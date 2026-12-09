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
from saxo_parser import SaxoFormatError
from main import (
    RESTORED_MARKER,
    SITE,
    SessionCollector,
    _decode_session,
    _encode_session,
    _new_browser,
    _Reader,
    _close_resources,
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


class SlotWatchingBrowser:
    """Records how many browser slots were taken at the moment it was closed."""

    def __init__(self):
        self.slots_at_close = None

    async def close(self):
        self.slots_at_close = main._browsers


class BrowserSlotTest(unittest.TestCase):
    def test_a_context_that_fails_to_open_releases_its_slot_and_browser(self):
        browser = FakeBrowser()
        before = main._browsers
        with self.assertRaises(RuntimeError):
            run(_new_browser(FakePlaywright(browser), {"cookies": []}, {}))
        self.assertEqual(main._browsers, before)
        self.assertTrue(browser.closed)

    def test_the_slot_is_freed_only_once_the_browser_is_closed(self):
        async def scenario():
            await main._acquire_browser_slot()
            held = main._browsers
            browser = SlotWatchingBrowser()
            await _close_resources(None, browser, None)
            return held, browser.slots_at_close, main._browsers

        held, at_close, after = run(scenario())
        self.assertEqual(at_close, held)
        self.assertEqual(after, held - 1)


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
        f"{GATEWAY}/port/v1/balances?{query}": (200, {"Currency": "EUR", "CashBalance": 250.5,
                                                      "NonMarginPositionsValue": 1500.3}),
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

    def test_only_an_absent_or_null_next_link_ends_the_feed(self):
        for link in ("", "  ", 7, {"href": "x"}, False):
            answers, _ = portfolio_answers({"Data": [], "__next": link})
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_Reader(FakePage(answers), GATEWAY, None)))
            self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED", link)

    def test_a_feed_shorter_than_its_count_is_an_incomplete_portfolio(self):
        answers, positions = portfolio_answers()
        body = json.loads(json.dumps(answers[positions][1]))
        for count, detail in ((2, "PORTFOLIO_INCOMPLETE"), ("1", "UPSTREAM_FORMAT_CHANGED"),
                              (True, "UPSTREAM_FORMAT_CHANGED")):
            answers[positions] = (200, {**body, "__count": count, "__next": None})
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_Reader(FakePage(answers), GATEWAY, None)))
            self.assertEqual(raised.exception.detail, detail, count)
        answers[positions] = (200, {**body, "__count": 1})
        self.assertEqual(len(run(read_accounts(_Reader(FakePage(answers), GATEWAY, None)))), 1)

    def test_pages_are_followed_on_the_same_collection_only(self):
        answers, positions = portfolio_answers()
        line = answers[positions][1]["Data"][0]
        nxt = f"{positions}&$skip=1"
        answers[positions] = (200, {"Data": [line], "__count": 2, "__next": nxt})
        answers[nxt] = (200, {"Data": [line], "__count": 2})
        answers[f"{GATEWAY}/port/v1/balances?ClientKey=ck-1&AccountKey=ak-eur"][1]["NonMarginPositionsValue"] = 3000.6
        accounts = run(read_accounts(_Reader(FakePage(answers), GATEWAY, None)))
        self.assertEqual(len(accounts[0]["positions"]), 2)
        answers[positions] = (200, {"Data": [line], "__next": f"{GATEWAY}/port/v1/orders?$skip=1"})
        page = FakePage(answers)
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_Reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")
        self.assertFalse(any("/orders" in url for url, _ in page.calls))

    def test_an_account_row_that_cannot_be_classified_fails_the_read(self):
        for row, error in (("not-an-account", HTTPException), ({"AccountKey": "k", "Active": True}, SaxoFormatError)):
            answers, _ = portfolio_answers()
            answers[f"{GATEWAY}/port/v1/accounts/me"] = (200, {"Data": [row]})
            with self.assertRaises(error):
                run(read_accounts(_Reader(FakePage(answers), GATEWAY, None)))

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

    def test_only_a_404_gives_way_to_the_next_base(self):
        for answer in ((400, ""), (200, "not json"), (200, [])):
            answers, _ = portfolio_answers()
            answers[f"{RELAY}/port/v1/clients/me"] = answer
            collector = SessionCollector()
            collector.port_base = RELAY
            page = FakePage(answers)
            with self.assertRaises(HTTPException) as raised:
                run(open_reader(page, collector))
            self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED", answer)
            self.assertFalse(any(url.startswith(GATEWAY) for url, _ in page.calls), answer)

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

    def park(self, process_id, attempts=0):
        state = {"page": object(), "context": object(), "collector": SessionCollector(), "mfaType": "OTP",
                 "created_at": __import__("time").time(), "codeAttempts": attempts}
        run(main._pending.put_or_raise(process_id, state))
        self.addCleanup(lambda: run(main._pending.take(process_id)))
        return state

    def browser_answers(self, accepted_code):
        """Patches the browser steps: the page signs in for `accepted_code`, else keeps its code field."""
        typed = []

        async def submit(_page, code):
            typed.append(code)

        async def signed_in(_page, _collector, _deadline):
            return typed[-1] == accepted_code

        async def code_field(_page):
            return object()

        async def nothing(*_args):
            return False

        async def session(_page, _context):
            return "{}"

        async def no_dispose(_state):
            return None

        for name, fake in (("_submit_code", submit), ("_await_sign_in", signed_in), ("_otp_input", code_field),
                           ("_login_error_visible", nothing), ("_capture_diagnostics", nothing),
                           ("_session_state", session), ("_dispose_pending_state", no_dispose)):
            patcher = patch.object(main, name, fake)
            patcher.start()
            self.addCleanup(patcher.stop)
        return typed

    def test_a_wrong_code_keeps_the_attempt_for_a_second_try(self):
        typed = self.browser_answers("123456")
        headers = {"X-Picsou-Sidecar-Key": "test-key"}
        # One client for both calls: closing the app disposes every parked attempt.
        with TestClient(app) as client:
            self.park("p-retry")
            wrong = client.post("/complete", json={"processId": "p-retry", "code": "000000"}, headers=headers)
            self.assertEqual((wrong.status_code, wrong.json()), (401, {"detail": "INVALID_OTP"}))
            self.assertIn("p-retry", main._pending)
            right = client.post("/complete", json={"processId": "p-retry", "code": "123456"}, headers=headers)
            self.assertEqual((right.status_code, right.json()), (200, {"sessionState": "{}"}))
        self.assertEqual(typed, ["000000", "123456"])
        self.assertNotIn("p-retry", main._pending)

    def test_the_last_allowed_wrong_code_disposes_the_attempt(self):
        self.browser_answers("123456")
        self.park("p-last", attempts=main.MAX_CODE_ATTEMPTS - 1)
        wrong = self.post("/complete", {"processId": "p-last", "code": "000000"})
        # Not INVALID_OTP: that would keep the panel on a code form whose attempt is gone.
        self.assertEqual((wrong.status_code, wrong.json()), (410, {"detail": "AUTH_ATTEMPT_EXPIRED"}))
        self.assertNotIn("p-last", main._pending)

    def login_page(self, code_after=None):
        """Patches the browser for /initiate: the login form is filled and submitted, then the
        page shows a code field once `code_after` seconds have passed (never when None)."""
        closed = []

        class Field:
            def __init__(self, page):
                self.page = page

            async def fill(self, _value):
                return None

            async def click(self, **_kwargs):
                self.page.submitted = True

        class LoginPage:
            url = f"{SITE}/login/"
            submitted = False

            async def goto(self, *_args, **_kwargs):
                return None

        page = LoginPage()

        class Context:
            async def new_page(self):
                return page

        class Starter:
            async def start(self):
                return object()

        async def new_browser(_pw, *_args):
            return object(), Context(), SessionCollector()

        async def wait_visible(_page, _selectors, _timeout):
            return Field(page)

        async def first_visible(_page, selectors):
            if selectors is main.PASSWORD_SELECTORS and page.submitted:
                return None
            return Field(page)

        async def code_field(_page):
            if code_after is None:
                return None
            await asyncio.sleep(code_after)
            return Field(page)

        async def nothing(*_args):
            return False

        async def close(*resources):
            closed.append(resources)

        for name, fake in (("async_playwright", lambda: Starter()), ("_new_browser", new_browser),
                           ("_wait_for_visible", wait_visible), ("_first_visible", first_visible),
                           ("_dismiss_consent", nothing), ("_otp_input", code_field),
                           ("_app_prompt_visible", nothing), ("_login_error_visible", nothing),
                           ("_await_sign_in", nothing), ("_capture_diagnostics", nothing),
                           ("_close_resources", close)):
            patcher = patch.object(main, name, fake)
            patcher.start()
            self.addCleanup(patcher.stop)
        return closed

    def test_the_second_factor_wait_ends_with_the_initiation_budget(self):
        self.login_page(code_after=None)
        with patch.object(main, "INITIATE_BUDGET_SECONDS", 0.3), patch.object(main, "MFA_PROMPT_TIMEOUT_SECONDS", 30):
            started = __import__("time").monotonic()
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
            elapsed = __import__("time").monotonic() - started
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertLess(elapsed, 5, "the 30 s prompt wait must stop at the 0.3 s budget")

    def test_a_second_factor_shown_after_the_budget_is_never_parked(self):
        closed = self.login_page(code_after=0.2)
        with patch.object(main, "INITIATE_BUDGET_SECONDS", 0.1):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertEqual(len(closed), 1, "the browser is closed, not handed to the pending store")

    def test_a_malformed_code_or_body_never_reaches_the_browser(self):
        self.assertEqual(self.post("/complete", {"processId": "p", "code": "12ab"}).json(),
                         {"detail": "INVALID_OTP"})
        self.assertEqual(self.post("/initiate", {"login": "", "password": "x"}).json(),
                         {"detail": "INVALID_DATA"})
        self.assertEqual(self.post("/accounts", {"sessionState": "not-json"}).json(),
                         {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
