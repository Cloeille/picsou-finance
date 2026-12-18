"""AMEX's wiring of the shared remote-browser login: the member check that proves the session, and the routes end to end.

The attempt lifecycle, reconcile, display launch and websocket relay are tested in services/base
(test_remote_browser_*.py) against a fake bank. No real Firefox starts here.
"""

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

class AttemptTestCase(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"AMEX_PROFILES_DIR": self.root.name}),
            patch.object(shared, "POLL_SECONDS", 0.01),
            patch.object(shared, "FETCH_RETRY_SECONDS", 0.05),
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


class GracefulStopTest(AttemptTestCase):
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
            with patch.object(shared, "ATTEMPT_TTL_SECONDS", 0):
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


class RoutesTest(unittest.TestCase):
    """Through main.app: the shared routes and /remote/relogin are mounted, behind the key, on AMEX's attempts."""

    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.launcher = FakeLauncher()
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "AMEX_PROFILES_DIR": self.root.name}),
            patch.object(remote.attempts, "items", {}),
            patch.object(remote.attempts, "launcher", self.launcher),
            patch.object(remote.attempts, "transport", member_transport()),
            patch.object(shared, "POLL_SECONDS", 0.01),
        ):
            target.start()
            self.addCleanup(target.stop)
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

    def test_every_remote_route_is_behind_the_sidecar_key(self):
        with self.client() as client:
            for method, path in (("POST", "/remote/start"), ("POST", "/remote/relogin"), ("GET", "/remote/status/x"),
                                 ("POST", "/remote/cancel/x"), ("POST", "/remote/forget"),
                                 ("POST", "/remote/reconcile")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)

    def test_a_login_ends_done_with_the_session_state_through_the_routes(self):
        with self.client() as client:
            process_id = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-3"}).json()["processId"]
            write_amex_cookie(remote.attempts.profile_dir("member-3"))
            deadline = time.monotonic() + 5
            while True:
                status = client.get(f"/remote/status/{process_id}", headers=self.headers)
                if status.json()["status"] == "DONE":
                    break
                self.assertLess(time.monotonic(), deadline, status.text)
                time.sleep(0.05)
            self.assertEqual(set(status.json()), {"status", "sessionState"})
            self.assertEqual(json.loads(status.json()["sessionState"])["accountToken"], "tok-synthetic")
            self.assertEqual(client.get(f"/remote/status/{process_id}", headers=self.headers).status_code, 404)

    def test_the_view_websocket_is_mounted_behind_the_key(self):
        with TestClient(main.app) as client:
            for headers in ({}, {KEY_HEADER: KEY}):
                with self.subTest(headers=headers):
                    with self.assertRaises(WebSocketDisconnect) as caught:
                        with client.websocket_connect("/remote/view/" + "b" * 32, headers=headers):
                            pass
                    self.assertEqual(caught.exception.code, 1008)


if __name__ == "__main__":
    unittest.main()
