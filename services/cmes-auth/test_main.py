"""The sidecar's flows end to end, against a fake saver's site.

`euro_information.client.new_client` is patched to an `httpx.MockTransport` that plays the site:
login form, mobile confirmation, remembered-device cookie, detailed situation
and fund pages. Nothing reaches the real site.
"""

import json
import os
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
from fixtures import (
    FUND_SAVINGS,
    LOGIN_PAGE,
    LOGIN_PAGE_WRONG_PASSWORD,
    MOBILE_CONFIRMATION_PAGE,
    DASHBOARD_PAGE,
    SITUATION_PAGE,
    SKIP_LATER_PAGE,
    SMS_CONFIRMATION_PAGE,
    SMS_WRONG_CODE_PAGE,
    dashboard_page,
    fund_summary_page,
    plan_table,
    situation_page,
    transaction_state,
)

KEY = "cmes-sidecar-test-key"
HEADERS = {"X-Picsou-Sidecar-Key": KEY}
SPACE = "/fr/epargnants/espace-client"
MFA_PATH = f"{SPACE}/premiers-pas/authentification-forte-es/index.html"
HOME_PATH = f"{SPACE}/tableau-de-bord/index.html"
TRANSACTION_ID = "0123456789abcdef0123456789abcdef0123456789abcdef0"


LOCKED = "Votre accès est bloqué suite à de trop nombreuses tentatives."


def banner(kind: str, text: str) -> str:
    return f'<div class="blocmsg {kind}"><p>{text}</p></div>'


def login_page_with(content: str) -> str:
    return LOGIN_PAGE.replace("<body>", f"<body>{content}")


class FakeSite:
    """Just enough of the saver's site to drive every branch of the sidecar."""

    def __init__(
        self,
        *,
        second_factor="mobile",
        states=("PENDING", "VALIDATED"),
        saver_space=main.SAVER_SPACE,
        situation_path=main.SITUATION_PATH,
        dashboard_path=main.DASHBOARD_PATH,
    ):
        self.second_factor = second_factor
        self.saver_space = saver_space
        self.situation_path = situation_path
        self.dashboard_path = dashboard_path
        self.hosts: set[str] = set()
        self.fund_origin: str | None = None
        self.states = list(states)
        self.requests: list[tuple[str, str]] = []
        self.login_fields: dict[str, list[str]] = {}
        self.final_fields: dict[str, list[str]] = {}
        self.fund_fields: dict[str, list[str]] = {}
        self.cancelled = False
        self.situation = SITUATION_PAGE
        self.dashboard = DASHBOARD_PAGE
        self.expire_before_savings = False
        self.legacy_space = False
        self.refused_login: httpx.Response | None = None
        self.login_notice = ""

    def redirect(self, location: str, *cookies: str) -> httpx.Response:
        headers = [("location", location)] + [("set-cookie", cookie) for cookie in cookies]
        return httpx.Response(302, headers=headers)

    def __call__(self, request: httpx.Request) -> httpx.Response:
        path = request.url.path
        self.requests.append((request.method, path))
        self.hosts.add(request.url.host)
        cookies = request.headers.get("cookie", "")
        logged = "IdSes=" in cookies

        if path == main.LOGIN_PATH and request.method == "GET":
            if request.url.params.get("e") == "locked":
                return httpx.Response(200, text=login_page_with(banner("err", LOCKED)))
            return httpx.Response(200, text=login_page_with(self.login_notice))
        if path == main.LOGIN_PATH:
            self.login_fields = parse_qs(request.content.decode(), keep_blank_values=True)
            if self.login_fields.get("_cm_pwd") != ["secret"]:
                if self.refused_login is not None:
                    return self.refused_login
                return httpx.Response(200, text=LOGIN_PAGE_WRONG_PASSWORD)
            trusted = "auth_client_state=trusted-device" in cookies
            if self.second_factor and not trusted:
                return self.redirect(MFA_PATH, "IdSes=pending; Path=/")
            return self.redirect(HOME_PATH, "IdSes=live; Path=/")
        if path == MFA_PATH and request.method == "GET":
            page = {"mobile": MOBILE_CONFIRMATION_PAGE, "sms": SMS_CONFIRMATION_PAGE, "skip": SKIP_LATER_PAGE}
            return httpx.Response(200, text=page[self.second_factor])
        if path.endswith("SOSD_OTP_GetTransactionState.htm"):
            assert parse_qs(request.content.decode()) == {"transactionId": [TRANSACTION_ID]}
            state = self.states.pop(0)
            if state == "UNREACHABLE":
                raise httpx.ConnectError("polling endpoint unreachable", request=request)
            if isinstance(state, int):
                return httpx.Response(state, text="")
            return httpx.Response(200, text=transaction_state(state))
        if path.endswith("SOSD_OTP_CancelTransaction.htm"):
            self.cancelled = True
            return httpx.Response(200, text="")
        if path == MFA_PATH:
            self.final_fields = parse_qs(request.content.decode(), keep_blank_values=True)
            if self.second_factor == "sms" and (
                self.final_fields.get("otp_password") != ["123456"]
                or "_FID_CheckOrDeliverBackup" not in self.final_fields
            ):
                return httpx.Response(200, text=SMS_WRONG_CODE_PAGE)
            if self.second_factor == "mobile" and "_FID_DoValidate" not in self.final_fields:
                # Approved on the phone but not submitted with the button: still parked.
                return httpx.Response(200, text=MOBILE_CONFIRMATION_PAGE)
            return self.redirect(
                HOME_PATH,
                "IdSes=live; Path=/",
                "auth_client_state=trusted-device; Path=/; Max-Age=7776000",
            )
        if path.endswith("Bypass.html"):
            return self.redirect(HOME_PATH, "IdSes=live; Path=/")
        if not logged:
            return self.redirect(main.LOGIN_PATH)
        if self.legacy_space and path.startswith(self.saver_space):
            return self.redirect(main.LEGACY_DASHBOARD_PATH)
        if self.legacy_space and path == main.LEGACY_DASHBOARD_PATH:
            return httpx.Response(200, text='<a class="ei_tpl_ident_logout">Déconnexion</a>')
        space, situation_path, form_action = self.saver_space, self.situation_path, self.situation_path
        if self.legacy_space:
            # A relative action only reaches the fund when resolved against the page served.
            space, situation_path, form_action = main.LEGACY_SAVER_SPACE, main.LEGACY_SITUATION_PATH, "index.html"
        if path == HOME_PATH:
            return self.redirect(self.dashboard_path)
        if path == self.dashboard_path:
            if isinstance(self.dashboard, int):
                return httpx.Response(self.dashboard, text="")
            return httpx.Response(200, text=self.dashboard)
        if path == situation_path and request.method == "GET":
            # The fixtures carry the new saver space in their links and form actions.
            page = self.situation.replace(main.SITUATION_PATH, form_action).replace(main.SAVER_SPACE, space)
            return httpx.Response(200, text=page)
        if path == situation_path:
            fields = parse_qs(request.content.decode(), keep_blank_values=True)
            self.fund_fields = fields
            self.fund_origin = request.headers.get("origin")
            assert fields["$CPT"] == ["opaque-page-state"], "page state must be replayed"
            index = next(
                int(name.rsplit(":", 1)[1]) for name in fields if name.startswith("_FID_GoFundSummary")
            )
            return self.redirect(f"{space}/supports/synthese-du-support.html?k_fundIndex={index}")
        if path.endswith("synthese-du-support.html"):
            index = int(request.url.params["k_fundIndex"])
            if request.url.params.get("_fid") == "GoMyAsset":
                return self.redirect(f"{space}/supports/epargne-sur-le-support.html?k_fundIndex={index}")
            return httpx.Response(200, text=fund_summary_page(index, code=f"16{index}").replace(main.SAVER_SPACE, space))
        if path.endswith("epargne-sur-le-support.html"):
            if self.expire_before_savings:
                return self.redirect(main.LOGIN_PATH)
            return httpx.Response(200, text=FUND_SAVINGS[int(request.url.params["k_fundIndex"])])
        return httpx.Response(404)


class SiteTestCase(unittest.TestCase):
    """The sidecar app against a `FakeSite`, with the login steps every flow starts with."""

    def setUp(self):
        for patcher in (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(euro_client, "APP_VALIDATION_POLL_SECONDS", 0),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)
        self.site = FakeSite()
        patcher = patch.object(euro_client, "new_client", self.client_factory)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.client = TestClient(main.app)
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)

    def client_factory(self, site):
        return httpx.AsyncClient(
            base_url=site.base_url,
            transport=httpx.MockTransport(self.site),
            follow_redirects=False,
        )

    def initiate(self, password="secret", session=None, login="12345678"):
        body = {"login": login, "password": password}
        if session is not None:
            body["sessionState"] = session
        return self.client.post("/initiate", json=body, headers=HEADERS)

    def confirm(self) -> str:
        started = self.initiate()
        self.assertEqual(started.status_code, 200, started.text)
        self.assertEqual(started.json()["mfaType"], "APP_PUSH")
        completed = self.client.post(
            "/complete", json={"processId": started.json()["processId"], "code": None}, headers=HEADERS
        )
        self.assertEqual(completed.status_code, 200, completed.text)
        return completed.json()["sessionState"]


class FlowTest(SiteTestCase):
    def test_mobile_confirmation_then_positions(self):
        session = self.confirm()

        self.assertEqual(self.site.login_fields["_cm_user"], ["12345678"])
        self.assertEqual(self.site.login_fields["flag"], ["password"])
        self.assertEqual(self.site.final_fields["$CPT"], ["opaque-page-state"])
        names = {cookie["name"] for cookie in json.loads(session)["cookies"]}
        self.assertIn("auth_client_state", names)

        response = self.client.post("/positions", json={"sessionState": session}, headers=HEADERS)
        self.assertEqual(response.status_code, 200, response.text)
        [plan] = response.json()
        self.assertEqual(plan["externalId"], main.plan_external_id("Plan d'épargne groupe"))
        self.assertEqual(plan["employer"], "ACME INDUSTRIES")
        self.assertEqual(Decimal(plan["balanceEur"]), Decimal("1500.50"))
        self.assertEqual(
            [(p["fundCode"], p["label"], Decimal(p["quantity"]), Decimal(p["pnlEur"])) for p in plan["positions"]],
            [
                ("160", "FONDS EQUILIBRE SOLIDAIRE", Decimal("50.0000"), Decimal("90.91")),
                ("161", "FONDS ACTIONS MONDE", Decimal("25.0250"), Decimal("-12.83")),
            ],
        )

    def test_the_remembered_device_spares_the_confirmation_on_the_next_login(self):
        session = self.confirm()
        self.site.requests.clear()

        response = self.initiate(session=session)

        self.assertEqual(response.status_code, 200, response.text)
        self.assertFalse(response.json()["mfaRequired"])
        self.assertIsNotNone(response.json()["sessionState"])
        self.assertNotIn(("GET", MFA_PATH), self.site.requests)

    def test_an_unattended_re_login_withdraws_the_confirmation_from_the_phone(self):
        response = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "unattended": True}, headers=HEADERS
        )

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "SESSION_EXPIRED"}))
        self.assertTrue(self.site.cancelled)

    def test_a_previous_session_only_lends_its_remembered_device_cookie(self):
        stale = json.dumps({"cookies": [{"name": "IdSes", "value": "dead", "domain": "", "path": "/"}]})

        response = self.initiate(session=stale)

        self.assertTrue(response.json()["mfaRequired"])

    def test_a_wrong_password_is_reported_as_such(self):
        response = self.initiate(password="wrong")

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "INVALID_CREDENTIALS"}))

    def test_each_refused_login_reads_as_what_the_bank_said(self):
        back_to_login = self.site.redirect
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
                    "Suite à des opérations inhabituelles, votre accès Internet est bloqué.",
                ]
            ),
            (
                "savings said blocked below the refusal",
                httpx.Response(
                    200,
                    text=login_page_with(
                        banner("err", "Acceptez les nouvelles conditions.")
                        + banner("alerte", "Vos avoirs sont bloqués pendant cinq ans.")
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
                self.site.refused_login = answer

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), expected)

    def test_a_refusal_split_by_a_tag_is_read_whole_even_if_the_login_page_shows_a_piece_of_it(self):
        self.site.login_notice = "<label>Mot de passe</label>"
        for refusal, expected in [
            ("<p><b>Mot de passe</b> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p>Votre <b>mot de passe</b> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p><code>Mot de passe</code> est faux</p>", "INVALID_CREDENTIALS"),
            ("<p><b>Mot de passe</b> à changer</p>", "ACTION_REQUIRED"),
        ]:
            with self.subTest(refusal=refusal):
                page = login_page_with(self.site.login_notice + refusal)
                self.site.refused_login = httpx.Response(200, text=page)

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

    def test_a_split_refusal_the_login_page_carries_hidden_still_counts(self):
        hidden = "<p hidden><b>Mot de passe</b> est faux</p>"
        self.site.login_notice = hidden
        self.site.refused_login = httpx.Response(200, text=login_page_with(hidden.replace(" hidden", "")))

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
                self.site.login_notice = known
                self.site.refused_login = httpx.Response(200, text=login_page_with(refused))

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, "ACTION_REQUIRED"))

    def test_an_empty_banner_does_not_hide_the_refusal_below_it(self):
        icon = '<div class="blocmsg alerte"><i class="icon"></i></div>'
        for page, expected in [
            (icon + banner("err", "Votre compte est bloqué."), "INVALID_CREDENTIALS"),
            (icon, "ACTION_REQUIRED"),
        ]:
            with self.subTest(expected=expected):
                self.site.refused_login = httpx.Response(200, text=login_page_with(page))

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

    def test_a_standing_notice_on_the_login_page_is_not_the_refusal(self):
        notice = banner("alerte", "Votre accès sera bloqué après trois essais : restez vigilant.")
        self.site.login_notice = notice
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
            ("sent back to the login form", self.site.redirect(main.LOGIN_PATH), "INVALID_CREDENTIALS"),
        ]
        for case, answer, expected in cases:
            with self.subTest(case=case):
                self.site.refused_login = answer

                response = self.initiate(password="wrong")

                self.assertEqual((response.status_code, response.json()["detail"]), (401, expected))

        # A lock the login page already shows, a remembered device naming the
        # customer, is still why, here on a page without the login form.
        locked = banner("err", LOCKED)
        self.site.login_notice = locked
        self.site.refused_login = httpx.Response(200, text=f"<html><body>{locked}</body></html>")
        response = self.initiate(password="wrong")
        self.assertEqual((response.status_code, response.json()["detail"]), (401, "INVALID_CREDENTIALS"))

        # A wrong-password message the login page carries hidden, shown once the
        # login is refused.
        self.site.login_notice = '<p style="display:none">Votre identifiant ou mot de passe est incorrect.</p>'
        self.site.refused_login = httpx.Response(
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
                self.site.refused_login = httpx.Response(200, text=login_page_with(content))
                self.initiate(password="Secret-Pass", login=login)
            # A password too short to mask without showing where it is.
            self.site.refused_login = httpx.Response(200, text=login_page_with("<p>Contactez votre conseiller.</p>"))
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
                self.site.refused_login = httpx.Response(200, text=login_page_with(content))
                self.initiate(password=password, login=login)

        text = "\n".join(logs.output).lower()
        self.assertEqual(text.count("[withheld]"), 2, text)
        for fragment in ("dupont", "ret-pa", "sec ret"):
            self.assertNotIn(fragment, text)

    def test_an_unknown_confirmation_state_is_named_in_the_log(self):
        self.site.states = ["REFUSED"]
        started = self.initiate()

        with self.assertLogs(euro_client.log, level="WARNING") as logs:
            response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertTrue(self.site.cancelled)
        self.assertIn("unknown state (state=REFUSED)", "\n".join(logs.output))

    def test_no_second_factor_logs_straight_in(self):
        self.site.second_factor = None

        response = self.initiate()

        self.assertFalse(response.json()["mfaRequired"])

    def test_the_site_own_skip_link_is_followed(self):
        self.site.second_factor = "skip"

        response = self.initiate()

        self.assertEqual(response.status_code, 200, response.text)
        self.assertFalse(response.json()["mfaRequired"])

    def sms_login(self) -> str:
        self.site.second_factor = "sms"
        started = self.initiate()
        self.assertEqual(started.status_code, 200, started.text)
        self.assertEqual(started.json()["mfaType"], "SMS")
        return started.json()["processId"]

    def test_an_sms_code_logs_in_and_earns_the_remembered_device(self):
        process = self.sms_login()

        response = self.client.post("/complete", json={"processId": process, "code": "123456"}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(self.site.final_fields["otp_password"], ["123456"])
        self.assertEqual(self.site.final_fields["otp_hidden"], ["opaque-otp-state"])
        self.assertEqual(self.site.final_fields["$CPT"], ["opaque-page-state"])
        # The form's button is what checks the code; without it the site sends a new SMS.
        self.assertEqual(self.site.final_fields["_FID_CheckOrDeliverBackup"], ["Valider"])
        names = {cookie["name"] for cookie in json.loads(response.json()["sessionState"])["cookies"]}
        self.assertIn("auth_client_state", names)

    def test_a_mistyped_sms_code_can_be_typed_again(self):
        process = self.sms_login()

        wrong = self.client.post("/complete", json={"processId": process, "code": "000000"}, headers=HEADERS)
        right = self.client.post("/complete", json={"processId": process, "code": "123456"}, headers=HEADERS)

        self.assertEqual((wrong.status_code, wrong.json()), (400, {"detail": "INVALID_OTP"}))
        self.assertEqual(right.status_code, 200, right.text)

    def test_an_sms_login_without_its_code_stays_open(self):
        process = self.sms_login()

        missing = self.client.post("/complete", json={"processId": process}, headers=HEADERS)
        right = self.client.post("/complete", json={"processId": process, "code": "123456"}, headers=HEADERS)

        self.assertEqual(missing.json(), {"detail": "INVALID_OTP"})
        self.assertEqual(right.status_code, 200, right.text)

    def test_a_confirmation_refused_on_the_phone(self):
        self.site.states = ["PENDING", "CANCELLED"]
        started = self.initiate()

        response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual(response.json(), {"detail": "APP_VALIDATION_CANCELLED"})

    def test_a_confirmation_never_approved_times_out_and_is_withdrawn(self):
        self.site.states = ["PENDING"] * 1000
        started = self.initiate()

        with patch.object(euro_client, "APP_VALIDATION_TIMEOUT_SECONDS", 0.05):
            response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (408, {"detail": "APP_VALIDATION_TIMEOUT"}))
        self.assertTrue(self.site.cancelled)

    def test_a_polling_failure_withdraws_the_confirmation_from_the_phone(self):
        self.site.states = ["PENDING", "UNREACHABLE"]
        started = self.initiate()

        response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertTrue(self.site.cancelled)

    def test_a_polling_error_status_withdraws_the_confirmation_from_the_phone(self):
        for status in (429, 503):
            with self.subTest(status=status):
                self.site.states = ["PENDING", status]
                self.site.cancelled = False
                started = self.initiate()

                response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
                self.assertTrue(self.site.cancelled)

    def test_a_wrong_code_the_full_pool_cannot_keep_is_disposed_of(self):
        process = self.sms_login()
        dispose = AsyncMock(wraps=euro_client.dispose_pending_state)

        with (
            patch.object(main._pending, "put", AsyncMock(return_value=False)),
            patch.object(main._pending, "_dispose", dispose),
        ):
            wrong = self.client.post("/complete", json={"processId": process, "code": "000000"}, headers=HEADERS)

        self.assertEqual(wrong.status_code, 503)
        dispose.assert_awaited_once()

    def test_the_fund_button_is_sent_with_its_served_value(self):
        self.site.situation = SITUATION_PAGE.replace(
            'value="FONDS ACTIONS MONDE" name=', 'value="Voir le support" name='
        )
        session = self.confirm()

        response = self.client.post("/positions", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(self.site.fund_fields["_FID_GoFundSummary_selectedFundIndex:1"], ["Voir le support"])

    def test_a_saver_still_on_the_legacy_space_gets_the_plans(self):
        session = self.confirm()
        self.site.legacy_space = True

        response = self.client.post("/positions", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        [plan] = response.json()
        self.assertEqual(len(plan["positions"]), 2)
        self.assertEqual(plan["externalId"], main.plan_external_id(plan["name"]))
        self.assertIsNone(plan["employer"])

    def test_a_session_that_ends_before_the_savings_tab_reads_as_session_expired(self):
        session = self.confirm()
        self.site.expire_before_savings = True

        response = self.client.post("/positions", json={"sessionState": session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "SESSION_EXPIRED"}))

    def plans_listed(self, *labels: str) -> list[dict]:
        self.site.situation = situation_page("".join(plan_table(label, "0,00", "") for label in labels))
        response = self.client.post("/positions", json={"sessionState": self.session}, headers=HEADERS)
        self.assertEqual(response.status_code, 200, response.text)
        return response.json()

    def test_a_plan_keeps_its_id_while_other_plans_come_and_go(self):
        self.session = self.confirm()
        company, inter_company = "Plan d&#39;&#233;pargne entreprise", "Plan d&#39;&#233;pargne interentreprises"

        [alone] = self.plans_listed(company)
        together = self.plans_listed(company, inter_company)
        [other_alone] = self.plans_listed(inter_company)

        self.assertEqual([plan["externalId"] for plan in together], [alone["externalId"], other_alone["externalId"]])
        self.assertNotEqual(alone["externalId"], other_alone["externalId"])
        self.assertTrue(alone["externalId"].startswith("cmes_plan-d-pargne-entreprise-"))

    def test_a_dashboard_that_cannot_be_read_gives_no_employer_but_the_plans(self):
        self.session = self.confirm()
        self.site.dashboard = 404

        response = self.client.post("/positions", json={"sessionState": self.session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        [plan] = response.json()
        self.assertIsNone(plan["employer"])
        self.assertEqual(plan["externalId"], main.plan_external_id("Plan d'épargne groupe"))

    def test_a_dashboard_title_past_the_employer_limit_gives_no_employer_but_the_plans(self):
        self.session = self.confirm()
        self.site.dashboard = dashboard_page(f"Mon &#233;pargne salariale {'A' * 201}")

        response = self.client.post("/positions", json={"sessionState": self.session}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        [plan] = response.json()
        self.assertIsNone(plan["employer"])

    def test_an_unavailable_dashboard_fails_the_read_rather_than_renaming_the_accounts(self):
        self.session = self.confirm()
        for status in (408, 429, 503):
            with self.subTest(status=status):
                self.site.dashboard = status

                response = self.client.post("/positions", json={"sessionState": self.session}, headers=HEADERS)

                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
                self.assertEqual("X-Picsou-Upstream-Transient" in response.headers, status == 503)

    def test_labels_that_slug_alike_keep_distinct_ids(self):
        self.session = self.confirm()

        plans = self.plans_listed("Plan d&#39;&#233;pargne entreprise ACME+A", "Plan d&#39;&#233;pargne entreprise ACME A")

        self.assertEqual(len({plan["externalId"] for plan in plans}), 2)

    def test_two_plans_sharing_an_id_are_refused(self):
        self.session = self.confirm()
        self.site.situation = situation_page(
            plan_table("Plan d&#39;&#233;pargne groupe", "0,00", "")
            + plan_table("Plan d&#39;&#233;pargne entreprise", "0,00", "")
        )

        with patch.object(main, "plan_external_id", lambda label: "cmes_same"):
            response = self.client.post("/positions", json={"sessionState": self.session}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_FORMAT_CHANGED"}))

    def test_each_plan_names_every_id_earlier_builds_could_have_given_it(self):
        self.session = self.confirm()

        [alone] = self.plans_listed("Plan d&#39;&#233;pargne groupe ACME")
        beside = self.plans_listed("Plan d&#39;&#233;pargne groupe ACME", "Plan d&#39;&#233;pargne groupe GLOBEX")

        # The plans listed beside it at the last old sync are unknown now: a plan
        # names the same candidates whatever it is listed with.
        self.assertEqual(
            alone["legacyExternalIds"],
            ["cmes_PEG", "cmes_PEG-plan-d-pargne-groupe-acme"],
        )
        self.assertEqual(beside[0]["legacyExternalIds"], alone["legacyExternalIds"])
        self.assertEqual(
            beside[1]["legacyExternalIds"],
            ["cmes_PEG", "cmes_PEG-plan-d-pargne-groupe-globex"],
        )

    def test_labels_that_differ_only_by_an_accent_keep_distinct_ids(self):
        # The slug drops accented letters, so both slug to plan-d-pargne-groupe-acme;
        # the label digest still tells them apart.
        self.session = self.confirm()

        plans = self.plans_listed("Plan d&#39;&#233;pargne groupe ACME", "Plan d&#39;&#232;pargne groupe ACME")

        self.assertEqual(len({plan["externalId"] for plan in plans}), 2)

    def test_an_entity_encoded_skip_link_is_found(self):
        page = '<a href="/skip.html">Passer cette &eacute;tape</a>'

        self.assertEqual(euro_client.link_with(page, "passer cette étape"), "/skip.html")

    def test_an_unknown_process_has_expired(self):
        response = self.client.post("/complete", json={"processId": "nope"}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (410, {"detail": "AUTH_ATTEMPT_EXPIRED"}))

    def test_a_malformed_code_is_refused(self):
        response = self.client.post("/complete", json={"processId": "p", "code": "12ab"}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_OTP"}))

    def test_a_mobile_confirmation_takes_no_code(self):
        started = self.initiate()

        response = self.client.post(
            "/complete", json={"processId": started.json()["processId"], "code": "123456"}, headers=HEADERS
        )

        self.assertEqual(response.json(), {"detail": "MFA_TYPE_UNSUPPORTED"})

    def test_an_expired_session_reads_as_session_expired(self):
        dead = json.dumps({"cookies": [{"name": "other", "value": "x", "domain": "", "path": "/"}]})

        response = self.client.post("/positions", json={"sessionState": dead}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (401, {"detail": "SESSION_EXPIRED"}))

    def test_a_malformed_session_is_invalid_data(self):
        response = self.client.post("/positions", json={"sessionState": "{]"}, headers=HEADERS)

        self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))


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


class CicSiteTest(SiteTestCase):
    """CIC Épargne Salariale: the same flows on www.cic-ere.fr, whose savers are still in
    the former saver space."""

    CIC_HOST = "www.cic-ere.fr"
    CREDIT_MUTUEL_HOST = "www.creditmutuel-ere.fr"

    def setUp(self):
        super().setUp()
        self.site = FakeSite(
            saver_space=main.LEGACY_SAVER_SPACE,
            situation_path=main.LEGACY_SITUATION_PATH,
            dashboard_path=main.LEGACY_DASHBOARD_PATH,
        )

    def cic_login(self) -> str:
        started = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "bank": "CIC"}, headers=HEADERS
        )
        self.assertEqual(started.status_code, 200, started.text)
        completed = self.client.post(
            "/complete", json={"processId": started.json()["processId"], "bank": "CIC"}, headers=HEADERS
        )
        self.assertEqual(completed.status_code, 200, completed.text)
        return completed.json()["sessionState"]

    def test_a_cic_saver_logs_in_and_reads_the_plans_on_cic_ere(self):
        session = self.cic_login()

        response = self.client.post("/positions", json={"sessionState": session, "bank": "CIC"}, headers=HEADERS)

        self.assertEqual(response.status_code, 200, response.text)
        [plan] = response.json()
        self.assertEqual(plan["externalId"], main.plan_external_id("Plan d'épargne groupe"))
        self.assertEqual(plan["employer"], "ACME INDUSTRIES")
        self.assertEqual(len(plan["positions"]), 2)
        self.assertEqual(self.site.hosts, {self.CIC_HOST})
        self.assertEqual(self.site.fund_origin, f"https://{self.CIC_HOST}")
        self.assertIn(("GET", main.LEGACY_SITUATION_PATH), self.site.requests)
        self.assertNotIn(("GET", main.SITUATION_PATH), self.site.requests)

    def test_a_body_without_bank_still_goes_to_credit_mutuel(self):
        self.site = FakeSite()

        self.confirm()

        self.assertEqual(self.site.hosts, {self.CREDIT_MUTUEL_HOST})

    def test_a_confirmation_started_at_cic_cannot_be_completed_at_credit_mutuel(self):
        started = self.client.post(
            "/initiate", json={"login": "12345678", "password": "secret", "bank": "CIC"}, headers=HEADERS
        )

        response = self.client.post("/complete", json={"processId": started.json()["processId"]}, headers=HEADERS)

        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})

    def test_an_unknown_bank_is_refused(self):
        for route, body in (
            ("/initiate", {"login": "12345678", "password": "secret", "bank": "cic"}),
            ("/complete", {"processId": "p", "bank": "BNP"}),
            ("/positions", {"sessionState": "{}", "bank": "CREDIT MUTUEL"}),
        ):
            with self.subTest(route=route):
                response = self.client.post(route, json=body, headers=HEADERS)

                self.assertEqual(response.status_code, 400, response.text)
        self.assertEqual(self.site.requests, [])


if __name__ == "__main__":
    unittest.main()
