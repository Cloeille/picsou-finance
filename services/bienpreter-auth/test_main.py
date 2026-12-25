"""Tests for the BienPrêter sidecar, entirely synthetic and offline.

Every HTTP call goes through an ``httpx.MockTransport`` bound to a fresh client;
no test touches the real site and every value is made up.
"""

import asyncio
import json
import logging
import os
import unittest
from datetime import timedelta
from decimal import Decimal
from unittest.mock import patch
from urllib.parse import parse_qs

import httpx
from fastapi.testclient import TestClient
from picsou_sidecar import PendingStore

import main

TEST_KEY = "bienpreter-test-key"

LOGIN_HTML = """<html><body><form method="post" action="/connexion">
<input type="hidden" name="_csrf_token" value="csrf-synthetic">
<input type="hidden" name="user_login[_token]" value="login-token-synthetic">
<input type="email" name="user_login[email]" value="">
<input type="password" name="user_login[password]" value="">
</form></body></html>"""

MFA_HTML = """<html><body><form method="post" action="/2fa">
<input type="hidden" name="two_factor_code[_token]" value="mfa-token-synthetic">
<input type="text" name="two_factor_code[authCode]" value="">
</form></body></html>"""

MFA_HTML_REFRESHED = MFA_HTML.replace("mfa-token-synthetic", "mfa-token-refreshed")

DASHBOARD_HTML = "<html><body>Tableau de bord</body></html>"


def dec(value) -> Decimal:
    return Decimal(str(value))


def html(text: str) -> httpx.Response:
    return httpx.Response(
        200, headers={"Content-Type": "text/html; charset=utf-8"}, text=text
    )


def redirect(location: str, *cookies: str) -> httpx.Response:
    headers = [("Location", location), *(("Set-Cookie", c) for c in cookies)]
    return httpx.Response(302, headers=headers)


def make_client(handler) -> httpx.AsyncClient:
    return httpx.AsyncClient(
        base_url=main.BASE_URL,
        transport=httpx.MockTransport(handler),
        follow_redirects=True,
        max_redirects=5,
        timeout=5.0,
    )


def session_state(*cookies: tuple[str, str]) -> str:
    return json.dumps({
        "cookies": [
            {
                "name": name,
                "value": value,
                "domain": "www.bienpreter.com",
                "path": "/",
            }
            for name, value in cookies
        ]
    })


def default_session() -> str:
    return session_state(("PHPSESSID", "sess-synthetic"), ("api-v2-token", "api-synthetic"))


def contract(
    contract_id,
    reference,
    title,
    amount,
    status_value,
    status_label,
    *,
    effective_rate=10.5,
    refund_rate=9.0,
    created="2025-11-01T12:00:00+01:00",
):
    return {
        "@type": "Contract",
        "@id": f"/api/v2/contracts/{contract_id}",
        "id": contract_id,
        "reference": reference,
        "amount": amount,
        # Deliberately the account-wide bug value: must never be used per contract.
        "capitalRemaining": 999999,
        "statusValue": status_value,
        "statusLabel": status_label,
        "statusDetail": "synthetic",
        "createdAt": created,
        "effectiveRefundRate": effective_rate,
        "refundRate": refund_rate,
        "project": {"id": contract_id * 10, "title": title},
    }


def due(due_id, contract_id, date_text, capital, interest, status, label, time=0):
    return {
        "@type": "ContractDue",
        "id": due_id,
        "contractId": contract_id,
        "time": time,
        "date": date_text,
        "capitalAmount": capital,
        "interestAmount": interest,
        "interestAmountNet": interest,
        "status": status,
        "statusLabel": label,
        "isSale": False,
        "isRefundByAnticipation": False,
        "isContractBoosted": False,
        "isRefundByReserveFund": False,
    }


def operation(op_type, amount, date_text, project="", title="", subtitle=""):
    return {
        "@type": "Operation",
        "@id": "/api/v2/operations/genid-ephemeral",
        "type": op_type,
        "amount": amount,
        "date": date_text,
        "project": project,
        "title": title,
        "subtitle": subtitle,
        "icon": "synthetic.svg",
    }


CONTRACTS = [
    contract(101, "BP-REF-101", "Projet Alpha", 1000.0, 3, "En cours", effective_rate=10.5, refund_rate=9.0),
    contract(
        102, "BP-REF-102", "Projet Beta", 500.0, 8, "Terminé",
        effective_rate=None, refund_rate=8.0, created="2024-11-01T12:00:00+01:00",
    ),
]

# Deliberately unordered: ranks must be chronological per contract.
DUES = [
    due(202, 101, "2026-02-05T00:00:00+01:00", 900.0, 90.0, 1, "A venir", time=2),
    due(201, 101, "2026-01-05T00:00:00+01:00", 100.0, 10.0, 2, "Versée", time=1),
    due(203, 102, "2025-12-05T00:00:00+01:00", 500.0, 25.0, 2, "Versée", time=1),
]

OPERATIONS = [
    operation("Dépôt de fonds", 200.0, "2026-01-03T10:00:00+01:00", title="Dépôt de fonds"),
    operation(
        "Remboursement mensuel", 110.0, "2026-01-05T08:00:00+01:00",
        project="PROJET ALPHA 🎄", title="Remboursement mensuel", subtitle="Échéance 1",
    ),
]


class PortfolioSite:
    """A synthetic BienPrêter API v2 that records requests and pages by `per_page`."""

    def __init__(
        self,
        *,
        contracts=None,
        dues=None,
        operations=None,
        wallet_amount=310.0,
        per_page=1,
        rotate_cookie=True,
        user_status=200,
        user_body=None,
        user_text=None,
        contracts_override=None,
        dues_override=None,
        operations_override=None,
        dashboard_override=None,
    ):
        self.contracts = list(CONTRACTS if contracts is None else contracts)
        self.dues = list(DUES if dues is None else dues)
        self.operations = list(OPERATIONS if operations is None else operations)
        self.wallet_amount = wallet_amount
        self.per_page = per_page
        self.rotate_cookie = rotate_cookie
        self.user_status = user_status
        self.user_body = user_body
        self.user_text = user_text
        self.contracts_override = contracts_override
        self.dues_override = dues_override
        self.operations_override = operations_override
        self.dashboard_override = dashboard_override
        self.calls: list[tuple[str, str, dict[str, str], str]] = []

    def _page(self, items, page, nested):
        size = self.per_page
        chunk = items[(page - 1) * size: page * size]
        total = len(items)
        if nested:
            return {
                "@context": "/api/v2/contexts/Contract",
                "@type": "Collection",
                "items": {"results": chunk, "total": total, "limit": 100, "page": page},
            }
        return {
            "@context": "/api/v2/contexts/Collection",
            "@type": "Collection",
            "results": chunk,
            "total": total,
            "limit": 100,
            "page": page,
        }

    def __call__(self, request: httpx.Request) -> httpx.Response:
        path = request.url.path
        params = dict(request.url.params)
        self.calls.append((
            request.method, path, params, request.headers.get("cookie", "")
        ))
        page = int(params.get("page", "1"))
        if path == main.USER_ME_PATH:
            if self.user_status != 200:
                return httpx.Response(self.user_status, json={"code": self.user_status})
            if self.user_text is not None:
                return httpx.Response(200, text=self.user_text)
            body = self.user_body if self.user_body is not None else {"walletAmount": self.wallet_amount}
            headers = []
            if self.rotate_cookie:
                headers.append(("Set-Cookie", "api-v2-token=api-rotated; Path=/; HttpOnly; Secure"))
            return httpx.Response(200, headers=headers, json=body)
        if path == main.DASHBOARD_PATH:
            if self.dashboard_override is not None:
                return self.dashboard_override(request)
            return httpx.Response(200, json={"keyFigures": {"synthetic": True}})
        if path == main.CONTRACTS_PATH:
            if self.contracts_override is not None:
                return self.contracts_override(request)
            return httpx.Response(200, json=self._page(self.contracts, page, nested=True))
        if path == main.CONTRACT_DUES_PATH:
            if self.dues_override is not None:
                return self.dues_override(request)
            return httpx.Response(200, json=self._page(self.dues, page, nested=False))
        if path == main.OPERATIONS_PATH:
            if self.operations_override is not None:
                return self.operations_override(request)
            return httpx.Response(200, json=self._page(self.operations, page, nested=False))
        return httpx.Response(404, json={"code": 404})


class SidecarTestCase(unittest.TestCase):
    def setUp(self):
        env = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY})
        env.start()
        self.addCleanup(env.stop)
        self.store = PendingStore(
            dispose=main._dispose_pending_state,
            log=logging.getLogger("bienpreter-test"),
            ttl_seconds=600,
            max_size=64,
        )
        store_patch = patch.object(main, "_pending", self.store)
        store_patch.start()
        self.addCleanup(store_patch.stop)
        client_cm = TestClient(main.app, headers={"X-Picsou-Sidecar-Key": TEST_KEY})
        self.client = client_cm.__enter__()
        self.addCleanup(client_cm.__exit__, None, None, None)
        self.addCleanup(lambda: asyncio.run(self.store.close_all()))

    def use(self, handler):
        patcher = patch.object(main, "_new_client", lambda: make_client(handler))
        patcher.start()
        self.addCleanup(patcher.stop)
        return handler

    # ── initiate ──────────────────────────────────────────────────────────

    def test_initiate_parses_login_csrf_and_opens_the_email_second_factor(self):
        seen = {}

        def handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion" and request.method == "POST":
                body = parse_qs(request.content.decode())
                seen["body"] = body
                seen["cookie"] = request.headers.get("cookie", "")
                return redirect("/2fa", "PHPSESSID=sess-synthetic; Path=/; HttpOnly; Secure")
            if request.url.path == "/2fa" and request.method == "GET":
                seen["mfa_cookie"] = request.headers.get("cookie", "")
                return html(MFA_HTML)
            return httpx.Response(404)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()
        self.assertTrue(body["mfaRequired"])
        self.assertEqual(body["mfaType"], "EMAIL")
        self.assertIsNotNone(body["processId"])
        self.assertIsNone(body["sessionState"])
        self.assertEqual(seen["body"]["_csrf_token"], ["csrf-synthetic"])
        self.assertEqual(seen["body"]["user_login[_token]"], ["login-token-synthetic"])
        self.assertEqual(seen["body"]["user_login[email]"], ["synthetic@example.test"])
        self.assertEqual(seen["body"]["user_login[password]"], ["synthetic-password"])
        # Same session carried from the login page through the redirect to /2fa.
        self.assertIn("PHPSESSID=sess-synthetic", seen["mfa_cookie"])

    def test_initiate_without_second_factor_returns_the_session_cookies(self):
        def handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion":
                return redirect(
                    "/u/tableau-de-bord",
                    "PHPSESSID=sess-synthetic; Path=/; HttpOnly; Secure",
                    "api-v2-token=api-synthetic; Path=/; HttpOnly; Secure",
                )
            if request.url.path == "/u/tableau-de-bord":
                return html(DASHBOARD_HTML)
            return httpx.Response(404)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()
        self.assertFalse(body["mfaRequired"])
        self.assertIsNone(body["processId"])
        cookies = json.loads(body["sessionState"])["cookies"]
        self.assertEqual(
            {(c["name"], c["value"]) for c in cookies},
            {("PHPSESSID", "sess-synthetic"), ("api-v2-token", "api-synthetic")},
        )

    def test_bad_credentials_are_reported_without_inventing_a_format_error(self):
        def handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion":
                return html(LOGIN_HTML)
            return httpx.Response(404)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "wrong"}
        )
        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "INVALID_CREDENTIALS"})

    def test_a_changed_login_page_is_a_format_error(self):
        def handler(request):
            return html('<html><form><input name="another_field"></form></html>')

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_a_changed_second_factor_page_is_a_format_error(self):
        def handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion":
                return redirect("/2fa", "PHPSESSID=sess-synthetic; Path=/")
            if request.url.path == "/2fa":
                return html("<html><body>Two-step verification, but no form</body></html>")
            return httpx.Response(404)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_upstream_outage_is_reported_with_its_transient_hint(self):
        def handler(request):
            return httpx.Response(503)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})
        self.assertEqual(response.headers.get("X-Picsou-Upstream-Transient"), "1")

    def test_rate_limit_is_not_a_bad_password(self):
        def handler(request):
            return httpx.Response(429)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 429)
        self.assertEqual(response.json(), {"detail": "RATE_LIMITED"})

    def test_connection_failure_is_upstream_unavailable(self):
        def handler(request):
            raise httpx.ConnectError("synthetic connection failure", request=request)

        self.use(handler)
        response = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})

    def test_initiate_validation_and_repr_never_echo_the_password(self):
        self.use(lambda request: httpx.Response(404))
        response = self.client.post(
            "/initiate",
            json={"email": "synthetic@example.test", "password": "synthetic-secret", "extra": "x"},
        )
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_DATA"})
        request = main.InitiateRequest(email="synthetic@example.test", password="synthetic-secret")
        self.assertNotIn("synthetic-secret", repr(request))

    # ── complete ──────────────────────────────────────────────────────────

    def _initiate_for_mfa(self, mfa_posts):
        def handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion":
                return redirect("/2fa", "PHPSESSID=sess-synthetic; Path=/; HttpOnly; Secure")
            if request.url.path == "/2fa" and request.method == "GET":
                return html(MFA_HTML)
            if request.url.path == "/2fa" and request.method == "POST":
                return mfa_posts(request)
            if request.url.path == "/u/tableau-de-bord":
                return html(DASHBOARD_HTML)
            return httpx.Response(404)

        self.use(handler)
        initiated = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(initiated.status_code, 200, initiated.text)
        return initiated.json()["processId"]

    def test_complete_posts_the_code_and_returns_the_opened_session(self):
        seen = {}

        def mfa_posts(request):
            seen["body"] = parse_qs(request.content.decode())
            return redirect(
                "/u/tableau-de-bord",
                "api-v2-token=api-synthetic; Path=/; HttpOnly; Secure",
            )

        process_id = self._initiate_for_mfa(mfa_posts)
        response = self.client.post(
            "/complete", json={"processId": process_id, "code": "123456"}
        )
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(seen["body"]["two_factor_code[authCode]"], ["123456"])
        self.assertEqual(seen["body"]["two_factor_code[_token]"], ["mfa-token-synthetic"])
        cookies = json.loads(response.json()["sessionState"])["cookies"]
        self.assertIn(("api-v2-token", "api-synthetic"), {(c["name"], c["value"]) for c in cookies})
        self.assertIn(("PHPSESSID", "sess-synthetic"), {(c["name"], c["value"]) for c in cookies})

    def test_a_wrong_code_keeps_the_attempt_open_and_uses_the_refreshed_csrf(self):
        attempts = []

        def mfa_posts(request):
            body = parse_qs(request.content.decode())
            attempts.append(body)
            if len(attempts) == 1:
                return html(MFA_HTML_REFRESHED)
            if body.get("two_factor_code[authCode]") != ["654321"]:
                return html(MFA_HTML_REFRESHED)
            if body.get("two_factor_code[_token]") != ["mfa-token-refreshed"]:
                return html(MFA_HTML_REFRESHED)
            return redirect(
                "/u/tableau-de-bord",
                "api-v2-token=api-synthetic; Path=/; HttpOnly; Secure",
            )

        process_id = self._initiate_for_mfa(mfa_posts)
        first = self.client.post("/complete", json={"processId": process_id, "code": "000000"})
        self.assertEqual(first.status_code, 401)
        self.assertEqual(first.json(), {"detail": "INVALID_OTP"})
        self.assertIn(process_id, self.store)
        second = self.client.post("/complete", json={"processId": process_id, "code": "654321"})
        self.assertEqual(second.status_code, 200, second.text)
        self.assertEqual(attempts[1]["two_factor_code[_token]"], ["mfa-token-refreshed"])
        self.assertNotIn(process_id, self.store)

    def test_complete_mints_the_api_token_when_only_the_web_session_exists(self):
        def mfa_posts(request):
            return redirect(
                "/u/tableau-de-bord",
                "PHPSESSID=sess-synthetic; Path=/; HttpOnly; Secure",
            )

        def handler(request):
            if request.url.path == main.API_TOKEN_PATH:
                return httpx.Response(
                    204,
                    headers={"Set-Cookie": "api-v2-token=api-minted; Path=/; HttpOnly; Secure"},
                )
            return base_handler(request)

        def base_handler(request):
            if request.url.path == "/connexion" and request.method == "GET":
                return html(LOGIN_HTML)
            if request.url.path == "/connexion":
                return redirect("/2fa", "PHPSESSID=sess-synthetic; Path=/; HttpOnly; Secure")
            if request.url.path == "/2fa" and request.method == "GET":
                return html(MFA_HTML)
            if request.url.path == "/2fa" and request.method == "POST":
                return mfa_posts(request)
            if request.url.path == "/u/tableau-de-bord":
                return html(DASHBOARD_HTML)
            return httpx.Response(404)

        self.use(handler)
        initiated = self.client.post(
            "/initiate", json={"email": "synthetic@example.test", "password": "synthetic-password"}
        )
        self.assertEqual(initiated.status_code, 200, initiated.text)
        response = self.client.post(
            "/complete", json={"processId": initiated.json()["processId"], "code": "123456"}
        )
        self.assertEqual(response.status_code, 200, response.text)
        cookies = json.loads(response.json()["sessionState"])["cookies"]
        self.assertIn(
            ("api-v2-token", "api-minted"),
            {(c["name"], c["value"]) for c in cookies},
        )

    def test_an_unknown_attempt_reports_an_expired_authentication(self):
        response = self.client.post("/complete", json={"processId": "gone", "code": "123456"})
        self.assertEqual(response.status_code, 410)
        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})

    def test_a_malformed_code_is_reported_as_an_invalid_otp(self):
        response = self.client.post("/complete", json={"processId": "p", "code": "12"})
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_OTP"})

    def test_an_invalidated_attempt_is_expired(self):
        def mfa_posts(request):
            return redirect("/connexion")

        process_id = self._initiate_for_mfa(mfa_posts)
        response = self.client.post(
            "/complete", json={"processId": process_id, "code": "123456"}
        )
        self.assertEqual(response.status_code, 410)
        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})
        self.assertNotIn(process_id, self.store)

    # ── portfolio ─────────────────────────────────────────────────────────

    def test_portfolio_paginates_and_maps_contracts_dues_and_operations(self):
        site = self.use(PortfolioSite())
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()

        # Every API call used the JSON-LD accept header and the restored cookie.
        api_calls = [c for c in site.calls if c[1].startswith("/api/v2/")]
        self.assertEqual(
            {c[1] for c in api_calls},
            {
                main.USER_ME_PATH, main.DASHBOARD_PATH, main.CONTRACTS_PATH,
                main.CONTRACT_DUES_PATH, main.OPERATIONS_PATH,
            },
        )
        for _, path, _, cookie in api_calls:
            self.assertIn("api-v2-token=api-", cookie)
        self.assertIn("api-v2-token=api-synthetic", api_calls[0][3])
        self.assertIn("api-v2-token=api-rotated", api_calls[-1][3])
        self.assertEqual([c[2].get("page") for c in site.calls if c[1] == main.CONTRACTS_PATH], ["1", "2"])
        self.assertEqual(
            [c[2].get("page") for c in site.calls if c[1] == main.CONTRACT_DUES_PATH],
            ["1", "2", "3"],
        )
        self.assertEqual(
            [c[2].get("page") for c in site.calls if c[1] == main.OPERATIONS_PATH],
            ["1", "2"],
        )

        self.assertEqual(body["currency"], "EUR")
        self.assertEqual(len(body["loans"]), 2)
        first, second = body["loans"]

        self.assertEqual(first["loanId"], "BP-REF-101")
        self.assertEqual(first["kind"], "OPERATION")
        self.assertEqual(first["name"], "Projet Alpha")
        self.assertEqual(first["status"], "En cours")
        self.assertEqual(first["collectedOn"], "2025-11-01")
        self.assertEqual(first["maturityOn"], "2026-02-05")
        self.assertEqual(dec(first["ratePercent"]), dec("10.5"))
        self.assertEqual(dec(first["investedEur"]), dec("1000"))
        # capitalRemaining (999999) is ignored; 1000 - 900 unpaid capital = 100 repaid.
        self.assertEqual(dec(first["capitalRepaidEur"]), dec("100"))
        self.assertEqual(dec(first["valueEur"]), dec("900"))
        self.assertFalse(first["repaid"])
        self.assertFalse(first["late"])

        self.assertEqual(second["loanId"], "BP-REF-102")
        self.assertEqual(second["name"], "Projet Beta")
        self.assertEqual(second["status"], "Terminé")
        self.assertEqual(second["collectedOn"], "2024-11-01")
        self.assertEqual(second["maturityOn"], "2025-12-05")
        self.assertEqual(dec(second["ratePercent"]), dec("8.0"))
        self.assertEqual(dec(second["investedEur"]), dec("500"))
        self.assertEqual(dec(second["capitalRepaidEur"]), dec("500"))
        self.assertEqual(dec(second["valueEur"]), dec("0"))
        self.assertTrue(second["repaid"])
        self.assertEqual(dec(body["loansTotalEur"]), dec("900"))

        self.assertEqual(len(body["instalments"]), 3)
        by_key = {(i["project"], i["number"]): i for i in body["instalments"]}
        alpha_one = by_key[("Projet Alpha", 1)]
        alpha_two = by_key[("Projet Alpha", 2)]
        beta_one = by_key[("Projet Beta", 1)]
        self.assertEqual(alpha_one["kind"], "OPERATION")
        self.assertEqual(alpha_one["status"], "Versée")
        self.assertTrue(alpha_one["paid"])
        self.assertEqual(alpha_one["dueOn"], "2026-01-05")
        self.assertEqual(alpha_one["paidOn"], "2026-01-05")
        self.assertEqual(dec(alpha_one["amountEur"]), dec("110"))
        self.assertEqual(dec(alpha_one["capitalEur"]), dec("100"))
        self.assertEqual(dec(alpha_one["interestEur"]), dec("10"))
        self.assertEqual(dec(alpha_one["capitalOwedBeforeEur"]), dec("1000"))
        self.assertIsNone(alpha_one["bonusEur"])
        self.assertIsNone(alpha_one["penaltyEur"])
        self.assertFalse(alpha_one["extended"])

        self.assertEqual(alpha_two["status"], "A venir")
        self.assertFalse(alpha_two["paid"])
        self.assertEqual(alpha_two["dueOn"], "2026-02-05")
        self.assertIsNone(alpha_two["paidOn"])
        self.assertEqual(dec(alpha_two["amountEur"]), dec("990"))
        self.assertEqual(dec(alpha_two["capitalOwedBeforeEur"]), dec("900"))

        self.assertTrue(beta_one["paid"])
        self.assertEqual(beta_one["status"], "Versée")
        self.assertEqual(beta_one["dueOn"], "2025-12-05")

        self.assertEqual(body["pendingSubscriptions"], None)
        self.assertTrue(body["snapshotComplete"])
        self.assertEqual(dec(body["walletEur"]), dec("310"))
        self.assertTrue(body["walletReconciled"])
        self.assertEqual(dec(body["walletOperationsTotalEur"]), dec("310"))

        self.assertEqual(len(body["walletOperations"]), 2)
        top_up, repayment = body["walletOperations"]
        self.assertEqual(top_up["kind"], "TOP_UP")
        self.assertEqual(dec(top_up["amountEur"]), dec("200"))
        self.assertEqual(top_up["label"], "Dépôt de fonds")
        self.assertTrue(top_up["succeeded"])
        self.assertEqual(top_up["status"], "Réussi")
        self.assertIsNone(top_up["project"])
        self.assertIsNone(top_up["instalmentNumber"])
        self.assertRegex(top_up["operationId"], r"^[0-9a-f]{24}$")

        self.assertEqual(repayment["kind"], "REPAYMENT")
        self.assertEqual(dec(repayment["amountEur"]), dec("110"))
        self.assertEqual(repayment["project"], "Projet Alpha")
        self.assertEqual(repayment["instalmentNumber"], 1)
        self.assertRegex(repayment["operationId"], r"^[0-9a-f]{24}$")
        self.assertEqual(
            body["walletOperations"][1]["executedAt"], "2026-01-05T08:00:00+01:00"
        )

        refreshed = json.loads(body["sessionState"])["cookies"]
        values = {c["name"]: c["value"] for c in refreshed}
        self.assertEqual(values["api-v2-token"], "api-rotated")
        self.assertEqual(values["PHPSESSID"], "sess-synthetic")

    def test_operation_ids_are_deterministic_across_reads(self):
        self.use(PortfolioSite())
        first = self.client.post("/portfolio", json={"sessionState": default_session()}).json()
        second = self.client.post("/portfolio", json={"sessionState": default_session()}).json()
        self.assertEqual(
            [op["operationId"] for op in first["walletOperations"]],
            [op["operationId"] for op in second["walletOperations"]],
        )

    def test_identical_operations_get_distinct_stable_ids(self):
        duplicate = [
            operation("Bonus", 5.0, "2026-02-01T09:00:00+01:00", title="Bonus"),
            operation("Bonus", 5.0, "2026-02-01T09:00:00+01:00", title="Bonus"),
        ]
        snapshot = main.build_snapshot(CONTRACTS, DUES, duplicate, dec("310"))
        ids = [op["operationId"] for op in snapshot["walletOperations"]]
        self.assertEqual(len(set(ids)), 2)
        again = main.build_snapshot(CONTRACTS, DUES, duplicate, dec("310"))
        self.assertEqual(ids, [op["operationId"] for op in again["walletOperations"]])

    def test_wallet_is_not_reconciled_when_the_operation_sum_differs(self):
        self.use(PortfolioSite(wallet_amount=250.0))
        body = self.client.post("/portfolio", json={"sessionState": default_session()}).json()
        self.assertFalse(body["walletReconciled"])
        self.assertEqual(dec(body["walletOperationsTotalEur"]), dec("310"))

    def test_a_rounding_gap_within_five_cents_is_reconciled(self):
        self.use(PortfolioSite(wallet_amount=310.04))
        body = self.client.post("/portfolio", json={"sessionState": default_session()}).json()
        self.assertTrue(body["walletReconciled"])

    def test_an_expired_session_is_a_401_session_expired(self):
        self.use(PortfolioSite(user_status=401))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def test_a_changed_envelope_is_a_format_error(self):
        def contracts(request):
            return httpx.Response(200, json={"results": [], "total": 0, "limit": 100, "page": 1})

        self.use(PortfolioSite(contracts_override=contracts))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_pagination_ending_early_is_a_format_error(self):
        def contracts(request):
            page = int(request.url.params.get("page", "1"))
            results = [CONTRACTS[0]] if page == 1 else []
            return httpx.Response(200, json={"items": {"results": results, "total": 2, "limit": 100, "page": page}})

        self.use(PortfolioSite(contracts_override=contracts))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_a_non_json_user_payload_is_a_format_error(self):
        self.use(PortfolioSite(user_text="not json"))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_a_missing_wallet_amount_or_project_title_is_a_format_error(self):
        self.use(PortfolioSite(user_body={"user": {"id": 1}}))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

        broken = dict(CONTRACTS[0])
        broken["project"] = {"id": 1, "title": ""}
        self.use(PortfolioSite(contracts=[broken, CONTRACTS[1]]))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_an_unhealthy_session_state_is_rejected_before_calling_upstream(self):
        calls = []
        self.use(lambda request: calls.append(request) or httpx.Response(500))
        for broken in ("not-json", "[]", '{"cookies": []}', '{"cookies": [{}]}'):
            with self.subTest(broken=broken):
                response = self.client.post("/portfolio", json={"sessionState": broken})
                self.assertEqual(response.status_code, 400)
                self.assertEqual(response.json(), {"detail": "INVALID_SESSION_STATE"})
        self.assertEqual(calls, [])

    def test_negative_wallet_amount_is_invalid_data(self):
        self.use(PortfolioSite(wallet_amount=-1.0))
        response = self.client.post("/portfolio", json={"sessionState": default_session()})
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "INVALID_DATA"})


class MappingUnitTest(unittest.TestCase):
    def test_wallet_kind_mapping_covers_the_observed_api_types(self):
        cases = [
            ("Dépôt de fonds", "TOP_UP"),
            ("Intention de prêt acceptée", "SUBSCRIPTION"),
            ("Intention de prêt remboursée", "SUBSCRIPTION_CANCELLED"),
            ("Collecte annulée", "SUBSCRIPTION_CANCELLED"),
            ("Remboursement mensuel", "REPAYMENT"),
            ("Remboursement anticipé partiel", "REPAYMENT"),
            ("Remboursement anticipé total", "REPAYMENT"),
            ("Prélèvements fiscaux", "CSG_CRDS"),
            ("Bonus", "WALLET_INTEREST"),
            ("Retrait", "WITHDRAWAL"),
            ("Vente BP Flex", "OTHER"),
            ("Frais et taxes", "OTHER"),
            ("Libellé inconnu", "OTHER"),
        ]
        for operation_type, expected in cases:
            with self.subTest(operation_type=operation_type):
                self.assertEqual(main.map_wallet_kind(operation_type), expected)

    def test_tax_detail_selects_income_tax_when_it_names_ir(self):
        self.assertEqual(
            main.map_wallet_kind("Prélèvements fiscaux", "Prélèvement IR"), "INCOME_TAX"
        )
        self.assertEqual(
            main.map_wallet_kind("Prélèvements fiscaux", "CSG/CRDS"), "CSG_CRDS"
        )

    def test_capital_repaid_is_computed_from_dues_even_without_any_due(self):
        running_no_dues = contract(301, "BP-REF-301", "Projet Gamma", 300.0, 3, "En cours")
        repaid_no_dues = contract(302, "BP-REF-302", "Projet Delta", 200.0, 8, "Terminé")
        snapshot = main.build_snapshot([running_no_dues, repaid_no_dues], [], [], dec("0"))
        running, repaid = snapshot["loans"]
        self.assertEqual(dec(running["capitalRepaidEur"]), dec("0"))
        self.assertEqual(dec(running["valueEur"]), dec("300"))
        self.assertFalse(running["repaid"])
        self.assertEqual(dec(repaid["capitalRepaidEur"]), dec("200"))
        self.assertEqual(dec(repaid["valueEur"]), dec("0"))
        self.assertTrue(repaid["repaid"])

    def test_loan_ids_stay_unique_and_bounded_when_references_collide_or_are_long(self):
        long_reference = "R" * 100
        contracts = [
            contract(401, "SAME", "Projet Un", 100.0, 3, "En cours"),
            contract(402, "SAME", "Projet Deux", 100.0, 3, "En cours"),
            contract(403, long_reference, "Projet Trois", 100.0, 3, "En cours"),
        ]
        snapshot = main.build_snapshot(contracts, [], [], dec("0"))
        ids = [loan["loanId"] for loan in snapshot["loans"]]
        self.assertEqual(len(set(ids)), 3)
        self.assertTrue(all(1 <= len(loan_id) <= 64 for loan_id in ids))

    def test_repayment_matching_is_only_done_when_unambiguous(self):
        instalments = [
            {
                "project": "Projet Alpha", "kind": "OPERATION", "number": 1,
                "amountEur": dec("110"), "dueOn": main.date(2026, 1, 5),
            },
            {
                "project": "Projet Alpha", "kind": "OPERATION", "number": 2,
                "amountEur": dec("110"), "dueOn": main.date(2026, 1, 5),
            },
        ]
        self.assertIsNone(main._match_instalment("Projet Alpha", main.date(2026, 1, 5), dec("110"), instalments))
        self.assertEqual(
            main._match_instalment("Projet Alpha", main.date(2026, 1, 5), dec("110"), instalments[:1]),
            1,
        )
        self.assertIsNone(main._match_instalment("Projet Alpha", main.date(2026, 6, 5), dec("110"), instalments[:1]))
        self.assertIsNone(main._match_instalment("Projet Alpha", main.date(2026, 1, 5), dec("111"), instalments[:1]))


if __name__ == "__main__":
    unittest.main()
