"""Automatic relogin: RFB events, outcome mapping, the typist's order, the route. No Firefox, no network."""

import asyncio
import dataclasses
import logging
import os
import socketserver
import struct
import tempfile
import threading
import unittest
from unittest.mock import patch

from fastapi import HTTPException
from fastapi.testclient import TestClient

from picsou_sidecar import KEY_HEADER

import a11y
import main
import relogin
import remote
import rfb
from test_remote import FakeLauncher, KEY, AttemptTestCase

LOGIN = "member.login"
PASSWORD = "S3cr3t!Pw-unique-4f2a"


def field(element_id, x=100, y=100, role="entry", **extra):
    return {"role": role, "id": element_id, "name": "", "autocomplete": "", "invalid": "",
            "x": x, "y": y, "w": 200, "h": 30, "text_len": 0, **extra}


def snapshot(*elements, url=relogin.LOGIN_URL):
    return {"elements": list(elements), "url": url, "titles": []}


FORM = snapshot(field("eliloUserID", 10, 20), field("eliloPassword", 30, 40, role="password text"))
ALERT = {"role": "alert", "id": "", "name": "Erreur", "autocomplete": "", "invalid": "",
         "x": 5, "y": 5, "w": 100, "h": 20, "text_len": 42}


class FakeClient:
    """Records the typist's moves in order; never sleeps."""

    def __init__(self, log):
        self.log = log

    async def click(self, x, y):
        self.log.append(("click", x, y))

    async def select_all(self):
        self.log.append(("select_all",))

    async def type_text(self, text):
        self.log.append(("type", text))

    async def key_tap(self, symbol):
        self.log.append(("tap", symbol))

    async def close(self):
        self.log.append(("close",))


class Script:
    """A scan that plays snapshots in turn and repeats the last one."""

    def __init__(self, *snapshots):
        self.snapshots = list(snapshots)
        self.calls = 0

    async def __call__(self, display_):
        index = min(self.calls, len(self.snapshots) - 1)
        self.calls += 1
        return self.snapshots[index]


class RfbWireTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.path = os.path.join(self.dir.name, "v.sock")
        self.received = bytearray()
        received = self.received
        self.drained = threading.Event()
        drained = self.drained

        class Handler(socketserver.BaseRequestHandler):
            def handle(self):
                s = self.request
                s.sendall(b"RFB 003.008\n")
                s.recv(12)
                s.sendall(b"\x01\x01")
                s.recv(1)
                s.sendall(struct.pack(">I", 0))
                s.recv(1)
                name = b"fake"
                s.sendall(struct.pack(">HHBBBBHHHBBBxxx", 640, 480, 32, 24, 0, 1, 255, 255, 255, 16, 8, 0) + struct.pack(">I", len(name)) + name)
                while chunk := s.recv(4096):
                    received.extend(chunk)
                drained.set()

        class Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
            daemon_threads = True

        self.server = Server(self.path, Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    async def sleep_none(self, _):
        return None

    def events(self):
        # The handler thread reads at its own pace: wait until it has seen the client close.
        self.assertTrue(self.drained.wait(5), "the RFB handler never saw the client close")
        out, data = [], bytes(self.received)
        while data:
            if data[0] == 4:
                _, down, symbol = struct.unpack(">BBxxI", data[:8])
                out.append(("key", symbol, bool(down)))
                data = data[8:]
            else:
                _, mask, x, y = struct.unpack(">BBHH", data[:6])
                out.append(("ptr", x, y, mask))
                data = data[6:]
        return out

    async def test_handshake_reads_the_screen_size(self):
        client = await rfb.connect(self.path, self.sleep_none)
        self.assertEqual((client.width, client.height), (640, 480))
        await client.close()

    async def test_shifted_characters_hold_shift_around_the_key(self):
        client = await rfb.connect(self.path, self.sleep_none)
        await client.type_text("aB!")
        await client.close()
        self.assertEqual(self.events(), [
            ("key", ord("a"), True), ("key", ord("a"), False),
            ("key", 0xFFE1, True), ("key", ord("B"), True), ("key", ord("B"), False), ("key", 0xFFE1, False),
            ("key", 0xFFE1, True), ("key", ord("!"), True), ("key", ord("!"), False), ("key", 0xFFE1, False),
        ])

    async def test_click_moves_in_steps_then_presses_and_releases(self):
        client = await rfb.connect(self.path, self.sleep_none)
        await client.click(300, 200)
        await client.close()
        pointer = self.events()
        self.assertEqual(len(pointer), 10)
        self.assertEqual([e[3] for e in pointer], [0] * 8 + [1, 0])
        self.assertEqual(pointer[-1][1:3], (300, 200))
        self.assertEqual(pointer[7][1:3], (300, 200))

    async def test_keysym_ranges(self):
        self.assertEqual(rfb.keysym("a"), 97)
        self.assertEqual(rfb.keysym("é"), 0xE9)
        self.assertEqual(rfb.keysym("€"), 0x010020AC)
        with self.assertRaises(ValueError):
            rfb.keysym("\x00")


class RunTestCase(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        for name, value in (
            ("FORM_WAIT_SECONDS", 0.5), ("OUTCOME_WAIT_SECONDS", 0.5), ("SCAN_POLL_SECONDS", 0.01),
            ("MODAL_SETTLE_SECONDS", 0.01), ("FOCUS_SETTLE_SECONDS", 0.0),
        ):
            target = patch.object(relogin, name, value)
            target.start()
            self.addCleanup(target.stop)
        self.log = []
        self.ended = []
        self.live = True

    async def connect(self, path):
        self.log.append(("connect", path))
        return FakeClient(self.log)

    async def end(self, status, code):
        self.ended.append((status, code))
        self.live = False

    async def drive(self, scan, credentials=None):
        await relogin.run(
            type("D", (), {"socket_path": "/v.sock"})(),
            lambda: self.live, self.end, scan, self.connect, credentials or [LOGIN, PASSWORD],
        )


class FillerTest(RunTestCase):
    async def test_fills_user_then_password_then_enter_and_closes(self):
        await self.drive(Script(FORM, FORM))
        typed = [e for e in self.log if e[0] in ("click", "type", "tap", "select_all")]
        self.assertEqual(typed, [
            ("click", 10, 20), ("select_all",), ("type", LOGIN),
            ("click", 30, 40), ("select_all",), ("type", PASSWORD),
            ("tap", rfb.KEY_ENTER),
        ])
        self.assertIn(("close",), self.log)

    async def test_continue_modal_is_clicked_before_the_form_is_filled(self):
        for name in ("Continue", "Continuer"):
            with self.subTest(name):
                self.log.clear()
                self.live = True
                modal = snapshot(field("", 7, 8, role="push button", name=name))
                await self.drive(Script(modal, FORM, FORM))
                clicks = [e for e in self.log if e[0] == "click"]
                self.assertEqual(clicks[0], ("click", 7, 8))
                self.assertEqual(clicks[1], ("click", 10, 20))
                self.assertLess(self.log.index(("click", 7, 8)), self.log.index(("type", LOGIN)))

    async def test_a_continue_modal_over_the_form_is_clicked_before_typing(self):
        modal = snapshot(*FORM["elements"], field("", 7, 8, role="push button", name="Continue"))
        await self.drive(Script(modal, FORM, FORM))
        clicks = [e for e in self.log if e[0] == "click"]
        self.assertEqual(clicks, [("click", 7, 8), ("click", 10, 20), ("click", 30, 40)])
        self.assertLess(self.log.index(("click", 7, 8)), self.log.index(("type", LOGIN)))

    async def test_a_continue_button_that_stays_beside_the_form_does_not_block_it(self):
        page = snapshot(*FORM["elements"], field("", 7, 8, role="push button", name="Continue"))
        await self.drive(Script(page))
        clicks = [e for e in self.log if e[0] == "click"]
        self.assertEqual(clicks, [("click", 7, 8)] * 3 + [("click", 10, 20), ("click", 30, 40)])
        self.assertIn(("type", PASSWORD), self.log)

    async def test_windows_closed_before_the_form_do_not_count_against_the_one_over_it(self):
        button = field("", 7, 8, role="push button", name="Continue")
        alone, over = snapshot(button), snapshot(*FORM["elements"], button)
        await self.drive(Script(alone, alone, alone, over, FORM, FORM))
        clicks = [e for e in self.log if e[0] == "click"]
        self.assertEqual(clicks, [("click", 7, 8)] * 4 + [("click", 10, 20), ("click", 30, 40)])

    async def test_a_form_on_another_page_gets_nothing(self):
        for url in (
            None, "https://evil.example/fr-fr/account/login/", "http://www.americanexpress.com/fr-fr/account/login/",
            "https://www.americanexpress.com.evil.example/login", "https://evilamericanexpress.com/login",
            "file:///tmp/fake-login.html",
        ):
            with self.subTest(url=url):
                self.log.clear()
                self.ended.clear()
                self.live = True
                await self.drive(Script(snapshot(*FORM["elements"], url=url)))
                self.assertEqual(self.ended, [("FAILED", "UPSTREAM_UNAVAILABLE")])
                self.assertFalse([e for e in self.log if e[0] in ("click", "type", "tap")])

    async def test_the_file_fixture_login_url_points_at_is_filled(self):
        fixture = "file:///spike/login.html"
        with patch.dict(os.environ, {"AMEX_LOGIN_URL": fixture}):
            await self.drive(Script(snapshot(*FORM["elements"], url=fixture)))
        self.assertIn(("type", PASSWORD), self.log)

    async def test_hidden_fields_do_not_count(self):
        hidden = snapshot(field("eliloUserID", w=0), field("eliloPassword", w=0, role="password text"))
        hidden["elements"][0]["w"] = hidden["elements"][1]["w"] = 0
        await self.drive(Script(hidden))
        self.assertEqual(self.ended, [("FAILED", "UPSTREAM_UNAVAILABLE")])
        self.assertFalse([e for e in self.log if e[0] == "type"])

    async def test_the_credentials_list_is_emptied(self):
        credentials = [LOGIN, PASSWORD]
        await self.drive(Script(FORM), credentials)
        self.assertEqual(credentials, [])


class OutcomeTest(RunTestCase):
    async def test_a_new_alert_with_the_form_still_there_is_invalid_credentials(self):
        await self.drive(Script(FORM, snapshot(*FORM["elements"], ALERT)))
        self.assertEqual(self.ended, [("FAILED", "INVALID_CREDENTIALS")])

    async def test_an_alert_already_there_before_typing_is_not_a_rejection(self):
        banner = snapshot(*FORM["elements"], ALERT)
        await self.drive(Script(banner))
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_a_single_transient_alert_is_not_a_rejection(self):
        with_alert = snapshot(*FORM["elements"], ALERT)
        await self.drive(Script(FORM, FORM, with_alert, FORM))
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_an_alert_without_the_form_is_not_a_rejection(self):
        await self.drive(Script(FORM, snapshot(ALERT)))
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_code_pages_are_session_expired(self):
        pages = {
            "one-time-code input": snapshot(field("code", autocomplete="one-time-code")),
            "channel radios": snapshot(field("channel_SMS", role="radio button")),
            "two-step url": snapshot(url="https://www.americanexpress.com/fr-fr/two-step-verification/x"),
        }
        for label, page in pages.items():
            with self.subTest(label):
                self.ended.clear()
                self.live = True
                await self.drive(Script(FORM, page))
                self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_a_code_page_wins_over_an_alert(self):
        page = snapshot(*FORM["elements"], ALERT, field("channel_EMAIL", role="radio button"))
        await self.drive(Script(FORM, page))
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_no_outcome_after_submitting_waits_for_a_manual_login(self):
        """Submitted, then nothing recognised: never UPSTREAM_UNAVAILABLE, which the backend would retry
        with a password that may be wrong until AMEX locks the account."""
        await self.drive(Script(FORM))
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_a_vnc_failure_after_submitting_waits_for_a_manual_login(self):
        class DropsOnEnter(FakeClient):
            async def key_tap(self, symbol):
                raise ConnectionResetError

        async def connect(path):
            return DropsOnEnter(self.log)

        await relogin.run(type("D", (), {"socket_path": "/v"})(), lambda: self.live, self.end,
                          Script(FORM), connect, [LOGIN, PASSWORD])
        self.assertEqual(self.ended, [("FAILED", "SESSION_EXPIRED")])

    async def test_no_form_in_time_is_upstream_unavailable_and_types_nothing(self):
        await self.drive(Script(snapshot()))
        self.assertEqual(self.ended, [("FAILED", "UPSTREAM_UNAVAILABLE")])
        self.assertFalse([e for e in self.log if e[0] in ("type", "tap")])

    async def test_an_attempt_that_ended_meanwhile_is_left_alone(self):
        self.live = False
        await self.drive(Script(FORM))
        self.assertEqual(self.ended, [])

    async def test_a_vnc_connection_failure_is_upstream_unavailable(self):
        async def refuse(path):
            raise ConnectionRefusedError

        await relogin.run(type("D", (), {"socket_path": "/v"})(), lambda: self.live, self.end,
                          Script(FORM), refuse, [LOGIN, PASSWORD])
        self.assertEqual(self.ended, [("FAILED", "UPSTREAM_UNAVAILABLE")])

    async def test_a_vnc_handshake_failure_is_upstream_unavailable(self):
        async def bad_handshake(path):
            raise rfb.RfbError("unsupported security type")

        await relogin.run(type("D", (), {"socket_path": "/v"})(), lambda: self.live, self.end,
                          Script(FORM), bad_handshake, [LOGIN, PASSWORD])
        self.assertEqual(self.ended, [("FAILED", "UPSTREAM_UNAVAILABLE")])


class AttemptReloginTest(AttemptTestCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        self.typed = []
        self.scan = Script(FORM, FORM)

        async def connect(path):
            return FakeClient(self.typed)

        self.attempts.scan = self.scan
        self.attempts.connect = connect
        for name, value in (("FORM_WAIT_SECONDS", 0.5), ("OUTCOME_WAIT_SECONDS", 5.0),
                            ("SCAN_POLL_SECONDS", 0.01), ("FOCUS_SETTLE_SECONDS", 0.0)):
            target = patch.object(relogin, name, value)
            target.start()
            self.addCleanup(target.stop)

    async def test_a_relogin_starts_an_accessible_display_and_types(self):
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        self.assertTrue(self.launcher.accessible)
        self.assertEqual(self.launcher.calls[0][1:3], (1280, 900))
        await self.until(attempt.process_id, {"WAITING_LOGIN"})
        deadline = asyncio.get_running_loop().time() + 3
        while ("type", PASSWORD) not in self.typed:
            self.assertLess(asyncio.get_running_loop().time(), deadline)
            await asyncio.sleep(0.01)
        self.assertIn(("type", LOGIN), self.typed)

    async def test_a_relogin_leaves_a_live_manual_sign_in_alone(self):
        manual = await self.attempts.start("member-1", 412, 860)
        with self.assertRaises(HTTPException) as caught:
            await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        self.assertEqual(caught.exception.status_code, 503)
        self.assertEqual((await self.attempts.status(manual.process_id))["status"], "WAITING_LOGIN")
        self.assertEqual(len(self.launcher.displays), 1)
        self.assertEqual(self.typed, [])

    async def test_a_manual_sign_in_replaces_a_live_relogin(self):
        auto = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        manual = await self.attempts.start("member-1", 412, 860)
        self.assertEqual((await self.attempts.status(auto.process_id))["status"], "CANCELLED")
        self.assertEqual((await self.attempts.status(manual.process_id))["status"], "WAITING_LOGIN")

    async def test_a_plain_start_is_not_accessible_and_has_no_typist(self):
        attempt = await self.attempts.start("member-1", 412, 860)
        self.assertFalse(self.launcher.accessible)
        self.assertIsNone(attempt.companion)

    async def test_the_dashboard_ends_done_and_stops_the_typist(self):
        from test_remote import write_amex_cookie
        self.scan.snapshots = [FORM]
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        write_amex_cookie(self.attempts.profile_dir("member-1"))
        body = await self.until(attempt.process_id, {"DONE"})
        self.assertIn("sessionState", body)
        await attempt.stopping
        self.assertEqual(self.launcher.displays[0].stopped, 1)
        self.assertTrue(attempt.companion.done())

    async def test_a_slow_session_read_on_the_dashboard_is_not_failed_by_the_typist(self):
        """The outcome timeout runs out while the watcher still reads the session (FETCHING): DONE, not FAILED."""
        read = self.attempts.bank.complete

        async def slow_read(attempt, cookies):
            await asyncio.sleep(0.5)
            return await read(attempt, cookies)

        self.attempts.bank = dataclasses.replace(self.attempts.bank, complete=slow_read)
        self.scan.snapshots = [FORM]
        with patch.object(relogin, "OUTCOME_WAIT_SECONDS", 0.2):
            attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
            while ("tap", rfb.KEY_ENTER) not in self.typed:
                await asyncio.sleep(0.01)
            from test_remote import write_amex_cookie
            write_amex_cookie(self.attempts.profile_dir("member-1"))
            body = await self.until(attempt.process_id, {"DONE", "FAILED"})
        self.assertEqual(body["status"], "DONE", body)

    async def test_a_rejection_fails_the_attempt_with_invalid_credentials(self):
        self.scan.snapshots = [FORM, snapshot(*FORM["elements"], ALERT)]
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        body = await self.until(attempt.process_id, {"FAILED"})
        self.assertEqual(body["errorCode"], "INVALID_CREDENTIALS")
        await attempt.stopping
        self.assertEqual(self.launcher.displays[0].stopped, 1)

    async def test_cancel_stops_the_typist(self):
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        await self.attempts.cancel(attempt.process_id)
        await asyncio.sleep(0.05)
        self.assertTrue(attempt.companion.done())

    async def test_logs_never_carry_the_credentials(self):
        records = []

        class Capture(logging.Handler):
            def emit(self, record):
                records.append(record.getMessage() + " " + str(record.args) + " " + str(record.exc_info))

        handler = Capture(level=logging.DEBUG)
        root = logging.getLogger()
        previous = root.level
        root.addHandler(handler)
        root.setLevel(logging.DEBUG)
        self.addCleanup(root.removeHandler, handler)
        self.addCleanup(root.setLevel, previous)
        self.scan.snapshots = [FORM, snapshot(*FORM["elements"], ALERT)]
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        await self.until(attempt.process_id, {"FAILED"})
        self.assertTrue(records)
        joined = "\n".join(records)
        self.assertNotIn(PASSWORD, joined)
        self.assertNotIn(LOGIN, joined)

    async def test_the_attempt_never_holds_the_credentials(self):
        attempt = await self.attempts.start("member-1", 1280, 900, (LOGIN, PASSWORD))
        await asyncio.sleep(0.1)
        self.assertNotIn(PASSWORD, repr(vars(attempt)))
        self.assertNotIn(LOGIN, repr(vars(attempt)))


class ReloginRouteTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.launcher = FakeLauncher()

        async def refuse(path):
            raise ConnectionRefusedError

        for target in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "AMEX_PROFILES_DIR": self.root.name}),
            patch.object(remote.attempts, "items", {}),
            patch.object(remote.attempts, "launcher", self.launcher),
            patch.object(remote.attempts, "connect", refuse),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.headers = {KEY_HEADER: KEY}

    def test_relogin_answers_like_start_and_uses_the_default_desktop_viewport(self):
        with TestClient(main.app) as client:
            response = client.post("/remote/relogin", headers=self.headers, json={
                "profileKey": "member-12", "login": LOGIN, "password": PASSWORD,
            })
            self.assertEqual(response.status_code, 200)
            body = response.json()
            self.assertEqual(set(body), {"processId", "status"})
            self.assertEqual(body["status"], "WAITING_LOGIN")
            self.assertEqual(self.launcher.calls[0][1:3], (1280, 900))
            self.assertTrue(self.launcher.accessible)
            self.assertNotIn(PASSWORD, response.text)
            status = client.get(f"/remote/status/{body['processId']}", headers=self.headers)
            self.assertEqual(status.status_code, 200)
            client.post(f"/remote/cancel/{body['processId']}", headers=self.headers)

    def test_relogin_validation(self):
        good = {"profileKey": "member-1", "login": "l", "password": "p"}
        bad = [
            {**good, "profileKey": "../x"}, {**good, "login": ""}, {**good, "password": ""},
            {**good, "login": "a" * 101}, {**good, "password": "a" * 201}, {**good, "extra": 1},
            {"profileKey": "member-1", "login": "l"}, {},
            *({**good, field: f"a{char}b"} for field in ("login", "password") for char in ("\t", "\n", "\r", "\x00", "\x7f", "\x85")),
        ]
        with TestClient(main.app) as client:
            for body in bad:
                with self.subTest(body=sorted(body)):
                    response = client.post("/remote/relogin", headers=self.headers, json=body)
                    self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))
                    self.assertNotIn("l" * 3, response.text.replace("INVALID_DATA", ""))
            edge = {**good, "login": "a" * 100, "password": "b" * 200}
            ok = client.post("/remote/relogin", headers=self.headers, json=edge)
            self.assertEqual(ok.status_code, 200)
            client.post(f"/remote/cancel/{ok.json()['processId']}", headers=self.headers)

    def test_a_control_character_is_refused_before_firefox_starts(self):
        secret = "pa\tss-w0rd"
        with TestClient(main.app) as client:
            response = client.post("/remote/relogin", headers=self.headers, json={
                "profileKey": "member-1", "login": "user\nname", "password": secret,
            })
            self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))
            self.assertNotIn("w0rd", response.text)
            self.assertFalse(self.launcher.calls)

    def test_printable_credentials_stay_valid(self):
        printable = {"profileKey": "member-1", "login": "jean dupont", "password": "p@ss w0rd é€ 密码 😀"}
        with TestClient(main.app) as client:
            ok = client.post("/remote/relogin", headers=self.headers, json=printable)
            self.assertEqual(ok.status_code, 200)
            client.post(f"/remote/cancel/{ok.json()['processId']}", headers=self.headers)

    def test_relogin_is_behind_the_sidecar_key(self):
        body = {"profileKey": "member-1", "login": "l", "password": "p"}
        with TestClient(main.app) as client:
            self.assertEqual(client.post("/remote/relogin", json=body).status_code, 401)
            self.assertEqual(client.post("/remote/relogin", json=body, headers={KEY_HEADER: "wrong"}).status_code, 401)
            self.assertFalse(self.launcher.calls)

    def test_a_validation_error_never_echoes_the_password(self):
        with TestClient(main.app) as client:
            response = client.post("/remote/relogin", headers=self.headers, json={
                "profileKey": "BAD KEY", "login": LOGIN, "password": PASSWORD,
            })
            self.assertEqual(response.status_code, 400)
            self.assertNotIn(PASSWORD, response.text)


class A11yScanEnvTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_helper_never_inherits_the_sidecar_key(self):
        seen = {}

        class Process:
            returncode = 0

            async def communicate(self):
                return b'{"elements": [], "url": null, "titles": []}', b""

        async def fake_exec(*args, **kwargs):
            seen.update(kwargs["env"])
            return Process()

        fake_display = type("D", (), {"a11y_env": {"DISPLAY": ":20", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/x"}})()
        with patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY, "OTHER_SECRET": "x", "PATH": "/usr/bin"}), \
                patch("asyncio.create_subprocess_exec", fake_exec):
            await a11y.scan(fake_display)
        self.assertNotIn("APP_SIDECAR_API_KEY", seen)
        self.assertNotIn("OTHER_SECRET", seen)
        self.assertEqual(seen["DISPLAY"], ":20")
        self.assertEqual(seen["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/x")
        self.assertEqual(seen["PATH"], "/usr/bin")


class A11yScanFailureTest(unittest.IsolatedAsyncioTestCase):
    """A stuck reader is killed: on its timeout the scan is empty and the relogin goes on; on a cancel it is re-raised."""

    killed = waited = False

    def stuck(self):
        test = self

        class Process:
            returncode = None

            async def communicate(self):
                await asyncio.sleep(10)

            def kill(self):
                test.killed = True

            async def wait(self):
                test.waited = True

        async def fake_exec(*args, **kwargs):
            return Process()

        return patch("asyncio.create_subprocess_exec", fake_exec)

    async def test_a_timeout_kills_the_reader_and_gives_an_empty_snapshot(self):
        with self.stuck(), patch.object(a11y, "SCAN_TIMEOUT_SECONDS", 0.05):
            snapshot = await a11y.scan(object())
        self.assertEqual(snapshot, a11y.EMPTY)
        self.assertTrue(self.killed and self.waited)

    async def test_a_cancel_kills_the_reader_and_propagates(self):
        with self.stuck():
            task = asyncio.ensure_future(a11y.scan(object()))
            await asyncio.sleep(0.05)
            task.cancel()
            with self.assertRaises(asyncio.CancelledError):
                await task
        self.assertTrue(self.killed and self.waited)


class LoginUrlTest(unittest.TestCase):
    def test_default_is_the_real_login_page(self):
        with patch.dict(os.environ, {}, clear=False):
            os.environ.pop("AMEX_LOGIN_URL", None)
            self.assertEqual(relogin.login_url(), relogin.LOGIN_URL)

    def test_only_a_file_url_overrides_it(self):
        with patch.dict(os.environ, {"AMEX_LOGIN_URL": "file:///spike/page.html"}):
            self.assertEqual(relogin.login_url(), "file:///spike/page.html")
        for value in (
            "https://evil.example/login", "http://x", "", "javascript:alert(1)", "https://[x",
            "file://evil.example/login.html", "file:relative.html", "file:///spike/page.html\n", "fi\tle:///x",
        ):
            with self.subTest(value=value), patch.dict(os.environ, {"AMEX_LOGIN_URL": value}):
                self.assertEqual(relogin.login_url(), relogin.LOGIN_URL)


if __name__ == "__main__":
    unittest.main()
