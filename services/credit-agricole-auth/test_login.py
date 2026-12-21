"""The login flows end to end against the synthetic bank of fixtures.py (httpx.MockTransport)."""

import asyncio
import json
import os
import unittest
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient

import bank
import fixtures
import main
from fixtures import CODE, IDENTIFIER, POSITIONS, SMS_CODE, STRUCTURE_ID, FakeBank

KEY = "credit-agricole-test-key"
HEADERS = {"X-Picsou-Sidecar-Key": KEY}
# Every product the default synthesis imports, in its order.
ALL_KINDS = ["CURRENT_ACCOUNT", "LIVRET_A", "CEL", "PEL", "COMPTE_TITRES", "COOPERATIVE_SHARES", "PEA"]


class BankTestCase(unittest.TestCase):
    scenario = "plain"

    def setUp(self):
        self.bank = FakeBank(self.scenario)
        for patcher in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(bank, "TRANSPORT", httpx.MockTransport(self.bank)),
            patch.object(bank, "_banks_cache", None),
            patch.object(bank, "_slots", 0),
            patch.object(bank, "SECURIPASS_FIRST_POLL_SECONDS", 0),
            patch.object(bank, "SECURIPASS_POLL_SECONDS", 0),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)
        self.client = TestClient(main.app)
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)

    def post(self, path, body):
        return self.client.post(path, json=body, headers=HEADERS)

    def initiate(self):
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assertEqual(response.status_code, 200, response.text)
        return response.json()

    def keypad(self, process_id, positions=POSITIONS):
        return self.post("/keypad", {"processId": process_id, "positions": positions})

    def login(self):
        """/initiate then /keypad; the keypad answer."""
        return self.keypad(self.initiate()["processId"])

    def assert_error(self, response, status, code):
        self.assertEqual((response.status_code, response.json()), (status, {"detail": code}))

    def assert_no_secrets(self, logs):
        text = "\n".join(logs.output)
        positions = ",".join(map(str, POSITIONS))
        for secret in (IDENTIFIER, CODE, SMS_CODE, positions, positions.replace(",", ", "), fixtures.AUTH_CODE,
                       fixtures.EC_STATE, *fixtures.SECRETS):
            self.assertNotIn(secret, text)
        return text

    def accounts(self, session):
        response = self.post("/accounts", {"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        return response.json()


class ParseJsonTest(unittest.TestCase):
    def test_a_body_nested_too_deep_reads_as_no_json(self):
        self.assertIsNone(bank.parse_json(b"[" * 200_000))


class InitiateTest(BankTestCase):
    def test_banks_lists_the_public_regional_banks_of_the_customer_space(self):
        response = self.client.get("/banks", headers=HEADERS)
        self.assertEqual(response.json(), [
            {"identifier": "ca-test-nord", "structureId": STRUCTURE_ID, "name": "Caisse Test Nord"},
            {"identifier": "ca-test-sud", "structureId": "99902", "name": "Caisse Test Sud"},
        ])
        self.client.get("/banks", headers=HEADERS)
        self.assertEqual(len(self.bank.paths("/fe/assets/configuration/app-config.json")), 1, "cached")

    def test_initiate_returns_the_bank_keypad_in_its_order(self):
        answer = self.initiate()
        self.assertEqual(answer["keypad"], {"keys": fixtures.LAYOUT, "columns": 4})
        self.assertEqual(answer["expiresInSeconds"], bank.PENDING_TTL_SECONDS)
        self.assertEqual(self.bank.paths("/bff/api/authentication/login"), [])

    def test_an_unknown_structure_id_sends_nothing_to_the_login(self):
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": "99903"})  # Chalus
        self.assert_error(response, 400, "INVALID_DATA")
        self.assertEqual(self.bank.paths("/authorize"), [])

    def test_an_invalid_identifier_is_refused_without_echo(self):
        response = self.post("/initiate", {"customerId": "12ab5", "structureId": STRUCTURE_ID})
        self.assert_error(response, 400, "INVALID_DATA")

    def test_digits_other_than_ascii_are_refused_before_the_bank(self):
        # Full-width digits match \d but cannot be sent in the X-Auth-Login header.
        # The structureId is the valid one in full-width digits: refused by its pattern, before /banks is read.
        for body in ({"customerId": "１２３４５６７８９０１", "structureId": STRUCTURE_ID},
                     {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID.translate({ord("0") + d: 0xFF10 + d
                                                                                       for d in range(10)})}):
            with self.subTest(body=body):
                self.assert_error(self.post("/initiate", body), 400, "INVALID_DATA")
                self.assertEqual(self.bank.calls, [])

    def test_regional_banks_that_are_not_a_list_are_a_format_change(self):
        valid = fixtures.APP_CONFIG["regionalBanks"][0]
        for banks in (1, "ca-test-nord", {"0": valid}, {"regionalBanks": [valid]}):
            with self.subTest(banks=banks), patch.dict(fixtures.APP_CONFIG, {"regionalBanks": banks}):
                bank._banks_cache = None
                with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
                    response = self.client.get("/banks", headers=HEADERS)
                self.assert_error(response, 502, "UPSTREAM_FORMAT_CHANGED")
                # Refused for its shape, not because no bank was left after filtering.
                self.assertIn("app_config_regional_banks", "\n".join(logs.output))

    def test_a_non_ascii_xsrf_token_from_the_bank_is_a_format_change(self):
        self.bank.cac_xsrf = "tök"
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assert_error(response, 502, "UPSTREAM_FORMAT_CHANGED")
        self.assertEqual(self.bank.paths("/bff/api/authentication/username"), [])

    def test_a_session_cookie_from_the_bank_that_could_not_be_restored_is_a_format_change(self):
        # Caught when the session is written, not at the next /accounts as INVALID_SESSION_STATE.
        self.bank.ec_xsrf = "tök"
        self.assert_error(self.login(), 502, "UPSTREAM_FORMAT_CHANGED")


class StructureChoiceTest(BankTestCase):
    scenario = "structure_choice"

    def test_structure_choice_is_invalid_data(self):
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assert_error(response, 400, "INVALID_DATA")
        self.assertEqual(self.bank.paths("/bff/api/authentication/username"), [])


class CaptchaTest(BankTestCase):
    scenario = "captcha"

    def test_a_captcha_fails_closed_before_the_keypad(self):
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assert_error(response, 403, "CAPTCHA_BLOCKED")
        self.assertEqual(self.bank.paths("/bff/api/authentication/keypad"), [])
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/username")), 1)


class BadLayoutTest(BankTestCase):
    scenario = "bad_layout"

    def test_a_layout_that_is_not_the_ten_digits_is_a_format_change(self):
        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assert_error(response, 502, "UPSTREAM_FORMAT_CHANGED")


class NoSecondFactorTest(BankTestCase):
    def test_the_login_finishes_inside_keypad_and_complete_returns_the_jar(self):
        answer = self.initiate()
        response = self.keypad(answer["processId"])
        self.assertEqual(response.json(), {"processId": answer["processId"], "status": "AUTHENTICATED"})
        self.assertEqual(len(self.bank.paths("/bff/api/security/login")), 1)
        login = self.bank.paths("/bff/api/authentication/login")[0]
        self.assertEqual(login[5]["liste_touches"], "[" + ",".join(map(str, POSITIONS)) + "]")

        session = self.post("/complete", {"processId": answer["processId"]}).json()["sessionState"]
        cookies = {(c["name"], c["domain"]): c["value"] for c in json.loads(session)["cookies"]}
        self.assertEqual(cookies[("SESSION_ID", fixtures.EC)], "fake-session-live")
        self.assertEqual(cookies[("XSRF-TOKEN", fixtures.EC)], "ec-xsrf-0002")
        # CA-Connect's session is kept by name, for the detail-dav hop's silent authorize. Nothing else of
        # CA-Connect's leaves the login (its XSRF token and browserId stay behind), nor of the parent domain.
        self.assertEqual({c for c in cookies if c[1].lstrip(".") != fixtures.EC},
                         {("MAUI_J_SESSION_ID", ".credit-agricole.fr")})
        self.assertEqual(cookies[("MAUI_J_SESSION_ID", ".credit-agricole.fr")], "fake-maui-0001")
        # Consumed.
        self.assert_error(self.post("/complete", {"processId": answer["processId"]}), 410, "AUTH_ATTEMPT_EXPIRED")

    def test_the_session_from_keypad_reads_the_accounts(self):
        answer = self.initiate()
        self.keypad(answer["processId"])
        session = self.post("/complete", {"processId": answer["processId"]}).json()["sessionState"]
        body = self.accounts(session)
        self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS)
        # The refreshed jar works again.
        self.assertEqual(len(self.accounts(body["sessionState"])["accounts"]), len(ALL_KINDS))

    def test_each_host_is_sent_its_own_cookies_and_xsrf_token(self):
        answer = self.initiate()
        self.keypad(answer["processId"])
        self.accounts(self.post("/complete", {"processId": answer["processId"]}).json()["sessionState"])
        bff = [c for c in self.bank.calls if c[1] == fixtures.CAC and c[2].startswith("/bff/api/")]
        self.assertTrue(bff)
        for _, _, path, _, headers, _ in bff:
            with self.subTest(path=path):
                self.assertIn("XSRF-TOKEN=cac-xsrf-0001", headers["cookie"])
                self.assertIn("MAUI_J_SESSION_ID=fake-maui-0001", headers["cookie"])
                self.assertNotIn("ec-xsrf", headers["cookie"])
                if path != "/bff/api/context":
                    self.assertEqual(headers["x-xsrf-token"], "cac-xsrf-0001")
        after = self.bank.calls[self.bank.calls.index(self.bank.paths("/bff/api/security/login")[0]) + 1:]
        customer_space = [c for c in after if c[1] == fixtures.EC]
        self.assertGreater(len(customer_space), 5)
        for _, _, path, _, headers, _ in customer_space:
            with self.subTest(path=path):
                self.assertEqual(headers["x-xsrf-token"], "ec-xsrf-0002")
                self.assertIn("XSRF-TOKEN=ec-xsrf-0002", headers["cookie"])
                self.assertIn("PSSID=fake-pssid", headers["cookie"])
                self.assertNotIn("cac-xsrf", headers["cookie"])

    def test_the_jar_round_trips_with_its_domains_and_expiry(self):
        answer = self.initiate()
        self.keypad(answer["processId"])
        session = self.post("/complete", {"processId": answer["processId"]}).json()["sessionState"]
        cookies = {c["name"]: c for c in json.loads(session)["cookies"]}
        self.assertNotIn("LEFTOVER", cookies)  # Max-Age=0
        self.assertEqual(cookies["PSSID"]["domain"], "." + fixtures.EC)
        self.assertEqual(cookies["SESSION_EXPIRES_AT"]["expires"], 4102444800)
        self.assertIsInstance(cookies["SESSION_REFRESH"]["expires"], int)
        self.assertIsNone(cookies["SESSION_ID"]["expires"])
        restored = bank.dump_session(bank.load_session(session))
        key = lambda c: (c["name"], c["domain"])  # noqa: E731
        self.assertEqual(sorted(json.loads(restored)["cookies"], key=key),
                         sorted(json.loads(session)["cookies"], key=key))

    def test_secrets_never_reach_the_logs(self):
        with self.assertLogs(level="DEBUG") as logs:
            answer = self.initiate()
            self.keypad(answer["processId"])
            self.accounts(self.post("/complete", {"processId": answer["processId"]}).json()["sessionState"])
        self.assertIn("AUTHENTICATED", self.assert_no_secrets(logs))

    def test_secrets_never_reach_the_logs_on_a_wrong_code(self):
        with self.assertLogs(level="DEBUG") as logs:
            answer = self.initiate()
            self.assert_error(self.keypad(answer["processId"], list(reversed(POSITIONS))), 401, "INVALID_CREDENTIALS")
        self.assertIn("auth_keypad_ko", self.assert_no_secrets(logs))

    def test_keypad_stops_at_its_budget(self):
        process_id = self.initiate()["processId"]
        with patch.object(bank, "KEYPAD_SECONDS", 0.5):
            self.assert_error(self.keypad(process_id), 504, "UPSTREAM_UNAVAILABLE")
        self.assertEqual(self.bank.paths("/bff/api/authentication/login"), [])

    def test_no_room_sends_nothing_to_the_bank(self):
        with patch.object(bank, "MAX_PENDING", 1):
            self.initiate()
            response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
        self.assert_error(response, 503, "UPSTREAM_UNAVAILABLE")
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/username")), 1)
        self.assertEqual(len(self.bank.paths("/authorize")), 1)

    def test_an_unknown_process_is_expired(self):
        self.assert_error(self.keypad("nope"), 410, "AUTH_ATTEMPT_EXPIRED")
        self.assert_error(self.post("/complete", {"processId": "nope"}), 410, "AUTH_ATTEMPT_EXPIRED")

    def test_an_expired_process_is_expired(self):
        answer = self.initiate()
        with patch.object(bank.pending, "ttl_seconds", -1):
            self.assert_error(self.keypad(answer["processId"]), 410, "AUTH_ATTEMPT_EXPIRED")
        self.assertEqual(self.bank.paths("/bff/api/authentication/login"), [])

    def test_an_early_complete_leaves_the_keypad_parked(self):
        process_id = self.initiate()["processId"]
        self.assert_error(self.post("/complete", {"processId": process_id}), 409, "INVALID_DATA")
        self.assertEqual(self.keypad(process_id).json()["status"], "AUTHENTICATED")
        self.assertIn("sessionState", self.post("/complete", {"processId": process_id}).json())

    def test_an_expired_process_out_of_order_is_still_expired(self):
        process_id = self.initiate()["processId"]
        with patch.object(bank.pending, "ttl_seconds", -1):
            self.assert_error(self.post("/complete", {"processId": process_id}), 410, "AUTH_ATTEMPT_EXPIRED")
        self.assertEqual(bank._slots, 0)

    def test_positions_must_be_six_digits_between_0_and_9(self):
        process_id = self.initiate()["processId"]
        for positions in ([1, 2, 3], [1, 2, 3, 4, 5, 10], [1, 2, 3, 4, 5, "6"], [1, 2, 3, 4, 5, True]):
            with self.subTest(positions=positions):
                self.assert_error(self.keypad(process_id, positions), 400, "INVALID_POSITIONS")
        self.assertEqual(self.bank.paths("/bff/api/authentication/login"), [])

    def test_a_redirect_url_answered_by_a_302_is_followed(self):
        self.bank.redirect_302 = True
        self.assertEqual(self.login().json()["status"], "AUTHENTICATED")
        self.assertEqual(len(self.bank.paths("/bff/api/security/login")), 1)

    def test_a_state_that_does_not_match_stops_the_login(self):
        self.bank.redirect_state = "T" * 64
        self.assert_error(self.login(), 502, "UPSTREAM_FORMAT_CHANGED")
        self.assertEqual(self.bank.paths("/bff/api/security/login"), [])


class LoginErrorTest(BankTestCase):
    def check(self, scenario, status, code):
        self.bank.scenario = scenario
        answer = self.initiate()
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            self.assert_error(self.keypad(answer["processId"]), status, code)
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/login")), 1, "never retried")
        self.assert_error(self.keypad(answer["processId"]), 410, "AUTH_ATTEMPT_EXPIRED")
        return "\n".join(logs.output)

    def test_a_wrong_code_is_invalid_credentials_once(self):
        self.bank.scenario = "plain"
        answer = self.initiate()
        self.assert_error(self.keypad(answer["processId"], list(reversed(POSITIONS))), 401, "INVALID_CREDENTIALS")
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/login")), 1)
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/keypad")), 1)

    def test_an_expired_keypad(self):
        self.check("expired", 408, "KEYPAD_EXPIRED")

    def test_a_locked_access(self):
        self.check("locked", 401, "INVALID_CREDENTIALS")

    def test_no_strong_authentication_method(self):
        self.check("no_method", 501, "MFA_TYPE_UNSUPPORTED")

    def test_an_unknown_method(self):
        self.check("unknown_method", 501, "MFA_TYPE_UNSUPPORTED")

    def test_an_unknown_error_key_is_logged_by_key(self):
        text = self.check("new_error", 502, "UPSTREAM_FORMAT_CHANGED")
        self.assertIn("auth_brand_new", text)


class KeypadLayoutTest(BankTestCase):
    def test_a_layout_sent_as_one_string_is_read_digit_by_digit(self):
        self.bank.layout = "".join(fixtures.LAYOUT)  # GUESSED form, accepted for safety
        self.assertEqual(self.initiate()["keypad"]["keys"], fixtures.LAYOUT)

    def test_positions_follow_the_layout_the_bank_sent(self):
        layout = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
        self.bank.layout = layout
        answer = self.initiate()
        self.assertEqual(answer["keypad"]["keys"], layout)
        positions = [layout.index(d) for d in CODE]
        self.assertEqual(self.keypad(answer["processId"], positions).json()["status"], "AUTHENTICATED")

    def test_a_mangled_layout_is_a_format_change_never_a_crash(self):
        for layout in (None, 3920184756, "392018475", "3920184756x", ["3"] * 10, [3, 9, 2, 0, 1, 8, 4, 7, 5, True],
                       [["3"]] * 10, "３９２０１８４７５６", "<b>3920184756</b>", {"keys": fixtures.LAYOUT}):
            with self.subTest(layout=layout):
                self.bank.layout = layout
                response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
                self.assert_error(response, 502, "UPSTREAM_FORMAT_CHANGED")
                self.assertEqual(self.bank.paths("/bff/api/authentication/login"), [])


class RedirectTest(BankTestCase):
    def test_a_redirect_url_off_the_bank_or_over_http_is_refused(self):
        for url in ("https://evil.example/?code=x&state=" + fixtures.EC_STATE,
                    f"http://{fixtures.EC}/?code={fixtures.AUTH_CODE}&state={fixtures.EC_STATE}",
                    f"https://{fixtures.EC}.evil.example/?code=x&state={fixtures.EC_STATE}", "javascript:alert(1)"):
            with self.subTest(url=url):
                self.bank.redirect_url = url
                self.assert_error(self.login(), 502, "UPSTREAM_FORMAT_CHANGED")
                self.assertEqual(self.bank.paths("/bff/api/security/login"), [])
                self.assertFalse([c for c in self.bank.calls if c[1] not in (fixtures.EC, fixtures.CAC)])


class UpstreamFailureTest(BankTestCase):
    def test_a_network_error_after_the_login_is_sent_is_never_retried(self):
        self.bank.broken["authentication/login"] = httpx.ReadError("connection reset")
        process_id = self.initiate()["processId"]
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            self.assert_error(self.keypad(process_id), 502, "UPSTREAM_UNAVAILABLE")
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/login")), 1)
        # The attempt is over: the code is not sent twice.
        self.assert_error(self.keypad(process_id), 410, "AUTH_ATTEMPT_EXPIRED")
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/login")), 1)
        self.assert_no_secrets(logs)

    def test_a_rate_limit_or_server_error_from_ca_connect_is_upstream_unavailable(self):
        for endpoint in ("context", "authentication/username", "authentication/keypad", "authentication/login"):
            for status in (429, 500, 503):
                with self.subTest(endpoint=endpoint, status=status):
                    self.bank = FakeBank()
                    self.bank.broken[endpoint] = status
                    bank.TRANSPORT = httpx.MockTransport(self.bank)
                    if endpoint == "authentication/login":
                        response = self.keypad(self.initiate()["processId"])
                    else:
                        response = self.post("/initiate", {"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})
                    self.assert_error(response, 502, "UPSTREAM_UNAVAILABLE")
                    self.assertLessEqual(len(self.bank.paths("/bff/api/authentication/login")), 1)


class SecuriPassTest(BankTestCase):
    scenario = "securipass"

    def test_securipass_is_preferred_and_polled_until_validated(self):
        answer = self.initiate()
        self.assertEqual(self.keypad(answer["processId"]).json()["status"], "APPROVAL_PENDING")
        self.assertEqual(self.bank.paths("/bff/api/af/confirmation"), [])
        response = self.post("/complete", {"processId": answer["processId"]})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/request")), 1)
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/validate")), 2)
        self.assertEqual(len(self.bank.paths("/bff/api/security/login")), 1)

    def test_a_long_approval_is_not_cut_by_the_step_limit(self):
        self.bank.approve_after = 12
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        with patch.object(bank, "MAX_STEPS", 4):
            self.assertEqual(self.post("/complete", {"processId": process_id}).status_code, 200)
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/validate")), 12)


class SecuriPassRestartTest(BankTestCase):
    scenario = "securipass_restart"

    def test_a_second_method_choice_never_sends_another_push(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assert_error(self.post("/complete", {"processId": process_id}), 401, "APP_VALIDATION_CANCELLED")
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/request")), 1)
        self.assertEqual(self.bank.paths("/bff/api/af/confirmation"), [])


class SecuriPassThenSmsTest(BankTestCase):
    scenario = "securipass_then_sms"

    def test_an_sms_asked_after_the_approval_is_another_round(self):
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "APPROVAL_PENDING")
        response = self.post("/complete", {"processId": process_id})
        self.assertEqual(response.json(), {"processId": process_id, "status": "CODE_REQUIRED"})
        self.assertEqual(self.bank.paths("/bff/api/af/validate"), [])
        self.bank.validated = True  # the code below opens the session
        self.bank.scenario = "sms"
        session = self.post("/complete", {"processId": process_id, "code": SMS_CODE}).json()["sessionState"]
        self.assertEqual(len(self.accounts(session)["accounts"]), len(ALL_KINDS))


class SmsThenSecuriPassTest(BankTestCase):
    scenario = "sms_then_securipass"

    def test_an_approval_asked_after_the_code_is_awaited(self):
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "CODE_REQUIRED")
        response = self.post("/complete", {"processId": process_id, "code": SMS_CODE})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertIn("sessionState", response.json())
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/validate")), 2)


class NewDeviceTest(BankTestCase):
    scenario = "new_device"

    def test_a_new_device_is_validated_after_securipass(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assertEqual(self.post("/complete", {"processId": process_id}).status_code, 200)
        self.assertEqual(len(self.bank.paths("/bff/api/af/device/validate")), 1)


class SecuriPassThenDeviceTest(BankTestCase):
    scenario = "securipass_then_device"

    def test_a_device_validation_after_securipass_is_not_a_repeated_method_choice(self):
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "APPROVAL_PENDING")
        response = self.post("/complete", {"processId": process_id})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertIn("sessionState", response.json())
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/request")), 2)
        self.assertEqual(len(self.bank.paths("/bff/api/af/device/validate")), 1)

    def test_methods_of_another_shape_are_a_format_change(self):
        for af in (1, {"securipass": True}, ["securipass", 2], True):
            with self.subTest(af=af):
                self.bank = FakeBank("securipass")
                self.bank.af = af
                bank.TRANSPORT = httpx.MockTransport(self.bank)
                process_id = self.initiate()["processId"]
                self.assert_error(self.keypad(process_id), 502, "UPSTREAM_FORMAT_CHANGED")
                self.assertEqual(self.bank.paths("/bff/api/af/securipass/request"), [])

    def test_known_shapes_with_no_usable_method_are_unsupported(self):
        for af in (["carte"], "carte", []):
            with self.subTest(af=af):
                self.bank = FakeBank("securipass")
                self.bank.af = af
                bank.TRANSPORT = httpx.MockTransport(self.bank)
                process_id = self.initiate()["processId"]
                self.assert_error(self.keypad(process_id), 501, "MFA_TYPE_UNSUPPORTED")

    def test_methods_sent_as_one_string_are_read(self):
        self.bank.scenario, self.bank.af = "securipass", "securipass"  # GUESSED form
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "APPROVAL_PENDING")
        self.assertEqual(len(self.bank.paths("/bff/api/af/securipass/request")), 1)


class SecuriPassTimeoutTest(BankTestCase):
    scenario = "securipass_timeout"

    def test_no_poll_starts_with_less_than_a_second_of_approval_time_left(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        with patch.object(bank, "APPROVAL_SECONDS", 0.8):
            self.assert_error(self.post("/complete", {"processId": process_id}), 408, "APP_VALIDATION_TIMEOUT")
        self.assertEqual(self.bank.paths("/bff/api/af/securipass/validate"), [])

    def test_nobody_approves_in_time(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        with patch.object(bank, "SECURIPASS_POLL_SECONDS", 1), patch.object(bank, "APPROVAL_SECONDS", 0.5):
            self.assert_error(self.post("/complete", {"processId": process_id}), 408, "APP_VALIDATION_TIMEOUT")
        self.assertEqual(self.bank.paths("/bff/api/security/login"), [])


class SmsTest(BankTestCase):
    scenario = "sms"

    def test_an_sms_code_completes_the_login(self):
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "CODE_REQUIRED")
        self.assertEqual(len(self.bank.paths("/bff/api/af/confirmation")), 1)
        with self.assertLogs(level="DEBUG") as logs:
            self.assert_error(self.post("/complete", {"processId": process_id, "code": "999999"}), 401, "INVALID_OTP")
            response = self.post("/complete", {"processId": process_id, "code": SMS_CODE})
            self.accounts(response.json()["sessionState"])
        self.assertEqual(response.status_code, 200, response.text)
        self.assertNotIn("999999", self.assert_no_secrets(logs))

    def test_an_sms_code_in_other_digits_is_refused_and_keeps_the_attempt(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assert_error(self.post("/complete", {"processId": process_id, "code": "２４６８０１"}), 400, "INVALID_OTP")
        self.assertEqual(self.bank.paths("/bff/api/af/validate"), [])
        self.assertEqual(self.post("/complete", {"processId": process_id, "code": SMS_CODE}).status_code, 200)

    def test_a_repeated_keypad_leaves_the_code_step_parked(self):
        process_id = self.initiate()["processId"]
        self.assertEqual(self.keypad(process_id).json()["status"], "CODE_REQUIRED")
        self.assert_error(self.keypad(process_id), 409, "INVALID_DATA")
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/login")), 1)
        response = self.post("/complete", {"processId": process_id, "code": SMS_CODE})
        self.assertEqual(response.status_code, 200, response.text)

    def test_a_missing_code_keeps_the_attempt(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assert_error(self.post("/complete", {"processId": process_id}), 400, "INVALID_OTP")
        self.assert_error(self.post("/complete", {"processId": process_id, "code": "12x"}), 400, "INVALID_OTP")
        self.assertEqual(self.bank.paths("/bff/api/af/validate"), [])
        self.assertEqual(self.post("/complete", {"processId": process_id, "code": SMS_CODE}).status_code, 200)

    def test_a_wrong_code_can_be_retyped_while_the_bank_asks_again(self):
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assert_error(self.post("/complete", {"processId": process_id, "code": "999999"}), 401, "INVALID_OTP")
        self.assertEqual(self.post("/complete", {"processId": process_id, "code": SMS_CODE}).status_code, 200)
        self.assertEqual(len(self.bank.paths("/bff/api/af/validate")), 2)

    def test_a_locked_access_after_a_wrong_code_ends_the_attempt(self):
        self.bank.scenario = "sms_locked"
        process_id = self.initiate()["processId"]
        self.keypad(process_id)
        self.assert_error(self.post("/complete", {"processId": process_id, "code": "999999"}), 401,
                          "INVALID_CREDENTIALS")
        self.assert_error(self.post("/complete", {"processId": process_id, "code": SMS_CODE}), 410,
                          "AUTH_ATTEMPT_EXPIRED")



class ConcurrentRoutesTest(unittest.IsolatedAsyncioTestCase):
    """Routes running at the same time, against a fake bank that can hold or slow an answer."""

    async def asyncSetUp(self):
        self.bank = FakeBank("sms")
        self.held: dict[str, tuple[asyncio.Event, asyncio.Event]] = {}
        self.slow: dict[str, float] = {}
        self.errors: dict[str, Exception] = {}
        self.answers: dict[str, httpx.Response] = {}  # an answer that replaces the fake bank's

        async def handler(request):
            # A path, or a path and its synthesis family: "/bff/api/synthesis/contract/data#CREDITS".
            keys = [request.url.path, f"{request.url.path}#{request.url.params.get('code_grande_famille')}"]
            if request.url.path in self.held:
                entered, release = self.held[request.url.path]
                entered.set()
                await release.wait()
            for key in keys:
                if key in self.slow:
                    await asyncio.sleep(self.slow[key])
                if key in self.errors:
                    raise self.errors[key]
                if key in self.answers:
                    return self.answers[key]
            return self.bank(request)

        for patcher in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(bank, "TRANSPORT", httpx.MockTransport(handler)),
            patch.object(bank, "_banks_cache", None),
            patch.object(bank, "_slots", 0),
            patch.object(bank, "MAX_PENDING", 1),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)
        self.client = httpx.AsyncClient(transport=httpx.ASGITransport(app=main.app), base_url="http://sidecar",
                                        headers=HEADERS)
        self.addAsyncCleanup(bank.pending.close_all)
        self.addAsyncCleanup(self.client.aclose)

    def hold(self, path):
        self.held[path] = (asyncio.Event(), asyncio.Event())
        return self.held[path]

    def initiate(self):
        return self.client.post("/initiate", json={"customerId": IDENTIFIER, "structureId": STRUCTURE_ID})

    async def test_a_second_initiate_at_the_limit_never_sends_the_identifier(self):
        entered, release = self.hold("/bff/api/authentication/username")
        first = asyncio.create_task(self.initiate())
        await entered.wait()
        second = await self.initiate()
        self.assertEqual((second.status_code, second.json()), (503, {"detail": "UPSTREAM_UNAVAILABLE"}))
        release.set()
        self.assertEqual((await first).status_code, 200)
        self.assertEqual(len(self.bank.paths("/bff/api/authentication/username")), 1)
        self.assertEqual(len(self.bank.paths("/authorize")), 1)

    async def test_a_login_the_bank_is_answering_keeps_its_room(self):
        process_id = (await self.initiate()).json()["processId"]
        entered, release = self.hold("/bff/api/authentication/login")
        keypad = asyncio.create_task(self.client.post("/keypad", json={"processId": process_id,
                                                                       "positions": POSITIONS}))
        await entered.wait()
        # The login left the store while the bank answers: another login must not take its room.
        self.assertEqual((await self.initiate()).status_code, 503)
        release.set()
        self.assertEqual((await keypad).json()["status"], "CODE_REQUIRED")
        done = await self.client.post("/complete", json={"processId": process_id, "code": SMS_CODE})
        self.assertEqual(done.status_code, 200, done.text)
        # Finished: the room is free again.
        self.bank = FakeBank()
        self.assertEqual((await self.initiate()).status_code, 200)

    async def test_an_answer_that_trickles_is_cut_at_the_route_budget(self):
        process_id = (await self.initiate()).json()["processId"]
        self.slow["/bff/api/authentication/login"] = 30
        started = asyncio.get_running_loop().time()
        with patch.object(bank, "KEYPAD_SECONDS", 1.5):
            response = await self.client.post("/keypad", json={"processId": process_id, "positions": POSITIONS})
        self.assertEqual((response.status_code, response.json()), (504, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertLess(asyncio.get_running_loop().time() - started, 5)
        # The attempt is over, never sent again.
        again = await self.client.post("/keypad", json={"processId": process_id, "positions": POSITIONS})
        self.assertEqual(again.status_code, 410)

    async def test_a_slow_synthesis_is_cut_at_the_accounts_budget(self):
        process_id = (await self.initiate()).json()["processId"]
        self.bank.scenario = "plain"
        await self.client.post("/keypad", json={"processId": process_id, "positions": POSITIONS})
        session = (await self.client.post("/complete", json={"processId": process_id})).json()["sessionState"]
        self.slow["/bff/api/synthesis/contract/data"] = 30
        started = asyncio.get_running_loop().time()
        with patch.object(bank, "ACCOUNTS_SECONDS", 1.5):
            response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual((response.status_code, response.json()), (504, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertLess(asyncio.get_running_loop().time() - started, 5)

    async def session(self):
        self.bank.scenario = "plain"
        process_id = (await self.initiate()).json()["processId"]
        await self.client.post("/keypad", json={"processId": process_id, "positions": POSITIONS})
        return (await self.client.post("/complete", json={"processId": process_id})).json()["sessionState"]

    async def test_a_transport_error_on_an_optional_read_keeps_the_balances(self):
        for key in ("/bff/api/interstitials/post_authentication_journey_sequence",
                    "/bff/api/synthesis/contract/data#CREDITS", "/bff/api/synthesis/contract/data#ASSURANCES"):
            with self.subTest(key=key):
                self.bank = FakeBank()
                session = await self.session()
                self.errors = {key: httpx.ReadError("connection reset")}
                response = await self.client.post("/accounts", json={"sessionState": session})
                self.assertEqual(response.status_code, 200, response.text)
                body = response.json()
                self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS)
                self.assertIs(body["listingComplete"], True)
                self.assertIsNone(body["actionRequired"])

    async def test_a_failed_placements_read_keeps_the_other_balances_and_closes_none_of_its_accounts(self):
        key = "/bff/api/synthesis/contract/data#PLACEMENTS"
        for errors, slow in (({key: httpx.ReadError("connection reset")}, {}), ({}, {key: 30})):
            with self.subTest(slow=bool(slow)):
                self.bank = FakeBank()
                session = await self.session()
                self.bank.interstitials = fixtures.KYC
                self.errors, self.slow = errors, slow
                # A hung PLACEMENTS stops at its own cap: the interstitials after it still get their time.
                with patch.object(bank, "ACCOUNTS_SECONDS", 4), patch.object(bank, "PLACEMENTS_READ_SECONDS", 1), \
                        patch.object(bank, "OPTIONAL_READ_SECONDS", 1):
                    response = await self.client.post("/accounts", json={"sessionState": session})
                self.assertEqual(response.status_code, 200, response.text)
                body = response.json()
                self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS[:3])
                self.assertEqual(body["completeFamilies"], ["COMPTES", "EPARGNE"])
                self.assertIs(body["listingComplete"], False)
                self.assertEqual(body["actionRequired"], "ACTION_REQUIRED")

    async def test_a_transport_error_on_an_imported_family_fails_the_read(self):
        session = await self.session()
        self.errors = {"/bff/api/synthesis/contract/data#EPARGNE": httpx.ReadError("connection reset")}
        response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))

    async def test_a_slow_optional_read_is_skipped_within_its_own_limit(self):
        session = await self.session()
        self.slow = {"/bff/api/interstitials/post_authentication_journey_sequence": 30,
                     "/bff/api/synthesis/contract/data#CREDITS": 30}
        started = asyncio.get_running_loop().time()
        with patch.object(bank, "OPTIONAL_READ_SECONDS", 1):
            response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(len(response.json()["accounts"]), len(ALL_KINDS))
        self.assertLess(asyncio.get_running_loop().time() - started, 5)

    async def test_a_securipass_poll_that_hangs_ends_at_the_approval_deadline(self):
        self.bank.scenario = "securipass"
        process_id = (await self.initiate()).json()["processId"]
        await self.client.post("/keypad", json={"processId": process_id, "positions": POSITIONS})
        self.slow["/bff/api/af/securipass/validate"] = 60
        started = asyncio.get_running_loop().time()
        with patch.object(bank, "APPROVAL_SECONDS", 1.5), patch.object(bank, "SECURIPASS_FIRST_POLL_SECONDS", 0):
            response = await self.client.post("/complete", json={"processId": process_id})
        self.assertEqual((response.status_code, response.json()), (408, {"detail": "APP_VALIDATION_TIMEOUT"}))
        self.assertLess(asyncio.get_running_loop().time() - started, 5)

    @staticmethod
    def cookies(session):
        return sorted((c["name"], c["value"]) for c in json.loads(session)["cookies"])

    async def test_a_cookie_left_by_a_failed_optional_read_never_reaches_the_session(self):
        session = await self.session()
        self.answers = {"/bff/api/synthesis/contract/data#CREDITS": httpx.Response(
            503, headers=[("set-cookie", "BROKEN=tök; Path=/".encode())])}
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([a["kind"] for a in response.json()["accounts"]], ALL_KINDS)
        returned = response.json()["sessionState"]
        bank.load_session(returned)  # restorable
        self.assertEqual(self.cookies(returned), self.cookies(session))
        self.assertNotIn("tök", "\n".join(logs.output))

    async def test_an_optional_read_that_times_out_leaves_the_session_as_it_was(self):
        session = await self.session()
        self.slow = {"/bff/api/interstitials/post_authentication_journey_sequence": 30}
        with patch.object(bank, "OPTIONAL_READ_SECONDS", 1):
            response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(self.cookies(response.json()["sessionState"]), self.cookies(session))

    async def test_a_successful_optional_read_keeps_its_cookies(self):
        session = await self.session()
        body = json.dumps(fixtures.NO_INTERSTITIAL).encode()
        self.answers = {"/bff/api/interstitials/post_authentication_journey_sequence": httpx.Response(
            200, headers=[("set-cookie", f"SESSION_ID=renewed-0001; Domain={fixtures.EC}; Path=/")], content=body)}
        response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertIn(("SESSION_ID", "renewed-0001"), self.cookies(response.json()["sessionState"]))

    async def test_an_unsendable_cookie_from_a_successful_optional_read_is_dropped(self):
        session = await self.session()
        body = json.dumps(fixtures.NO_INTERSTITIAL).encode()
        self.answers = {"/bff/api/interstitials/post_authentication_journey_sequence": httpx.Response(
            200, headers=[("set-cookie", "BROKEN=tök; Path=/".encode())], content=body)}
        response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(len(response.json()["accounts"]), len(ALL_KINDS))
        returned = response.json()["sessionState"]
        bank.load_session(returned)
        self.assertNotIn("BROKEN", [name for name, _ in self.cookies(returned)])

    async def test_a_cookie_rotated_by_a_failed_optional_read_is_used_afterwards(self):
        # The bank may rotate a token even on an error answer: sending the old one again would be stale.
        session = await self.session()
        self.assertIn(("XSRF-TOKEN", "ec-xsrf-0002"), self.cookies(session))
        self.answers = {"/bff/api/interstitials/post_authentication_journey_sequence": httpx.Response(
            503, headers=[("set-cookie", "XSRF-TOKEN=ec-xsrf-0001; Path=/")])}
        response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        # The interstitials come after the balances: the reads after them are the families only listed.
        credits = [c for c in self.bank.paths("/bff/api/synthesis/contract/data")
                   if c[3]["code_grande_famille"] == ["CREDITS"]][-1]
        self.assertEqual(credits[4]["x-xsrf-token"], "ec-xsrf-0001")
        returned = response.json()["sessionState"]
        self.assertIn(("XSRF-TOKEN", "ec-xsrf-0001"), self.cookies(returned))
        self.assertNotIn(("XSRF-TOKEN", "ec-xsrf-0002"), self.cookies(returned))
        # Handed to the next sync, the session sends the new token from its first read.
        self.answers = {}
        calls = len(self.bank.calls)
        again = await self.client.post("/accounts", json={"sessionState": returned})
        self.assertEqual(again.status_code, 200, again.text)
        self.assertEqual(self.bank.calls[calls][2], "/bff/api/security/user")
        self.assertEqual({c[4]["x-xsrf-token"] for c in self.bank.calls[calls:] if c[1] == fixtures.EC},
                         {"ec-xsrf-0001"})

    async def test_the_session_one_sync_returns_opens_the_next(self):
        session = await self.session()
        first = await self.client.post("/accounts", json={"sessionState": session})
        second = await self.client.post("/accounts", json={"sessionState": first.json()["sessionState"]})
        self.assertEqual(second.status_code, 200, second.text)
        self.assertEqual(second.json()["accounts"], first.json()["accounts"])
        self.assertEqual(self.cookies(second.json()["sessionState"]), self.cookies(first.json()["sessionState"]))

    async def test_an_unsendable_cookie_set_after_a_deleted_one_is_still_dropped(self):
        # The deleted cookie is freed at once; the next one created can take its address (its id()).
        session = await self.session()
        self.assertIn("SESSION_REFRESH", [name for name, _ in self.cookies(session)])
        self.answers = {"/bff/api/synthesis/contract/data#CREDITS": httpx.Response(503, headers=[
            ("set-cookie", "SESSION_REFRESH=; Path=/; Max-Age=0"), ("set-cookie", "BROKEN=tök; Path=/".encode())])}
        response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(len(response.json()["accounts"]), len(ALL_KINDS))
        names = [name for name, _ in self.cookies(response.json()["sessionState"])]
        self.assertNotIn("BROKEN", names)
        self.assertNotIn("SESSION_REFRESH", names)

    async def test_a_slow_interstitials_read_never_costs_the_balances(self):
        session = await self.session()
        # Balance reads of 1 s each leave about 4 s of slack in a 6 s budget. Read first, the hanging interstitials
        # took up to 5 s (budget minus one) and left the balance reads under a second: 504.
        self.slow = {"/bff/api/synthesis/contract/data#COMPTES": 1, "/bff/api/synthesis/contract/data#EPARGNE": 1,
                     "/bff/api/interstitials/post_authentication_journey_sequence": 60}
        with patch.object(bank, "ACCOUNTS_SECONDS", 6):
            response = await self.client.post("/accounts", json={"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([a["kind"] for a in response.json()["accounts"]], ALL_KINDS)
        self.assertIsNone(response.json()["actionRequired"])


if __name__ == "__main__":
    unittest.main()
