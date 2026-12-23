"""A reused session that fails to harvest keeps the session and never starts a login.

Run from services/revolut-auth: python -m unittest test_reused_session_errors
"""

import os
import unittest
from unittest.mock import AsyncMock, patch

from fastapi import HTTPException
from fastapi.testclient import TestClient

import harvest
import main


TEST_KEY = "revolut-sidecar-test-key"


class ReusedSessionErrorsTest(unittest.TestCase):
    def test_a_browser_error_does_not_expire_the_profile_or_restart_login(self):
        member_id = "synthetic-browser-error"
        with patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY}), TestClient(main.app) as client:
            for allow_login in (False, True):
                with self.subTest(allow_login=allow_login), \
                        patch.object(main, "_harvest_from_profile", side_effect=RuntimeError("browser stopped")), \
                        patch.object(main, "_open_camoufox") as open_browser:
                    response = client.post("/sync", headers={"X-Picsou-Sidecar-Key": TEST_KEY},
                                           json={"phoneNumber": "synthetic", "passcode": "000000",
                                                 "memberId": member_id, "allowLogin": allow_login})
                    open_browser.assert_not_called()
                    self.assertEqual(response.status_code, 502)
                    self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})

    def test_reused_session_harvest_errors_do_not_expire_session_or_start_login(self):
        member_id = "synthetic-harvest-error"
        profile_key = main._profile_key(member_id)
        try:
            with patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY}), TestClient(main.app) as client:
                for allow_login in (False, True):
                    for code in ("INVALID_DATA", "UPSTREAM_UNAVAILABLE", "PORTFOLIO_INCOMPLETE"):
                        with patch.object(main, "_harvest_from_profile", new=AsyncMock(
                            side_effect=HTTPException(status_code=502, detail=code)
                        )), patch.object(main, "_open_camoufox") as open_browser:
                            response = client.post("/sync", headers={"X-Picsou-Sidecar-Key": TEST_KEY},
                                json={"phoneNumber": "+336****0000", "passcode": "000000",
                                      "memberId": member_id, "allowLogin": allow_login})
                        self.assertEqual(response.status_code, 502, response.json())
                        self.assertEqual(response.json(), {"detail": code})
                        open_browser.assert_not_called()
                        self.assertFalse(main._member_locks[profile_key].locked())
        finally:
            main._member_locks.pop(profile_key, None)
            main._progress.pop(profile_key, None)


class ProfileRefreshTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_failed_headless_launch_leaves_the_profile_in_place(self):
        manager = AsyncMock()
        manager.__aenter__.side_effect = RuntimeError("runtime unavailable")
        with patch.object(main, "_has_profile", return_value=True), \
                patch.object(main, "_camoufox", return_value=manager), \
                patch.object(main, "_quarantine_profile") as move:
            with self.assertRaises(main.BrowserLaunchError):
                await main._harvest_from_profile("synthetic")
            move.assert_not_called()

    async def test_a_cookie_read_error_is_not_a_missing_device(self):
        context = AsyncMock()
        context.cookies.side_effect = RuntimeError("page closed")
        with self.assertRaises(HTTPException) as error:
            await main._device_id(context)
        self.assertEqual(error.exception.detail, "UPSTREAM_UNAVAILABLE")

    async def test_only_a_refusal_can_trigger_login_after_a_refresh(self):
        browser = AsyncMock()
        with patch.object(main, "_has_profile", return_value=True), \
                patch.object(main, "_open_camoufox", return_value=browser), \
                patch.object(main, "_settle", AsyncMock()), \
                patch.object(main, "_device_id", AsyncMock(return_value="device")), \
                patch.object(main, "harvest_accounts", AsyncMock()) as harvest_accounts:
            for statuses in ((0,), (429,), (503,), (204, 503), (200, 0), (200, 401), (401,)):
                calls = AsyncMock(side_effect=[{"status": s} for s in statuses])
                with self.subTest(statuses=statuses), patch.object(main, "api_call", calls), \
                        patch.object(harvest, "api_call", calls):
                    if statuses[-1] == 401:
                        self.assertIsNone(await main._harvest_from_profile("synthetic"))
                    else:
                        with self.assertRaises(HTTPException) as error:
                            await main._harvest_from_profile("synthetic")
                        self.assertEqual(error.exception.detail, "UPSTREAM_UNAVAILABLE")
                    self.assertEqual(calls.await_count, len(statuses))
                    harvest_accounts.assert_not_awaited()

    async def test_an_uncertain_refresh_is_never_replayed(self):
        page = AsyncMock()
        page.evaluate.side_effect = RuntimeError("execution context was destroyed")
        self.assertEqual(await harvest.refresh_access_token(page, "device"), 0)
        self.assertEqual(page.evaluate.await_count, 1)


if __name__ == "__main__":
    unittest.main()
