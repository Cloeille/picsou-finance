"""The sidecar's own logic without a browser: the session signal, the stored state, the page
links it follows and the portfolio reads. Synthetic keys, tokens and figures only."""

import asyncio
import json
import os
import unittest
from unittest.mock import patch

from fastapi import HTTPException
from fastapi.testclient import TestClient

import main
from main import (
    RESTORED_MARKER,
    SITE,
    SessionCollector,
    _decode_session,
    _encode_session,
    _new_browser,
    _Reader,
    _restore_script,
    app,
    on_base,
    open_reader,
    openapi_base,
    read_accounts,
)

GATEWAY = "https://gateway.saxobank.com/openapi"
RELAY = f"{SITE}/oapi"


class FakeRequest:
    def __init__(self, headers):
        self.headers = headers


class FakeResponse:
    def __init__(self, url, status=200, headers=None):
        self.url = url
        self.status = status
        self.request = FakeRequest(headers or {})


class FakePage:
    """Answers the in-page fetch with canned bodies, keyed by URL."""

    def __init__(self, answers):
        self.answers = answers
        self.calls = []

    async def evaluate(self, _script, args):
        url, authorization, _timeout = args
        self.calls.append((url, authorization))
        status, body = self.answers.get(url, (404, ""))
        return {"status": status, "text": body if isinstance(body, str) else json.dumps(body)}


def run(coroutine):
    return asyncio.run(coroutine)


class SessionCollectorTest(unittest.TestCase):
    def test_a_bearer_call_signs_in_and_gives_its_base_and_header(self):
        collector = SessionCollector()
        collector._on_response(FakeResponse(f"{GATEWAY}/root/v1/sessions/capabilities",
                                            headers={"authorization": "Bearer t1"}))
        self.assertTrue(collector.signed_in)
        self.assertEqual(collector.base, GATEWAY)
        self.assertEqual(collector.authorization, "Bearer t1")
        collector._on_response(FakeResponse(f"{GATEWAY}/port/v1/balances/me",
                                            headers={"authorization": "Bearer t2"}))
        self.assertEqual(collector.authorization, "Bearer t2")

    def test_the_login_pages_own_calls_never_sign_in(self):
        collector = SessionCollector()
        for url in (f"{SITE}/oapi/platform/v1/maintenance/notices", f"{SITE}/oapi/tradingplatform/log",
                    f"{SITE}/am/json/realms/root/realms/dca/authenticate", "https://evil.example/port/v1/x"):
            collector._on_response(FakeResponse(url))
        collector._on_response(FakeResponse(f"{GATEWAY}/port/v1/clients/me", status=401,
                                            headers={"authorization": "Bearer t"}))
        self.assertFalse(collector.signed_in)

    def test_the_portfolio_is_read_where_a_portfolio_call_succeeded_not_where_the_last_bearer_went(self):
        collector = SessionCollector()
        collector._on_response(FakeResponse(f"{GATEWAY}/port/v1/balances/me",
                                            headers={"authorization": "Bearer t1"}))
        collector._on_response(FakeResponse(f"{SITE}/oapi/tradingplatform/log",
                                            headers={"authorization": "Bearer t2"}))
        self.assertEqual(collector.candidate_bases(), [GATEWAY, RELAY])
        self.assertEqual(collector.authorization, "Bearer t2")
        self.assertEqual(collector.bearer_targets,
                         {"gateway.saxobank.com/openapi/port 200", "www.saxoinvestor.fr/oapi/tradingplatform 200"})

    def test_without_a_portfolio_call_the_gateway_is_tried_before_the_relay(self):
        collector = SessionCollector()
        collector._on_response(FakeResponse(f"{SITE}/oapi/tradingplatform/log",
                                            headers={"authorization": "Bearer t"}))
        self.assertTrue(collector.signed_in)
        self.assertEqual(collector.candidate_bases(), [GATEWAY, RELAY])

    def test_a_cookie_session_on_the_relay_signs_in_without_a_header(self):
        collector = SessionCollector()
        collector._on_response(FakeResponse(f"{SITE}/oapi/port/v1/clients/me"))
        self.assertEqual(collector.base, f"{SITE}/oapi")
        self.assertIsNone(collector.authorization)


class LinksTest(unittest.TestCase):
    def test_bases_and_page_links_stay_on_saxo(self):
        self.assertEqual(openapi_base(f"{GATEWAY}/port/v1/x"), GATEWAY)
        self.assertIsNone(openapi_base(f"{GATEWAY}x/port"))
        nxt = f"{GATEWAY}/port/v1/positions?$skip=500"
        self.assertEqual(on_base(GATEWAY, nxt), nxt)
        self.assertEqual(on_base(GATEWAY, "/openapi/port/v1/positions?$skip=500"), nxt)
        for link in ("https://evil.example/openapi/port", f"{GATEWAY}x/y", "//evil.example/openapi/x",
                     "/sim/openapi/port"):
            self.assertIsNone(on_base(GATEWAY, link), link)

    def test_a_link_in_the_gateways_form_is_read_through_the_relay_the_platform_uses(self):
        expected = f"{RELAY}/port/v1/positions?$skip=500"
        self.assertEqual(on_base(RELAY, f"{GATEWAY}/port/v1/positions?$skip=500"), expected)
        self.assertEqual(on_base(RELAY, "/openapi/port/v1/positions?$skip=500"), expected)
        self.assertEqual(on_base(RELAY, "/oapi/port/v1/positions?$skip=500"), expected)


class RestoreScriptTest(unittest.TestCase):
    def test_restores_once_on_the_platforms_top_level_document_only(self):
        script = _restore_script({"token": "t\"'</script>"})
        self.assertIn("window.top !== window", script)
        self.assertIn(json.dumps(SITE), script)
        self.assertIn(json.dumps(RESTORED_MARKER), script)
        self.assertIn(json.dumps({"token": "t\"'</script>"}), script)


class FakeBrowser:
    def __init__(self):
        self.closed = False

    async def new_context(self, **_kwargs):
        raise RuntimeError("storage state refused")

    async def close(self):
        self.closed = True


class FakePlaywright:
    def __init__(self, browser):
        self.chromium = self
        self._browser = browser

    async def launch(self, **_kwargs):
        return self._browser


class BrowserSlotTest(unittest.TestCase):
    def test_a_context_that_fails_to_open_releases_its_slot_and_browser(self):
        browser = FakeBrowser()
        before = main._browsers
        with self.assertRaises(RuntimeError):
            run(_new_browser(FakePlaywright(browser), {"cookies": []}, {}))
        self.assertEqual(main._browsers, before)
        self.assertTrue(browser.closed)


class SessionStateTest(unittest.TestCase):
    def test_round_trips_cookies_and_session_storage(self):
        raw = _encode_session({"cookies": [], "origins": []}, {"k": "v"})
        self.assertEqual(_decode_session(raw), ({"cookies": [], "origins": []}, {"k": "v"}))

    def test_an_unreadable_state_is_invalid_data(self):
        for broken in ("not-json", "[]", '{"sessionStorage": {}}', '{"storageState": {}, "sessionStorage": {"k": 1}}'):
            with self.assertRaises(HTTPException) as raised:
                _decode_session(broken)
            self.assertEqual(raised.exception.detail, "INVALID_DATA")


def portfolio_answers(positions_page=None, **extra):
    query = "ClientKey=ck-1&AccountKey=ak-eur"
    positions = f"{GATEWAY}/port/v1/positions?{query}&FieldGroups=PositionBase%2CPositionView%2CDisplayAndFormat&%24top=500"
    answers = {
        f"{GATEWAY}/port/v1/clients/me": (200, {"ClientKey": "ck-1"}),
        f"{GATEWAY}/port/v1/accounts/me": (200, {"Data": [
            {"AccountKey": "ak-eur", "AccountId": "9000001", "Currency": "EUR", "Active": True},
            {"AccountKey": "ak-usd", "AccountId": "9000002", "Currency": "USD", "Active": True},
            {"AccountKey": "ak-old", "AccountId": "9000003", "Currency": "EUR", "Active": False},
        ]}),
        f"{GATEWAY}/port/v1/balances?{query}": (200, {"CashBalance": 250.5}),
        positions: (200, positions_page or {"Data": [{
            "PositionBase": {"AssetType": "Etf", "Status": "Open", "Amount": 3},
            "PositionView": {"MarketValueInBaseCurrency": 1500.3},
            "DisplayAndFormat": {"Symbol": "CW8:xpar", "Description": "Synthetic World ETF", "Currency": "EUR"},
        }]}),
    }
    answers.update(extra)
    return answers, positions


class ReadAccountsTest(unittest.TestCase):
    def test_reads_the_active_eur_accounts_with_the_platforms_header(self):
        answers, _ = portfolio_answers()
        page = FakePage(answers)
        accounts = run(read_accounts(_Reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual([a["externalId"] for a in accounts], ["ak-eur"])
        self.assertEqual(str(accounts[0]["balanceEur"]), "1750.8")
        self.assertTrue(all(auth == "Bearer t1" for _, auth in page.calls))
        self.assertFalse(any("ak-usd" in url or "ak-old" in url for url, _ in page.calls))

    def test_a_next_page_off_the_gateway_is_never_requested(self):
        answers, positions = portfolio_answers({"Data": [], "__next": "https://evil.example/openapi/x"})
        page = FakePage(answers)
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_Reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")
        self.assertFalse(any("evil.example" in url for url, _ in page.calls))

    def test_a_refused_session_is_session_expired(self):
        page = FakePage({f"{GATEWAY}/port/v1/clients/me": (401, "")})
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_Reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "SESSION_EXPIRED")

    def test_a_base_without_the_portfolio_gives_way_to_the_next(self):
        answers, _ = portfolio_answers()
        answers[f"{RELAY}/port/v1/clients/me"] = (404, "")
        collector = SessionCollector()
        collector.port_base = RELAY
        collector.authorization = "Bearer t1"
        page = FakePage(answers)
        reader, client = run(open_reader(page, collector))
        self.assertEqual(reader.base, GATEWAY)
        self.assertEqual(client["ClientKey"], "ck-1")
        accounts = run(read_accounts(reader, client))
        self.assertEqual([a["externalId"] for a in accounts], ["ak-eur"])

    def test_no_base_serving_the_portfolio_is_a_format_change(self):
        collector = SessionCollector()
        with self.assertRaises(HTTPException) as raised:
            run(open_reader(FakePage({}), collector))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")

    def test_a_forbidden_read_is_an_outage_not_an_ended_session(self):
        page = FakePage({f"{GATEWAY}/port/v1/clients/me": (403, "<html>Access Denied</html>")})
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_Reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")

    def test_no_eur_account_is_an_incomplete_portfolio(self):
        page = FakePage({
            f"{GATEWAY}/port/v1/clients/me": (200, {"ClientKey": "ck-1"}),
            f"{GATEWAY}/port/v1/accounts/me": (200, {"Data": [{"AccountKey": "k", "Currency": "USD"}]}),
        })
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_Reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "PORTFOLIO_INCOMPLETE")


class RoutesTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"})
        key.start()
        self.addCleanup(key.stop)

    def post(self, path, body):
        with TestClient(app) as client:
            return client.post(path, json=body, headers={"X-Picsou-Sidecar-Key": "test-key"})

    def test_an_unknown_attempt_is_expired(self):
        response = self.post("/complete", {"processId": "nope", "code": "123456"})
        self.assertEqual(response.status_code, 410)
        self.assertEqual(response.json(), {"detail": "AUTH_ATTEMPT_EXPIRED"})

    def test_a_malformed_code_or_body_never_reaches_the_browser(self):
        self.assertEqual(self.post("/complete", {"processId": "p", "code": "12ab"}).json(),
                         {"detail": "INVALID_OTP"})
        self.assertEqual(self.post("/initiate", {"login": "", "password": "x"}).json(),
                         {"detail": "INVALID_DATA"})
        self.assertEqual(self.post("/accounts", {"sessionState": "not-json"}).json(),
                         {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
