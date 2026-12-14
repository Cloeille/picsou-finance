"""Regression tests for the Camoufox profile-lock collision that made /sync 500.

A persistent Camoufox/Firefox profile can be opened by only ONE Firefox process at
a time. Two failure modes broke /sync with
"Firefox is already running, but is not responding":

  1. concurrent /sync calls for the same member launched two browsers on the same
     profile (the second died), and
  2. a browser that exited uncleanly left `lock`/`.parentlock` behind, wedging every
     later /sync until manual cleanup.

The fix is per-member serialization (fast-fail 409 when a sync is already running)
plus clearing stale Firefox lock files before each launch. These tests exercise both
without a real browser.

Run from services/revolut-auth: python -m unittest test_profile_lock
"""

import asyncio
import json
import os
import tempfile
import unittest
from unittest.mock import patch

import main


class ProfileLockTest(unittest.IsolatedAsyncioTestCase):
    async def test_only_explicit_forget_can_clear_an_unusable_profile(self):
        with tempfile.TemporaryDirectory() as root, patch.object(main, "PROFILES_ROOT", root):
            profile = main._profile_dir("42")
            other = main._profile_dir("43")
            main._set_progress("42", "CHECKING_SESSION")
            with self.assertRaises(main.HTTPException):
                await main.forget_profile("42!")
            async with main._member_lock("42"):
                pending = asyncio.create_task(main.forget_profile("42"))
                await asyncio.sleep(0)
                self.assertFalse(pending.done())
                self.assertTrue(os.path.isdir(profile))
            self.assertEqual(await pending, {"cleared": True})
            self.assertFalse(os.path.exists(profile))
            self.assertTrue(os.path.isdir(other))
            self.assertIsNone((await main.progress("42"))["phase"])
            self.assertEqual(await main.forget_profile("42"), {"cleared": False})

    async def test_concurrent_sync_for_same_member_fast_fails_409(self):
        """A second /sync for a member whose sync is already in flight must be rejected
        with 409 and must NOT reach the browser layer (which would collide on the profile)."""
        harvest_calls = 0
        started = asyncio.Event()

        async def slow_harvest(member_id):
            nonlocal harvest_calls
            harvest_calls += 1
            started.set()
            await asyncio.sleep(0.5)  # hold the member "busy" while the 2nd request arrives
            return {"accounts": []}

        original = main._harvest_from_profile
        main._harvest_from_profile = slow_harvest
        main._member_locks.clear()
        try:
            req = main.SyncRequest(phoneNumber="+33600000000", passcode="123456", memberId="1")
            results = {}

            async def first():
                results["first"] = await main.sync(req)

            async def second():
                await started.wait()          # ensure the first call already holds the lock
                results["second"] = await main.sync(req)

            await asyncio.gather(first(), second())

            self.assertEqual(harvest_calls, 1, f"expected exactly one harvest, got {harvest_calls}")
            second = results["second"]
            self.assertEqual(getattr(second, "status_code", None), 409,
                             f"second concurrent sync should be 409, got {second!r}")
            self.assertEqual(results["first"], {"accounts": []}, results["first"])
        finally:
            main._harvest_from_profile = original
            main._member_locks.clear()

    async def test_lock_keyed_on_sanitized_profile_key(self):
        """The sync lock must key on the SAME canonical key as the profile dir. Raw ids that
        sanitize to the same profile (e.g. "1" and "1!") must share one lock, else two syncs
        would take different locks yet collide on one Firefox profile."""
        main._member_locks.clear()
        try:
            self.assertEqual(main._profile_key("1"), "1")
            self.assertEqual(main._profile_key("1!"), "1")
            self.assertIs(main._member_lock("1"), main._member_lock("1!"), "same profile must share a lock")
            self.assertIs(main._member_lock("1"), main._member_lock("1"), "same id must reuse its lock")
            self.assertIsNot(main._member_lock("1"), main._member_lock("2"), "distinct profiles must differ")
        finally:
            main._member_locks.clear()

    async def test_clear_stale_locks_removes_lock_files(self):
        """Stale `lock` (a symlink) and `.parentlock` in a profile dir must be removed, the
        profile dir itself kept, and a second call on a clean dir must be a no-op."""
        with tempfile.TemporaryDirectory() as root:
            original_root = main.PROFILES_ROOT
            main.PROFILES_ROOT = root
            try:
                profile = main._profile_dir("1")  # creates <root>/1
                os.symlink("127.0.1.1:+475", os.path.join(profile, "lock"))  # dangling, like Firefox
                open(os.path.join(profile, ".parentlock"), "w").close()
                (open(os.path.join(profile, "prefs.js"), "w")).close()  # real profile data — must survive

                main._clear_stale_locks("1")

                self.assertFalse(os.path.lexists(os.path.join(profile, "lock")))
                self.assertFalse(os.path.exists(os.path.join(profile, ".parentlock")))
                self.assertTrue(os.path.isdir(profile), "profile dir must be preserved")
                self.assertTrue(os.path.exists(os.path.join(profile, "prefs.js")), "profile data must be preserved")

                main._clear_stale_locks("1")  # idempotent, no raise on a clean dir
            finally:
                main.PROFILES_ROOT = original_root

    async def test_progress_endpoint_reads_back_last_phase(self):
        """GET /progress/{member_id} must read back the last phase written by _set_progress
        (including extra kwargs like remainingSeconds), and return {"phase": None} for a
        member id with no recorded progress."""
        main._progress.clear()
        try:
            main._set_progress("1", "AWAITING_APPROVAL", remainingSeconds=255)

            result = await main.progress("1")
            self.assertEqual(result["phase"], "AWAITING_APPROVAL", result)
            self.assertEqual(result["remainingSeconds"], 255, result)

            self.assertEqual(await main.progress("999"), {"phase": None})
        finally:
            main._progress.clear()

    async def test_sync_without_login_returns_session_expired_when_profile_is_dead(self):
        """Unattended scheduler syncs must not fall back to a fresh login/mobile approval.
        When the profile session cannot be reused, the sidecar should return the same flat
        401 shape the backend already understands."""
        original_harvest = main._harvest_from_profile

        async def dead_profile(member_id):
            return None

        main._harvest_from_profile = dead_profile
        main._member_locks.clear()
        try:
            req = main.SyncRequest(
                phoneNumber="+33600000000",
                passcode="123456",
                memberId="1",
                allowLogin=False,
            )

            result = await main.sync(req)

            self.assertEqual(getattr(result, "status_code", None), 401, result)
            self.assertEqual(json.loads(result.body), {"error": "SESSION_EXPIRED"})
        finally:
            main._harvest_from_profile = original_harvest
            main._member_locks.clear()

    async def test_browser_launch_failure_is_flat_503_not_asgi_exception(self):
        """A Camoufox launch failure during fresh login should be converted to a flat
        sidecar error instead of escaping through FastAPI as a stacktrace."""
        original_harvest = main._harvest_from_profile
        original_camoufox = main._camoufox

        async def dead_profile(member_id):
            return None

        class FailingCamoufox:
            async def __aenter__(self):
                raise main.BrowserLaunchError("boom")

            async def __aexit__(self, exc_type, exc, tb):
                return False

        main._harvest_from_profile = dead_profile
        main._camoufox = lambda member_id, headless: FailingCamoufox()
        main._member_locks.clear()
        try:
            req = main.SyncRequest(phoneNumber="+33600000000", passcode="123456", memberId="1")

            result = await main.sync(req)

            self.assertEqual(getattr(result, "status_code", None), 503, result)
            self.assertEqual(json.loads(result.body), {"error": "BROWSER_LAUNCH_FAILED"})
        finally:
            main._harvest_from_profile = original_harvest
            main._camoufox = original_camoufox
            main._member_locks.clear()

    async def test_launch_recovery_quarantines_profile_and_retries_once(self):
        """When an existing profile prevents browser launch, the sidecar quarantines it
        and retries once with a clean profile instead of leaving the member wedged."""
        with tempfile.TemporaryDirectory() as root:
            original_root = main.PROFILES_ROOT
            original_camoufox = main._camoufox
            main.PROFILES_ROOT = root
            entries = 0

            class SometimesFailingCamoufox:
                async def __aenter__(self):
                    nonlocal entries
                    entries += 1
                    if entries == 1:
                        raise RuntimeError("profile is wedged")
                    return "ctx"

                async def __aexit__(self, exc_type, exc, tb):
                    return False

            try:
                profile = main._profile_dir("1")
                open(os.path.join(profile, "prefs.js"), "w").close()
                main._camoufox = lambda member_id, headless: SometimesFailingCamoufox()

                async with main._open_camoufox("1", headless=True, recover_profile=True) as ctx:
                    self.assertEqual(ctx, "ctx")

                quarantine_root = os.path.join(root, ".quarantine")
                quarantined = os.listdir(quarantine_root)
                self.assertEqual(len(quarantined), 1)
                self.assertTrue(os.path.exists(os.path.join(quarantine_root, quarantined[0], "prefs.js")))
                self.assertEqual(entries, 2)
            finally:
                main.PROFILES_ROOT = original_root
                main._camoufox = original_camoufox

    async def test_camoufox_uses_explicit_locale_and_timezone_without_ip_lookup(self):
        """_camoufox passes fixed fr-FR / Europe/Paris locale and timezone kwargs and no
        IP-lookup flag, matching amex-auth."""
        with tempfile.TemporaryDirectory() as root:
            original_root = main.PROFILES_ROOT
            main.PROFILES_ROOT = root
            try:
                with patch.object(main, "AsyncCamoufox", return_value="fake-camoufox") as launcher:
                    result = main._camoufox("1", headless=True)

                self.assertEqual(result, "fake-camoufox")
                launcher.assert_called_once_with(
                    headless=True,
                    humanize=True,
                    os="linux",
                    locale="fr-FR",
                    timezone_id="Europe/Paris",
                    firefox_user_prefs={"layout.css.getBoxQuads.enabled": True},
                    persistent_context=True,
                    user_data_dir=main._profile_dir("1"),
                )
            finally:
                main.PROFILES_ROOT = original_root


if __name__ == "__main__":
    unittest.main()
