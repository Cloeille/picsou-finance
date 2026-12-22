"""The sidecar's flows end to end, against a fake CIC customer site.

`euro_information.client.new_client` is patched to an `httpx.MockTransport` that plays the site:
login form, mobile confirmation or SMS code, remembered-device cookie,
"Gestion des pouvoirs" notice and the accounts page. Nothing reaches the bank.
"""

import json
import os
import re
import time
import unittest
from decimal import Decimal
from unittest.mock import AsyncMock, patch
from urllib.parse import parse_qs

import httpx
from euro_information import client as euro_client
from euro_information import forms
from fastapi.testclient import TestClient

import main
from accounts_parser import _PageParser
from fixtures import (
    ACCOUNTS_PAGE,
    AUTHORITY_MANAGEMENT_PAGE,
    LOGIN_PAGE,
    LOGIN_PAGE_WRONG_PASSWORD,
    MOBILE_CONFIRMATION_PAGE,
    SMS_CONFIRMATION_PAGE,
    accounts_table,
    transaction_state,
)

KEY = "cic-sidecar-test-key"
HEADERS = {"X-Picsou-Sidecar-Key": KEY}
MFA_PATH = "/fr/banque/validation.aspx"
HOME_PATH = "/fr/banque/pageaccueil.html"
AUTHORITY_PATH = "/fr/banque/migr_gestion_pouvoirs.html"
DEVICE_COOKIE = "%5Fwirt%5Fsosd%5FSOSD%5FOTPAUTH%5Fsaguid"
TRANSACTION_ID = "0123456789abcdef0123456789abcdef0123456789abcdef0"


LOCKED = "Votre accès est bloqué suite à de trop nombreuses tentatives."


def banner(kind: str, text: str) -> str:
    return f'<div class="blocmsg {kind}"><p>{text}</p></div>'


def login_page_with(content: str) -> str:
    return LOGIN_PAGE.replace("<body>", f"<body>{content}")


class FakeBank:
    def __init__(self, *, second_factor="mobile", states=("PENDING", "VALIDATED"), authority_notice=False):
        self.second_factor = second_factor
        self.states = list(states)
        self.authority_notice = authority_notice
        self.requests: list[tuple[str, str]] = []
        self.final_fields: dict[str, list[str]] = {}
        self.cancelled = False
        self.accounts_page = ACCOUNTS_PAGE
        self.hosts: set[str] = set()
        # How the site answers a refused login, in place of its wrong-password page.
        self.refused_login: httpx.Response | None = None
        # A notice the login page always shows.
        self.login_notice = ""

    def redirect(self, location: str, *cookies: str) -> httpx.Response:
        headers = [("location", location)] + [("set-cookie", cookie) for cookie in cookies]
        return httpx.Response(302, headers=headers)

    def logged_in(self) -> httpx.Response:
        if self.authority_notice:
            return self.redirect(AUTHORITY_PATH, "IdSes=live; Path=/")
        return self.redirect(HOME_PATH, "IdSes=live; Path=/")

    def __call__(self, request: httpx.Request) -> httpx.Response:
        path = request.url.path
        self.requests.append((request.method, path))
        self.hosts.add(request.url.host)
        cookies = request.headers.get("cookie", "")
        logged = "IdSes=live" in cookies

        if path == main.LOGIN_PATH and request.method == "GET":
            if request.url.params.get("e") == "locked":
                return httpx.Response(200, text=login_page_with(banner("err", LOCKED)))
            return httpx.Response(200, text=login_page_with(self.login_notice))
        if path == main.LOGIN_PATH:
            fields = parse_qs(request.content.decode(), keep_blank_values=True)
            if fields.get("_cm_pwd") != ["secret"]:
                if self.refused_login is not None:
                    return self.refused_login
                return httpx.Response(200, text=LOGIN_PAGE_WRONG_PASSWORD)
            # The device is remembered by the trust cookie and the device id together.
            trusted = "auth_client_state=trusted-device" in cookies and f"{DEVICE_COOKIE}=device-1" in cookies
            if self.second_factor and not trusted:
                return self.redirect(MFA_PATH, "IdSes=pending; Path=/")
            return self.logged_in()
        if path == MFA_PATH and request.method == "GET":
            page = {"mobile": MOBILE_CONFIRMATION_PAGE, "sms": SMS_CONFIRMATION_PAGE}[self.second_factor]
            return httpx.Response(200, text=page)
        if path == main.DEFAULT_STATE_PATH:
            state = self.states.pop(0)
            if state == "UNREACHABLE":
                raise httpx.ConnectError("polling endpoint unreachable", request=request)
            if isinstance(state, int):
                return httpx.Response(state, text="Polling failed")
            if state == "MALFORMED":
                return httpx.Response(200, text="Unknown polling response")
            return httpx.Response(200, text=transaction_state(state))
        if path == main.DEFAULT_CANCEL_PATH:
            self.cancelled = True
            return httpx.Response(200, text="")
        if path == MFA_PATH:
            self.final_fields = parse_qs(request.content.decode(), keep_blank_values=True)
            if self.second_factor == "sms" and (
                self.final_fields.get("otp_password") != ["123456"]
                or "_FID_CheckOrDeliverBackup" not in self.final_fields
            ):
                return httpx.Response(200, text=SMS_CONFIRMATION_PAGE)
            if self.second_factor == "mobile" and "_FID_DoValidate" not in self.final_fields:
                # Approved on the phone but not submitted with the button: still parked.
                return httpx.Response(200, text=MOBILE_CONFIRMATION_PAGE)
            target = AUTHORITY_PATH if self.authority_notice else HOME_PATH
            return self.redirect(
                target,
                "IdSes=live; Path=/",
                "auth_client_state=trusted-device; Path=/; Max-Age=7776000",
                f"{DEVICE_COOKIE}=device-1; Path=/",
            )
        if not logged:
            return self.redirect(main.LOGIN_PATH)
        if path == AUTHORITY_PATH and request.method == "GET":
            return httpx.Response(200, text=AUTHORITY_MANAGEMENT_PAGE)
        if path == AUTHORITY_PATH:
            assert "_FID_DoStopPaciAndRemind" in parse_qs(request.content.decode())
            self.authority_notice = False
            return self.redirect(HOME_PATH)
        if path in (HOME_PATH, main.ACCOUNTS_PATH):
            return httpx.Response(200, text=self.accounts_page)
        return httpx.Response(404)


class FlowTest(unittest.TestCase):
    def setUp(self):
        for patcher in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(euro_client, "APP_VALIDATION_POLL_SECONDS", 0),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)
        self.bank = FakeBank()
        patcher = patch.object(euro_client, "new_client", self.client_factory)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.client = TestClient(main.app)
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)

    def client_factory(self, site):
        return httpx.AsyncClient(base_url=site.base_url, transport=httpx.MockTransport(self.bank), follow_redirects=False)

    def initiate(self, password="secret", session=None, login="12345678"):
        body = {"login": login, "password": password}
        if session is not None:
            body["sessionState"] = session
        return self.client.post("/initiate", json=body, headers=HEADERS)

    def confirm(self) -> str:
        started = self.initiate()
        self.assertEqual(started.status_code, 200, started.text)
        self.assertEqual(started.json()["mfaType"], "APP_PUSH")
        done = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)
        self.assertEqual(done.status_code, 200, done.text)
        return done.json()["sessionState"]

    def test_a_credit_mutuel_login_runs_on_its_own_site_from_login_to_accounts(self):
        started = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "bank": "CREDIT_MUTUEL"}, headers=HEADERS)
        self.assertEqual(started.status_code, 200, started.text)
        done = self.client.post(
            "/complete", json={"processId": started.json()["processId"], "bank": "CREDIT_MUTUEL"}, headers=HEADERS)
        self.assertEqual(done.status_code, 200, done.text)
        listing = self.client.post(
            "/accounts/listing", json={"sessionState": done.json()["sessionState"], "bank": "CREDIT_MUTUEL"},
            headers=HEADERS)

        self.assertEqual(listing.status_code, 200, listing.text)
        self.assertEqual(len(listing.json()["accounts"]), 4)
        self.assertEqual(self.bank.hosts, {"www.creditmutuel.fr"})

    def test_a_confirmation_started_at_one_site_cannot_be_completed_at_the_other(self):
        started = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "bank": "CREDIT_MUTUEL"}, headers=HEADERS)
        process = started.json()["processId"]

        elsewhere = self.client.post("/complete", json={"processId": process}, headers=HEADERS)
        own = self.client.post("/complete", json={"processId": process, "bank": "CREDIT_MUTUEL"}, headers=HEADERS)

        self.assertNotEqual(elsewhere.status_code, 200, elsewhere.text)
        self.assertEqual(own.status_code, 200, own.text)
        self.assertEqual(self.bank.hosts, {"www.creditmutuel.fr"})

    def test_a_cic_body_without_bank_stays_on_cic(self):
        self.confirm()
        self.assertEqual(self.bank.hosts, {"www.cic.fr"})

    def test_an_unknown_bank_is_refused_before_any_request(self):
        response = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "bank": "ARKEA"}, headers=HEADERS)
        self.assertEqual(response.status_code, 400, response.text)
        self.assertEqual(self.bank.hosts, set())

    def test_mobile_confirmation_polls_the_documented_path_then_reads_the_accounts(self):
        session = self.confirm()

        # The page script named no URL: the platform's documented one is used.
        self.assertIn(("POST", main.DEFAULT_STATE_PATH), self.bank.requests)
        self.assertEqual(self.bank.final_fields["$CPT"], ["opaque-page-state"])
        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(
            [(a["externalId"], a["type"], Decimal(a["balanceEur"])) for a in response.json()],
            [
                ("cic_1000000012345601", "CHECKING", Decimal("1234.56")),
                ("cic_1000000012345602", "LIVRET_A", Decimal("5000.00")),
                ("cic_1000000012345603", "LDDS", Decimal("800.00")),
                ("cic_1000000012345604", "PEL", Decimal("3100.50")),
            ],
        )

    def test_the_remembered_device_spares_the_confirmation_next_time(self):
        session = self.confirm()
        self.bank.requests.clear()

        response = self.initiate(session=session)

        self.assertFalse(response.json()["mfaRequired"])
        self.assertNotIn(("GET", MFA_PATH), self.bank.requests)

    def test_an_sms_code_is_posted_with_the_check_button(self):
        self.bank.second_factor = "sms"
        started = self.initiate()
        self.assertEqual(started.json()["mfaType"], "SMS")

        wrong = self.client.post("/complete", json={"processId": started.json()["processId"], "code": "000000"}, headers=HEADERS)
        right = self.client.post("/complete", json={"processId": started.json()["processId"], "code": "123456"}, headers=HEADERS)

        self.assertEqual(wrong.json(), {"detail": "INVALID_OTP"})
        self.assertEqual(right.status_code, 200, right.text)
        self.assertEqual(self.bank.final_fields["_FID_CheckOrDeliverBackup"], ["Valider"])

    def test_a_wrong_code_the_full_pool_cannot_keep_is_disposed_of(self):
        self.bank.second_factor = "sms"
        process = self.initiate().json()["processId"]
        dispose = AsyncMock(wraps=euro_client.dispose_pending_state)

        with (
            patch.object(main._pending, "put", AsyncMock(return_value=False)),
            patch.object(main._pending, "_dispose", dispose),
        ):
            wrong = self.client.post("/complete", json={"processId": process, "code": "000000"}, headers=HEADERS)

        self.assertEqual(wrong.status_code, 503)
        dispose.assert_awaited_once()

    def test_a_polling_failure_withdraws_the_confirmation_from_the_phone(self):
        self.bank.states = ["PENDING", "UNREACHABLE"]
        started = self.initiate()

        response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertTrue(self.bank.cancelled)

    def test_terminal_http_polling_failures_withdraw_and_classify_the_confirmation(self):
        for status, expected_status, code in (
            (500, 502, "UPSTREAM_UNAVAILABLE"),
            (503, 502, "UPSTREAM_UNAVAILABLE"),
            (429, 502, "UPSTREAM_UNAVAILABLE"),
            (403, 410, "AUTH_ATTEMPT_EXPIRED"),
            (302, 410, "AUTH_ATTEMPT_EXPIRED"),
            (404, 502, "UPSTREAM_FORMAT_CHANGED"),
        ):
            with self.subTest(status=status):
                self.bank.states = [status]
                self.bank.cancelled = False
                process = self.initiate().json()["processId"]

                response = self.client.post("/complete", json={"processId": process}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (expected_status, {"detail": code}))
                self.assertTrue(self.bank.cancelled)
                repeated = self.client.post("/complete", json={"processId": process}, headers=HEADERS)
                self.assertEqual(repeated.status_code, 410)

    def test_unreadable_polling_responses_withdraw_the_confirmation(self):
        for state in ("MALFORMED", "UNKNOWN"):
            with self.subTest(state=state):
                self.bank.states = [state]
                self.bank.cancelled = False
                process = self.initiate().json()["processId"]

                response = self.client.post("/complete", json={"processId": process}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))
                self.assertTrue(self.bank.cancelled)

    def test_an_account_without_its_title_does_not_return_a_partial_snapshot(self):
        session = self.confirm()
        self.bank.accounts_page = ACCOUNTS_PAGE.replace('ei_sdsf_title _c1">LIVRET A', 'other _c1">LIVRET A')
        self.assertNotEqual(self.bank.accounts_page, ACCOUNTS_PAGE)

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_unknown_product_names_and_balances_do_not_reach_logs(self):
        session = self.confirm()
        title = "Assurance 12 500,00 EUR M EXAMPLE"
        row = f'<tr><td><span class="ei_sdsf_title">{title}</span></td></tr>'
        table = accounts_table("Nouveaux contrats", row)
        self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", table + "</body>")

        for path in ("/accounts", "/accounts/listing"):
            with self.subTest(path=path), self.assertLogs(euro_client.log, level="WARNING") as logs:
                response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
            self.assertEqual((response.status_code, response.json()),
                             (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))
            message = " ".join(logs.output)
            self.assertIn("nouveaux contrats", message)
            for private_text in (title, "12 500", "EXAMPLE", "Assurance"):
                self.assertNotIn(private_text, message)

    def test_skipped_categories_are_bounded_in_logs(self):
        session = self.confirm()
        category = "x" * 60 + "synthetic-private-suffix" * 20
        row = '<tr><td><span class="ei_sdsf_title">Nos offres</span></td></tr>'
        table = accounts_table(category, row)
        self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", table + "</body>")

        for path in ("/accounts", "/accounts/listing"):
            with self.subTest(path=path), self.assertLogs(main.log, level="INFO") as logs:
                response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
            self.assertEqual(response.status_code, 200, response.text)
            message = " ".join(logs.output)
            self.assertIn("x" * 60, message)
            self.assertNotIn("synthetic-private-suffix", message)

    def test_unknown_balances_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        for cells in ('<td>EUR 0</td>', '<td>EUR 12</td>', '<td>eur 999</td>',
                      '<td>USD 500</td>', '<td>1 234,56</td><td>3,50 %</td>',
                      '<td>3,50 %</td><td>1 234,56</td>'):
            for category in ("", "Nouveaux comptes"):
                row = ('<tr><td><span class="ei_sdsf_title">LIVRET X</span></td>'
                       + cells + '</tr>')
                table = accounts_table(category, row)
                self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", table + "</body>")
                for path in ("/accounts", "/accounts/listing"):
                    with self.subTest(cells=cells, category=category, path=path):
                        response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
                        self.assertEqual((response.status_code, response.json()),
                                         (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_a_renamed_savings_table_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        prefix, remaining = ACCOUNTS_PAGE.split("ei_comptescontrats", 1)
        self.bank.accounts_page = prefix + "ei_comptescontrats" + remaining.replace(
            "ei_comptescontrats", "ei_savingscontracts", 1)

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_a_truncated_savings_table_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        ending = '+5&nbsp;000,00 EUR</span>'
        self.bank.accounts_page = ACCOUNTS_PAGE[:ACCOUNTS_PAGE.index(ending) + len(ending)]

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_an_early_truncated_savings_table_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        savings_start = ACCOUNTS_PAGE.index("Livrets et comptes d&#39;épargne")
        for ending in (
            'Livrets et comptes d&#39;épargne</span></caption>',
            'class="_c1 ei_sdsf_ti',
        ):
            with self.subTest(ending=ending):
                self.bank.accounts_page = ACCOUNTS_PAGE[:ACCOUNTS_PAGE.index(ending, savings_start) + len(ending)]

                response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_an_entity_encoded_skip_link_is_found(self):
        page = '<a href="/skip.html">Passer cette &eacute;tape</a>'

        self.assertEqual(euro_client.link_with(page, "passer cette étape"), "/skip.html")

    def test_a_cut_before_or_during_the_next_table_opening_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        table_start = ACCOUNTS_PAGE.index('<table ', ACCOUNTS_PAGE.index('</table>'))
        opening_end = ACCOUNTS_PAGE.index('>', table_start) + 1
        for cut in range(table_start, opening_end + 1):
            with self.subTest(cut=cut):
                self.bank.accounts_page = ACCOUNTS_PAGE[:cut]

                response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_a_cut_after_the_last_table_cannot_certify_a_snapshot(self):
        session = self.confirm()
        self.bank.accounts_page = ACCOUNTS_PAGE[:ACCOUNTS_PAGE.index('</form>')]

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_a_complete_page_with_only_checking_accounts_certifies_the_snapshot(self):
        session = self.confirm()
        table_start = ACCOUNTS_PAGE.index('<table ', ACCOUNTS_PAGE.index('</table>'))
        self.bank.accounts_page = ACCOUNTS_PAGE[:table_start] + ACCOUNTS_PAGE[ACCOUNTS_PAGE.index('</form>'):]

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([account["type"] for account in response.json()], ["CHECKING"])
        self.assertTrue(response.json()[0]["snapshotComplete"])

    def test_a_savings_table_without_its_caption_does_not_return_a_partial_snapshot(self):
        session = self.confirm()
        self.bank.accounts_page = ACCOUNTS_PAGE.replace(
            '<caption class="invisible"><span class="invisible">Liste des comptes li&#233;s &#224; la cat&#233;gorie : '
            'Livrets et comptes d&#39;épargne</span></caption>',
            '',
        )
        self.assertNotEqual(self.bank.accounts_page, ACCOUNTS_PAGE)

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_a_typographic_apostrophe_returns_a_complete_snapshot(self):
        session = self.confirm()
        self.bank.accounts_page = ACCOUNTS_PAGE.replace("d&#39;épargne", "d’épargne")

        response = self.client.post("/accounts", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([account["type"] for account in response.json()], ["CHECKING", "LIVRET_A", "LDDS", "PEL"])
        self.assertTrue(all(account["snapshotComplete"] for account in response.json()))

        listing = self.client.post("/accounts/listing", json={"sessionState": session}, headers=HEADERS)
        self.assertEqual(listing.status_code, 200, listing.text)
        self.assertEqual([account["type"] for account in listing.json()["accounts"]],
                         ["CHECKING", "LIVRET_A", "LDDS", "PEL"])
        self.assertEqual(listing.json()["categoriesRead"], ["CHECKING", "SAVINGS"])

    def test_incidental_page_content_and_title_only_contracts_preserve_certified_accounts(self):
        session = self.confirm()
        fragments = (
            '<table class="layout"><tr><td>Depuis 2026 ils proposent. '
            'SOS 24h/24. Top 10</td></tr></table>',
            '<table class="layout"><tr><td>TOP 10 des offres</td></tr></table>',
            '<table class="layout"><tr><td>ALL 3 offres</td></tr></table>',
            '<table class="layout"><tr><td>SOS 112</td></tr></table>',
            accounts_table("Offres TOP 3", '<tr><td><a href="/offres">'
                           '<span class="ei_sdsf_title">Nos offres</span>'
                           '<span>Formule ALL 4 YOU</span></a></td></tr>'),
            "<p>Total : 10 135,06 EUR</p>",
            '<div class="doux">Mentions légales</div>',
            "<p>Jusqu'à 80 € offerts</p>",
            '<table class="ei_comptescontrats"><tr><td>'
            '<span class="ei_sdsf_title">Vos contrats et nos offres</span></td>'
            '<td class="ei_sdsf_solde"></td></tr></table>',
            '<table class="ei_comptescontrats"><tr><td>'
            '<span class="ei_sdsf_title">Contrat 2024 USD</span></td></tr></table>',
        )
        self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", "".join(fragments) + "</body>")

        for path in ("/accounts", "/accounts/listing"):
            with self.subTest(path=path):
                response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)

                self.assertEqual(response.status_code, 200, response.text)
                payload = response.json()
                accounts = payload if path == "/accounts" else payload["accounts"]
                self.assertEqual([account["type"] for account in accounts], ["CHECKING", "LIVRET_A", "LDDS", "PEL"])
                self.assertTrue(all(account["snapshotComplete"] for account in accounts))
                if path == "/accounts/listing":
                    self.assertEqual(payload["categoriesRead"], ["CHECKING", "SAVINGS"])

    def test_fake_script_openings_preserve_both_account_responses(self):
        session = self.confirm()
        self.bank.accounts_page = ACCOUNTS_PAGE.replace(
            "<body>", '<body><!-- <script> --><div title="<style>">Aide</div>',
        ).replace("</body>", "<script>ignored</script><style>ignored</style></body>")

        for path in ("/accounts", "/accounts/listing"):
            with self.subTest(path=path):
                response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
                self.assertEqual(response.status_code, 200, response.text)
                payload = response.json()
                accounts = payload if path == "/accounts" else payload["accounts"]
                self.assertEqual([account["type"] for account in accounts], ["CHECKING", "LIVRET_A", "LDDS", "PEL"])
                self.assertTrue(all(account["snapshotComplete"] for account in accounts))
                if path == "/accounts/listing":
                    self.assertEqual(payload["categoriesRead"], ["CHECKING", "SAVINGS"])

    def test_whole_number_balances_in_titles_cannot_certify_a_partial_snapshot(self):
        session = self.confirm()
        for title in ('<span class="ei_sdsf_title">LIVRET X 1234 EUR',
                      '<span class="ei_sdsf_title">LIVRET X <span>1 234 EUR</span></span>'):
            for category in ("", "Nouveaux comptes"):
                table = accounts_table(category, f"<tr><td>{title}</td></tr>")
                self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", table + "</body>")
                for path in ("/accounts", "/accounts/listing"):
                    with self.subTest(title=title, category=category, path=path):
                        response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
                        self.assertEqual((response.status_code, response.json()),
                                         (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_account_endpoints_preprocess_the_accounts_page_once(self):
        session = self.confirm()
        for path in ("/accounts", "/accounts/listing"):
            with self.subTest(path=path), patch.object(
                _PageParser, "visible_html", autospec=True,
                side_effect=_PageParser.visible_html,
            ) as visible_html:
                response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
                self.assertEqual(response.status_code, 200, response.text)
                visible_html.assert_called_once()

    def test_unmarked_balances_in_unknown_tables_cannot_certify_a_snapshot(self):
        session = self.confirm()
        for amount in ("+1 234,56", "1 234,56 euros"):
            table = accounts_table("", '<tr><td><span class="ei_sdsf_title">LIVRET X</span>'
                                   f'</td><td>{amount}</td></tr>')
            self.bank.accounts_page = ACCOUNTS_PAGE.replace("</body>", table + "</body>")
            for path in ("/accounts", "/accounts/listing"):
                with self.subTest(amount=amount, path=path):
                    response = self.client.post(path, json={"sessionState": session}, headers=HEADERS)
                    self.assertEqual((response.status_code, response.json()),
                                     (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_the_listing_reports_only_the_tables_on_the_page(self):
        # The savings table is missing: the backend must not read that as "no livret any more".
        self.bank.accounts_page = re.sub(
            r"<table[^>]*>\s*<caption[^>]*>\s*<span[^>]*>[^<]*cat&#233;gorie : Livrets.*?</table>",
            "", ACCOUNTS_PAGE, flags=re.DOTALL)
        self.assertNotIn("LIVRET A", self.bank.accounts_page)
        session = self.confirm()

        listing = self.client.post("/accounts/listing", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(listing.status_code, 200, listing.text)
        self.assertEqual([account["type"] for account in listing.json()["accounts"]], ["CHECKING"])
        self.assertEqual(listing.json()["categoriesRead"], ["CHECKING"])

    def test_the_listing_reports_an_empty_savings_table_as_read(self):
        session = self.confirm()
        table_start = ACCOUNTS_PAGE.index('<table ', ACCOUNTS_PAGE.index('</table>'))
        self.bank.accounts_page = (
            ACCOUNTS_PAGE[:table_start]
            + accounts_table("Livrets et comptes d&#39;épargne", "")
            + ACCOUNTS_PAGE[ACCOUNTS_PAGE.index('</form>'):]
        )

        listing = self.client.post("/accounts/listing", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(listing.status_code, 200, listing.text)
        self.assertEqual([account["type"] for account in listing.json()["accounts"]], ["CHECKING"])
        self.assertTrue(listing.json()["accounts"][0]["snapshotComplete"])
        self.assertEqual(listing.json()["categoriesRead"], ["CHECKING", "SAVINGS"])

    def test_the_listing_rejects_a_partial_page_before_reporting_categories(self):
        session = self.confirm()
        table_start = ACCOUNTS_PAGE.index('<table ', ACCOUNTS_PAGE.index('</table>'))
        prefix, remaining = ACCOUNTS_PAGE.split("ei_comptescontrats", 1)
        for page in (
            ACCOUNTS_PAGE[:table_start],
            ACCOUNTS_PAGE[:ACCOUNTS_PAGE.index('>LIVRET A</span>')],
            prefix + "ei_comptescontrats" + remaining.replace("ei_comptescontrats", "ei_savingscontracts", 1),
        ):
            with self.subTest(page=page):
                self.bank.accounts_page = page

                listing = self.client.post("/accounts/listing", json={"sessionState": session}, headers=HEADERS)

                self.assertEqual((listing.status_code, listing.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_only_checked_boxes_are_sent(self):
        [form] = forms.parse_forms(
            '<form action="/a">'
            '<input type="checkbox" name="consent" value="unchecked" />'
            '<input type="checkbox" name="remember" checked />'
            '<input type="radio" name="channel" value="sms" checked="checked" />'
            "</form>"
        )

        self.assertEqual(form.fields, {"remember": "on", "channel": "sms"})

    def test_the_authority_management_notice_is_postponed_like_woob_does(self):
        self.bank.second_factor = None
        self.bank.authority_notice = True

        response = self.initiate()

        self.assertEqual(response.status_code, 200, response.text)
        self.assertFalse(response.json()["mfaRequired"])
        self.assertIn(("POST", AUTHORITY_PATH), self.bank.requests)

    def test_an_unattended_re_login_withdraws_the_confirmation_from_the_phone(self):
        response = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "unattended": True}, headers=HEADERS
        )

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "SESSION_EXPIRED"}))
        self.assertTrue(self.bank.cancelled)

    def test_a_wrong_password_is_reported_as_such(self):
        response = self.initiate(password="wrong")

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "INVALID_CREDENTIALS"}))

    def test_each_refused_login_reads_as_what_the_bank_said(self):
        back_to_login = self.bank.redirect
        cases = [
            (
                "locked access banner",
                httpx.Response(200, text=login_page_with(banner("err", LOCKED))),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "standing notice above the wrong-password banner",
                httpx.Response(
                    200,
                    text=login_page_with(
                        banner("alerte", "Attention aux tentatives de fraude.")
                        + banner("err", "Votre identifiant ou mot de passe est incorrect.")
                    ),
                ),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "banner the connector does not know",
                httpx.Response(
                    200,
                    text=login_page_with(banner("alerte", "Pour des raisons de sécurité, contactez votre conseiller.")),
                ),
                (401, "ACTION_REQUIRED"),
            ),
            (
                "a card said blocked below the refusal",
                httpx.Response(
                    200,
                    text=login_page_with(
                        banner("err", "Acceptez les nouvelles conditions.") + banner("alerte", "Votre carte est bloquée.")
                    ),
                ),
                (401, "ACTION_REQUIRED"),
            ),
            (
                "locked access below another notice",
                httpx.Response(
                    200, text=login_page_with(banner("alerte", "Attention aux tentatives de fraude.") + banner("err", LOCKED))
                ),
                (401, "INVALID_CREDENTIALS"),
            ),
            *(
                (
                    f"{locked} below another notice",
                    httpx.Response(
                        200,
                        text=login_page_with(banner("alerte", "Attention aux tentatives de fraude.") + banner("err", locked)),
                    ),
                    (401, "INVALID_CREDENTIALS"),
                )
                for locked in [
                    "Votre compte est bloqué.",
                    "Votre mot de passe est bloqué.",
                    "Par sécurité, nous avons bloqué votre accès.",
                    "Votre carte est bloquée. Votre compte est bloqué suite à des opérations inhabituelles.",
                ]
            ),
            (
                "transfers said blocked below the refusal",
                httpx.Response(
                    200,
                    text=login_page_with(
                        banner("err", "Acceptez les nouvelles conditions.")
                        + banner("alerte", "Les virements depuis votre compte sont bloqués. Nous avons bloqué votre carte.")
                    ),
                ),
                (401, "ACTION_REQUIRED"),
            ),
            (
                "wrong password in a block nested in the banner",
                httpx.Response(
                    200,
                    text=login_page_with(
                        '<div class="page">' + banner("err", "<div><b>Erreur</b> : votre mot de passe est faux.</div>")
                    ),
                ),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "wrong password said outside an error banner",
                httpx.Response(
                    200, text=login_page_with("<p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>")
                ),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "wrong password said after an apostrophe in an unquoted attribute",
                httpx.Response(
                    200,
                    text=login_page_with(
                        "<img alt=l'aide><p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>"
                    ),
                ),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "a card said blocked outside an error banner",
                httpx.Response(200, text=login_page_with("<p>Une carte bloquée ? Faites opposition.</p>")),
                (401, "ACTION_REQUIRED"),
            ),
            ("login form shown again without a reason", httpx.Response(200, text=LOGIN_PAGE), (401, "ACTION_REQUIRED")),
            ("sent back to the login form without a reason", back_to_login(main.LOGIN_PATH), (401, "INVALID_CREDENTIALS")),
            (
                "sent back to the login form of a locked access",
                back_to_login(f"{main.LOGIN_PATH}?e=locked"),
                (401, "INVALID_CREDENTIALS"),
            ),
            (
                "a page that is not the login form",
                httpx.Response(200, text="<html><body><p>Maintenance</p></body></html>"),
                (502, "UPSTREAM_FORMAT_CHANGED"),
            ),
        ]
        for case, answer, expected in cases:
            with self.subTest(case=case):
                self.bank.refused_login = answer

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), expected)

    def test_a_refusal_split_by_a_tag_is_read_whole_even_if_the_login_page_shows_a_piece_of_it(self):
        self.bank.login_notice = "<label>Mot de passe</label>"
        for refusal, expected in [
            ("<p><b>Mot de passe</b> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p>Votre <b>mot de passe</b> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p><code>Mot de passe</code> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p><b>Mot de passe</b> à changer</p>", "ACTION_REQUIRED"),
        ]:
            with self.subTest(refusal=refusal):
                page = login_page_with(self.bank.login_notice + refusal)
                self.bank.refused_login = httpx.Response(200, text=page)

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

    def test_a_split_refusal_the_login_page_carries_hidden_still_counts(self):
        hidden = "<p hidden><b>Mot de passe</b> est faux</p>"
        self.bank.login_notice = hidden
        self.bank.refused_login = httpx.Response(200, text=login_page_with(hidden.replace(" hidden", "")))

        response = self.initiate(password="wrong")

        self.assertEqual((response.status_code, response.json()["detail"]), (401, "INVALID_CREDENTIALS"))

    def test_a_menu_that_only_reads_as_a_refusal_end_to_end_does_not_forget_the_password(self):
        access, locked = "<a>Problème d'accès</a>", "<a>Bloqué à l'étranger ?</a>"
        for known, refused in [
            (access + locked, access + locked),
            (access + locked, access + locked + "<a>Retour</a>"),
            (locked, access + locked),
        ]:
            with self.subTest(known=known, refused=refused):
                self.bank.login_notice = known
                self.bank.refused_login = httpx.Response(200, text=login_page_with(refused))

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, "ACTION_REQUIRED"))

    def test_an_empty_banner_does_not_hide_the_refusal_below_it(self):
        icon = '<div class="blocmsg alerte"><i class="icon"></i></div>'
        for page, expected in [
            (icon + banner("err", "Votre compte est bloqué."), "INVALID_CREDENTIALS"),
            (icon, "ACTION_REQUIRED"),
        ]:
            with self.subTest(expected=expected):
                self.bank.refused_login = httpx.Response(200, text=login_page_with(page))

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

    def test_a_standing_notice_on_the_login_page_is_not_the_refusal(self):
        notice = banner("alerte", "Votre accès sera bloqué après trois essais : restez vigilant.")
        self.bank.login_notice = notice
        cases = [
            (
                "wrong password said outside a banner",
                httpx.Response(
                    200,
                    text=login_page_with(
                        notice + "<p>Votre code d'accès est inconnu ou votre mot de passe est faux.</p>"
                    ),
                ),
                "INVALID_CREDENTIALS",
            ),
            (
                "a refusal the connector does not know",
                httpx.Response(
                    200,
                    text=login_page_with(notice + banner("alerte", "Acceptez les nouvelles conditions sur notre site.")),
                ),
                "ACTION_REQUIRED",
            ),
            ("login form shown again", httpx.Response(200, text=login_page_with(notice)), "ACTION_REQUIRED"),
            ("sent back to the login form", self.bank.redirect(main.LOGIN_PATH), "INVALID_CREDENTIALS"),
        ]
        for case, answer, expected in cases:
            with self.subTest(case=case):
                self.bank.refused_login = answer

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

        # A lock the login page already shows, a remembered device naming the
        # customer, is still why, here on a page without the login form.
        locked = banner("err", LOCKED)
        self.bank.login_notice = locked
        self.bank.refused_login = httpx.Response(200, text=f"<html><body>{locked}</body></html>")
        response = self.initiate(password="wrong")
        self.assertEqual((response.status_code, response.json()["detail"]), (401, "INVALID_CREDENTIALS"))

        # A wrong-password message the login page carries hidden, shown once the
        # login is refused.
        self.bank.login_notice = '<p style="display:none">Votre identifiant ou mot de passe est incorrect.</p>'
        self.bank.refused_login = httpx.Response(
            200, text=login_page_with("<p>Votre identifiant ou mot de passe est incorrect.</p>")
        )
        response = self.initiate(password="wrong")
        self.assertEqual((response.status_code, response.json()["detail"]), (401, "INVALID_CREDENTIALS"))

    def test_the_bank_message_reaches_the_log_with_its_personal_details_masked(self):
        refusals = [
            ("12345678", banner("alerte", "L'accès 87654321 est suspendu. Écrivez à jean.dupont@example.org.")),
            ("12345678", '<p class="ei_msg">Identifiant 87654321 inconnu, écrivez à jean.dupont@example.org.</p>'),
            # The login, typed with stray spaces, and the password echoed in the
            # text; a value holding a ">"; a script that never closes.
            (
                " Jean  Dupont",
                '<p>Identifiant jean dupont inconnu.</p><p>Mot de passe secret-pass refusé.</p>'
                '<input data-r="a>b" value="HIDDEN-VALUE"><script>var m = "HIDDEN-SCRIPT";',
            ),
        ]
        with self.assertLogs(euro_client.log, level="WARNING") as logs:
            for login, content in refusals:
                self.bank.refused_login = httpx.Response(200, text=login_page_with(content))
                self.initiate(password="Secret-Pass", login=login)
            # A password too short to mask without showing where it is.
            self.bank.refused_login = httpx.Response(200, text=login_page_with("<p>Contactez votre conseiller.</p>"))
            self.initiate(password="co")

        text = "\n".join(logs.output)
        self.assertIn("L'accès ######## est suspendu. Écrivez à [e-mail]", text)
        self.assertIn(
            "login refused (ACTION_REQUIRED) without an error banner (the login form came back); new text: "
            "Identifiant ######## inconnu, écrivez à [e-mail]",
            text,
        )
        self.assertIn("new text: Identifiant [login] inconnu. | Mot de passe [password] refusé.", text)
        self.assertIn("new text: [withheld]", text)
        for personal in ("87654321", "12345678", "dupont", "secret-pass", "hidden-value", "hidden-script", "ntactez"):
            self.assertNotIn(personal, text.lower())

    def test_a_typed_value_split_by_markup_withholds_the_message(self):
        refusals = [
            # The login echoed across two segments of the bare form.
            ("jeandupont", "Secret-Pass", '<p>Identifiant jean<b>dupont</b> inconnu.</p>'),
            # The password echoed across inline tags inside the error banner.
            ("12345678", "Secret-Pass", banner("alerte", "Mot de passe sec<b>ret-Pa</b>ss suspendu.")),
        ]
        with self.assertLogs(euro_client.log, level="WARNING") as logs:
            for login, password, content in refusals:
                self.bank.refused_login = httpx.Response(200, text=login_page_with(content))
                self.initiate(password=password, login=login)

        text = "\n".join(logs.output).lower()
        self.assertEqual(text.count("[withheld]"), 2, text)
        for fragment in ("dupont", "ret-pa", "sec ret"):
            self.assertNotIn(fragment, text)

    def test_an_unknown_confirmation_state_is_named_in_the_log(self):
        self.bank.states = ["REFUSED"]
        started = self.initiate()

        with self.assertLogs(euro_client.log, level="WARNING") as logs:
            response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertTrue(self.bank.cancelled)
        self.assertIn("unknown state (state=REFUSED)", "\n".join(logs.output))

    def test_an_unapproved_confirmation_times_out_and_is_withdrawn(self):
        self.bank.states = ["PENDING"] * 1000
        started = self.initiate()

        with patch.object(euro_client, "APP_VALIDATION_TIMEOUT_SECONDS", 0.05):
            response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual(response.json(), {"detail": "APP_VALIDATION_TIMEOUT"})
        self.assertTrue(self.bank.cancelled)

    def test_an_expired_session_reads_as_session_expired(self):
        dead = json.dumps({"cookies": [{"name": "other", "value": "x", "domain": "", "path": "/"}]})

        response = self.client.post("/accounts", json={"sessionState": dead}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "SESSION_EXPIRED"}))


class PageTextTest(unittest.TestCase):
    def test_tags_split_the_text_like_the_rust_tag_pattern(self):
        cases = [
            ('a<p class="x>y">b', ["a", "b"]),
            ("a<img alt=l'aide>b", ["a", "b"]),
            ("""a<i t='"'>b<i u="'">c""", ["a", "b", "c"]),
            ('a<i t=  "x>y" u=z>b', ["a", "b"]),
            ('a<i t="x>b', ["a", "b"]),
            ('a<i t="x>b<i u="y>c', ["a", "c"]),
            ("a<<>b< >c<a<b>d", ["a", "b", "c", "d"]),
            ("a<p>b<i c", ["a", "b<i c"]),
        ]
        for page, segments in cases:
            with self.subTest(page=page):
                self.assertEqual(euro_client._text_segments(page), segments)

    def test_unclosed_elements_are_read_quickly(self):
        n = 50_000
        pages = [
            '<div class="blocmsg err">' * n,
            '<div class="bloctxt err">' * n,
            '<div class="' * n,
            '<div class="' + "blocmsg err bloctxt err " * n + ">",
            "<div " * n,
            "<div " * n + ">",
            "<a>" * n,
            "<form>" * n,
        ]
        reads = [
            euro_client._banners,
            lambda page: euro_client.link_with(page, "plus tard"),
            euro_client.parse_forms,
        ]
        for page in pages:
            for read in reads:
                with self.subTest(page=page[:24]):
                    started = time.perf_counter()
                    self.assertFalse(read(page))
                    self.assertLess(time.perf_counter() - started, 1)

    def test_a_banner_full_of_unclosed_tags_is_read_quickly(self):
        page = '<div class="blocmsg err">' + "<" * 100_000 + "</div>"
        started = time.perf_counter()
        self.assertEqual(len(euro_client._banners(page)), 1)
        self.assertLess(time.perf_counter() - started, 1)

    def test_a_hostile_page_is_read_quickly(self):
        n = 100_000
        pages = [
            "<" + '=""' * n + ">",
            "<" + '=""' * n,
            "<=" + '=""' * n + "<p>x",
            "<" * n + ">",
            "<" * n,
            "<a=" + "\"'=" * n + ">",
            "<a " + "='" * n + '="' * n + ">",
            "<script>" + "<p>" * n,
            "<!--" + "<p>" * n,
            "<p>" + "<script" * n + ">",
        ]
        for page in pages:
            with self.subTest(page=page[:24]):
                started = time.perf_counter()
                euro_client._text_segments(page)
                self.assertLess(time.perf_counter() - started, 1)

    def test_an_echo_cut_by_deduplication_is_withheld(self):
        login_page = '<form name="bloc"><p>Identifiant</p></form>'
        refused = "<p>Mot de passe <b>Secret</b><b>Secret</b> refusé.</p>"
        new = euro_client._new_text(login_page, refused)
        self.assertEqual(new, ["Mot de passe", "Secret", "refusé."])
        self.assertEqual(euro_client._loggable(refused, new, ("12345678", "SecretSecret")), "[withheld]")
        self.assertEqual(euro_client._loggable(refused, new, ("12345678", "Autre-Pass")), "Mot de passe | Secret | refusé.")

    def test_a_long_word_is_masked_quickly(self):
        for text in ("a" * 100_000, "a" * 100_000 + "@", "a@" * 50_000):
            with self.subTest(text=text[:24]):
                started = time.perf_counter()
                euro_client._mask_personal(text, ("12345678", "Secret-Pass"))
                self.assertLess(time.perf_counter() - started, 1)

if __name__ == "__main__":
    unittest.main()
