"""Remote-browser login: attempts, login detection, routes and the VNC websocket. No real Firefox starts here."""

import asyncio
import json
import os
import socketserver
import tempfile
import threading
import time
import unittest
from unittest.mock import Mock, patch

import httpx
from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from picsou_sidecar import KEY_HEADER

import display
import main
import remote
from test_firefox_profile import write_session_store

DASHBOARD = "https://global.americanexpress.com/dashboard"
LOGIN = "https://www.americanexpress.com/fr-fr/account/login/"
KEY = "test-key"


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


def member_transport(status=200, payload=None, calls=None):
    def handler(request: httpx.Request) -> httpx.Response:
        if calls is not None:
            calls.append(request)
        if request.url.path != "/api/servicing/v1/member":
            return httpx.Response(404)
        body = {"accounts": [{"account_token": "tok-synthetic"}]} if payload is None else payload
        return httpx.Response(status, json=body if status == 200 else {})
    return httpx.MockTransport(handler)


def write_amex_cookie(profile, value="synthetic-secret"):
    """The session store of the profile: the dashboard is open and one AMEX session cookie lives there."""
    return write_session_store(profile, DASHBOARD, cookies=[
        {"name": "sid", "value": value, "host": "global.americanexpress.com", "path": "/", "secure": True, "httponly": True},
    ])


class ProfileKeyAndViewportTest(unittest.TestCase):
    def test_profile_key_validation(self):
        for key, ok in (
            ("member-12", True), ("a", True), ("a" * 64, True), ("a" * 65, False), ("", False),
            ("Member-1", False), ("member_1", False), ("../etc", False), ("a/b", False), ("a b", False),
            ("member-1\n", False),
        ):
            with self.subTest(key=key):
                if ok:
                    self.assertEqual(remote.StartRequest(profileKey=key).profileKey, key)
                else:
                    with self.assertRaises(ValueError):
                        remote.StartRequest(profileKey=key)

    def test_viewport_is_clamped_and_defaults_to_a_phone(self):
        self.assertEqual(remote.clamp_viewport(None, None), (412, 860))
        self.assertEqual(remote.clamp_viewport(100, 100), (320, 480))
        self.assertEqual(remote.clamp_viewport(5000, 5000), (1920, 1200))
        self.assertEqual(remote.clamp_viewport(800, 600), (800, 600))
        self.assertEqual(remote.clamp_viewport(500, None), (500, 860))


class AttemptTestCase(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target, value in (
            (patch.dict(os.environ, {"AMEX_PROFILES_DIR": self.root.name}), None),
            (patch.object(remote, "POLL_SECONDS", 0.01), None),
            (patch.object(remote, "FETCH_RETRY_SECONDS", 0.05), None),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.launcher = FakeLauncher()
        self.attempts = remote.Attempts()
        self.attempts.launcher = self.launcher
        self.attempts.transport = member_transport()
        self.addAsyncCleanup(self.attempts.close_all)

    async def until(self, process_id, wanted, timeout=3.0):
        deadline = asyncio.get_running_loop().time() + timeout
        while True:
            body = await self.attempts.status(process_id)
            if body is not None and body["status"] in wanted:
                return body
            self.assertLess(asyncio.get_running_loop().time(), deadline, f"stuck at {body}")
            await asyncio.sleep(0.01)


class LoginDetectionTest(AttemptTestCase):
    async def test_dashboard_then_fetching_then_done_with_the_session_state(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        self.assertEqual(self.launcher.calls[0][1:3], (412, 860))
        self.assertEqual(self.launcher.calls[0][0], profile)
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "WAITING_LOGIN"})

        write_session_store(profile, LOGIN)
        await asyncio.sleep(0.1)
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")

        member_calls = []
        self.attempts.transport = member_transport(calls=member_calls)
        write_amex_cookie(profile)
        body = await self.until(attempt.process_id, {"DONE"})

        state = json.loads(body["sessionState"])
        self.assertEqual(state["accountToken"], "tok-synthetic")
        self.assertEqual(
            state["cookies"],
            [{"name": "sid", "value": "synthetic-secret", "domain": "global.americanexpress.com",
              "path": "/", "expires": -1, "httpOnly": True, "secure": True}],
        )
        self.assertEqual(set(state), {"cookies", "accountToken"})
        self.assertEqual(member_calls[0].headers["cookie"], "sid=synthetic-secret")
        # Firefox is stopped (gracefully) once the session is read.
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_the_session_state_is_delivered_once_then_the_attempt_is_gone(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_amex_cookie(self.attempts.profile_dir("member-1"))
        first = await self.until(attempt.process_id, {"DONE"})
        self.assertIn("sessionState", first)
        self.assertIsNone(await self.attempts.status(attempt.process_id))

    async def test_a_401_from_the_member_api_keeps_waiting_and_a_later_200_finishes(self):
        calls = []
        self.attempts.transport = member_transport(status=401, calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_amex_cookie(self.attempts.profile_dir("member-1"))
        deadline = asyncio.get_running_loop().time() + 3
        while len(calls) < 2:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        body = await self.attempts.status(attempt.process_id)
        self.assertIn(body["status"], ("WAITING_LOGIN", "FETCHING"))
        self.assertNotIn("sessionState", body)
        self.assertEqual(self.launcher.displays[0].stopped, 0)

        self.attempts.transport = member_transport()
        await self.until(attempt.process_id, {"DONE"})

    async def test_a_member_answer_without_an_account_token_does_not_finish(self):
        calls = []
        self.attempts.transport = member_transport(payload={"accounts": []}, calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_amex_cookie(self.attempts.profile_dir("member-1"))
        deadline = asyncio.get_running_loop().time() + 3
        while not calls:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        self.assertNotEqual((await self.attempts.status(attempt.process_id))["status"], "DONE")

    async def test_a_session_store_left_by_an_earlier_login_is_not_this_attempts_page(self):
        profile = self.attempts.profile_dir("member-1")
        path = write_amex_cookie(profile)
        os.utime(path, (1000, 1000))
        attempt = await self.attempts.start("member-1", 412, 860)
        await asyncio.sleep(0.15)
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")

    async def test_a_dead_browser_fails_the_attempt(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        self.launcher.displays[0]._alive = False
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body["errorCode"], "UPSTREAM_UNAVAILABLE")
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_logs_never_carry_cookie_values_or_urls(self):
        with self.assertLogs("amex-auth", level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_amex_cookie(self.attempts.profile_dir("member-1"), value="very-secret-cookie")
            await self.until(attempt.process_id, {"DONE"})
        text = "\n".join(captured.output)
        for secret in ("very-secret-cookie", "tok-synthetic", "americanexpress.com", "dashboard"):
            self.assertNotIn(secret, text)


class LifecycleTest(AttemptTestCase):
    async def test_status_of_an_unknown_id_is_none(self):
        self.assertIsNone(await self.attempts.status("0" * 32))

    async def test_an_attempt_expires_after_the_ttl_and_its_processes_are_killed(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        with patch.object(remote, "ATTEMPT_TTL_SECONDS", 0):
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
            write_amex_cookie(self.attempts.profile_dir("member-1"))
            deadline = asyncio.get_running_loop().time() + 3
            while not self.launcher.displays[0].stopped:
                self.assertLess(asyncio.get_running_loop().time(), deadline)
                await asyncio.sleep(0.01)
            with patch.object(remote, "ATTEMPT_TTL_SECONDS", 0):
                body = await asyncio.wait_for(self.attempts.status(attempt.process_id), 1)
                await asyncio.wait_for(self.attempts.expire(), 1)
                await asyncio.sleep(0.05)
            self.assertEqual(body, {"status": "FETCHING"})
            self.assertEqual(self.attempts.items[attempt.process_id].status, "FETCHING")
        finally:
            release.set()
        done = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(done["status"], "DONE")
        self.assertIn("sessionState", done)

    async def test_the_sweeper_expires_an_abandoned_attempt(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        with patch.object(remote, "ATTEMPT_TTL_SECONDS", 0):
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
        self.assertEqual(remote.MAX_LIVE_ATTEMPTS, 1)
        await self.attempts.start("member-1", 412, 860)
        with self.assertRaises(remote.HTTPException) as caught:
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
        with self.assertRaises(remote.HTTPException) as caught:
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

        with patch.object(remote.shutil, "rmtree", rmtree):
            with self.assertRaises(PermissionError):
                await self.attempts.forget("member-1")


class StopProcessTest(unittest.IsolatedAsyncioTestCase):
    async def test_sigterm_is_enough_for_a_process_that_exits(self):
        process = await asyncio.create_subprocess_exec("sleep", "30", start_new_session=True)
        await display.stop_process(process, grace=2)
        self.assertEqual(process.returncode, -15)

    async def test_a_process_that_ignores_sigterm_is_killed_after_the_grace_period(self):
        process = await asyncio.create_subprocess_exec(
            "sh", "-c", "trap '' TERM; echo ready; while true; do sleep 1; done",
            stdout=asyncio.subprocess.PIPE, start_new_session=True,
        )
        await process.stdout.readline()
        await display.stop_process(process, grace=0.2)
        self.assertEqual(process.returncode, -9)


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
        old = self.make_profile("member-3", age=remote.ATTEMPT_TTL_SECONDS + 60)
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
        real = remote.shutil.rmtree

        def rmtree(path, *args, **kwargs):
            if path.endswith("member-1"):
                raise PermissionError("denied")
            return real(path, *args, **kwargs)

        with patch.object(remote.shutil, "rmtree", rmtree), self.assertLogs("amex-auth", "WARNING") as logs:
            self.assertEqual(await self.attempts.reconcile([]), 1)
        self.assertNotIn("member-1", "\n".join(logs.output))
        self.assertTrue(os.path.exists(self.attempts.profile_dir("member-1")))


class RoutesTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "AMEX_PROFILES_DIR": self.root.name}),
            patch.object(remote, "attempts", remote.Attempts()),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.launcher = FakeLauncher()
        remote.attempts.launcher = self.launcher
        self.headers = {KEY_HEADER: KEY}

    def client(self):
        return TestClient(main.app)

    def test_start_status_cancel_round_trip(self):
        with self.client() as client:
            started = client.post("/remote/start", headers=self.headers, json={
                "profileKey": "member-12", "viewport": {"width": 100, "height": 5000},
            })
            self.assertEqual(started.status_code, 200)
            process_id = started.json()["processId"]
            self.assertRegex(process_id, r"^[0-9a-f]{32}$")
            self.assertEqual(started.json()["status"], "WAITING_LOGIN")
            self.assertEqual(self.launcher.calls[0][1:3], (320, 1200))

            status = client.get(f"/remote/status/{process_id}", headers=self.headers)
            self.assertEqual((status.status_code, status.json()), (200, {"status": "WAITING_LOGIN"}))
            self.assertEqual(client.get("/remote/status/nope", headers=self.headers).status_code, 404)

            cancelled = client.post(f"/remote/cancel/{process_id}", headers=self.headers)
            self.assertEqual(cancelled.json(), {"cancelled": True})
            self.assertEqual(client.get(f"/remote/status/{process_id}", headers=self.headers).json(), {"status": "CANCELLED"})
            self.assertEqual(client.post(f"/remote/cancel/{process_id}", headers=self.headers).json(), {"cancelled": False})

    def test_start_defaults_the_viewport_and_rejects_a_bad_profile_key_with_400(self):
        with self.client() as client:
            ok = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-1"})
            self.assertEqual(ok.status_code, 200)
            self.assertEqual(self.launcher.calls[0][1:3], (412, 860))
            for body in ({"profileKey": "Member 1"}, {"profileKey": "../x"}, {}, {"profileKey": "a", "extra": 1}):
                with self.subTest(body=body):
                    response = client.post("/remote/start", headers=self.headers, json=body)
                    self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))
            client.post(f"/remote/cancel/{ok.json()['processId']}", headers=self.headers)

    def test_a_second_live_attempt_is_a_503(self):
        with self.client() as client:
            first = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-1"}).json()["processId"]
            second = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-2"})
            self.assertEqual((second.status_code, second.json()), (503, {"detail": "UPSTREAM_UNAVAILABLE"}))
            client.post(f"/remote/cancel/{first}", headers=self.headers)

    def test_forget_deletes_the_profile_and_answers_204(self):
        profile = os.path.join(self.root.name, "member-7")
        os.makedirs(profile)
        with self.client() as client:
            response = client.post("/remote/forget", headers=self.headers, json={"profileKey": "member-7"})
            self.assertEqual((response.status_code, response.content), (204, b""))
            self.assertFalse(os.path.exists(profile))
            self.assertEqual(
                client.post("/remote/forget", headers=self.headers, json={"profileKey": "../x"}).status_code, 400)

    def test_reconcile_deletes_the_profiles_not_kept_and_reports_the_count(self):
        old = time.time() - 3600
        for key in ("member-1", "member-2"):
            path = os.path.join(self.root.name, key)
            os.makedirs(path)
            os.utime(path, (old, old))
        with self.client() as client:
            response = client.post("/remote/reconcile", headers=self.headers, json={"keep": ["member-1"]})
            self.assertEqual((response.status_code, response.json()), (200, {"deleted": 1}))
            self.assertTrue(os.path.exists(os.path.join(self.root.name, "member-1")))
            self.assertFalse(os.path.exists(os.path.join(self.root.name, "member-2")))

    def test_reconcile_rejects_a_bad_key_a_missing_list_and_extra_fields_with_400(self):
        with self.client() as client:
            for body in ({"keep": ["../etc"]}, {"keep": ["Member-1"]}, {"keep": "member-1"}, {}, {"keep": [], "x": 1}):
                with self.subTest(body=body):
                    self.assertEqual(
                        client.post("/remote/reconcile", headers=self.headers, json=body).status_code, 400)

    def test_every_remote_route_is_behind_the_sidecar_key(self):
        with self.client() as client:
            for method, path in (("POST", "/remote/start"), ("POST", "/remote/relogin"), ("GET", "/remote/status/x"),
                                 ("POST", "/remote/cancel/x"), ("POST", "/remote/forget"),
                                 ("POST", "/remote/reconcile")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)


class ChildEnvTest(unittest.TestCase):
    def test_only_the_allowlist_reaches_xvnc_and_firefox(self):
        parent = {
            "APP_SIDECAR_API_KEY": "sidecar-secret", "SECRET_THING": "x", "HOME": "/home/amex", "PATH": "/usr/bin",
            "LANG": "C", "LC_ALL": "C", "TZ": "UTC", "MOZ_FOO": "1", "XDG_RUNTIME_DIR": "/run", "DATABASE_URL": "postgres://",
        }
        with patch.dict(os.environ, parent, clear=True):
            env = display.child_env({"DISPLAY": ":20"})
        self.assertEqual(set(env), {"HOME", "PATH", "LANG", "LC_ALL", "TZ", "MOZ_FOO", "XDG_RUNTIME_DIR", "DISPLAY"})
        self.assertNotIn("sidecar-secret", env.values())


class FakeProcessesTestCase(unittest.IsolatedAsyncioTestCase):
    """launch_display with every subprocess faked: the calls and the terminate order are recorded."""

    accessible = False
    fail_on: str | None = None

    async def asyncSetUp(self):
        self.calls = []
        self.stopped = []
        stopped = self.stopped
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        profile_dir = os.path.join(self.tmp.name, "profile")

        async def fake_exec(*argv, **kwargs):
            self.calls.append((argv, kwargs))
            if argv[0] == self.fail_on:
                raise OSError(2, "No such file or directory")

            class Process:
                returncode = None
                pid = 0

                def terminate(self):
                    stopped.append(argv[0])
                    self.returncode = 0

                def kill(self):
                    self.returncode = -9

                async def wait(self):
                    self.returncode = self.returncode or 0

            return Process()

        async def ready(path, xvnc):
            self.socket_dir_mode = os.stat(os.path.dirname(path)).st_mode & 0o777

        async def present(path, process, what):
            pass

        for target in (
            patch.object(display, "SOCKET_DIR", self.tmp.name),
            patch.object(display.asyncio, "create_subprocess_exec", fake_exec),
            patch.object(display, "_wait_for_socket", ready),
            patch.object(display, "_wait_for_path", present),
            patch.object(display, "A11Y_SETTLE_SECONDS", 0),
            patch.object(display.os, "killpg"),
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "sidecar-secret", "PATH": "/usr/bin", "HOME": "/home/amex"}),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.profile_dir = profile_dir
        if self.fail_on is not None:
            with self.assertRaises(OSError):
                await display.launch_display(profile_dir, 412, 860, "abc", accessible=self.accessible)
            return
        self.display = await display.launch_display(profile_dir, 412, 860, "abc", accessible=self.accessible)
        self.addAsyncCleanup(self.display.stop)

    def display_number(self):
        argv, _ = self.calls[0]
        return argv[1]

    def call(self, binary):
        return next(call for call in self.calls if call[0][0] == binary)


class LaunchDisplayTest(FakeProcessesTestCase):
    """What launch_display passes to the processes it starts."""

    async def test_xvnc_has_no_tcp_listener_and_a_private_0600_unix_socket(self):
        argv, _ = self.calls[0]
        self.assertEqual(argv[0], "Xvnc")
        self.assertEqual(argv[argv.index("-rfbport") + 1], "-1")
        self.assertEqual(argv[argv.index("-rfbunixmode") + 1], "0600")
        self.assertEqual(argv[argv.index("-nolisten") + 1], "tcp")
        self.assertEqual(argv[argv.index("-rfbunixpath") + 1], self.display.socket_path)

    async def test_the_socket_lives_in_its_own_0700_directory_removed_with_the_display(self):
        socket_dir = os.path.dirname(self.display.socket_path)
        self.assertNotEqual(socket_dir, self.tmp.name)
        self.assertEqual(self.socket_dir_mode, 0o700)
        await self.display.stop()
        self.assertFalse(os.path.exists(socket_dir))

    async def test_neither_process_inherits_the_sidecar_key(self):
        for argv, kwargs in self.calls:
            with self.subTest(process=argv[0]):
                self.assertIn("env", kwargs)
                self.assertNotIn("APP_SIDECAR_API_KEY", kwargs["env"])
                self.assertEqual(kwargs["env"]["PATH"], "/usr/bin")
        self.assertEqual(self.calls[-1][1]["env"]["DISPLAY"], self.display_number())

    async def test_a_window_manager_keeps_firefox_maximised_on_the_same_display(self):
        argv, kwargs = self.call("matchbox-window-manager")
        self.assertEqual(argv, ("matchbox-window-manager", "-use_titlebar", "no"))
        self.assertEqual(kwargs["env"]["DISPLAY"], self.display_number())
        self.assertEqual(self.calls[-1][0][0], "firefox")

    async def test_stop_ends_every_process_in_reverse_start_order(self):
        await self.display.stop()
        self.assertEqual(self.stopped, [argv[0] for argv, _ in reversed(self.calls)])


class AccessibleLaunchDisplayTest(LaunchDisplayTest):
    """A relogin display adds a dbus session and the AT-SPI launcher, without loosening the environment."""

    accessible = True

    async def test_the_accessibility_stack_starts_between_xvnc_and_firefox(self):
        self.assertEqual(
            [argv[0] for argv, _ in self.calls],
            ["Xvnc", "matchbox-window-manager", "dbus-daemon", "/usr/libexec/at-spi-bus-launcher", "firefox"],
        )

    async def test_the_bus_socket_lives_in_the_private_directory_and_firefox_gets_the_bus(self):
        socket_dir = os.path.dirname(self.display.socket_path)
        bus = f"unix:path={os.path.join(socket_dir, 'dbus.sock')}"
        self.assertIn(f"--address={bus}", self.call("dbus-daemon")[0])
        firefox_env = self.call("firefox")[1]["env"]
        self.assertEqual(firefox_env["DBUS_SESSION_BUS_ADDRESS"], bus)
        self.assertEqual(firefox_env["GNOME_ACCESSIBILITY"], "1")
        self.assertEqual(self.display.a11y_env["DBUS_SESSION_BUS_ADDRESS"], bus)
        await self.display.stop()
        self.assertFalse(os.path.exists(socket_dir))


class FirefoxLaunchFailureTest(FakeProcessesTestCase):
    """Firefox cannot start: what already runs is stopped, not left behind."""

    accessible = True
    fail_on = "firefox"

    async def test_what_started_is_stopped_in_reverse_order(self):
        self.assertEqual(
            self.stopped, ["/usr/libexec/at-spi-bus-launcher", "dbus-daemon", "matchbox-window-manager", "Xvnc"],
        )


class LaunchDisplayFailureTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_socket_dir_that_cannot_be_made_releases_the_display_number(self):
        before = set(display._display_numbers)
        with patch.object(display.tempfile, "mkdtemp", side_effect=OSError(28, "No space left on device")):
            with self.assertRaises(OSError):
                await display.launch_display("/nonexistent", 412, 860, "abc")
        self.assertEqual(display._display_numbers, before)


class UnixEcho(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


class EchoHandler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(b"RFB 003.008\n")
        while data := self.request.recv(4096):
            self.request.sendall(b"echo:" + data)


class WebSocketTest(unittest.TestCase):
    def setUp(self):
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(remote, "attempts", remote.Attempts()),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.socket_dir = tempfile.mkdtemp(prefix="vnc")
        self.addCleanup(os.rmdir, self.socket_dir)
        self.socket_path = os.path.join(self.socket_dir, "s.sock")
        self.server = UnixEcho(self.socket_path, EchoHandler)
        self.addCleanup(self._close_server)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.display = FakeDisplay(self.socket_path)
        attempt = remote.Attempt("a" * 32, "member-1")
        attempt.display = self.display
        remote.attempts.items[attempt.process_id] = attempt
        self.process_id = attempt.process_id

    def _close_server(self):
        self.server.shutdown()
        self.server.server_close()
        if os.path.exists(self.socket_path):
            os.remove(self.socket_path)

    def assert_closed_1008(self, path, headers):
        with TestClient(main.app) as client:
            with self.assertRaises(WebSocketDisconnect) as caught:
                with client.websocket_connect(path, headers=headers):
                    pass
        self.assertEqual(caught.exception.code, 1008)

    def test_a_missing_or_wrong_key_closes_with_1008(self):
        path = f"/remote/view/{self.process_id}"
        for headers in ({}, {KEY_HEADER: "wrong"}, {KEY_HEADER: ""}):
            with self.subTest(headers=headers):
                self.assert_closed_1008(path, headers)

    def test_an_unknown_process_id_closes_with_1008(self):
        self.assert_closed_1008("/remote/view/" + "b" * 32, {KEY_HEADER: KEY})

    def test_a_finished_attempt_closes_with_1008(self):
        remote.attempts.items[self.process_id].status = remote.CANCELLED
        self.assert_closed_1008(f"/remote/view/{self.process_id}", {KEY_HEADER: KEY})

    def test_a_relogin_attempt_is_never_shown(self):
        attempt = remote.attempts.items[self.process_id]
        attempt.filler = Mock()  # a typist is running
        self.assert_closed_1008(f"/remote/view/{self.process_id}", {KEY_HEADER: KEY})

    def test_bytes_flow_both_ways_with_the_binary_subprotocol(self):
        with TestClient(main.app) as client:
            with client.websocket_connect(
                f"/remote/view/{self.process_id}", headers={KEY_HEADER: KEY}, subprotocols=["binary"],
            ) as ws:
                self.assertEqual(ws.accepted_subprotocol, "binary")
                self.assertEqual(ws.receive_bytes(), b"RFB 003.008\n")
                ws.send_bytes(b"\x00\x01\xff")
                self.assertEqual(ws.receive_bytes(), b"echo:\x00\x01\xff")

    def test_a_second_viewer_replaces_the_first(self):
        path = f"/remote/view/{self.process_id}"
        with TestClient(main.app) as client:
            with client.websocket_connect(path, headers={KEY_HEADER: KEY}) as first:
                self.assertEqual(first.receive_bytes(), b"RFB 003.008\n")
                with client.websocket_connect(path, headers={KEY_HEADER: KEY}) as second:
                    self.assertEqual(second.receive_bytes(), b"RFB 003.008\n")
                    with self.assertRaises(WebSocketDisconnect) as caught:
                        first.receive_bytes()
                    self.assertEqual(caught.exception.code, 1008)
                    second.send_bytes(b"\x01")
                    self.assertEqual(second.receive_bytes(), b"echo:\x01")

    def test_a_send_on_a_socket_already_closed_ends_the_relay_without_an_error(self):
        # Starlette raises RuntimeError when a replaced viewer's pump writes to its closed socket.
        async def closed_send(websocket, reader):
            raise RuntimeError('Cannot call "send" once a close message has been sent.')

        with patch.object(remote, "_pump_from_vnc", closed_send):
            with TestClient(main.app) as client:
                with client.websocket_connect(f"/remote/view/{self.process_id}", headers={KEY_HEADER: KEY}) as ws:
                    with self.assertRaises(WebSocketDisconnect):
                        ws.receive_bytes()


if __name__ == "__main__":
    unittest.main()
