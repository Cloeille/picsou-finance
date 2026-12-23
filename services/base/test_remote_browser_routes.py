"""The `/remote/*` routes and the VNC websocket relay, behind the shared sidecar key, against a fake bank."""

import os
import socketserver
import tempfile
import threading
import time
import unittest
from unittest.mock import Mock, patch

from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from picsou_sidecar import KEY_HEADER, create_app
from picsou_sidecar.remote_browser import routes
from picsou_sidecar.remote_browser.attempts import CANCELLED, Attempt, Attempts, Done
from picsou_sidecar.remote_browser.routes import make_router

from test_remote_browser_attempts import (
    PROFILES_ENV, FakeBank, FakeDisplay, FakeLauncher, write_bank_cookie,
)

KEY = "test-key"


def build_app(attempts):
    app = create_app(background=attempts, validation_detail="INVALID_DATA")
    app.include_router(make_router(attempts))
    return app


class RoutesTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, PROFILES_ENV: self.root.name}),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.fake_bank = FakeBank()
        self.attempts = Attempts(self.fake_bank.bank())
        self.launcher = FakeLauncher()
        self.attempts.launcher = self.launcher
        self.headers = {KEY_HEADER: KEY}

    def client(self):
        return TestClient(build_app(self.attempts))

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
            for method, path in (("POST", "/remote/start"), ("GET", "/remote/status/x"),
                                 ("POST", "/remote/cancel/x"), ("POST", "/remote/forget"),
                                 ("POST", "/remote/reconcile")):
                with self.subTest(path=path):
                    self.assertEqual(client.request(method, path).status_code, 401)

    def test_a_done_result_is_merged_into_the_status_once(self):
        self.fake_bank.outcomes = [Done({"token": "tok-synthetic"})]
        patcher = patch("picsou_sidecar.remote_browser.attempts.POLL_SECONDS", 0.01)
        patcher.start()
        self.addCleanup(patcher.stop)
        with self.client() as client:
            started = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-1"})
            process_id = started.json()["processId"]
            write_bank_cookie(self.attempts.profile_dir("member-1"))
            deadline = time.monotonic() + 5
            while True:
                status = client.get(f"/remote/status/{process_id}", headers=self.headers)
                if status.json()["status"] == "DONE":
                    break
                self.assertLess(time.monotonic(), deadline, status.text)
                time.sleep(0.05)
            self.assertEqual((status.status_code, status.json()), (200, {"status": "DONE", "token": "tok-synthetic"}))
            self.assertEqual(client.get(f"/remote/status/{process_id}", headers=self.headers).status_code, 404)

    def test_a_failed_status_carries_its_error_code_and_nothing_else(self):
        with self.client() as client:
            process_id = client.post("/remote/start", headers=self.headers, json={"profileKey": "member-1"}).json()["processId"]
            with patch("picsou_sidecar.remote_browser.attempts.ATTEMPT_TTL_SECONDS", 0):
                status = client.get(f"/remote/status/{process_id}", headers=self.headers)
            self.assertEqual(status.json(), {"status": "FAILED", "errorCode": "AUTH_ATTEMPT_EXPIRED"})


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
        ):
            target.start()
            self.addCleanup(target.stop)
        self.attempts = Attempts(FakeBank().bank())
        self.app = build_app(self.attempts)
        self.socket_dir = tempfile.mkdtemp(prefix="vnc")
        self.addCleanup(os.rmdir, self.socket_dir)
        self.socket_path = os.path.join(self.socket_dir, "s.sock")
        self.server = UnixEcho(self.socket_path, EchoHandler)
        self.addCleanup(self._close_server)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.display = FakeDisplay(self.socket_path)
        attempt = Attempt("a" * 32, "member-1")
        attempt.display = self.display
        self.attempts.items[attempt.process_id] = attempt
        self.process_id = attempt.process_id

    def _close_server(self):
        self.server.shutdown()
        self.server.server_close()
        if os.path.exists(self.socket_path):
            os.remove(self.socket_path)

    def assert_closed_1008(self, path, headers):
        with TestClient(self.app) as client:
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
        self.attempts.items[self.process_id].status = CANCELLED
        self.assert_closed_1008(f"/remote/view/{self.process_id}", {KEY_HEADER: KEY})

    def test_an_attempt_the_sidecar_drives_is_never_shown(self):
        self.attempts.items[self.process_id].companion = Mock()  # a relogin typist is running
        self.assert_closed_1008(f"/remote/view/{self.process_id}", {KEY_HEADER: KEY})

    def test_bytes_flow_both_ways_with_the_binary_subprotocol(self):
        with TestClient(self.app) as client:
            with client.websocket_connect(
                f"/remote/view/{self.process_id}", headers={KEY_HEADER: KEY}, subprotocols=["binary"],
            ) as ws:
                self.assertEqual(ws.accepted_subprotocol, "binary")
                self.assertEqual(ws.receive_bytes(), b"RFB 003.008\n")
                ws.send_bytes(b"\x00\x01\xff")
                self.assertEqual(ws.receive_bytes(), b"echo:\x00\x01\xff")

    def test_a_second_viewer_replaces_the_first(self):
        path = f"/remote/view/{self.process_id}"
        with TestClient(self.app) as client:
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

        with patch.object(routes, "_pump_from_vnc", closed_send):
            with TestClient(self.app) as client:
                with client.websocket_connect(f"/remote/view/{self.process_id}", headers={KEY_HEADER: KEY}) as ws:
                    with self.assertRaises(WebSocketDisconnect):
                        ws.receive_bytes()


if __name__ == "__main__":
    unittest.main()
