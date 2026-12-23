"""Revolut's wiring of the shared remote-browser login: the token check, the harvest and the snapshot.

The attempt lifecycle, reconcile, display launch and websocket relay are tested in services/base
(test_remote_browser_*.py) against a fake bank. No real Firefox starts here.
"""

import asyncio
import os
import tempfile
import time
import unittest
from unittest.mock import patch

import httpx
from fastapi import HTTPException
from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from picsou_sidecar import KEY_HEADER
from picsou_sidecar.remote_browser import attempts as shared

import harvest
import main
import remote
from test_firefox_profile import write_session_store

APP = "https://app.revolut.com/home"
SIGN_IN = "https://sso.revolut.com/signin"
KEY = "test-key"
SNAPSHOT = {"accounts": [{"externalId": "pocket-1", "name": "Revolut EUR", "balance": 12.5}]}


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

    async def __call__(self, profile_dir, width, height, attempt_id, **extra):
        self.calls.append((profile_dir, width, height, attempt_id))
        fake = FakeDisplay()
        self.displays.append(fake)
        return fake


def revolut_transport(token_status=200, wallets_status=200, calls=None):
    """token/info and wallets answer with the given statuses; anything else is a 404."""
    def handler(request: httpx.Request) -> httpx.Response:
        if calls is not None:
            calls.append(request)
        if request.url.path == "/api/retail/token/info":
            return httpx.Response(token_status, json={"lifetime": 280} if token_status == 200 else {})
        if request.url.path == "/api/retail/wallets":
            return httpx.Response(wallets_status, json={"PERSONAL": []} if wallets_status == 200 else {})
        return httpx.Response(404)
    return httpx.MockTransport(handler)


async def fake_harvester(caller, device_id, on_progress=None):
    """The harvest of a one-call account list: it goes through the caller, so the transport sees it."""
    response = await harvest.api_call(caller, "/api/retail/wallets", device_id)
    if on_progress:
        on_progress(1)
    return {"accounts": [dict(SNAPSHOT["accounts"][0], wallets=response["status"])]}


def write_revolut_session(profile, url=APP, value="synthetic-secret"):
    """The session store of the profile: the page is open and the Revolut cookies live there."""
    return write_session_store(profile, url, cookies=[
        {"name": "token", "value": value, "host": "app.revolut.com", "path": "/", "secure": True, "httponly": True},
        {"name": "revo_device_id", "value": "device-synthetic", "host": ".revolut.com", "path": "/", "secure": True},
        {"name": "tracker", "value": "x", "host": ".doubleclick.net", "path": "/"},
    ])


class AttemptTestCase(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"REVOLUT_PROFILES_DIR": self.root.name}),
            patch.object(shared, "POLL_SECONDS", 0.01),
            patch.object(shared, "FETCH_RETRY_SECONDS", 0.05),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.launcher = FakeLauncher()
        self.attempts = remote.Attempts()
        self.attempts.launcher = self.launcher
        self.attempts.transport = revolut_transport()
        self.attempts.harvester = fake_harvester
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
    async def test_signed_in_page_then_fetching_then_done_with_a_snapshot_and_no_data_in_the_status(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        profile = self.attempts.profile_dir("member-1")
        self.assertEqual(self.launcher.calls[0][1:3], (412, 860))
        self.assertEqual(self.launcher.calls[0][0], profile)
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "WAITING_LOGIN"})

        write_session_store(profile, SIGN_IN)
        await asyncio.sleep(0.1)
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")

        calls = []
        self.attempts.transport = revolut_transport(calls=calls)
        write_revolut_session(profile)
        body = await self.until(attempt.process_id, {"DONE"})

        self.assertEqual(body, {"status": "DONE"})
        self.assertEqual(self.attempts.take_snapshot("member-1")["accounts"][0]["externalId"], "pocket-1")
        self.assertEqual([call.url.path for call in calls[:2]], ["/api/retail/token/info", "/api/retail/wallets"])
        for call in calls:
            self.assertEqual(call.headers["x-device-id"], "device-synthetic")
            self.assertEqual(call.headers["x-browser-application"], "WEB_CLIENT")
            self.assertEqual(call.headers["x-client-version"], "100.0")
            self.assertEqual(call.headers["accept"], "application/json")
            self.assertIn("Firefox", call.headers["user-agent"])
            self.assertEqual(call.method, "GET")
            self.assertIn("token=synthetic-secret", call.headers["cookie"])
            self.assertNotIn("tracker", call.headers["cookie"])
        # Firefox is stopped (gracefully) once the harvest is done, not before.
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_firefox_is_still_open_while_the_harvest_runs(self):
        release = asyncio.Event()
        seen = {}

        async def harvester(caller, device_id, on_progress=None):
            seen["stopped_during"] = self.launcher.displays[0].stopped
            seen["status_during"] = (await self.attempts.status(attempt.process_id))["status"]
            await release.wait()
            return SNAPSHOT

        self.attempts.harvester = harvester
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        deadline = asyncio.get_running_loop().time() + 3
        while "stopped_during" not in seen:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        release.set()
        await self.until(attempt.process_id, {"DONE"})
        self.assertEqual(seen, {"stopped_during": 0, "status_during": "FETCHING"})

    async def test_the_snapshot_is_delivered_once(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        await self.until(attempt.process_id, {"DONE"})
        self.assertIsNotNone(self.attempts.take_snapshot("member-1"))
        self.assertIsNone(self.attempts.take_snapshot("member-1"))
        self.assertEqual(await self.attempts.status(attempt.process_id), {"status": "DONE"})

    async def test_the_snapshot_expires_after_its_ttl(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        await self.until(attempt.process_id, {"DONE"})
        with patch.object(remote, "_clock", return_value=remote._clock() + remote.SNAPSHOT_TTL_SECONDS + 1):
            self.assertIsNone(self.attempts.take_snapshot("member-1"))

    async def test_progress_follows_the_harvest(self):
        self.assertEqual(self.attempts.progress("member-1"), {"phase": None})
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        await self.until(attempt.process_id, {"DONE"})
        progress = self.attempts.progress("member-1")
        self.assertEqual((progress["phase"], progress["accountsFound"]), ("HARVESTING", 1))
        self.assertIn("updatedAt", progress)

    async def test_a_401_from_token_info_keeps_waiting_and_a_later_200_finishes(self):
        calls = []
        self.attempts.transport = revolut_transport(token_status=401, calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        deadline = asyncio.get_running_loop().time() + 3
        while len(calls) < 2:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        body = await self.attempts.status(attempt.process_id)
        self.assertIn(body["status"], ("WAITING_LOGIN", "FETCHING"))
        self.assertEqual(self.launcher.displays[0].stopped, 0)
        self.assertEqual({call.url.path for call in calls}, {"/api/retail/token/info"})

        self.attempts.transport = revolut_transport()
        await self.until(attempt.process_id, {"DONE"})

    async def test_without_a_device_cookie_revolut_is_not_even_asked(self):
        calls = []
        self.attempts.transport = revolut_transport(calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_session_store(self.attempts.profile_dir("member-1"), APP, cookies=[
            {"name": "token", "value": "x", "host": "app.revolut.com", "path": "/"},
        ])
        await asyncio.sleep(0.15)
        self.assertEqual(calls, [])
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")

    async def test_the_sso_page_is_not_a_signed_in_page_even_with_cookies(self):
        calls = []
        self.attempts.transport = revolut_transport(calls=calls)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"), url=SIGN_IN)
        await asyncio.sleep(0.15)
        self.assertEqual(calls, [])
        self.assertEqual((await self.attempts.status(attempt.process_id))["status"], "WAITING_LOGIN")

    async def test_a_session_that_stays_401_during_the_harvest_fails_with_session_expired(self):
        self.attempts.transport = revolut_transport(wallets_status=401)
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "SESSION_EXPIRED"})
        await self.attempts.items[attempt.process_id].stopping
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertIsNone(self.attempts.take_snapshot("member-1"))

    async def test_a_typed_harvest_failure_is_the_error_code(self):
        async def harvester(caller, device_id, on_progress=None):
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")

        self.attempts.harvester = harvester
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "PORTFOLIO_INCOMPLETE"})
        self.assertIsNone(self.attempts.take_snapshot("member-1"))

    async def test_an_unexpected_harvest_error_is_internal_error(self):
        async def harvester(caller, device_id, on_progress=None):
            raise RuntimeError("boom")

        self.attempts.harvester = harvester
        attempt = await self.attempts.start("member-1", 412, 860)
        write_revolut_session(self.attempts.profile_dir("member-1"))
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body, {"status": "FAILED", "errorCode": "INTERNAL_ERROR"})

    async def test_a_session_store_left_by_an_earlier_login_is_not_this_attempts_page(self):
        profile = self.attempts.profile_dir("member-1")
        path = write_revolut_session(profile)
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
        with self.assertLogs("revolut-auth", level="DEBUG") as captured:
            attempt = await self.attempts.start("member-1", 412, 860)
            write_revolut_session(self.attempts.profile_dir("member-1"), value="very-secret-cookie")
            await self.until(attempt.process_id, {"DONE"})
        text = "\n".join(captured.output)
        for secret in ("very-secret-cookie", "device-synthetic", "app.revolut.com", "/home"):
            self.assertNotIn(secret, text)


class SnapshotLifecycleTest(AttemptTestCase):
    async def test_the_ttl_does_not_cut_a_harvest_or_the_graceful_stop_after_it(self):
        release_harvest = asyncio.Event()
        release_stop = asyncio.Event()

        class SlowStop(FakeDisplay):
            async def stop(self):
                self.stopped += 1
                await release_stop.wait()

        async def launcher(profile_dir, width, height, attempt_id, **extra):
            display = SlowStop()
            self.launcher.displays.append(display)
            return display

        async def harvester(caller, device_id, on_progress=None):
            await release_harvest.wait()
            return SNAPSHOT

        self.attempts.launcher = launcher
        self.attempts.harvester = harvester
        attempt = await self.attempts.start("member-1", 412, 860)
        try:
            write_revolut_session(self.attempts.profile_dir("member-1"))
            await self.until(attempt.process_id, {"FETCHING"})
            with patch.object(shared, "ATTEMPT_TTL_SECONDS", 0):
                self.assertEqual(await asyncio.wait_for(self.attempts.status(attempt.process_id), 1), {"status": "FETCHING"})
                await asyncio.wait_for(self.attempts.expire(), 1)
                release_harvest.set()
                deadline = asyncio.get_running_loop().time() + 3
                while not self.launcher.displays[0].stopped:
                    self.assertLess(asyncio.get_running_loop().time(), deadline)
                    await asyncio.sleep(0.01)
                self.assertEqual(await asyncio.wait_for(self.attempts.status(attempt.process_id), 1), {"status": "FETCHING"})
                await asyncio.wait_for(self.attempts.expire(), 1)
                await asyncio.sleep(0.05)
            self.assertEqual(self.attempts.items[attempt.process_id].status, "FETCHING")
        finally:
            release_harvest.set()
            release_stop.set()
        done = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(done, {"status": "DONE"})
        self.assertIsNotNone(self.attempts.take_snapshot("member-1"))

    async def test_close_all_stops_every_attempt_and_drops_the_snapshots(self):
        await self.attempts.start("member-1", 412, 860)
        self.attempts.store_snapshot("member-9", SNAPSHOT)
        await self.attempts.close_all()
        self.assertEqual([d.stopped for d in self.launcher.displays], [1])
        self.assertIsNone(self.attempts.take_snapshot("member-9"))

    async def test_forget_drops_that_members_snapshot_and_progress_only(self):
        self.attempts.store_snapshot("member-1", SNAPSHOT)
        self.attempts.store_snapshot("member-2", SNAPSHOT)
        self.attempts.set_progress("member-1", "HARVESTING")
        await self.attempts.forget("member-1")
        self.assertIsNone(self.attempts.take_snapshot("member-1"))
        self.assertEqual(self.attempts.progress("member-1"), {"phase": None})
        self.assertIsNotNone(self.attempts.take_snapshot("member-2"))

    async def test_the_sweeper_prunes_expired_snapshots(self):
        self.attempts.store_snapshot("member-1", SNAPSHOT)
        with patch.object(remote, "_clock", return_value=remote._clock() + remote.SNAPSHOT_TTL_SECONDS + 1):
            await self.attempts.expire()
        self.assertEqual(self.attempts._snapshots, {})



class RoutesTest(unittest.TestCase):
    """Through main.app: the shared routes are mounted, behind the key, on Revolut's attempts."""

    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.launcher = FakeLauncher()
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "REVOLUT_PROFILES_DIR": self.root.name}),
            patch.object(remote.attempts, "items", {}),
            patch.object(remote.attempts, "launcher", self.launcher),
            patch.object(remote.attempts, "transport", revolut_transport()),
            patch.object(remote.attempts, "harvester", fake_harvester),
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
            self.assertEqual(started.json()["status"], "WAITING_LOGIN")
            self.assertEqual(self.launcher.calls[0][1:3], (320, 1200))
            self.assertEqual(client.post(f"/remote/cancel/{process_id}", headers=self.headers).json(), {"cancelled": True})
            self.assertEqual(client.get(f"/remote/status/{process_id}", headers=self.headers).json(), {"status": "CANCELLED"})

    def test_every_remote_route_is_behind_the_sidecar_key(self):
        with self.client() as client:
            for method, path in (("POST", "/remote/start"), ("GET", "/remote/status/x"), ("POST", "/remote/cancel/x"),
                                 ("POST", "/remote/forget"), ("POST", "/remote/reconcile")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)

    def test_a_login_ends_done_without_data_and_the_snapshot_goes_to_sync_once(self):
        with self.client() as client:
            process_id = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-3"}).json()["processId"]
            write_revolut_session(remote.attempts.profile_dir("member-3"))
            deadline = time.monotonic() + 5
            while True:
                status = client.get(f"/remote/status/{process_id}", headers=self.headers)
                if status.json()["status"] == "DONE":
                    break
                self.assertLess(time.monotonic(), deadline, status.text)
                time.sleep(0.05)
            self.assertEqual(status.json(), {"status": "DONE"})
            first = client.post("/sync", headers=self.headers, json={"memberId": "3"})
            self.assertEqual(first.json()["accounts"][0]["externalId"], "pocket-1")
            self.assertEqual(client.post("/sync", headers=self.headers, json={"memberId": "3"}).status_code, 401)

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
