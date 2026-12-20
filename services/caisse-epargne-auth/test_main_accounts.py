"""HTTP-level tests for the Caisse d'Epargne sidecar: /token-check and /accounts.

The bank is played by `httpx.MockTransport` (see test_replay.FakeBank); no
network, no real credentials, no bank data. The shared-key contract is in
test_sidecar_auth.py.
"""

import asyncio
import copy
import io
import json
import logging
import os
import unittest
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient

import main
from bpce import fetcher, replay
from test_fetcher import DATA_HOST, FIXTURES, LOAN_ID, FakeCE, default_pages
from test_replay import (
    ALL_SECRETS,
    SECRET_TOKEN,
    FakeBank,
    make_params,
    make_state,
)

TEST_KEY = "caisse-epargne-sidecar-test-key"
HEADERS = {"X-Picsou-Sidecar-Key": TEST_KEY}


class KeyBoundaryTest(unittest.TestCase):
    """What the shared key guards here: no unauthenticated call reaches the bank."""

    def setUp(self):
        key = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY})
        key.start()
        self.addCleanup(key.stop)
        self.client = TestClient(main.app)

    def test_wrong_key_never_reaches_the_bank(self):
        bank = FakeBank()
        with patch.object(main, "_TRANSPORT", bank.transport()), self.client as client:
            client.post(
                "/token-check",
                json={"sessionState": make_state()},
                headers={"X-Picsou-Sidecar-Key": "wrong-key"},
            )

        self.assertEqual(bank.requests, [])

    def test_authorized_request_reaches_validation_without_a_challenge(self):
        with self.client as client:
            response = client.post("/token-check", json={}, headers=HEADERS)

        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_SESSION_STATE"})
        self.assertNotIn("WWW-Authenticate", response.headers)



class TokenCheckTest(unittest.TestCase):
    def setUp(self):
        self.key_patch = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY})
        self.key_patch.start()
        self.addCleanup(self.key_patch.stop)
        self.cache_patch = patch.object(main, "_token_cache", replay.TokenCache(main.SITE))
        self.cache_patch.start()
        self.addCleanup(self.cache_patch.stop)

    def check(self, bank: FakeBank, body=None, *, raw: str | None = None):
        payload = {"sessionState": make_state()} if body is None else body
        with patch.object(main, "_TRANSPORT", bank.transport()), TestClient(main.app) as client:
            if raw is not None:
                return client.post("/token-check", content=raw, headers=HEADERS)
            return client.post("/token-check", json=payload, headers=HEADERS)

    def test_happy_path_returns_ok_and_expires_in_only(self):
        bank = FakeBank(expires_in=267)

        response = self.check(bank)

        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json(), {"ok": True, "expiresIn": 267})
        self.assertEqual(len(bank.requests), 4)

    def test_saml_status_other_than_success_is_session_expired(self):
        response = self.check(FakeBank(authn_status="AUTHENTICATION_FAILED"))

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def test_empty_authn_body_is_session_expired(self):
        response = self.check(FakeBank(authn_body=b""))

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def test_non_allow_listed_action_is_an_upstream_error_with_no_further_request(self):
        bank = FakeBank(action="https://evil.example.com/dacswebssoissuer/AuthnRequestServlet")

        response = self.check(bank)

        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_ERROR"})
        self.assertEqual(bank.paths(), ["/api/oauth/v2/authorize"])

    def test_upstream_failures_are_upstream_errors(self):
        for bank in (FakeBank(token_http=500, token_body=b""), FakeBank(authorize_body=b"nope")):
            with self.subTest(bank=bank):
                response = self.check(bank)
                self.assertEqual(response.status_code, 502)
                self.assertEqual(response.json(), {"detail": "UPSTREAM_ERROR"})

    def test_invalid_session_states_are_400_without_any_bank_request(self):
        bank = FakeBank()
        good = json.loads(make_state())
        bodies = (
            {},
            {"sessionState": ""},
            {"sessionState": 5},
            {"sessionState": "{"},
            {"sessionState": json.dumps({"cookies": [], "authorizeParams": good["authorizeParams"]})},
            {"sessionState": make_state(), "extra": 1},
        )
        for body in bodies:
            with self.subTest(body=body):
                response = self.check(bank, body)
                self.assertEqual(response.status_code, 400)
                self.assertEqual(response.json(), {"detail": "INVALID_SESSION_STATE"})
        response = self.check(bank, raw="not json at all")
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json(), {"detail": "INVALID_SESSION_STATE"})
        self.assertEqual(bank.requests, [])

    def test_token_is_cached_between_calls_but_never_returned(self):
        bank = FakeBank(expires_in=267)

        first = self.check(bank)
        second = self.check(bank)

        self.assertEqual(len(bank.requests), 4)  # second call served from memory
        self.assertEqual(second.status_code, 200)
        self.assertLessEqual(second.json()["expiresIn"], first.json()["expiresIn"])
        self.assertNotIn("access_token", second.text)
        self.assertNotIn("accessToken", second.text)

    def test_unexpected_exceptions_are_a_generic_500_without_detail(self):
        async def boom(*args, **kwargs):
            raise RuntimeError("leak " + ALL_SECRETS[0])

        with patch.object(main._token_cache, "get", boom), TestClient(
            main.app, raise_server_exceptions=False
        ) as client:
            response = client.post(
                "/token-check", json={"sessionState": make_state()}, headers=HEADERS
            )

        self.assertEqual(response.status_code, 500)
        self.assertEqual(response.json(), {"detail": "INTERNAL_ERROR"})
        for secret in ALL_SECRETS:
            self.assertNotIn(secret, response.text)

    def test_no_secret_in_any_response_body_or_captured_log(self):
        stream = io.StringIO()
        handler = logging.StreamHandler(stream)
        handler.setLevel(logging.DEBUG)
        root = logging.getLogger()
        old_level = root.level
        root.addHandler(handler)
        root.setLevel(logging.DEBUG)
        bodies = []
        try:
            scenarios = (
                FakeBank(),
                FakeBank(),  # served from the cache the second time
                FakeBank(authn_status="AUTHENTICATION_FAILED"),
                FakeBank(authn_body=b""),
                FakeBank(action="https://evil.example.com/x"),
                FakeBank(token_http=500, token_body=b"token=" + b"access-token-secret-EEEE"),
            )
            for index, bank in enumerate(scenarios):
                if index == 1:
                    self.check(scenarios[0])  # warm the cache with the first bank
                    bodies.append(self.check(scenarios[0]).text)
                    continue
                state = make_state() if index == 0 else make_state(
                    cookies=[{"name": "SSO", "value": f"cookie-secret-AAAA-{index}", "domain": ".caisse-epargne.fr", "path": "/"}]
                )
                bodies.append(self.check(bank, {"sessionState": state}).text)
            bodies.append(self.check(FakeBank(), {"sessionState": "{" + ALL_SECRETS[0]}).text)
        finally:
            root.removeHandler(handler)
            root.setLevel(old_level)

        rendered = stream.getvalue() + "\n".join(bodies)
        for secret in ALL_SECRETS + ("id-token-secret-GGGG", "cookie-secret-AAAA-"):
            self.assertNotIn(secret, rendered)
        for word in ("login_hint", "SAMLRequest", "SAMLResponse", "code_verifier", "Bearer"):
            self.assertNotIn(word, rendered)

class AccountsEndpointTest(unittest.TestCase):
    def setUp(self):
        self.key_patch = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY})
        self.key_patch.start()
        self.addCleanup(self.key_patch.stop)
        self.cache_patch = patch.object(main, "_token_cache", replay.TokenCache(main.SITE))
        self.cache_patch.start()
        self.addCleanup(self.cache_patch.stop)

    def accounts(self, ce: FakeCE, body=None, *, headers=HEADERS, raise_exc=True):
        payload = {"sessionState": make_state()} if body is None else body
        with patch.object(main, "_TRANSPORT", ce.transport()), TestClient(
            main.app, raise_server_exceptions=raise_exc
        ) as client:
            return client.post("/accounts", json=payload, headers=headers)

    def test_unauthenticated_request_is_challenged_and_never_reaches_the_bank(self):
        ce = FakeCE()

        response = self.accounts(ce, headers={})

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "UNAUTHORIZED"})
        self.assertEqual(ce.bank.requests, [])
        self.assertEqual(ce.data_requests, [])

    def test_happy_path_returns_the_contract_with_decimal_strings(self):
        ce = FakeCE()

        response = self.accounts(ce)

        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertEqual(set(body), {"accounts", "unsupported", "unavailable"})
        # Synthesis order: a card follows its parent contract.
        self.assertEqual([a["externalId"] for a in body["accounts"]], ["1001", "2001", "1002"])
        self.assertEqual(body["accounts"][0]["balance"], "1234.56")
        self.assertEqual(body["accounts"][1]["kind"], "CARD")
        self.assertEqual(len(body["accounts"][0]["transactions"]), 4)
        self.assertEqual(len(ce.bank.requests), 4)  # the OAuth chain ran once
        for request in ce.data_requests:
            self.assertEqual(request.url.host, DATA_HOST)
        self.assertNotIn(SECRET_TOKEN, response.text)

    def test_refreshes_before_a_long_read_and_reports_only_verified_cookie_changes(self):
        now = 0
        ce = FakeCE()
        handle = ce.bank.handle

        def rotating(request):
            response = handle(request)
            if request.url.path.endswith("/token") and now:
                response.headers["Set-Cookie"] = "SSO=rotated; Domain=caisse-epargne.fr; Path=/; Secure"
            return response

        ce.bank.handle = rotating
        with patch.object(main, "_token_cache", replay.TokenCache(main.SITE, clock=lambda: now)):
            self.assertNotIn("sessionState", self.accounts(ce).json())
            now = 267 - main.ACCOUNTS_DEADLINE_SECONDS - 1
            self.assertNotIn("sessionState", self.accounts(ce).json())
            self.assertEqual(len(ce.bank.requests), 4)
            now += 1
            result = self.accounts(ce).json()
            self.assertEqual(len(ce.bank.requests), 8)
            self.assertIn("accounts", result)
            changed = json.loads(make_state())
            changed["cookies"][0]["value"] = "rotated"
            self.assertEqual(json.loads(result["sessionState"]), changed)
            self.assertNotIn(SECRET_TOKEN, json.dumps(result))
            again = self.accounts(ce, {"sessionState": result["sessionState"]})
            self.assertEqual(again.status_code, 200)
            self.assertEqual(len(ce.bank.requests), 8)

    def test_a_cookie_received_before_a_refusal_or_invalid_token_is_never_saved(self):
        for ce in (FakeCE(token_http=503), FakeCE(synthesis_http=401)):
            handle = ce.bank.handle

            def rotating(request):
                response = handle(request)
                response.headers["Set-Cookie"] = "SSO=untrusted; Domain=caisse-epargne.fr; Path=/"
                return response

            ce.bank.handle = rotating
            with self.subTest(ce=ce):
                response = self.accounts(ce)
                self.assertIn(response.status_code, (401, 502))
                self.assertNotIn("sessionState", response.json())
                self.assertNotIn("untrusted", response.text)

    def test_the_token_cache_is_shared_with_token_check(self):
        ce = FakeCE()

        self.accounts(ce)
        self.accounts(ce)

        self.assertEqual(len(ce.bank.requests), 4)  # second call served from the cache

    def test_invalid_session_state_is_400_without_any_request(self):
        ce = FakeCE()
        for body in ({}, {"sessionState": ""}, {"sessionState": "{"}, {"sessionState": make_state(), "x": 1}):
            with self.subTest(body=body):
                response = self.accounts(ce, body)
                self.assertEqual(response.status_code, 400)
                self.assertEqual(response.json(), {"detail": "INVALID_SESSION_STATE"})
        self.assertEqual(ce.bank.requests, [])
        self.assertEqual(ce.data_requests, [])

    def test_dead_sso_session_is_session_expired(self):
        ce = FakeCE(authn_status="AUTHENTICATION_FAILED")
        response = self.accounts(ce)

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})
        self.assertEqual(len(ce.bank.requests), 2)  # authorize + failed SSO, once
        self.assertEqual(ce.data_requests, [])

    def test_401_on_a_data_call_is_session_expired(self):
        for ce in (FakeCE(synthesis_http=401), FakeCE(tx_http=401)):
            with self.subTest(ce=ce):
                response = self.accounts(ce)
                self.assertEqual(response.status_code, 401)
                self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def flaky_first_data_call(self, ce: FakeCE, after_first_401=None) -> httpx.MockTransport:
        """The first data-host request gets a 401 (stale cached token); the rest are normal."""
        state = {"failed": False}

        def handler(request: httpx.Request) -> httpx.Response:
            if request.url.host == DATA_HOST and not state["failed"]:
                state["failed"] = True
                ce.data_requests.append(request)
                if after_first_401 is not None:
                    after_first_401()
                return httpx.Response(401)
            return ce.handle(request)

        return httpx.MockTransport(handler)

    def post_accounts(self, transport: httpx.MockTransport):
        with patch.object(main, "_TRANSPORT", transport), TestClient(main.app) as client:
            return client.post("/accounts", json={"sessionState": make_state()}, headers=HEADERS)

    def test_a_first_401_evicts_the_token_and_the_replay_runs_once_more(self):
        ce = FakeCE()
        handle = ce.bank.handle
        replacements = iter(("first", "latest"))

        def rotating(request):
            response = handle(request)
            if request.url.path.endswith("/token"):
                response.headers["Set-Cookie"] = f"SSO={next(replacements)}; Domain=caisse-epargne.fr; Path=/"
            return response

        ce.bank.handle = rotating

        response = self.post_accounts(self.flaky_first_data_call(ce))

        self.assertEqual(response.status_code, 200)
        self.assertEqual(len(ce.bank.requests), 8)  # the chain ran twice: initial + after eviction
        self.assertIn("SSO=first", ce.bank.requests[5].headers["cookie"])
        self.assertEqual(json.loads(response.json()["sessionState"])["cookies"][0]["value"], "latest")
        self.assertEqual(len(response.json()["accounts"]), 3)

    def test_a_second_401_is_session_expired_after_exactly_one_retry(self):
        ce = FakeCE(synthesis_http=401)

        response = self.accounts(ce)

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})
        self.assertEqual(len(ce.bank.requests), 8)  # one retry, never a loop

    def test_a_401_followed_by_a_dead_sso_session_is_session_expired(self):
        ce = FakeCE()
        transport = self.flaky_first_data_call(
            ce, after_first_401=lambda: setattr(ce.bank, "authn_status", "AUTHENTICATION_FAILED")
        )

        response = self.post_accounts(transport)

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})

    def test_a_401_followed_by_an_upstream_outage_is_upstream_unavailable(self):
        ce = FakeCE()
        transport = self.flaky_first_data_call(
            ce, after_first_401=lambda: setattr(ce.bank, "token_http", 500)
        )

        response = self.post_accounts(transport)

        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})

    def test_the_overall_deadline_returns_upstream_unavailable_without_partial_result(self):
        ce = FakeCE()

        async def slow(request: httpx.Request) -> httpx.Response:
            if request.url.host == DATA_HOST:
                await asyncio.sleep(5)
            return ce.handle(request)

        with patch.object(main, "ACCOUNTS_DEADLINE_SECONDS", 0.05):
            response = self.post_accounts(httpx.MockTransport(slow))

        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})
        self.assertNotIn("accounts", response.text)

    def products_ce(self, **kwargs) -> FakeCE:
        # Isolate the second loan OAuth chain here; the complete PER HTTP flow has
        # its own insurer-routing fixture in test_per_main.py.
        synthesis = copy.deepcopy(FIXTURES["synthesis_products"])
        synthesis["items"] = [
            item for item in synthesis["items"]
            if item["identity"]["productFamilyPFM"]["code"] != "4"
        ]
        return FakeCE(synth=synthesis, **kwargs)

    def test_a_loan_gets_its_detail_through_the_second_oauth_chain(self):
        ce = self.products_ce()

        response = self.accounts(ce)

        self.assertEqual(response.status_code, 200)
        by_id = {a["externalId"]: a for a in response.json()["accounts"]}
        self.assertEqual(by_id[LOAN_ID]["loan"]["durationMonths"], 48)
        self.assertEqual(by_id[LOAN_ID]["loan"]["interestRate"], "0.03")
        self.assertIsNone(by_id["1001"]["loan"])
        # Two chains: the main token, then the personal-loan one.
        self.assertEqual(len(ce.bank.requests), 8)
        client_ids = [
            r.url.params.get("client_id") for r in ce.bank.requests if r.url.path.endswith("/authorize")
        ]
        self.assertEqual(client_ids, [make_params()["client_id"], dict(main.LOAN_CHAIN.overrides)["client_id"]])
        self.assertEqual(len(ce.loan_requests()), 1)

    def test_both_tokens_are_served_from_the_cache_on_the_next_call(self):
        ce = self.products_ce()

        self.accounts(ce)
        self.accounts(ce)

        self.assertEqual(len(ce.bank.requests), 8)

    def test_no_loan_contract_never_mints_the_loan_token(self):
        ce = FakeCE()

        self.accounts(ce)

        self.assertEqual(len(ce.bank.requests), 4)

    def test_a_failed_loan_detail_still_imports_the_rest(self):
        response = self.accounts(self.products_ce(loan_http=503))

        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertNotIn(LOAN_ID, {a["externalId"] for a in body["accounts"]})
        self.assertIn("1001", {a["externalId"] for a in body["accounts"]})
        self.assertEqual(
            body["unavailable"],
            [{"externalId": LOAN_ID, "kind": "LOAN", "code": "UPSTREAM_UNAVAILABLE"}],
        )

    def test_a_401_on_the_loan_detail_evicts_both_tokens_and_retries_once(self):
        ce = self.products_ce(loan_http=401)

        response = self.accounts(ce)

        self.assertEqual(response.status_code, 401)
        self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})
        self.assertEqual(len(ce.bank.requests), 16)  # both chains, twice: one retry, no loop

    def test_the_default_deadline_is_below_the_backend_120_seconds_timeout(self):
        self.assertEqual(main.ACCOUNTS_DEADLINE_SECONDS, 100)

    def test_upstream_failures_are_upstream_unavailable(self):
        for ce in (FakeCE(synthesis_http=503), FakeCE(tx_http=500), FakeCE(token_http=500, token_body=b"")):
            with self.subTest(ce=ce), patch.object(main, "_token_cache", replay.TokenCache(main.SITE)):
                response = self.accounts(ce)
                self.assertEqual(response.status_code, 502)
                self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})

    def test_parse_error_is_format_changed_and_never_partial(self):
        pages = default_pages()
        pages["1001"][0]["data"][0]["amount"] = "not-a-number"

        response = self.accounts(FakeCE(pages=pages))

        self.assertEqual(response.status_code, 502)
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertNotIn("accounts", response.text)

    def test_unexpected_exceptions_are_a_generic_500(self):
        async def boom(*args, **kwargs):
            raise RuntimeError("leak " + ALL_SECRETS[0])

        with patch.object(fetcher, "fetch_import", boom):
            response = self.accounts(FakeCE(), raise_exc=False)

        self.assertEqual(response.status_code, 500)
        self.assertEqual(response.json(), {"detail": "INTERNAL_ERROR"})
        self.assertNotIn(ALL_SECRETS[0], response.text)

    def test_no_value_in_any_response_or_captured_log(self):
        stream = io.StringIO()
        handler = logging.StreamHandler(stream)
        handler.setLevel(logging.DEBUG)
        root = logging.getLogger()
        old_level = root.level
        root.addHandler(handler)
        root.setLevel(logging.DEBUG)
        bad = default_pages()
        bad["1001"][0]["data"][0]["amount"] = "secret-amount-string"
        bodies = []
        try:
            bodies.append(self.accounts(FakeCE()).text.replace("FAKE", "").replace("1234.56", ""))
            for ce in (FakeCE(pages=bad), FakeCE(tx_http=401), FakeCE(synthesis_http=500)):
                bodies.append(self.accounts(ce).text)
        finally:
            root.removeHandler(handler)
            root.setLevel(old_level)

        rendered = stream.getvalue() + "\n".join(bodies)
        for value in ALL_SECRETS + ("FAKE ACHAT", "FAKE CPT", "1234.56", "secret-amount-string", "Bearer"):
            self.assertNotIn(value, rendered)


class OutOfScopeEndpointsTest(unittest.TestCase):
    """Logout and any password-taking route other than /initiate are not implemented.

    `/initiate` and `/complete` are the browser login (test_main_login.py).
    """

    def test_these_endpoints_do_not_exist(self):
        with patch.dict(os.environ, {"APP_SIDECAR_API_KEY": TEST_KEY}), TestClient(main.app) as client:
            for path in ("/logout", "/login", "/password"):
                with self.subTest(path=path):
                    response = client.post(path, json={}, headers=HEADERS)
                    self.assertEqual(response.status_code, 404)
        paths = {route.path for route in main.app.routes}
        self.assertTrue({"/health", "/token-check", "/accounts", "/initiate", "/complete"} <= paths)


if __name__ == "__main__":
    unittest.main()
