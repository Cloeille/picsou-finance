"""The login, the code check and the positions read, end to end against a fake Natixis.

The fake answers with the hosts, paths, status codes and payload shapes the
live saver space uses; the fixtures are synthetic.
"""

import asyncio
import base64
import copy
import hashlib
import io
import json
import logging
import os
import unittest
from unittest import mock
from urllib.parse import parse_qs, urlsplit

import httpx
from fastapi.testclient import TestClient
from picsou_sidecar import KEY_HEADER

import main
from op_fixtures import INVESTMENT_DEMAND, PAYMENT_DEMAND, TRANSACTIONS

from fixtures import (
    AUTHENTICATION_MODES,
    FUND_DETAIL,
    PRODUCTS,
    SAVINGS,
    STRONG_AUTHENTICATION_MODES,
    STRONG_AUTHENTICATION_REQUIRED,
    USERS_ME,
)

EMAIL = "saver@example.org"
PASSWORD = "pw-12345678"
CODE = "424242"
CSRF = "csrf-value-0123456789"
SAML_VALUE = "saml-response-value"
AUTH_CODE = "authorization-code-value"
SIDECAR_KEY = "test-sidecar-key"
ACCESS_TOKEN = "access-token-value"
REFRESH_TOKEN = "refresh-token-value"
VERIFICATION_ID = "verification-id-value"

AUTHORIZE_HTML = (
    '<html><body><form method="post" '
    'action="https://auth-nie.natixis.com/auth/nie-gateway/saml2/idp/sso">'
    '<input type="hidden" name="SAMLRequest" value="request&#x3d;"/></form></body></html>'
)
SSO_HTML = f'<html><head><meta name="_csrf" content="{CSRF}"/></head><body></body></html>'


class FakeNatixis:
    """A scripted Natixis. Each attribute changes one answer for a test."""

    def __init__(self):
        self.login_modes = copy.deepcopy(AUTHENTICATION_MODES)
        self.strong_modes = copy.deepcopy(STRONG_AUTHENTICATION_MODES)
        self.authorize_html = AUTHORIZE_HTML
        self.password_status = 201
        self.code_status = 201
        # A new device is asked to register a passkey until it puts it off ("later").
        self.passkey_required = False
        self.skip_status = 201
        self.skip_honoured = True
        self.skip_body = None
        self.token_status = 200
        self.api_status = 200
        self.fund_status = 200
        self.fund_error = None
        self.operations_status = 200
        self.detail_status = 200
        self.detail_delay = 0.0
        self.code_challenge = None
        self.exchanged_verifier = None
        self.service_provider_url = "https://nie-auth.api.natixis.com/api/oauth/authorize"
        self.savings = copy.deepcopy(SAVINGS)
        self.transactions = copy.deepcopy(TRANSACTIONS)
        self.investment_demand = copy.deepcopy(INVESTMENT_DEMAND)
        self.returned_refresh_token = REFRESH_TOKEN
        self.oauth_state = None
        self.idp_override = None
        self.expected_company_number = None
        self.mode_searches = []
        self.redirect_uris = []
        self.verification_cookies = []
        self.requests = []

    def transport(self) -> httpx.MockTransport:
        return httpx.MockTransport(self.handle)

    def handle(self, request: httpx.Request) -> httpx.Response:
        url = urlsplit(str(request.url))
        self.requests.append((request.method, url.hostname, url.path))
        route = (request.method, url.hostname, url.path)

        if route == ("GET", "nie-auth.api.natixis.com", "/api/oauth/authorize"):
            query = parse_qs(url.query)
            self.oauth_state = query["state"][0]
            self.code_challenge = query["code_challenge"][0]
            self.redirect_uris.append(query["redirect_uri"][0])
            if "oauth-attempt" in request.headers.get("cookie", ""):
                return httpx.Response(400)
            return httpx.Response(200, html=self.authorize_html, headers={"set-cookie": "oauth-attempt=1"})
        if route == ("POST", "auth-nie.natixis.com", "/auth/nie-gateway/saml2/idp/sso"):
            # One session per login started, so a test can tell which client made a call.
            return httpx.Response(200, html=SSO_HTML, headers={
                "set-cookie": f"SSO_SESSION=sess-{len(self.redirect_uris)}; Path=/"})
        if url.hostname == "auth-nie.natixis.com" and url.path.startswith("/auth/v1/"):
            return self.idp(request, url.path)
        if route == ("POST", "nie-auth.api.natixis.com", "/api/oauth/authorize"):
            location = f"{self.redirect_uris[-1]}?code={AUTH_CODE}&state={self.oauth_state}"
            return httpx.Response(302, headers={"location": location})
        if route == ("POST", "nie-auth.api.natixis.com", "/api/oauth/token"):
            form = parse_qs(request.content.decode())
            if form["grant_type"] == ["authorization_code"]:
                # A real authorization server only honours the verifier the challenge was made from.
                verifier = form.get("code_verifier", [""])[0]
                digest = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
                if digest != self.code_challenge or form.get("redirect_uri") != [self.redirect_uris[-1]]:
                    return httpx.Response(400, json={"error": "invalid_grant"})
                self.exchanged_verifier = verifier
            if self.token_status != 200:
                return httpx.Response(self.token_status, json={"error": "invalid_grant"})
            return httpx.Response(200, json={
                "access_token": ACCESS_TOKEN,
                "refresh_token": self.returned_refresh_token,
                "token_type": "Bearer",
                "expires_in": 1800,
            })
        if url.hostname == "nie.api.natixis.com":
            return self.api(url.path)
        return httpx.Response(404)

    def idp(self, request: httpx.Request, path: str) -> httpx.Response:
        if self.idp_override is not None:
            overridden = self.idp_override(request, path)
            if overridden is not None:
                return overridden
        if request.headers.get("x-csrf-token") != CSRF:
            return httpx.Response(403, json={"errors": [{"code": "csrf"}]})
        if path == "/auth/v1/authenticationModes/search":
            body = json.loads(request.content)
            self.mode_searches.append(body)
            if self.expected_company_number is not None:
                company = body.get("companyNumber")
                if company is None:
                    return httpx.Response(200, json={"items": [{"mode": "PASSWORD_COMPANY_NUMBER"}]})
                if type(company) is int and company == self.expected_company_number:
                    return httpx.Response(200, json={"items": [{"mode": "PASSWORD"}]})
                return httpx.Response(200, json={"items": [{"mode": "PASSWORD_COMPANY_NUMBER"}]})
            return httpx.Response(200, json=self.login_modes)
        if path == "/auth/v1/authenticate":
            return httpx.Response(self.password_status, json={"link": {"href": "/x", "rel": "MFA"}})
        if path == "/auth/v1/multiFactorsAuthenticate":
            if request.headers.get("strong-authentication") == VERIFICATION_ID:
                return httpx.Response(201, json={"link": {"href": "/y", "rel": "PROFILE_VERIFICATION"}})
            return httpx.Response(403, json=STRONG_AUTHENTICATION_REQUIRED)
        if path == "/auth/v1/strongAuthenticationModes":
            return httpx.Response(200, json=self.strong_modes)
        if path == "/auth/v1/strongAuthentications":
            return httpx.Response(201, json={
                "id": "attempt-1",
                "mode": "SMS",
                "expiresIn": 299000,
                "canRetryIn": 239000,
                "_links": {"verification": {"href": "/auth/v1/strongAuthentications/attempt-1/verifications"}},
            })
        if path == "/auth/v1/strongAuthentications/attempt-1/verifications":
            self.verification_cookies.append(request.headers.get("cookie"))
            if self.code_status != 201:
                return httpx.Response(self.code_status, json={"errors": [{"code": "invalid_code"}]})
            return httpx.Response(201, json={"id": VERIFICATION_ID})
        if path == "/auth/v1/profiles/me/webauthnRegistrations/CURRENT/skip":
            self.skip_body = json.loads(request.content)
            if self.skip_status == 201 and self.skip_honoured:
                self.passkey_required = False
            return httpx.Response(self.skip_status)
        if path == "/auth/v1/profiles/me/verifications":
            if self.passkey_required:
                return httpx.Response(403, json={"errors": [{"code": "WEBAUTHN_REGISTRATION_REQUIRED"}]})
            return httpx.Response(201, json={"saml": {
                "encodedValue": SAML_VALUE,
                "serviceProviderUrl": self.service_provider_url,
            }})
        return httpx.Response(404)

    def api(self, path: str) -> httpx.Response:
        if self.api_status != 200:
            return httpx.Response(self.api_status, json={})
        if path == "/auth/v3/users/me":
            return httpx.Response(200, json=USERS_ME)
        if path.endswith("/savings"):
            return httpx.Response(200, json=self.savings)
        if path.endswith("/products"):
            return httpx.Response(200, json=PRODUCTS)
        if path.startswith("/transaction/v1/employees/"):
            if self.operations_status != 200:
                return httpx.Response(self.operations_status, json={})
            if path.endswith("/transactions"):
                return httpx.Response(200, json=self.transactions)
            if self.detail_status != 200:
                return httpx.Response(self.detail_status, json={})
            demand_id = path.rsplit("/", 1)[1]
            if "/investmentDemands/" in path:
                return httpx.Response(200, json={**self.investment_demand, "id": demand_id})
            if "/paymentDemands/" in path:
                return httpx.Response(200, json={**PAYMENT_DEMAND, "id": demand_id})
        if path.startswith("/fund/v1/funds/"):
            if self.fund_error is not None:
                raise self.fund_error
            if self.fund_status != 200:
                return httpx.Response(self.fund_status, json={})
            fund_id = int(path.rsplit("/", 1)[1])
            return httpx.Response(200, json={**FUND_DETAIL, "id": fund_id,
                                             "identifiers": [{"type": "QS", "value": f"QS{fund_id:010d}"}]})
        return httpx.Response(404)


class SidecarTestCase(unittest.TestCase):
    """Runs the app against the fake, with the shared sidecar key set."""

    def setUp(self):
        patcher = mock.patch.dict(os.environ, {"APP_SIDECAR_API_KEY": SIDECAR_KEY})
        patcher.start()
        self.addCleanup(patcher.stop)
        self.main = main
        self.fake = FakeNatixis()
        patcher = mock.patch.object(
            main, "_new_client",
            lambda: httpx.AsyncClient(transport=self.fake.transport(), follow_redirects=False),
        )
        patcher.start()
        self.addCleanup(patcher.stop)
        self.client = TestClient(main.app)
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)
        self.headers = {KEY_HEADER: SIDECAR_KEY}

    def post(self, path, payload):
        return self.client.post(path, json=payload, headers=self.headers)

    def initiate(self):
        return self.post("/initiate", {"email": EMAIL, "password": PASSWORD})

    def login(self):
        process_id = self.initiate().json()["processId"]
        return self.post("/complete", {"processId": process_id, "code": CODE})


class PartnerPortalTest(SidecarTestCase):
    def redirect_login_modes(self, target, *, always=False):
        def override(request, path):
            if not path.endswith("/authenticationModes/search"):
                return None
            if not always and self.fake.redirect_uris[-1] == main.CAISSE_EPARGNE_REDIRECT_URI:
                return None
            return httpx.Response(400, json={"errors": [{
                "code": "REDIRECT",
                "additionalInformation": {"redirectUri": target},
            }]})

        self.fake.idp_override = override

    def test_partner_redirect_restarts_login_and_completes_sms(self):
        self.redirect_login_modes(main.CAISSE_EPARGNE_REDIRECT_URI)
        response = self.login()
        self.assertEqual(response.status_code, 200)
        self.assertEqual(self.fake.redirect_uris, [main.REDIRECT_URI, main.CAISSE_EPARGNE_REDIRECT_URI])
        self.assertEqual(sum(path == "/auth/v1/authenticate" for _, _, path in self.fake.requests), 1)
        self.assertEqual(self.fake.verification_cookies, ["SSO_SESSION=sess-2"])
        state = self.main.parse_session(response.json()["sessionState"])
        self.assertEqual(state["refreshToken"], REFRESH_TOKEN)

    def test_an_attempt_gone_during_the_redirect_closes_the_new_client_and_offers_no_code(self):
        self.redirect_login_modes(main.CAISSE_EPARGNE_REDIRECT_URI)
        clients = []
        new_client, send_code = self.main._new_client, self.main._send_code

        def recorded():
            clients.append(new_client())
            return clients[-1]

        async def evicted(client, state):
            mode = await send_code(client, state)
            await self.main._pending.close_all()
            return mode

        # The store closes the client it knows; here it loses the attempt before the redirect.
        async def lose_attempt(client, *args):
            if client is clients[0]:
                self.main._pending._states.clear()
            return await password_login(client, *args)

        password_login = self.main._password_login
        with mock.patch.object(self.main, "_new_client", recorded), \
                mock.patch.object(self.main, "_send_code", evicted), \
                mock.patch.object(self.main, "_password_login", lose_attempt):
            response = self.initiate()
        self.assertEqual(response.status_code, 410)
        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})
        self.assertEqual([client.is_closed for client in clients], [True, True])

    def test_repeated_redirect_stops_before_password(self):
        self.redirect_login_modes(main.CAISSE_EPARGNE_REDIRECT_URI, always=True)
        response = self.initiate()
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertEqual(self.fake.redirect_uris, [main.REDIRECT_URI, main.CAISSE_EPARGNE_REDIRECT_URI])
        self.assertFalse(any(path == "/auth/v1/authenticate" for _, _, path in self.fake.requests))

    def test_untrusted_portal_is_not_used(self):
        self.redirect_login_modes("https://epargnants.caisse-epargne.interepargne.natixis.fr.example.org/")
        response = self.initiate()
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertEqual(self.fake.redirect_uris, [main.REDIRECT_URI])
        self.assertFalse(any(path == "/auth/v1/authenticate" for _, _, path in self.fake.requests))


class HappyPathTest(SidecarTestCase):
    def test_initiate_sends_a_code(self):
        response = self.initiate()
        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertTrue(body["mfaRequired"])
        self.assertEqual(body["mfaType"], "SMS")
        self.assertTrue(body["processId"])

    def test_complete_returns_the_session(self):
        response = self.login()
        self.assertEqual(response.status_code, 200)
        state = self.main.parse_session(response.json()["sessionState"])
        self.assertEqual(state["refreshToken"], REFRESH_TOKEN)
        self.assertEqual(state["employeeId"], USERS_ME["id"])

    def test_positions_lists_the_plans(self):
        session = self.login().json()["sessionState"]
        response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200)
        plans = response.json()["plans"]
        self.assertEqual([p["planKind"] for p in plans], ["PEE", "PER"])
        self.assertEqual(len(plans[0]["positions"]), 6)
        codes = {p["label"]: p["fundCode"] for p in plans[0]["positions"]}
        ids = {o["label"]: o["fundId"] for o in SAVINGS["items"][0]["compartments"][0]["investmentOptions"]}
        self.assertEqual(codes, {label: f"QS{fund_id:010d}" for label, fund_id in ids.items()})

    def test_positions_carry_the_operations_history(self):
        session = self.login().json()["sessionState"]
        body = self.post("/positions", {"sessionState": session}).json()
        self.assertTrue(body["operationsComplete"])
        # The deletion window downstream starts from the date the history was asked from.
        self.assertRegex(body["operationsFrom"], r"^\d{4}-\d{2}-\d{2}$")
        operations = body["operations"]
        plan_ids = {p["externalId"] for p in body["plans"]}
        self.assertTrue(all(op["planExternalId"] in plan_ids for op in operations))
        buys = [op for op in operations if op["type"] == "BUY"]
        sells = [op for op in operations if op["type"] == "SELL"]
        # Two investment demands of six fund lines, each with its employer top-up; one release of four lines.
        self.assertEqual(len(buys), 24)
        self.assertEqual(len(sells), 4)
        self.assertEqual(sum(op["label"] == "Abondement employeur" for op in buys), 12)
        self.assertTrue(all(op["fundCode"].startswith("QS") for op in operations))
        self.assertEqual(len({op["externalId"] for op in operations}), len(operations))

    def test_unreadable_history_keeps_the_plans(self):
        session = self.login().json()["sessionState"]
        self.fake.operations_status = 503
        response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()
        self.assertFalse(body["operationsComplete"])
        self.assertIsNone(body["operationsFrom"])
        self.assertEqual(body["operations"], [])
        self.assertEqual(len(body["plans"]), 2)

    def assert_plans_without_history(self, response):
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()
        self.assertFalse(body["operationsComplete"])
        self.assertIsNone(body["operationsFrom"])
        self.assertEqual(body["operations"], [])
        self.assertEqual(len(body["plans"]), 2)

    def test_history_the_contract_refuses_keeps_the_plans(self):
        # The parser takes these, the response contract does not: the history is
        # dropped, never the plans.
        for field, value in (("investmentDate", "2025-07-23T10:00:00Z"), ("fundLabel", "F" * 201)):
            with self.subTest(field=field):
                self.fake.investment_demand = copy.deepcopy(INVESTMENT_DEMAND)
                self.fake.investment_demand["investments"][0][field] = value
                session = self.login().json()["sessionState"]
                self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))

    def test_history_refused_with_401_keeps_the_session_and_the_plans(self):
        # Optional data, like the fund details: a 401 there does not end the session.
        session = self.login().json()["sessionState"]
        self.fake.operations_status = 401
        self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))

    def test_a_history_the_parser_cannot_read_keeps_the_plans(self):
        # Not a format error the parser names: any failure there drops the history only.
        session = self.login().json()["sessionState"]
        self.fake.investment_demand["investments"][0]["product"] = "PEE"
        self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))

    def test_a_failed_detail_drops_the_history_and_keeps_the_session(self):
        for status in (401, 503):
            with self.subTest(status=status):
                session = self.login().json()["sessionState"]
                self.fake.detail_status = status
                self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))
                self.fake.detail_status = 200

    def test_a_history_over_its_budget_is_dropped_not_the_plans(self):
        session = self.login().json()["sessionState"]
        self.fake.transactions["items"] = self.fake.transactions["items"][:1]
        original = main._api_get

        async def slow_details(client, token, path, params=None):
            if "/investmentDemands/" in path:
                await asyncio.sleep(1)
            return await original(client, token, path, params)

        with mock.patch.object(main, "OPERATIONS_BUDGET_SECONDS", 0.2), \
                mock.patch.object(main, "_api_get", slow_details):
            self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))

    def test_a_detail_link_never_steers_the_token_elsewhere(self):
        base = f"/transaction/v1/employees/{USERS_ME['id']}"
        for href in (f"{base}/investmentDemands/../../../../auth/v3/users/me",
                     f"{base}/investmentDemands/%2e%2e/%2e%2e/x",
                     f"https://evil.example{base}/investmentDemands/2024-03-15-INT--10000001-"):
            with self.subTest(href=href):
                self.fake.transactions = copy.deepcopy(TRANSACTIONS)
                self.fake.transactions["items"][0]["_links"]["self"]["href"] = href
                session = self.login().json()["sessionState"]
                self.fake.requests.clear()
                self.assert_plans_without_history(self.post("/positions", {"sessionState": session}))
                self.assertNotIn(("GET", "nie.api.natixis.com", "/auth/v3/users/me"), self.fake.requests)
                self.assertFalse(any(host != "nie.api.natixis.com" and host != "nie-auth.api.natixis.com"
                                     for _, host, _ in self.fake.requests))
                self.assertFalse(any("/investmentDemands/" in path for _, _, path in self.fake.requests))

    def test_login_exchanges_the_pkce_verifier(self):
        self.assertEqual(self.login().status_code, 200)
        self.assertIsNotNone(self.fake.exchanged_verifier)

    def test_positions_returns_a_rotated_refresh_token(self):
        session = self.login().json()["sessionState"]
        self.fake.returned_refresh_token = "rotated-refresh-token"
        response = self.post("/positions", {"sessionState": session})
        state = self.main.parse_session(response.json()["sessionState"])
        self.assertEqual(state["refreshToken"], "rotated-refresh-token")

    def test_rotation_survives_a_failed_read_but_never_overrides_an_expiry(self):
        session = self.login().json()["sessionState"]
        self.fake.returned_refresh_token = "replacement"
        for status, code in ((503, "UPSTREAM_UNAVAILABLE"), (429, "RATE_LIMITED"), (403, "UPSTREAM_FORMAT_CHANGED")):
            with self.subTest(status=status):
                self.fake.api_status = status
                response = self.post("/positions", {"sessionState": session})
                self.assertEqual(response.status_code, 200)
                body = response.json()
                self.assertEqual(set(body), {"sessionState", "collectionError"})
                self.assertEqual(body["collectionError"], code)
                self.assertEqual(main.parse_session(body["sessionState"]),
                                 {**main.parse_session(session), "refreshToken": "replacement"})
        self.fake.api_status = 401
        response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def test_rotation_survives_response_validation(self):
        session = self.login().json()["sessionState"]
        self.fake.returned_refresh_token = "replacement"
        invalid = {"plans": [], "operationsFrom": {}, "operations": []}
        with mock.patch.object(main, "collect_plans", return_value=invalid):
            response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["collectionError"], "UPSTREAM_FORMAT_CHANGED")
        self.assertNotIn("plans", response.json())
        self.assertEqual(main.parse_session(response.json()["sessionState"])["refreshToken"], "replacement")

    def test_rotated_session_survives_the_positions_deadline(self):
        session = self.login().json()["sessionState"]
        self.fake.returned_refresh_token = "replacement"

        async def stalled_read(*args):
            await asyncio.sleep(2)

        with mock.patch.object(main, "POSITIONS_DEADLINE_SECONDS", 0.2), \
                mock.patch.object(main, "collect_plans", stalled_read):
            response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["collectionError"], "UPSTREAM_UNAVAILABLE")
        self.assertEqual(main.parse_session(response.json()["sessionState"])["refreshToken"], "replacement")

    def test_voice_is_used_when_sms_is_not_offered(self):
        self.fake.strong_modes["items"] = [m for m in self.fake.strong_modes["items"] if m["id"] == "VOICE"]
        self.assertEqual(self.initiate().json()["mfaType"], "VOICE")

    def test_missing_fund_code_does_not_block_the_sync(self):
        session = self.login().json()["sessionState"]
        self.fake.fund_status = 404
        response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200)
        self.assertTrue(all(p["fundCode"].startswith("NIE-") for p in response.json()["plans"][0]["positions"]))

    def test_unreachable_fund_details_do_not_block_the_sync(self):
        session = self.login().json()["sessionState"]
        self.fake.fund_error = httpx.ConnectError("unreachable")
        response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)
        self.assertTrue(all(p["fundCode"].startswith("NIE-") for p in response.json()["plans"][0]["positions"]))

    def test_slow_fund_details_are_dropped_not_the_sync(self):
        session = self.login().json()["sessionState"]

        async def slow(*_args, **_kwargs):
            await asyncio.sleep(1)

        real_get = self.main._api_get

        async def api_get(client, token, path, params=None):
            if path.startswith("/fund/"):
                await slow()
            return await real_get(client, token, path, params)

        with mock.patch.object(self.main, "FUND_DETAIL_BUDGET_SECONDS", 0.05), \
                mock.patch.object(self.main, "_api_get", api_get):
            response = self.post("/positions", {"sessionState": session})
        self.assertEqual(response.status_code, 200, response.text)

    def test_cancel_frees_a_waiting_login(self):
        process_id = self.initiate().json()["processId"]
        self.assertEqual(self.post("/cancel", {"processId": process_id}).status_code, 204)
        self.assertEqual(self.post("/cancel", {"processId": process_id}).status_code, 204)
        response = self.post("/complete", {"processId": process_id, "code": CODE})
        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})

    def test_a_cancel_during_the_code_check_ends_the_login_whatever_the_code(self):
        process_id = self.initiate().json()["processId"]
        verify_code = self.main._verify_code

        async def cancelled_meanwhile(client, state, code):
            await self.main.cancel(self.main.CancelRequest(processId=process_id))
            await verify_code(client, state, code)

        self.fake.code_status = 400
        with mock.patch.object(self.main, "_verify_code", cancelled_meanwhile):
            wrong = self.post("/complete", {"processId": process_id, "code": "111111"})
        self.fake.code_status = 201
        right = self.post("/complete", {"processId": process_id, "code": CODE})
        for response in (wrong, right):
            self.assertEqual(response.status_code, 410)
            self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})

    def test_full_store_refuses_before_a_code_is_sent(self):
        with mock.patch.object(self.main._pending, "max_size", 0):
            response = self.initiate()
        self.assertEqual(response.status_code, 503)
        self.assertNotIn(("POST", "auth-nie.natixis.com", "/auth/v1/strongAuthentications"), self.fake.requests)


class ErrorCodeTest(SidecarTestCase):
    def assertDetail(self, response, status, code):
        self.assertEqual(response.status_code, status, response.text)
        self.assertEqual(response.json(), {"detail": code})

    def test_wrong_password(self):
        self.fake.password_status = 401
        self.assertDetail(self.initiate(), 401, "INVALID_CREDENTIALS")

    def test_unknown_email(self):
        self.fake.login_modes = {"items": []}
        self.assertDetail(self.initiate(), 401, "INVALID_CREDENTIALS")

    def test_passkey_only_account(self):
        self.fake.login_modes = {"items": [{"mode": "WEBAUTHN"}]}
        self.assertDetail(self.initiate(), 501, "MFA_TYPE_UNSUPPORTED")

    def test_no_supported_second_factor(self):
        self.fake.strong_modes["items"] = []
        self.assertDetail(self.initiate(), 501, "MFA_TYPE_UNSUPPORTED")

    def test_passkey_registration_is_put_off(self):
        self.fake.passkey_required = True
        response = self.login()
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(self.fake.skip_body, {"duration": "SHORT", "reason": "BY_USER"})
        self.assertIn("sessionState", response.json())

    def test_passkey_registration_that_cannot_be_put_off(self):
        for status, honoured in ((403, True), (201, False)):
            with self.subTest(skip_status=status, honoured=honoured):
                self.fake.passkey_required = True
                self.fake.skip_status = status
                self.fake.skip_honoured = honoured
                self.fake.skip_body = None
                self.assertDetail(self.login(), 502, "UPSTREAM_FORMAT_CHANGED")
                self.assertIsNotNone(self.fake.skip_body)

    def test_throttled_login(self):
        self.fake.password_status = 429
        self.assertDetail(self.initiate(), 429, "RATE_LIMITED")

    def test_wrong_code_can_be_retried(self):
        process_id = self.initiate().json()["processId"]
        self.fake.code_status = 400
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": "111111"}), 400, "INVALID_OTP")
        self.fake.code_status = 201
        response = self.post("/complete", {"processId": process_id, "code": CODE})
        self.assertEqual(response.status_code, 200, response.text)

    def test_too_many_wrong_codes_drop_the_attempt(self):
        process_id = self.initiate().json()["processId"]
        self.fake.code_status = 400
        for _ in range(self.main.MAX_CODE_ATTEMPTS - 1):
            self.assertDetail(self.post("/complete", {"processId": process_id, "code": "111111"}), 400, "INVALID_OTP")
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": "111111"}), 410,
                          "AUTH_ATTEMPT_EXPIRED")
        self.fake.code_status = 201
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": CODE}), 410, "AUTH_ATTEMPT_EXPIRED")

    def test_malformed_code(self):
        process_id = self.initiate().json()["processId"]
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": "abc"}), 400, "INVALID_OTP")

    def test_unknown_attempt(self):
        self.assertDetail(self.post("/complete", {"processId": "nope", "code": CODE}), 410, "AUTH_ATTEMPT_EXPIRED")

    def test_completed_attempt_cannot_be_reused(self):
        process_id = self.initiate().json()["processId"]
        self.post("/complete", {"processId": process_id, "code": CODE})
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": CODE}), 410, "AUTH_ATTEMPT_EXPIRED")

    def test_refused_refresh_token(self):
        session = self.login().json()["sessionState"]
        self.fake.token_status = 400
        self.assertDetail(self.post("/positions", {"sessionState": session}), 401, "SESSION_EXPIRED")

    def test_an_unusable_refresh_token_never_replaces_the_session(self):
        session = self.login().json()["sessionState"]
        for token in ("", "  ", "x" * 10_000):
            self.fake.returned_refresh_token = token
            self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_api_refuses_the_token(self):
        session = self.login().json()["sessionState"]
        self.fake.api_status = 401
        self.assertDetail(self.post("/positions", {"sessionState": session}), 401, "SESSION_EXPIRED")

    def test_incomplete_portfolio(self):
        session = self.login().json()["sessionState"]
        self.fake.savings["items"][0]["compartments"][0]["investmentOptions"].pop()
        self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "PORTFOLIO_INCOMPLETE")

    def test_login_page_changed(self):
        self.fake.authorize_html = "<html><body>maintenance</body></html>"
        self.assertDetail(self.initiate(), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_untrusted_saml_destination(self):
        self.fake.service_provider_url = "https://example.org/collect"
        process_id = self.initiate().json()["processId"]
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": CODE}), 502,
                          "UPSTREAM_FORMAT_CHANGED")

    def test_api_forbidden_is_not_an_expired_session(self):
        session = self.login().json()["sessionState"]
        self.fake.api_status = 403
        self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_fund_detail_refused_does_not_block_the_sync(self):
        session = self.login().json()["sessionState"]
        self.fake.fund_status = 401
        self.assertEqual(self.post("/positions", {"sessionState": session}).status_code, 200)

    def test_refused_authorization_code_is_an_expired_attempt(self):
        process_id = self.initiate().json()["processId"]
        self.fake.token_status = 400
        self.assertDetail(self.post("/complete", {"processId": process_id, "code": CODE}), 410,
                          "AUTH_ATTEMPT_EXPIRED")

    def test_non_object_json_is_format_changed(self):
        session = self.login().json()["sessionState"]
        self.fake.savings = ["not", "an", "object"]
        self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_the_route_deadline_after_a_failed_detail_still_answers_upstream_unavailable(self):
        # A failed detail must leave the request task as it found it: the route
        # deadline that fires afterwards still turns into the 502 contract error.
        session = self.login().json()["sessionState"]
        self.fake.detail_status = 503
        original = main._api_get

        async def slow_funds(client, token, path, params=None):
            if path.startswith("/fund/"):
                await asyncio.sleep(1)
            return await original(client, token, path, params)

        with mock.patch.object(main, "POSITIONS_DEADLINE_SECONDS", 0.3), \
                mock.patch.object(main, "_api_get", slow_funds):
            self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "UPSTREAM_UNAVAILABLE")

    def test_no_api_call_leaves_the_allowed_paths(self):
        # The last guard before the network, whatever built the path.
        employee = USERS_ME["id"]
        for path in (f"/saving/v1/employees/{employee}/../../auth/v3/users/me",
                     f"/saving/v1/employees/{employee}/savings/x",
                     f"/transaction/v1/employees/{employee}/investmentDemands/a%2F..",
                     f"/transaction/v1/employees/{employee}/investmentDemands/x\n",
                     "/fund/v1/funds/1?x=1",
                     "//evil.example/x",
                     "@evil.example/x",
                     "/auth/v3/users/me/"):
            with self.subTest(path=path):
                self.fake.requests.clear()

                async def call():
                    async with main._new_client() as client:
                        await main._api_get(client, ACCESS_TOKEN, path)

                with self.assertRaises(main.NatixisError) as caught:
                    asyncio.run(call())
                self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")
                self.assertEqual(self.fake.requests, [])

    def test_slow_login_gives_up_before_the_backend(self):
        async def slow(*_):
            await asyncio.sleep(1)

        with mock.patch.object(self.main, "ROUTE_DEADLINE_SECONDS", 0.05), \
                mock.patch.object(self.main, "_password_login", slow):
            self.assertDetail(self.initiate(), 502, "UPSTREAM_UNAVAILABLE")

    def test_upstream_server_error(self):
        session = self.login().json()["sessionState"]
        self.fake.api_status = 503
        self.assertDetail(self.post("/positions", {"sessionState": session}), 502, "UPSTREAM_UNAVAILABLE")

    def test_network_error(self):
        def unreachable(request):
            raise httpx.ConnectError("unreachable", request=request)

        self.fake.handle = unreachable
        self.assertDetail(self.initiate(), 502, "UPSTREAM_UNAVAILABLE")

    def test_invalid_session_state(self):
        self.assertDetail(self.post("/positions", {"sessionState": "{not json"}), 400, "INVALID_DATA")
        self.assertDetail(self.post("/positions", {"sessionState": '{"v": 1}'}), 400, "INVALID_DATA")

    def test_unexpected_failure(self):
        session = self.login().json()["sessionState"]
        with mock.patch.object(self.main, "collect_plans", side_effect=RuntimeError("boom")):
            self.assertDetail(self.post("/positions", {"sessionState": session}), 500, "INTERNAL_ERROR")


class LogHygieneTest(SidecarTestCase):
    """Nothing the saver typed and no token Natixis handed out reaches a log line."""

    SENSITIVE = (EMAIL, PASSWORD, CODE, CSRF, SAML_VALUE, AUTH_CODE, ACCESS_TOKEN, REFRESH_TOKEN, VERIFICATION_ID)

    def _capture_logs(self, fn):
        stream = io.StringIO()
        handler = logging.StreamHandler(stream)
        handler.setLevel(logging.DEBUG)
        loggers = [logging.getLogger(), logging.getLogger("natixis-auth"),
                   logging.getLogger("httpx"), logging.getLogger("httpcore")]
        levels = [lg.level for lg in loggers]
        for lg in loggers:
            lg.addHandler(handler)
            lg.setLevel(logging.DEBUG)
        try:
            result = fn()
        finally:
            for lg, level in zip(loggers, levels):
                lg.removeHandler(handler)
                lg.setLevel(level)
        return result, stream.getvalue()

    def test_no_sensitive_value_is_logged(self):
        def run():
            session = self.login().json()["sessionState"]
            self.post("/positions", {"sessionState": session})
            process_id = self.initiate().json()["processId"]
            self.fake.code_status = 400
            self.post("/complete", {"processId": process_id, "code": CODE})
            self.fake.token_status = 400
            self.post("/positions", {"sessionState": session})
            with mock.patch.object(self.main, "collect_plans", side_effect=RuntimeError(REFRESH_TOKEN)):
                self.fake.token_status = 200
                self.post("/positions", {"sessionState": session})
                self.fake.returned_refresh_token = "replacement-secret"
                rotated = self.post("/positions", {"sessionState": session})
                self.assertEqual(rotated.json()["collectionError"], "INTERNAL_ERROR")

        _, logged = self._capture_logs(run)
        self.assertTrue(logged, "the test captured no log at all")
        self.assertNotIn("replacement-secret", logged)
        for value in self.SENSITIVE:
            with self.subTest(value=value):
                self.assertNotIn(value, logged)

    def test_login_step_rejections_log_sanitized_error_codes(self):
        body_secret = "upstream-message-must-not-be-logged"
        cases = [
            ("login modes", "/auth/v1/authenticationModes/search", False, 403, "LOGIN_MODES_DENIED", 401, "INVALID_CREDENTIALS", "initiate", False),
            ("password", "/auth/v1/authenticate", False, 403, "PASSWORD_BLOCKED", 401, "INVALID_CREDENTIALS", "initiate", False),
            ("password", "/auth/v1/authenticate", False, 418, "PASSWORD_UNEXPECTED", 502, "UPSTREAM_FORMAT_CHANGED", "initiate", False),
            ("second factor check", "/auth/v1/multiFactorsAuthenticate", False, 403, "MFA_CHECK_DENIED", 502, "UPSTREAM_FORMAT_CHANGED", "initiate", False),
            ("second factor modes", "/auth/v1/strongAuthenticationModes", False, 403, "MODES_FORBIDDEN", 502, "UPSTREAM_FORMAT_CHANGED", "initiate", False),
            ("code request", "/auth/v1/strongAuthentications", False, 403, "OTP_CHANNEL_DISABLED", 502, "UPSTREAM_FORMAT_CHANGED", "initiate", False),
            ("code check", "/auth/v1/strongAuthentications/attempt-1/verifications", False, 400, "invalid_code", 400, "INVALID_OTP", "complete", False),
            ("code check", "/auth/v1/strongAuthentications/attempt-1/verifications", False, 202, "UNEXPECTED_OK", 502, "UPSTREAM_FORMAT_CHANGED", "complete", False),
            ("second factor", "/auth/v1/multiFactorsAuthenticate", True, 403, "MFA_SESSION_REJECTED", 502, "UPSTREAM_FORMAT_CHANGED", "complete", False),
            ("profile check", "/auth/v1/profiles/me/verifications", False, 403, "PROFILE_BLOCKED", 502, "UPSTREAM_FORMAT_CHANGED", "complete", False),
            ("passkey registration skip", "/auth/v1/profiles/me/webauthnRegistrations/CURRENT/skip", False, 403, "SKIP_REFUSED", 502, "UPSTREAM_FORMAT_CHANGED", "complete", True),
        ]
        for step, target_path, need_strong, up_status, up_code, wire_status, wire_detail, route, need_passkey in cases:
            with self.subTest(step=step, status=up_status):
                self.fake.passkey_required = need_passkey
                self.fake.idp_override = None
                process_id = self.initiate().json()["processId"] if route == "complete" else None

                def override(request, path, tp=target_path, ns=need_strong, st=up_status, uc=up_code):
                    if path == tp and (not ns or "strong-authentication" in request.headers):
                        return httpx.Response(st, json={"errors": [{"code": uc, "message": body_secret}]})
                    return None

                self.fake.idp_override = override
                response, logged = self._capture_logs(
                    lambda r=route, pid=process_id: self.initiate() if r == "initiate"
                    else self.post("/complete", {"processId": pid, "code": CODE})
                )
                self.assertEqual(response.status_code, wire_status)
                self.assertEqual(response.json(), {"detail": wire_detail})
                self.assertIn(f"{step} answered {up_status} codes=[{up_code}]", logged)
                self.assertNotIn(body_secret, logged)
                for secret in self.SENSITIVE:
                    self.assertNotIn(secret, logged)

        # Unhonoured passkey skip logs the retried profile check's error code.
        self.fake.idp_override = None
        self.fake.passkey_required = True
        self.fake.skip_honoured = False
        response, logged = self._capture_logs(self.login)
        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertIn("profile check answered 403 codes=[WEBAUTHN_REGISTRATION_REQUIRED]", logged)

    def test_error_code_sanitization_and_empty_omission(self):
        max_len = "A" * 64
        too_long = "B" * 65
        dirty = httpx.Response(403, json={"errors": [
            {"code": ""}, {"code": "has space"}, {"code": "has-hyphen"}, {"code": "saver@example.org"},
            {"code": "line1\nline2"}, {"code": "TRAILING\n"}, {"code": "caf\u00e9"}, {"code": too_long},
            {"code": max_len}, {"code": "CODE_2"}, {"code": "CODE_3"}, {"code": "CODE_4"},
            {"code": "CODE_5"}, {"code": "CODE_6_DROPPED"},
        ]})
        msg = self.main._status_message("profile check", dirty)
        self.assertEqual(msg, f"profile check answered 403 codes=[{max_len}, CODE_2, CODE_3, CODE_4, CODE_5]")
        for empty in (httpx.Response(403, text="not json"), httpx.Response(403, json=[]),
                      httpx.Response(403, json={"errors": "bad"}), httpx.Response(403, json={"errors": [{"code": "bad-code"}]})):
            self.assertEqual(self.main._status_message("profile check", empty), "profile check answered 403")

    def test_multi_company_login_with_company_number(self):
        self.fake.expected_company_number = 420001
        # Missing companyNumber -> 401 INVALID_CREDENTIALS (not MFA_TYPE_UNSUPPORTED)
        missing = self.post("/initiate", {"email": EMAIL, "password": PASSWORD})
        self.assertEqual(missing.status_code, 401)
        self.assertEqual(missing.json(), {"detail": "INVALID_CREDENTIALS"})

        # Wrong companyNumber -> 401 INVALID_CREDENTIALS, never logged
        wrong, logged = self._capture_logs(
            lambda: self.post("/initiate", {"email": EMAIL, "password": PASSWORD, "companyNumber": 987654321})
        )
        self.assertEqual(wrong.status_code, 401)
        self.assertEqual(wrong.json(), {"detail": "INVALID_CREDENTIALS"})
        self.assertNotIn("987654321", logged)

        # Valid integer companyNumber -> retries search with integer and proceeds to SMS code
        self.fake.mode_searches.clear()
        ok = self.post("/initiate", {"email": EMAIL, "password": PASSWORD, "companyNumber": 420001})
        self.assertEqual(ok.status_code, 200, ok.text)
        self.assertEqual(ok.json()["mfaType"], "SMS")
        self.assertEqual(
            self.fake.mode_searches,
            [
                {"emailOrServerCode": EMAIL},
                {"emailOrServerCode": EMAIL, "companyNumber": 420001},
            ],
        )
        # Complete flow still finishes cleanly
        completed = self.post("/complete", {"processId": ok.json()["processId"], "code": CODE})
        self.assertEqual(completed.status_code, 200, completed.text)

    def test_invalid_company_number_values_are_rejected(self):
        for bad in ("420001", 0, -5, True, 12.5, 10**15):
            with self.subTest(bad=bad):
                res = self.post("/initiate", {"email": EMAIL, "password": PASSWORD, "companyNumber": bad})
                self.assertEqual(res.status_code, 400)
                self.assertEqual(res.json(), {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
