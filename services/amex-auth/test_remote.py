"""Remote-browser login: attempts, login detection, routes and the VNC websocket. No real Firefox starts here."""

import asyncio
import json
import os
import socketserver
import tempfile
import threading
import unittest
from unittest.mock import patch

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

    async def test_at_most_two_live_attempts(self):
        await self.attempts.start("member-1", 412, 860)
        await self.attempts.start("member-2", 412, 860)
        with self.assertRaises(remote.HTTPException) as caught:
            await self.attempts.start("member-3", 412, 860)
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (503, "UPSTREAM_UNAVAILABLE"))
        self.assertEqual(len(self.launcher.displays), 2)

    async def test_a_new_start_for_the_same_profile_cancels_the_old_attempt_first(self):
        first = await self.attempts.start("member-1", 412, 860)
        await self.attempts.start("member-2", 412, 860)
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
        await self.attempts.start("member-2", 412, 860)
        await self.attempts.close_all()
        self.assertEqual([d.stopped for d in self.launcher.displays], [1, 1])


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

    def test_a_third_live_attempt_is_a_503(self):
        with self.client() as client:
            ids = []
            for key in ("member-1", "member-2"):
                ids.append(client.post("/remote/start", headers=self.headers, json={"profileKey": key}).json()["processId"])
            third = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-3"})
            self.assertEqual((third.status_code, third.json()), (503, {"detail": "UPSTREAM_UNAVAILABLE"}))
            for process_id in ids:
                client.post(f"/remote/cancel/{process_id}", headers=self.headers)

    def test_forget_deletes_the_profile_and_answers_204(self):
        profile = os.path.join(self.root.name, "member-7")
        os.makedirs(profile)
        with self.client() as client:
            response = client.post("/remote/forget", headers=self.headers, json={"profileKey": "member-7"})
            self.assertEqual((response.status_code, response.content), (204, b""))
            self.assertFalse(os.path.exists(profile))
            self.assertEqual(
                client.post("/remote/forget", headers=self.headers, json={"profileKey": "../x"}).status_code, 400)

    def test_every_remote_route_is_behind_the_sidecar_key(self):
        with self.client() as client:
            for method, path in (("POST", "/remote/start"), ("POST", "/remote/relogin"), ("GET", "/remote/status/x"),
                                 ("POST", "/remote/cancel/x"), ("POST", "/remote/forget")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)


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

    def test_bytes_flow_both_ways_with_the_binary_subprotocol(self):
        with TestClient(main.app) as client:
            with client.websocket_connect(
                f"/remote/view/{self.process_id}", headers={KEY_HEADER: KEY}, subprotocols=["binary"],
            ) as ws:
                self.assertEqual(ws.accepted_subprotocol, "binary")
                self.assertEqual(ws.receive_bytes(), b"RFB 003.008\n")
                ws.send_bytes(b"\x00\x01\xff")
                self.assertEqual(ws.receive_bytes(), b"echo:\x00\x01\xff")


if __name__ == "__main__":
    unittest.main()
