"""E*TRADE's wiring of the shared remote-browser login: cookie capture, session check, profile deletion."""

import asyncio
import json
import os
import tempfile
import time
import unittest
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from picsou_sidecar import KEY_HEADER
from picsou_sidecar.remote_browser import attempts as shared

import main
import remote
import session
from test_firefox_profile import write_session_store
from test_main import PAGE, overview

STOCKPLAN = "https://us.etrade.com/etx/sp/stockplan"
LOGIN = "https://us.etrade.com/etx/pxy/login?TARGET=https%3A%2F%2Fus.etrade.com%2Fetx%2Fsp%2Fstockplan"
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

    async def __call__(self, profile_dir, width, height, attempt_id):
        self.calls.append((profile_dir, width, height, attempt_id))
        fake = FakeDisplay()
        self.displays.append(fake)
        return fake


def etrade_transport(status=200, calls=None, page=PAGE, payload=None):
    def handler(request: httpx.Request) -> httpx.Response:
        if calls is not None:
            calls.append(request)
        if request.url.path == session.STOCKPLAN_PATH:
            return httpx.Response(200, text=page)
        if request.url.path == session.ACCOUNT_LIST_PATH:
            if request.headers.get(session.TOKEN_HEADER) != "tok-synthetic":
                return httpx.Response(401)
            if status != 200:
                return httpx.Response(status)
            return httpx.Response(
                200, json=payload if payload is not None else overview()
            )
        return httpx.Response(404)

    return httpx.MockTransport(handler)


def write_etrade_cookie(profile, value="sid-synthetic"):
    return write_session_store(
        profile,
        STOCKPLAN,
        cookies=[
            {
                "name": "SMSESSION",
                "value": value,
                "host": ".etrade.com",
                "path": "/",
                "secure": True,
                "httponly": True,
            },
            {
                "name": "_abck",
                "value": "tracking",
                "host": ".etrade.com",
                "path": "/",
                "secure": True,
            },
        ],
    )


class AttemptTestCase(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"ETRADE_PROFILES_DIR": self.root.name}),
            patch.object(shared, "POLL_SECONDS", 0.01),
            patch.object(shared, "FETCH_RETRY_SECONDS", 0.05),
            patch.object(session, "REQUEST_TIMEOUT_SECONDS", 1.0),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.launcher = FakeLauncher()
        self.attempts = remote.Attempts()
        self.attempts.launcher = self.launcher
        self.attempts.transport = etrade_transport()
        self.addAsyncCleanup(self.attempts.close_all)

    async def until(self, process_id, wanted, timeout=3.0):
        deadline = asyncio.get_running_loop().time() + timeout
        while True:
            body = await self.attempts.status(process_id)
            if body is not None and body["status"] in wanted:
                return body
            self.assertLess(
                asyncio.get_running_loop().time(), deadline, f"stuck at {body}"
            )
            await asyncio.sleep(0.01)


class LoginDetectionTest(AttemptTestCase):
    async def test_stockplan_then_fetching_then_done_with_only_smsession(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        self.assertEqual(self.launcher.calls[0][1:3], (412, 860))
        self.assertEqual(self.launcher.calls[0][0], profile)
        self.assertEqual(
            await self.attempts.status(attempt.process_id), {"status": "WAITING_LOGIN"}
        )

        write_session_store(profile, LOGIN)
        await asyncio.sleep(0.1)
        self.assertEqual(
            (await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN"
        )

        calls = []
        self.attempts.transport = etrade_transport(calls=calls)
        write_etrade_cookie(profile)
        body = await self.until(attempt.process_id, {"DONE"})

        state = json.loads(body["sessionState"])
        self.assertEqual(
            state["cookies"],
            [
                {
                    "name": "SMSESSION",
                    "value": "sid-synthetic",
                    "domain": ".etrade.com",
                    "path": "/",
                    "expires": -1,
                    "httpOnly": True,
                    "secure": True,
                }
            ],
        )
        self.assertEqual(set(state), {"cookies"})
        self.assertTrue(calls)
        self.assertTrue(
            all(
                r.headers.get(session.TOKEN_HEADER) == "tok-synthetic"
                for r in calls
                if r.url.path != session.STOCKPLAN_PATH
            )
        )
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        # The profile (and its cookies) is gone as soon as the session was read.
        self.assertFalse(os.path.exists(profile))

    async def test_the_session_state_is_delivered_once_then_the_attempt_is_gone(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_etrade_cookie(self.attempts.profile_dir("member-1"))
        first = await self.until(attempt.process_id, {"DONE"})
        self.assertIn("sessionState", first)
        self.assertIsNone(await self.attempts.status(attempt.process_id))

    async def test_a_401_from_the_account_list_keeps_waiting_and_a_later_200_finishes(
        self,
    ):
        calls = []
        self.attempts.transport = etrade_transport(status=401, calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_etrade_cookie(self.attempts.profile_dir("member-1"))
        deadline = asyncio.get_running_loop().time() + 3
        while len([r for r in calls if r.url.path == session.ACCOUNT_LIST_PATH]) < 2:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        body = await self.attempts.status(attempt.process_id)
        self.assertIn(body["status"], ("WAITING_LOGIN", "FETCHING"))
        self.assertNotIn("sessionState", body)
        self.assertEqual(self.launcher.displays[0].stopped, 0)

        self.attempts.transport = etrade_transport()
        await self.until(attempt.process_id, {"DONE"})

    async def test_no_smsession_cookie_does_not_finish(self):
        calls = []
        self.attempts.transport = etrade_transport(calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_session_store(
            self.attempts.profile_dir("member-1"),
            STOCKPLAN,
            cookies=[
                {
                    "name": "ETSESSION",
                    "value": "only-tracking",
                    "host": ".etrade.com",
                    "path": "/",
                },
            ],
        )
        await asyncio.sleep(0.15)
        body = await self.attempts.status(attempt.process_id)
        self.assertEqual(body["status"], "WAITING_LOGIN")
        self.assertFalse([r for r in calls if r.url.path == session.ACCOUNT_LIST_PATH])

    async def test_a_changed_page_shape_does_not_finish(self):
        calls = []
        self.attempts.transport = etrade_transport(
            page="<html>new page</html>", calls=calls
        )
        attempt = await self.attempts.start("member-1", 412, 860)
        write_etrade_cookie(self.attempts.profile_dir("member-1"))
        await asyncio.sleep(0.15)
        self.assertNotEqual(
            (await self.attempts.status(attempt.process_id))["status"], "DONE"
        )

    async def test_a_session_store_left_by_an_earlier_login_is_not_this_attempts_page(
        self,
    ):
        profile = self.attempts.profile_dir("member-1")
        path = write_etrade_cookie(profile)
        os.utime(path, (1000, 1000))
        attempt = await self.attempts.start("member-1", 412, 860)
        await asyncio.sleep(0.15)
        self.assertEqual(
            (await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN"
        )

    async def test_a_dead_browser_fails_the_attempt(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        write_etrade_cookie(profile)
        self.launcher.displays[0]._alive = False
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body["errorCode"], "UPSTREAM_UNAVAILABLE")
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertFalse(os.path.exists(profile))

    async def test_a_cancelled_attempt_deletes_its_profile(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        write_etrade_cookie(profile)
        self.assertTrue(await self.attempts.cancel(attempt.process_id))
        self.assertFalse(os.path.exists(profile))

    async def test_an_expired_attempt_deletes_its_profile(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        write_etrade_cookie(profile)
        with patch.object(shared, "ATTEMPT_TTL_SECONDS", 0):
            body = await self.attempts.status(attempt.process_id)
        self.assertEqual(body, {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})
        self.assertFalse(os.path.exists(profile))

    async def test_a_new_attempt_starts_from_a_clean_profile(self):
        first = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        write_etrade_cookie(profile)
        await self.attempts.start("member-1", 412, 860)
        self.assertFalse(os.path.exists(profile))
        self.assertEqual(
            (await self.attempts.status(first.process_id))["status"], "CANCELLED"
        )

    async def test_close_all_deletes_the_profiles_of_live_attempts(self):
        await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        write_etrade_cookie(profile)
        await self.attempts.close_all()
        self.assertFalse(os.path.exists(profile))

    async def test_logs_never_carry_cookie_values_or_tokens(self):
        with self.assertLogs("etrade-auth", level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_etrade_cookie(
                self.attempts.profile_dir("member-1"), value="very-secret-cookie"
            )
            await self.until(attempt.process_id, {"DONE"})
        text = "\n".join(captured.output)
        for secret in (
            "very-secret-cookie",
            "tok-synthetic",
            "sid-synthetic",
            "us.etrade.com",
        ):
            self.assertNotIn(secret, text)


class RoutesTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.launcher = FakeLauncher()
        for target in (
            patch.dict(
                os.environ,
                {"APP_SIDECAR_API_KEY": KEY, "ETRADE_PROFILES_DIR": self.root.name},
            ),
            patch.object(remote.attempts, "items", {}),
            patch.object(remote.attempts, "launcher", self.launcher),
            patch.object(remote.attempts, "transport", etrade_transport()),
            patch.object(shared, "POLL_SECONDS", 0.01),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.headers = {KEY_HEADER: KEY}

    def test_start_status_cancel_round_trip(self):
        with TestClient(main.app) as client:
            started = client.post(
                "/remote/start",
                headers=self.headers,
                json={
                    "profileKey": "member-12",
                    "viewport": {"width": 100, "height": 5000},
                },
            )
            self.assertEqual(started.status_code, 200)
            process_id = started.json()["processId"]
            self.assertRegex(process_id, r"^[0-9a-f]{32}$")
            self.assertEqual(started.json()["status"], "WAITING_LOGIN")
            self.assertEqual(self.launcher.calls[0][1:3], (320, 1200))
            status = client.get(f"/remote/status/{process_id}", headers=self.headers)
            self.assertEqual(
                (status.status_code, status.json()), (200, {"status": "WAITING_LOGIN"})
            )
            cancelled = client.post(
                f"/remote/cancel/{process_id}", headers=self.headers
            )
            self.assertEqual(cancelled.json(), {"cancelled": True})

    def test_every_remote_route_is_behind_the_sidecar_key(self):
        with TestClient(main.app) as client:
            for method, path in (
                ("POST", "/remote/start"),
                ("GET", "/remote/status/x"),
                ("POST", "/remote/cancel/x"),
                ("POST", "/remote/forget"),
                ("POST", "/remote/reconcile"),
            ):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)

    def test_a_login_ends_done_with_the_session_state_through_the_routes(self):
        with TestClient(main.app) as client:
            process_id = client.post(
                "/remote/start", headers=self.headers, json={"profileKey": "member-3"}
            ).json()["processId"]
            write_etrade_cookie(remote.attempts.profile_dir("member-3"))
            deadline = time.monotonic() + 5
            while True:
                status = client.get(
                    f"/remote/status/{process_id}", headers=self.headers
                )
                if status.json()["status"] == "DONE":
                    break
                self.assertLess(time.monotonic(), deadline, status.text)
                time.sleep(0.05)
            self.assertEqual(set(status.json()), {"status", "sessionState"})
            self.assertEqual(
                json.loads(status.json()["sessionState"])["cookies"][0]["name"],
                "SMSESSION",
            )
            self.assertEqual(
                client.get(
                    f"/remote/status/{process_id}", headers=self.headers
                ).status_code,
                404,
            )

    def test_the_view_websocket_is_mounted_behind_the_key(self):
        with TestClient(main.app) as client:
            for headers in ({}, {KEY_HEADER: KEY}):
                with self.subTest(headers=headers):
                    with self.assertRaises(WebSocketDisconnect) as caught:
                        with client.websocket_connect(
                            "/remote/view/" + "b" * 32, headers=headers
                        ):
                            pass
                    self.assertEqual(caught.exception.code, 1008)


if __name__ == "__main__":
    unittest.main()
