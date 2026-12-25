"""Remote-browser attempts against a fake bank: lifecycle, login detection, the completion hook, cleanup.

No real Firefox starts: a fake launcher stands in, and the bank's `complete` hook is scripted.
"""

import asyncio
import dataclasses
import os
import shutil
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

from fastapi import HTTPException

from picsou_sidecar.remote_browser import attempts as attempts_module
from picsou_sidecar.remote_browser import display, firefox_profile
from picsou_sidecar.remote_browser.attempts import Attempts, Bank, Done, Failed, Retry
from picsou_sidecar.remote_browser.models import StartRequest, clamp_viewport

from test_remote_browser_profile import write_session_store

SIGNED_IN = "https://app.bank.invalid/home"
LOGIN = "https://bank.invalid/login"
DOMAIN = "bank.invalid"
LOG_NAME = "fake-auth"
PROFILES_ENV = "FAKE_PROFILES_DIR"


class FakeDisplay:
    def __init__(self, socket_path="/nonexistent.sock"):
        self.socket_path = socket_path
        self.stopped = 0
        self._alive = True

    def alive(self):
        return self._alive and not self.stopped

    async def stop(self):
        self.stopped += 1


class FakeLauncher:
    def __init__(self):
        self.calls = []
        self.displays = []
        self.accessible = False

    async def __call__(self, profile_dir, width, height, attempt_id, accessible=False):
        self.calls.append((profile_dir, width, height, attempt_id))
        self.accessible = accessible
        fake = FakeDisplay()
        self.displays.append(fake)
        return fake


def write_bank_cookie(profile, value="synthetic-secret"):
    """The session store of the profile: the signed-in page is open and one session cookie of the bank lives there."""
    return write_session_store(profile, SIGNED_IN, cookies=[
        {"name": "sid", "value": value, "host": "app.bank.invalid", "path": "/", "secure": True, "httponly": True},
        {"name": "track", "value": "x", "host": ".doubleclick.net", "path": "/"},
    ])


def is_signed_in(url):
    return bool(url) and url.startswith("https://app.bank.invalid/")


def bank_cookies(profile_dir):
    stored = firefox_profile.read_session_store(profile_dir)
    return firefox_profile.merge_cookies(
        DOMAIN, firefox_profile.sqlite_cookies(profile_dir),
        firefox_profile.session_store_cookies(stored) if stored else [],
    )


class FakeBank:
    """Scripted outcomes for the `complete` hook: the next one of `outcomes` (an exception is raised); Retry when empty."""

    def __init__(self):
        self.outcomes = []
        self.calls = []
        self.gate = None

    async def complete(self, attempt, cookies):
        self.calls.append((attempt.status, attempt.completing, cookies))
        if self.gate is not None:
            await self.gate.wait()
        outcome = self.outcomes.pop(0) if self.outcomes else Retry()
        if isinstance(outcome, BaseException):
            raise outcome
        return outcome

    def bank(self):
        return Bank(
            log_name=LOG_NAME, label="Fake", profiles_env=PROFILES_ENV, profiles_default="/nonexistent/profiles",
            socket_prefix="fake-vnc-", start_url=lambda: LOGIN, is_signed_in=is_signed_in,
            cookies=bank_cookies, complete=self.complete,
        )


class ProfileKeyAndViewportTest(unittest.TestCase):
    def test_profile_key_validation(self):
        for key, ok in (
            ("member-12", True), ("a", True), ("a" * 64, True), ("a" * 65, False), ("", False),
            ("Member-1", False), ("member_1", False), ("../etc", False), ("a/b", False), ("a b", False),
            ("member-1\n", False),
        ):
            with self.subTest(key=key):
                if ok:
                    self.assertEqual(StartRequest(profileKey=key).profileKey, key)
                else:
                    with self.assertRaises(ValueError):
                        StartRequest(profileKey=key)

    def test_viewport_is_clamped_and_defaults_to_a_phone(self):
        self.assertEqual(clamp_viewport(None, None), (412, 860))
        self.assertEqual(clamp_viewport(100, 100), (320, 480))
        self.assertEqual(clamp_viewport(5000, 5000), (1920, 1200))
        self.assertEqual(clamp_viewport(800, 600), (800, 600))
        self.assertEqual(clamp_viewport(500, None), (500, 860))


class AttemptTestCase(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {PROFILES_ENV: self.root.name}),
            patch.object(attempts_module, "POLL_SECONDS", 0.01),
            patch.object(attempts_module, "FETCH_RETRY_SECONDS", 0.05),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.launcher = FakeLauncher()
        self.fake_bank = FakeBank()
        self.attempts = Attempts(self.fake_bank.bank())
        self.attempts.launcher = self.launcher
        self.addAsyncCleanup(self.attempts.close_all)

    async def until(self, process_id, wanted, timeout=3.0):
        deadline = asyncio.get_running_loop().time() + timeout
        while True:
            body = await self.attempts.status(process_id)
            if body is not None and body["status"] in wanted:
                return body
            self.assertLess(asyncio.get_running_loop().time(), deadline, f"stuck at {body}")
            await asyncio.sleep(0.01)

    async def wait_for(self, condition, timeout=3.0):
        deadline = asyncio.get_running_loop().time() + timeout
        while not condition():
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)


class LoginDetectionTest(AttemptTestCase):
    async def test_signed_in_page_then_fetching_then_done_with_the_result(self):
        self.fake_bank.outcomes = [Done({"token": "tok-synthetic"})]
        self.fake_bank.gate = asyncio.Event()
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        self.assertEqual(self.launcher.calls[0][1:3], (412, 860))
        self.assertEqual(self.launcher.calls[0][0], profile)
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "WAITING_LOGIN"})

        write_session_store(profile, LOGIN)
        await asyncio.sleep(0.1)
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")
        self.assertEqual(self.fake_bank.calls, [])

        write_bank_cookie(profile)
        await self.wait_for(lambda: self.fake_bank.calls)
        # The hook runs with Firefox still open and the status FETCHING.
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "FETCHING"})
        self.assertEqual(self.launcher.displays[0].stopped, 0)
        self.fake_bank.gate.set()
        body = await self.until(attempt.process_id, {"DONE"})

        self.assertEqual(body, {"status": "DONE", "token": "tok-synthetic"})
        status, completing, cookies = self.fake_bank.calls[0]
        self.assertEqual((status, completing), ("FETCHING", True))
        # Only the bank's own cookies reach the hook.
        self.assertEqual(
            cookies,
            [{"name": "sid", "value": "synthetic-secret", "domain": "app.bank.invalid",
              "path": "/", "expires": -1, "httpOnly": True, "secure": True}],
        )
        # Firefox is stopped (gracefully) once the session is proven.
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_the_result_is_delivered_once_then_the_attempt_is_gone(self):
        self.fake_bank.outcomes = [Done({"token": "t"})]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        first = await self.until(attempt.process_id, {"DONE"})
        self.assertIn("token", first)
        self.assertIsNone(await self.attempts.status(attempt.process_id))

    async def test_a_done_without_a_result_stays_readable_until_the_retention_ends(self):
        self.fake_bank.outcomes = [Done()]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.until(attempt.process_id, {"DONE"})
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "DONE"})
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "DONE"})
        with patch.object(attempts_module, "FINISHED_RETENTION_SECONDS", 0):
            await self.attempts.expire()
        self.assertIsNone(await self.attempts.status(attempt.process_id))

    async def test_a_retry_keeps_waiting_and_a_later_done_finishes(self):
        self.fake_bank.outcomes = [Retry(), Retry(), Done({"token": "t"})]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.wait_for(lambda: len(self.fake_bank.calls) >= 2)
        body = await self.attempts.status(attempt.process_id)
        self.assertIn(body["status"], ("WAITING_LOGIN", "FETCHING"))
        self.assertNotIn("token", body)
        self.assertEqual(self.launcher.displays[0].stopped, 0)
        await self.until(attempt.process_id, {"DONE"})
        self.assertEqual(len(self.fake_bank.calls), 3)

    async def test_the_hook_is_not_called_again_before_the_retry_delay(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        with patch.object(attempts_module, "FETCH_RETRY_SECONDS", 30):
            await self.wait_for(lambda: self.fake_bank.calls)
            await asyncio.sleep(0.2)
        self.assertEqual(len(self.fake_bank.calls), 1)
        self.assertIn((await self.attempts.status(attempt.process_id))["status"], ("WAITING_LOGIN", "FETCHING"))

    async def test_a_failed_outcome_ends_the_attempt_with_its_error_code(self):
        self.fake_bank.outcomes = [Failed("SESSION_EXPIRED")]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "SESSION_EXPIRED"})
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_a_hook_that_raises_fails_the_attempt_without_leaking_the_error(self):
        self.fake_bank.outcomes = [RuntimeError("cookie value very-secret-cookie")]
        with self.assertLogs(LOG_NAME, level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "INTERNAL_ERROR"})
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertNotIn("very-secret-cookie", "\n".join(captured.output))
        self.assertIn("Fake remote login watcher failed error_type=RuntimeError", "\n".join(captured.output))

    async def test_a_session_store_left_by_an_earlier_login_is_not_this_attempts_page(self):
        profile = self.attempts.profile_dir("member-1")
        path = write_bank_cookie(profile)
        os.utime(path, (1000, 1000))
        attempt = await self.attempts.start("member-1", 412, 860)
        await asyncio.sleep(0.15)
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")
        self.assertEqual(self.fake_bank.calls, [])

    async def test_a_dead_browser_fails_the_attempt(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        self.launcher.displays[0]._alive = False
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body["errorCode"], "UPSTREAM_UNAVAILABLE")
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_logs_name_the_bank_and_never_carry_cookie_values_or_urls(self):
        self.fake_bank.outcomes = [Done({"token": "tok-synthetic"})]
        with self.assertLogs(LOG_NAME, level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_bank_cookie(self.attempts.profile_dir("member-1"), value="very-secret-cookie")
            await self.until(attempt.process_id, {"DONE"})
        text = "\n".join(captured.output)
        self.assertIn(f"INFO:{LOG_NAME}:Fake remote login started attempt={attempt.process_id[:8]}", text)
        self.assertIn(f"INFO:{LOG_NAME}:Fake remote login ended attempt={attempt.process_id[:8]} status=DONE", text)
        for secret in ("very-secret-cookie", "tok-synthetic", "bank.invalid", "home"):
            self.assertNotIn(secret, text)


class CompanionTest(AttemptTestCase):
    async def test_a_plain_start_is_not_accessible_and_has_no_companion(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        self.assertFalse(self.launcher.accessible)
        self.assertIsNone(attempt.companion)

    async def test_an_accessible_start_asks_the_display_for_the_accessibility_stack(self):
        await self.attempts.start("member-1", 1280, 900, accessible=True)
        self.assertTrue(self.launcher.accessible)
        self.assertEqual(self.launcher.calls[0][1:3], (1280, 900))

    async def test_the_companion_starts_after_the_launch_and_logs_its_kind(self):
        seen = []

        async def companion(attempt):
            seen.append((attempt.display is not None, attempt.process_id in self.attempts.items))
            await asyncio.Event().wait()

        with self.assertLogs(LOG_NAME, level="INFO") as captured:
            attempt = await self.attempts.start("member-1", 412, 860, kind="relogin", companion=companion)
        await self.wait_for(lambda: seen)
        self.assertEqual(seen, [(True, True)])
        self.assertIn("Fake remote relogin started attempt=", "\n".join(captured.output))
        self.assertFalse(attempt.companion.done())

    async def test_a_companion_attempt_leaves_a_live_hand_attempt_alone(self):
        manual = await self.attempts.start("member-1", 412, 860)

        async def companion(attempt):
            await asyncio.Event().wait()

        with self.assertRaises(HTTPException) as caught:
            await self.attempts.start("member-1", 1280, 900, companion=companion)
        self.assertEqual(caught.exception.status_code, 503)
        self.assertEqual((await self.attempts.status(manual.process_id))["status"], "WAITING_LOGIN")
        self.assertEqual(len(self.launcher.displays), 1)

    async def test_a_hand_attempt_replaces_a_live_companion_attempt(self):
        async def companion(attempt):
            await asyncio.Event().wait()

        auto = await self.attempts.start("member-1", 1280, 900, companion=companion)
        manual = await self.attempts.start("member-1", 412, 860)
        self.assertEqual((await self.attempts.status(auto.process_id))["status"], "CANCELLED")
        self.assertEqual((await self.attempts.status(manual.process_id))["status"], "WAITING_LOGIN")

    async def test_the_companion_is_cancelled_when_the_attempt_finishes(self):
        self.fake_bank.outcomes = [Done()]

        async def companion(attempt):
            await asyncio.Event().wait()

        attempt = await self.attempts.start("member-1", 412, 860, companion=companion)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.until(attempt.process_id, {"DONE"})
        await asyncio.sleep(0)
        self.assertTrue(attempt.companion.cancelled())

    async def test_the_companion_is_cancelled_on_cancel_failure_and_expiry(self):
        async def companion(attempt):
            await asyncio.Event().wait()

        attempt = await self.attempts.start("member-1", 412, 860, companion=companion)
        await self.attempts.cancel(attempt.process_id)
        await asyncio.sleep(0.05)
        self.assertTrue(attempt.companion.cancelled())

        failing = await self.attempts.start("member-1", 412, 860, companion=companion)
        self.fake_bank.outcomes = [Failed("X")]
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.until(failing.process_id, {"FAILED"})
        await asyncio.sleep(0.05)
        self.assertTrue(failing.companion.cancelled())

        expiring = await self.attempts.start("member-2", 412, 860, companion=companion)
        with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
            await self.attempts.expire()
        await asyncio.sleep(0.05)
        self.assertTrue(expiring.companion.cancelled())


class CompletionTtlTest(AttemptTestCase):
    async def test_the_ttl_does_not_end_an_attempt_while_the_hook_runs(self):
        # Revolut reads its accounts for minutes inside the hook: longer than the TTL.
        self.fake_bank.gate = asyncio.Event()
        self.fake_bank.outcomes = [Done()]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.wait_for(lambda: self.fake_bank.calls)
        try:
            with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
                body = await asyncio.wait_for(self.attempts.status(attempt.process_id), 1)
                await asyncio.wait_for(self.attempts.expire(), 1)
                await asyncio.sleep(0.05)
            self.assertEqual(body, {"status": "FETCHING"})
            self.assertEqual(self.launcher.displays[0].stopped, 0)
        finally:
            self.fake_bank.gate.set()
        self.assertEqual((await self.until(attempt.process_id, {"DONE", "FAILED"}))["status"], "DONE")

    async def test_the_ttl_applies_again_once_the_hook_asked_to_retry(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        with patch.object(attempts_module, "FETCH_RETRY_SECONDS", 30):
            await self.wait_for(lambda: self.fake_bank.calls)
            await self.wait_for(lambda: not attempt.completing)
            with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
                body = await self.attempts.status(attempt.process_id)
        self.assertEqual(body, {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})

    async def test_a_cancel_during_the_hook_ends_the_attempt_and_the_hook_is_abandoned(self):
        self.fake_bank.gate = asyncio.Event()
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(self.attempts.profile_dir("member-1"))
        await self.wait_for(lambda: self.fake_bank.calls)
        await self.attempts.cancel(attempt.process_id)
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "CANCELLED"})
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertFalse(attempt.completing)


    async def test_a_hook_that_never_returns_fails_the_attempt_and_frees_the_slot(self):
        self.fake_bank.gate = asyncio.Event()
        with patch.object(attempts_module, "COMPLETE_TIMEOUT_SECONDS", 0.05):
            attempt = await self.attempts.start("member-1", 412, 860)
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            body = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})
        self.assertFalse(attempt.completing)
        await attempt.stopping
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        await self.attempts.start("member-2", 412, 860)

    async def test_a_timeout_raised_inside_the_hook_is_the_hook_failing_not_the_bound(self):
        self.fake_bank.outcomes = [TimeoutError()]
        with self.assertLogs(LOG_NAME, level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            body = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "INTERNAL_ERROR"})
        self.assertNotIn("hook timed out", "\n".join(captured.output))

    async def test_a_cookie_read_that_never_returns_is_bounded_too(self):
        self.fake_bank.outcomes = [Done({"token": "t"})]
        release = threading.Event()
        self.addCleanup(release.set)

        def stuck_read(profile_dir):
            release.wait(5)
            return []

        self.attempts.bank = dataclasses.replace(self.attempts.bank, cookies=stuck_read)
        with patch.object(attempts_module, "COMPLETE_TIMEOUT_SECONDS", 0.05):
            attempt = await self.attempts.start("member-1", 412, 860)
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            body = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})
        self.assertEqual(self.fake_bank.calls, [])
        self.assertFalse(attempt.completing)


class LifecycleTest(AttemptTestCase):
    async def test_status_of_an_unknown_id_is_none(self):
        self.assertIsNone(await self.attempts.status("0" * 32))

    async def test_an_attempt_expires_after_the_ttl_and_its_processes_are_killed(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
            body = await self.attempts.status(attempt.process_id)
        self.assertEqual(body, {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_the_ttl_does_not_discard_a_validated_session_during_the_graceful_stop(self):
        release = asyncio.Event()

        class SlowStop(FakeDisplay):
            async def stop(self):
                self.stopped += 1
                await release.wait()

        async def launcher(profile_dir, width, height, attempt_id):
            display = SlowStop()
            self.launcher.displays.append(display)
            return display

        self.attempts.launcher = launcher
        attempt = await self.attempts.start("member-1", 412, 860)
        try:
            self.fake_bank.outcomes = [Done({"token": "t"})]
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            deadline = asyncio.get_running_loop().time() + 3
            while not self.launcher.displays[0].stopped:
                self.assertLess(asyncio.get_running_loop().time(), deadline)
                await asyncio.sleep(0.01)
            with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
                body = await asyncio.wait_for(self.attempts.status(attempt.process_id), 1)
                await asyncio.wait_for(self.attempts.expire(), 1)
                await asyncio.sleep(0.05)
            self.assertEqual(body, {"status": "FETCHING"})
            self.assertEqual(self.attempts.items[attempt.process_id].status, "FETCHING")
        finally:
            release.set()
        done = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(done["status"], "DONE")
        self.assertIn("token", done)

    async def test_the_sweeper_expires_an_abandoned_attempt(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        with patch.object(attempts_module, "ATTEMPT_TTL_SECONDS", 0):
            await self.attempts.expire()
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertEqual(self.attempts.items[attempt.process_id].error_code, "AUTH_ATTEMPT_EXPIRED")

    async def test_cancel_kills_the_processes_once_and_reports_it(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        self.assertTrue(await self.attempts.cancel(attempt.process_id))
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "CANCELLED"})
        self.assertFalse(await self.attempts.cancel(attempt.process_id))
        self.assertFalse(await self.attempts.cancel("unknown"))
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_at_most_one_live_attempt_at_a_time(self):
        # An Xvnc plus a Firefox is about 500 MB; the container is limited to 1g (Compose) / 1Gi (Helm).
        self.assertEqual(attempts_module.MAX_LIVE_ATTEMPTS, 1)
        await self.attempts.start("member-1", 412, 860)
        with self.assertRaises(HTTPException) as caught:
            await self.attempts.start("member-2", 412, 860)
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (503, "UPSTREAM_UNAVAILABLE"))
        self.assertEqual(len(self.launcher.displays), 1)

    async def test_a_new_start_for_the_same_profile_cancels_the_old_attempt_first(self):
        first = await self.attempts.start("member-1", 412, 860)
        second = await self.attempts.start("member-1", 412, 860)
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertEqual((await self.attempts.status(first.process_id))["status"], "CANCELLED")
        self.assertEqual((await self.attempts.status(second.process_id))["status"], "WAITING_LOGIN")

    async def test_a_launch_failure_is_a_503_and_leaves_nothing_behind(self):
        async def failing(*_):
            raise RuntimeError("Xvnc did not open its socket in time")
        self.attempts.launcher = failing
        with self.assertRaises(HTTPException) as caught:
            await self.attempts.start("member-1", 412, 860)
        self.assertEqual(caught.exception.status_code, 503)
        self.assertEqual(self.attempts.items, {})

    async def test_forget_cancels_and_deletes_only_that_profile(self):
        await self.attempts.start("member-1", 412, 860)
        mine, other = (self.attempts.profile_dir(k) for k in ("member-1", "member-2"))
        for path in (mine, other):
            os.makedirs(path)
            open(os.path.join(path, "cookies.sqlite"), "w").close()
        await self.attempts.forget("member-1")
        self.assertFalse(os.path.exists(mine))
        self.assertTrue(os.path.exists(other))
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    def test_a_profile_key_cannot_leave_the_profiles_root(self):
        for key in ("..", "../etc", "member-1/../..", "", "Member-1", "a/b"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.attempts.profile_dir(key)

    async def test_close_all_stops_every_attempt(self):
        await self.attempts.start("member-1", 412, 860)
        await self.attempts.close_all()
        self.assertEqual([d.stopped for d in self.launcher.displays], [1])

    async def test_a_bank_that_discards_profiles_deletes_them_on_cancel_and_finish(self):
        self.attempts.bank = dataclasses.replace(self.attempts.bank, discard_profile=True)
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        os.makedirs(profile)
        await self.attempts.cancel(attempt.process_id)
        self.assertFalse(os.path.exists(profile))

        self.fake_bank.outcomes = [Done({"token": "t"})]
        attempt = await self.attempts.start("member-1", 412, 860)
        write_bank_cookie(profile)
        await self.until(attempt.process_id, {"DONE"})
        self.assertFalse(os.path.exists(profile))


class SlowStopDisplay(FakeDisplay):
    """A display whose stop takes as long as the test lets it: Firefox flushing its profile."""

    def __init__(self):
        super().__init__()
        self.release = asyncio.Event()
        self.finished = False

    async def stop(self):
        self.stopped += 1
        await self.release.wait()
        self.finished = True


class ProfileRaceTest(AttemptTestCase):
    async def start_with_slow_stop(self, key="member-1"):
        slow = SlowStopDisplay()
        launches = []

        async def launcher(profile_dir, width, height, attempt_id):
            launches.append(slow if not launches else FakeDisplay())
            return launches[-1]

        self.attempts.launcher = launcher
        attempt = await self.attempts.start(key, 412, 860)
        return attempt, slow, launches

    async def test_another_members_firefox_still_stopping_holds_the_only_slot(self):
        attempt, slow, launches = await self.start_with_slow_stop()
        self.addCleanup(slow.release.set)
        cancel = asyncio.ensure_future(self.attempts.cancel(attempt.process_id))
        await asyncio.sleep(0.05)
        self.assertFalse(attempt.live)
        with self.assertRaises(HTTPException) as caught:
            await self.attempts.start("member-2", 412, 860)
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (503, "UPSTREAM_UNAVAILABLE"))
        self.assertEqual(len(launches), 1, "a second Xvnc and Firefox started while the first still held its memory")
        slow.release.set()
        await cancel
        await self.attempts.start("member-2", 412, 860)
        self.assertEqual(len(launches), 2)

    async def test_a_start_waits_for_the_previous_firefox_to_finish_stopping(self):
        attempt, slow, launches = await self.start_with_slow_stop()
        cancel = asyncio.ensure_future(self.attempts.cancel(attempt.process_id))
        await asyncio.sleep(0.05)
        restart = asyncio.ensure_future(self.attempts.start("member-1", 412, 860))
        await asyncio.sleep(0.05)
        self.assertEqual(len(launches), 1, "the new Firefox started while the old one still held the profile")
        slow.release.set()
        await cancel
        second = await restart
        self.assertTrue(slow.finished)
        self.assertEqual(len(launches), 2)
        self.assertEqual(second.status, "WAITING_LOGIN")

    async def test_forget_waits_for_the_stopping_firefox_before_deleting(self):
        attempt, slow, _ = await self.start_with_slow_stop()
        profile = self.attempts.profile_dir("member-1")
        os.makedirs(profile)
        cancel = asyncio.ensure_future(self.attempts.cancel(attempt.process_id))
        await asyncio.sleep(0.05)
        forget = asyncio.ensure_future(self.attempts.forget("member-1"))
        await asyncio.sleep(0.05)
        self.assertTrue(os.path.exists(profile), "the profile was deleted under a Firefox that was still flushing")
        slow.release.set()
        await asyncio.gather(cancel, forget)
        self.assertFalse(os.path.exists(profile))

    async def test_forget_holds_the_start_lock_so_a_start_in_flight_finishes_first(self):
        release = asyncio.Event()
        launches = []

        async def launcher(profile_dir, width, height, attempt_id):
            launches.append(profile_dir)
            await release.wait()
            return FakeDisplay()

        self.attempts.launcher = launcher
        profile = self.attempts.profile_dir("member-1")
        os.makedirs(profile)
        start = asyncio.ensure_future(self.attempts.start("member-1", 412, 860))
        await asyncio.sleep(0.05)
        forget = asyncio.ensure_future(self.attempts.forget("member-1"))
        await asyncio.sleep(0.05)
        self.assertFalse(forget.done(), "forget ran while a start was launching into the profile")
        self.assertTrue(os.path.exists(profile))
        release.set()
        await asyncio.gather(start, forget)
        self.assertFalse(os.path.exists(profile))
        self.assertEqual(self.launcher.displays, [])

    async def test_forget_of_an_absent_profile_is_fine_but_a_real_error_is_raised(self):
        await self.attempts.forget("member-9")
        profile = self.attempts.profile_dir("member-1")
        os.makedirs(profile)

        def rmtree(path, ignore_errors=False, **kwargs):
            # What the real one does: the error is swallowed only when the caller asks for it.
            if not ignore_errors:
                raise PermissionError("denied")

        with patch.object(shutil, "rmtree", rmtree):
            with self.assertRaises(PermissionError):
                await self.attempts.forget("member-1")


class ReconcileTest(AttemptTestCase):
    def make_profile(self, key, age=3600.0):
        """A profile directory last touched `age` seconds ago."""
        path = self.attempts.profile_dir(key)
        os.makedirs(path)
        cookies = os.path.join(path, "cookies.sqlite")
        open(cookies, "w").close()
        old = time.time() - age
        for target in (cookies, path):
            os.utime(target, (old, old))
        return path

    async def test_keeps_the_listed_profiles_and_deletes_the_others(self):
        kept = self.make_profile("member-1")
        gone = [self.make_profile("member-2"), self.make_profile("member-3")]
        self.assertEqual(await self.attempts.reconcile(["member-1"]), 2)
        self.assertTrue(os.path.exists(kept))
        self.assertFalse(any(os.path.exists(p) for p in gone))
        self.assertEqual(await self.attempts.reconcile(["member-1"]), 0)

    async def test_an_empty_keep_list_deletes_every_stale_profile(self):
        path = self.make_profile("member-1")
        self.assertEqual(await self.attempts.reconcile([]), 1)
        self.assertFalse(os.path.exists(path))

    async def test_a_missing_root_is_fine(self):
        self.root.cleanup()
        self.assertEqual(await self.attempts.reconcile(["member-1"]), 0)

    async def test_a_profile_with_a_live_attempt_is_left_alone(self):
        await self.attempts.start("member-1", 412, 860)
        path = self.make_profile("member-1")
        self.assertEqual(await self.attempts.reconcile([]), 0)
        self.assertTrue(os.path.exists(path))
        self.assertEqual(self.launcher.displays[0].stopped, 0)

    async def test_a_profile_whose_firefox_is_still_stopping_is_left_alone(self):
        attempt, slow, _ = await ProfileRaceTest.start_with_slow_stop(self)
        path = self.make_profile("member-1")
        cancel = asyncio.ensure_future(self.attempts.cancel(attempt.process_id))
        await asyncio.sleep(0.05)
        self.assertEqual(await self.attempts.reconcile([]), 0)
        self.assertTrue(os.path.exists(path))
        slow.release.set()
        await cancel
        self.assertEqual(await self.attempts.reconcile([]), 1)

    async def test_a_start_in_flight_holds_the_reconcile_off(self):
        release = asyncio.Event()

        async def launcher(profile_dir, width, height, attempt_id):
            await release.wait()
            return FakeDisplay()

        self.attempts.launcher = launcher
        path = self.make_profile("member-1")
        start = asyncio.ensure_future(self.attempts.start("member-1", 412, 860))
        await asyncio.sleep(0.05)
        self.assertEqual(await self.attempts.reconcile([]), 0)
        self.assertTrue(os.path.exists(path))
        release.set()
        await start

    async def test_a_profile_touched_within_the_attempt_ttl_is_left_alone(self):
        fresh = self.make_profile("member-1", age=30)
        fresh_file = self.make_profile("member-2")
        os.utime(os.path.join(fresh_file, "cookies.sqlite"))
        old = self.make_profile("member-3", age=attempts_module.ATTEMPT_TTL_SECONDS + 60)
        self.assertEqual(await self.attempts.reconcile([]), 1)
        self.assertTrue(os.path.exists(fresh) and os.path.exists(fresh_file))
        self.assertFalse(os.path.exists(old))

    async def test_symlinks_files_and_foreign_names_are_never_followed_or_deleted(self):
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        precious = os.path.join(outside.name, "precious")
        open(precious, "w").close()
        os.symlink(outside.name, os.path.join(self.root.name, "member-link"))
        stray_file = os.path.join(self.root.name, "member-file")
        open(stray_file, "w").close()
        foreign = os.path.join(self.root.name, "Not_A_Key")
        os.makedirs(foreign)
        inner = self.make_profile("member-1")
        escape = os.path.join(inner, "escape")
        os.symlink(outside.name, escape)
        old = time.time() - 3600
        os.utime(escape, (old, old), follow_symlinks=False)
        os.utime(inner, (old, old))
        self.assertEqual(await self.attempts.reconcile([]), 1)
        self.assertTrue(os.path.exists(precious), "reconcile followed a symlink out of the root")
        self.assertTrue(os.path.islink(os.path.join(self.root.name, "member-link")))
        self.assertTrue(os.path.exists(stray_file) and os.path.exists(foreign))
        self.assertFalse(os.path.exists(inner))

    async def test_one_undeletable_profile_does_not_stop_the_others(self):
        self.make_profile("member-1")
        self.make_profile("member-2")
        real = shutil.rmtree

        def rmtree(path, *args, **kwargs):
            if path.endswith("member-1"):
                raise PermissionError("denied")
            return real(path, *args, **kwargs)

        with patch.object(shutil, "rmtree", rmtree), self.assertLogs(LOG_NAME, "WARNING") as logs:
            self.assertEqual(await self.attempts.reconcile([]), 1)
        self.assertNotIn("member-1", "\n".join(logs.output))
        self.assertTrue(os.path.exists(self.attempts.profile_dir("member-1")))


class RealLauncherTest(AttemptTestCase):
    async def test_the_default_launcher_passes_the_banks_start_url_and_socket_prefix_to_the_display(self):
        calls = []

        async def launch_display(*args, **kwargs):
            calls.append((args, kwargs))
            return FakeDisplay()

        attempts = Attempts(self.fake_bank.bank())
        self.addAsyncCleanup(attempts.close_all)
        with patch.object(display, "launch_display", launch_display):
            await attempts.start("member-1", 412, 860)
            await attempts.cancel(next(iter(attempts.items)))
            await attempts.start("member-1", 1280, 900, accessible=True)
        (args, kwargs), (_, accessible_kwargs) = calls
        self.assertEqual(args[:3], (attempts.profile_dir("member-1"), 412, 860))
        self.assertEqual(kwargs, {"start_url": LOGIN, "socket_prefix": "fake-vnc-"})
        self.assertEqual(accessible_kwargs, {"start_url": LOGIN, "socket_prefix": "fake-vnc-", "accessible": True})

    async def test_the_profiles_root_comes_from_the_banks_variable_with_its_default(self):
        self.assertEqual(self.attempts.profiles_root(), self.root.name)
        with patch.dict(os.environ):
            os.environ.pop(PROFILES_ENV)
            self.assertEqual(self.attempts.profiles_root(), "/nonexistent/profiles")


if __name__ == "__main__":
    unittest.main()
