"""The sidecar's own logic without a browser: the session signal, the stored state, the page
links it follows and the portfolio reads. Synthetic keys, tokens and figures only."""

import asyncio
import json
import os
import unittest
from unittest.mock import AsyncMock, patch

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
    def __init__(self, headers, sent_at):
        self.headers = headers
        self.timing = {"startTime": sent_at}


class FakeResponse:
    def __init__(self, url, status=200, headers=None, sent_at=1.0):
        self.url = url
        self.status = status
        self.request = FakeRequest(headers or {}, sent_at)


def _reader(page, base, authorization):
    collector = SessionCollector()
    collector.authorization = authorization
    return _Reader(page, base, collector)


class FakePage:
    """Answers the in-page fetch with canned bodies, keyed by URL."""

    def __init__(self, answers):
        self.answers = answers
        self.calls = []

    async def evaluate(self, _script, args):
        url, authorization, _timeout = args
        self.calls.append((url, authorization))
        status, body, *retry_after = self.answers.get(url, (404, ""))
        answer = {"status": status, "text": body if isinstance(body, str) else json.dumps(body)}
        return {**answer, "hasRetryAfter": retry_after[0]} if retry_after else answer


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

    def test_a_late_answer_to_an_older_call_never_brings_its_token_back(self):
        collector = SessionCollector()
        for token, sent_at in (("t1", 10.0), ("t2", 30.0), ("t1", 20.0)):
            collector._on_response(FakeResponse(f"{GATEWAY}/port/v1/balances/me", sent_at=sent_at,
                                                headers={"authorization": f"Bearer {token}"}))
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
    def setUp(self):
        slots = patch.object(main, "_browsers", 0)
        slots.start()
        self.addCleanup(slots.stop)

    def start_driver(self, start):
        """Runs `_start_driver` with a driver whose start is `start(caller)`, then the closings."""
        async def scenario():
            class Starter:
                async def start(_self):
                    return await start(caller)

            with patch.object(main, "async_playwright", lambda: Starter()):
                caller = asyncio.create_task(main._start_driver(main.time.monotonic() + 10))
                outcome = (await asyncio.gather(caller, return_exceptions=True))[0]
                await asyncio.gather(*main._closings)
            return outcome

        return run(scenario())

    def test_a_context_that_fails_to_open_closes_its_browser(self):
        browser = FakeBrowser()
        with self.assertRaises(RuntimeError):
            run(_new_browser(FakePlaywright(browser), {"cookies": []}, {}))
        self.assertTrue(browser.closed)

    def test_a_started_driver_keeps_its_slot_for_the_caller_to_free(self):
        driver = AsyncMock()

        async def start(_caller):
            return driver

        self.assertIs(self.start_driver(start), driver)
        self.assertEqual(main._browsers, 1)
        driver.stop.assert_not_awaited()
        run(_close_resources(None, None, driver))
        self.assertEqual(main._browsers, 0)
        driver.stop.assert_awaited_once()

    def test_a_driver_that_fails_to_start_frees_its_slot(self):
        async def start(_caller):
            raise OSError("synthetic")

        self.assertIsInstance(self.start_driver(start), OSError)
        self.assertEqual(main._browsers, 0)

    def test_a_driver_ready_as_its_caller_is_cancelled_is_stopped_once(self):
        driver = AsyncMock()

        async def start(caller):
            caller.cancel()
            return driver

        self.assertIsInstance(self.start_driver(start), asyncio.CancelledError)
        driver.stop.assert_awaited_once()
        self.assertEqual(main._browsers, 0)

    def test_no_driver_is_started_past_the_capacity(self):
        started = []

        async def start(_caller):
            started.append(True)

        main._browsers = main.MAX_CONCURRENT_BROWSERS
        refused = self.start_driver(start)
        self.assertEqual((refused.status_code, refused.detail), (503, "UPSTREAM_UNAVAILABLE"))
        self.assertEqual((started, main._browsers), ([], main.MAX_CONCURRENT_BROWSERS))

    def test_the_slot_is_freed_only_once_the_browser_is_closed(self):
        async def scenario():
            await main._acquire_browser_slot()
            browser = SlotWatchingBrowser()
            await _close_resources(None, browser, AsyncMock())
            return browser.slots_at_close, main._browsers

        self.assertEqual(run(scenario()), (1, 0))

    def test_a_slow_close_outlives_the_answer_and_keeps_its_slot_until_it_is_done(self):
        async def scenario():
            release = asyncio.Event()

            class SlowBrowser:
                async def close(self):
                    await release.wait()

            await main._acquire_browser_slot()
            held = main._browsers
            await main._close_by(_close_resources(None, SlowBrowser(), AsyncMock()), main.time.monotonic())
            while_closing, closings = main._browsers, list(main._closings)
            release.set()
            await asyncio.gather(*closings)
            return held, while_closing, main._browsers, len(closings)

        held, while_closing, after, closings = run(scenario())
        self.assertEqual((while_closing, after, closings), (held, held - 1, 1))


class AwaitSignInTest(unittest.TestCase):
    def wait(self, url, *, code_field=False, app_prompt=False, interrupted=False):
        """Waits for a sign-in on a page at `url`; returns the outcome and the pages opened.
        `interrupted`: opening the platform fails because the site navigates by itself."""
        collector = SessionCollector()
        opened = []

        class Page:
            def __init__(self):
                self.url = url

            async def goto(self, target, **_kwargs):
                opened.append(target)
                if interrupted:
                    asyncio.get_running_loop().call_later(0.1, setattr, collector, "base", GATEWAY)
                    raise main.PlaywrightError("interrupted by another navigation")
                collector.base = GATEWAY

        async def scenario():
            return await main._await_sign_in(Page(), collector, main.time.monotonic() + 5.8)

        with (patch.object(main, "REOPEN_SECONDS", 5.7),
              patch.object(main, "_otp_input", AsyncMock(return_value=object() if code_field else None)),
              patch.object(main, "_app_prompt_visible", AsyncMock(return_value=app_prompt))):
            return run(scenario()), opened

    def test_a_login_that_ended_elsewhere_opens_the_platform_once(self):
        self.assertEqual(self.wait(f"{SITE}/welcome"), (True, [main.APP_URL]))

    def test_an_interrupted_opening_still_waits_for_the_sign_in(self):
        self.assertEqual(self.wait(f"{SITE}/welcome", interrupted=True), (True, [main.APP_URL]))

    def test_a_login_or_second_factor_screen_is_never_navigated_away(self):
        self.assertEqual(self.wait(f"{SITE}/login/code"), (False, []))
        self.assertEqual(self.wait(f"{SITE}/verify", code_field=True), (False, []))
        self.assertEqual(self.wait(f"{SITE}/verify", app_prompt=True), (False, []))


class SessionStateTest(unittest.TestCase):
    def test_the_capture_stops_at_its_deadline(self):
        class StuckContext:
            async def storage_state(self):
                await asyncio.sleep(30)

        class SettledPage:
            url = "https://other.example/"

            async def wait_for_load_state(self, _state, timeout):
                raise AssertionError(f"no time left to settle (timeout={timeout})")

        async def scenario():
            await main._session_state(SettledPage(), StuckContext(), main.time.monotonic() + 0.1)

        with self.assertRaises(HTTPException) as raised:
            run(scenario())
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")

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
            "PositionId": "p-1",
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
        accounts = run(read_accounts(_reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual([a["externalId"] for a in accounts], ["ak-eur"])
        self.assertEqual(str(accounts[0]["balanceEur"]), "1750.8")
        self.assertTrue(all(auth == "Bearer t1" for _, auth in page.calls))
        self.assertFalse(any("ak-usd" in url or "ak-old" in url for url, _ in page.calls))

    def test_a_next_page_off_the_gateway_is_never_requested(self):
        answers, positions = portfolio_answers({"Data": [], "__next": "https://evil.example/openapi/x"})
        page = FakePage(answers)
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")
        self.assertFalse(any("evil.example" in url for url, _ in page.calls))

    def test_only_an_absent_or_null_next_link_ends_the_feed(self):
        for link in ("", "  ", 7, {"href": "x"}, False):
            answers, _ = portfolio_answers({"Data": [], "__next": link})
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))
            self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED", link)

    def test_a_feed_shorter_than_its_count_is_an_incomplete_portfolio(self):
        answers, positions = portfolio_answers()
        body = json.loads(json.dumps(answers[positions][1]))
        for count, detail in ((2, "PORTFOLIO_INCOMPLETE"), ("1", "UPSTREAM_FORMAT_CHANGED"),
                              (True, "UPSTREAM_FORMAT_CHANGED")):
            answers[positions] = (200, {**body, "__count": count, "__next": None})
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))
            self.assertEqual(raised.exception.detail, detail, count)
        answers[positions] = (200, {**body, "__count": 1})
        self.assertEqual(len(run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))), 1)

    def test_pages_are_followed_on_the_same_collection_only(self):
        answers, positions = portfolio_answers()
        line = answers[positions][1]["Data"][0]
        nxt = f"{positions}&$skip=1"
        answers[positions] = (200, {"Data": [line], "__count": 2, "__next": nxt})
        answers[nxt] = (200, {"Data": [{**line, "PositionId": "p-2"}], "__count": 2})
        answers[f"{GATEWAY}/port/v1/balances?ClientKey=ck-1&AccountKey=ak-eur"][1]["NonMarginPositionsValue"] = 3000.6
        accounts = run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))
        self.assertEqual(len(accounts[0]["positions"]), 2)
        answers[positions] = (200, {"Data": [line], "__next": f"{GATEWAY}/port/v1/orders?$skip=1"})
        page = FakePage(answers)
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")
        self.assertFalse(any("/orders" in url for url, _ in page.calls))

    def two_pages(self, first_count, last_count):
        answers, positions = portfolio_answers()
        line = answers[positions][1]["Data"][0]
        nxt = f"{positions}&$skip=1"
        answers[positions] = (200, {"Data": [line], "__count": first_count, "__next": nxt})
        answers[nxt] = (200, {"Data": [{**line, "PositionId": "p-2"}], "__count": last_count})
        return run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))

    def test_a_count_given_by_any_page_holds_until_the_end_of_the_feed(self):
        for counts in ((3, None), (None, 3), (2, 3), (3, 2)):
            with self.assertRaises(HTTPException) as raised:
                self.two_pages(*counts)
            self.assertEqual(raised.exception.detail, "PORTFOLIO_INCOMPLETE", counts)
        for counts in ((2, None), (None, 2), (2, 2), (None, None)):
            self.assertEqual(len(self.two_pages(*counts)[0]["positions"]), 2, counts)

    def test_a_next_page_of_another_account_is_never_requested(self):
        answers, positions = portfolio_answers()
        line = answers[positions][1]["Data"][0]
        for link in (positions.replace("AccountKey=ak-eur", "AccountKey=ak-usd"),
                     positions.replace("&AccountKey=ak-eur", ""),
                     f"{positions}&AccountKey=ak-usd"):
            answers[positions] = (200, {"Data": [line], "__next": link})
            answers[link] = answers[positions] if link == positions else (200, {"Data": [line]})
            page = FakePage(answers)
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_reader(page, GATEWAY, None)))
            self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED", link)
            self.assertNotIn(link, [url for url, _ in page.calls])

    def test_each_call_carries_the_latest_bearer_the_platform_used(self):
        answers, _ = portfolio_answers()
        collector = SessionCollector()
        collector.port_base = GATEWAY
        collector.authorization = "Bearer t1"

        class RenewingPage(FakePage):
            async def evaluate(self, script, args):
                answer = await super().evaluate(script, args)
                collector.authorization = "Bearer t2"
                return answer

        page = RenewingPage(answers)
        reader, client = run(open_reader(page, collector))
        run(read_accounts(reader, client))
        self.assertEqual([auth for _, auth in page.calls], ["Bearer t1"] + ["Bearer t2"] * 3)

    def test_a_number_python_refuses_to_parse_is_a_format_change(self):
        page = FakePage({f"{GATEWAY}/port/v1/clients/me": (200, '{"ClientKey": 1' + "0" * 5000 + "}")})
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "UPSTREAM_FORMAT_CHANGED")

    def test_an_account_row_that_cannot_be_classified_fails_the_read(self):
        for row, error in (("not-an-account", HTTPException), ({"AccountKey": "k", "Active": True}, SaxoFormatError)):
            answers, _ = portfolio_answers()
            answers[f"{GATEWAY}/port/v1/accounts/me"] = (200, {"Data": [row]})
            with self.assertRaises(error):
                run(read_accounts(_reader(FakePage(answers), GATEWAY, None)))

    def test_a_refused_session_is_session_expired(self):
        page = FakePage({f"{GATEWAY}/port/v1/clients/me": (401, "")})
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_reader(page, GATEWAY, None)))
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
            run(read_accounts(_reader(page, GATEWAY, "Bearer t1")))
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")

    def test_only_a_brief_outage_known_without_retry_after_invites_a_second_read(self):
        # (status, Retry-After seen: None when the page could not see the headers, brief)
        for status, retry_after, brief in [(503, False, True), (502, False, True), (504, False, True),
                                           (503, None, False), (503, True, False), (429, False, False),
                                           (403, False, False), (500, False, False), (0, None, False)]:
            page = FakePage({f"{GATEWAY}/port/v1/clients/me": (status, "", retry_after)})
            with self.assertRaises(HTTPException) as raised:
                run(read_accounts(_reader(page, GATEWAY, "Bearer t1")))
            self.assertEqual((raised.exception.status_code, raised.exception.detail),
                             (502, "UPSTREAM_UNAVAILABLE"), status)
            self.assertEqual(bool(raised.exception.headers), brief, (status, retry_after))

    def test_no_eur_account_is_an_incomplete_portfolio(self):
        page = FakePage({
            f"{GATEWAY}/port/v1/clients/me": (200, {"ClientKey": "ck-1"}),
            f"{GATEWAY}/port/v1/accounts/me": (200, {"Data": [{"AccountKey": "k", "Currency": "USD"}]}),
        })
        with self.assertRaises(HTTPException) as raised:
            run(read_accounts(_reader(page, GATEWAY, None)))
        self.assertEqual(raised.exception.detail, "PORTFOLIO_INCOMPLETE")


class Clock:
    """Stands for the `time` module in main: moves only when told to."""

    def __init__(self):
        self.now = 0.0

    def monotonic(self):
        return self.now

    def time(self):
        return self.now

    def advance(self, seconds):
        self.now += seconds


class RoutesTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"})
        key.start()
        self.addCleanup(key.stop)
        # The fakes below close nothing: each test starts with every browser slot free.
        slots = patch.object(main, "_browsers", 0)
        slots.start()
        self.addCleanup(slots.stop)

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

        async def session(_page, _context, _deadline):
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

    def test_an_attempt_about_to_expire_is_not_offered_for_another_try(self):
        self.browser_answers("123456")
        almost = main.PENDING_TTL_SECONDS - main.RETRY_MIN_SECONDS_LEFT + 5
        for code in ("000000", None):
            self.park("p-old")["created_at"] -= almost
            late = self.post("/complete", {"processId": "p-old", "code": code})
            self.assertEqual((late.status_code, late.json()), (410, {"detail": "AUTH_ATTEMPT_EXPIRED"}), code)
            self.assertNotIn("p-old", main._pending)

    def test_a_screen_that_stops_answering_never_holds_an_answer_past_its_budget(self):
        clock = Clock()
        self.login_page()
        self.browser_answers("123456")
        looks = []
        shown = main._first_visible

        async def stuck(*_args):
            looks.append("started")
            try:
                await asyncio.sleep(30)
            except asyncio.CancelledError:
                looks.append("cancelled")
                raise

        async def late_submit(page, selectors):
            # The form is filled in time, with a moment left for the looks at the page that follow.
            if selectors is main.SUBMIT_SELECTORS:
                clock.now = main.INITIATE_BUDGET_SECONDS - 0.2
            return await shown(page, selectors)

        with (patch.object(main, "time", clock), patch.object(main, "_first_visible", late_submit),
              patch.object(main, "_await_sign_in", AsyncMock(return_value=False)),
              patch.object(main, "_otp_input", AsyncMock(return_value=None)),
              patch.object(main, "_login_error_visible", stuck), patch.object(main, "COMPLETE_BUDGET_SECONDS", 0.2)):
            for path, body in (("/initiate", {"login": "investor", "password": "pw"}),
                               ("/complete", {"processId": "p-stuck", "code": "123456"})):
                looks.clear()
                if path == "/complete":
                    self.park("p-stuck")
                response = self.post(path, body)
                self.assertEqual(looks, ["started", "cancelled"], path)
                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}), path)
        self.assertNotIn("p-stuck", main._pending)

    def login_page(self, show_code=None, on_poll=None, after_login=f"{SITE}/login/", until_started=None):
        """Patches the browser for /initiate: the login form is filled and submitted, then the
        page shows a code field after calling `show_code` (never when None), or the app prompt
        once `on_poll`, called at each look at the page, answers True. The submitted form leads to
        `after_login`; the pages opened are in `self.opened`."""
        closed = []
        self.opened = []
        self.driver = None

        class Field:
            def __init__(self, page):
                self.page = page

            async def fill(self, _value):
                return None

            async def click(self, **_kwargs):
                self.page.submitted = True
                self.page.url = after_login

        class LoginPage:
            url = f"{SITE}/login/"
            submitted = False

            async def goto(_self, target, **_kwargs):
                self.opened.append(target)
                # A real page always yields to the loop, which is when a time limit can stop it.
                await asyncio.sleep(0.01)

        page = self.page = LoginPage()

        class Context:
            async def new_page(self):
                return page

        class Starter:
            async def start(_self):
                if until_started is not None:
                    await until_started()
                self.driver = AsyncMock()
                return self.driver

        async def new_browser(_pw, *_args):
            return object(), Context(), SessionCollector()

        async def wait_visible(_page, _selectors, _timeout):
            return Field(page)

        async def first_visible(_page, selectors):
            if selectors is main.PASSWORD_SELECTORS and page.submitted:
                return None
            return Field(page)

        async def code_field(_page):
            if show_code is None:
                return None
            show_code()
            return Field(page)

        async def nothing(*_args):
            return False

        async def app_prompt(_page):
            return on_poll() if on_poll is not None else False

        async def close(*resources):
            closed.append(resources)

        for name, fake in (("async_playwright", lambda: Starter()), ("_new_browser", new_browser),
                           ("_wait_for_visible", wait_visible), ("_first_visible", first_visible),
                           ("_dismiss_consent", nothing), ("_otp_input", code_field),
                           ("_app_prompt_visible", app_prompt), ("_login_error_visible", nothing),
                           ("_await_sign_in", nothing), ("_capture_diagnostics", nothing),
                           ("_close_resources", close)):
            patcher = patch.object(main, name, fake)
            patcher.start()
            self.addCleanup(patcher.stop)
        return closed

    def polls(self, clock, shown_at=None):
        """An `on_poll` that takes five seconds a look, the prompt showing from `shown_at` on."""
        def look():
            clock.advance(5)
            return shown_at is not None and clock.now >= shown_at
        return look

    def test_the_second_factor_wait_ends_with_the_initiation_budget(self):
        clock = Clock()
        self.login_page(on_poll=self.polls(clock))
        with patch.object(main, "time", clock):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})
        self.assertLess(clock.now, main.INITIATE_BUDGET_SECONDS)

    def test_a_second_factor_slow_to_show_is_still_found_within_the_budget(self):
        clock = Clock()
        self.login_page(on_poll=self.polls(clock, shown_at=70))
        with patch.object(main, "time", clock):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json()["mfaType"]), (200, "APP_PUSH"))

    def test_a_late_second_factor_outside_the_login_pages_is_still_parked(self):
        clock = Clock()

        def look():
            # A slow login passes through another page, then reaches its second factor when opening
            # the platform is already due; the prompt takes two seconds to render.
            clock.advance(1)
            if clock.now >= 62:
                self.page.url = f"{SITE}/callback"
            if clock.now >= 63:
                self.page.url = f"{SITE}/verify"
            return clock.now >= 65

        self.login_page(on_poll=look)
        with patch.object(main, "time", clock):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json().get("mfaType")), (200, "APP_PUSH"))
        self.assertEqual(self.opened, [main.LOGIN_URL])

    def test_a_page_that_settles_without_a_second_factor_opens_the_platform_once(self):
        clock = Clock()
        looks = self.polls(clock)
        opened_at = []

        def look():
            if len(self.opened) == 2 and not opened_at:
                opened_at.append(clock.now)
            return looks()

        self.login_page(on_poll=look, after_login=f"{SITE}/welcome")
        with patch.object(main, "time", clock), patch.object(main, "REOPEN_SECONDS", 40):
            self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual(self.opened, [main.LOGIN_URL, main.APP_URL])
        sign_in_end = main.INITIATE_BUDGET_SECONDS - main.SESSION_CAPTURE_SECONDS
        self.assertGreaterEqual(opened_at[0], sign_in_end - 40)

    def test_a_driver_slow_to_start_is_not_waited_for_and_is_stopped_once_it_has(self):
        gate = {}

        async def until_released():
            # The limit only ends a route that waits for the start, wrongly.
            try:
                await asyncio.wait_for(gate["release"].wait(), 10)
            except TimeoutError:
                pass

        async def let_it_start():
            gate["release"].set()
            await asyncio.wait_for(asyncio.gather(*main._closings), 10)

        self.login_page(until_started=until_released)
        calls = (("/initiate", {"login": "investor", "password": "pw"}, "INITIATE_BUDGET_SECONDS",
                  main.SUBMIT_MIN_SECONDS_LEFT + 0.1),
                 ("/accounts", {"sessionState": _encode_session({"cookies": []}, {})},
                  "ACCOUNTS_BUDGET_SECONDS", 0.1))
        headers = {"X-Picsou-Sidecar-Key": "test-key"}
        with TestClient(app) as client:
            for path, body, budget, seconds in calls:
                gate["release"] = asyncio.Event()
                self.driver = None
                with patch.object(main, budget, seconds):
                    response = client.post(path, json=body, headers=headers)
                self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}), path)
                self.assertIsNone(self.driver, f"{path} waited for the driver")
                self.assertEqual(main._browsers, 1, "a start under way keeps its slot")
                client.portal.call(let_it_start)
                self.driver.stop.assert_awaited_once()
                self.assertEqual(main._browsers, 0)

    def test_a_driver_that_fails_to_start_is_an_internal_error_like_any_other(self):
        self.login_page()
        with patch.object(main, "async_playwright", side_effect=OSError("synthetic")):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json()), (500, {"detail": "INTERNAL_ERROR"}))

    def test_a_login_form_too_slow_to_answer_is_an_outage_and_nothing_is_typed(self):
        self.login_page()
        typed = []

        async def slow_form(_page, _selectors, _timeout):
            await asyncio.sleep(30)
            typed.append("identifier")

        with (patch.object(main, "_wait_for_visible", slow_form),
              patch.object(main, "INITIATE_BUDGET_SECONDS", main.SUBMIT_MIN_SECONDS_LEFT + 0.1)):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertEqual(typed, [])

    def test_a_portfolio_read_out_of_time_is_an_outage_and_closes_its_browser(self):
        closed = self.login_page()

        async def stuck(_self, _deadline):
            await asyncio.sleep(30)

        with (patch.object(main, "ACCOUNTS_BUDGET_SECONDS", 0.1),
              patch.object(SessionCollector, "wait_until", stuck)):
            response = self.post("/accounts", {"sessionState": _encode_session({"cookies": []}, {})})
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertEqual(len(closed), 1)

    def test_no_route_waits_for_a_slow_close_past_its_budget(self):
        self.login_page(show_code=None, on_poll=None)
        self.browser_answers("123456")
        gate = {}

        async def slow_close(*_resources):
            # Held until the answer is in; the limit only ends a route that waits for it, wrongly.
            try:
                await asyncio.wait_for(gate["release"].wait(), 10)
            except TimeoutError:
                pass
            gate["closed"].set()

        async def stuck(_self, _deadline):
            return False

        async def let_it_close():
            gate["release"].set()
            await asyncio.wait_for(gate["closed"].wait(), 10)

        headers = {"X-Picsou-Sidecar-Key": "test-key"}
        calls = (("/initiate", {"login": "investor", "password": "pw"}),
                 ("/complete", {"processId": "p-close", "code": "123456"}),
                 ("/accounts", {"sessionState": _encode_session({"cookies": []}, {})}))
        with (patch.object(main, "CLEANUP_GRACE_SECONDS", -1000), patch.object(main, "_close_resources", slow_close),
              patch.object(main, "_dispose_pending_state", slow_close), patch.object(SessionCollector, "wait_until", stuck),
              patch.object(main, "_wait_for_visible", AsyncMock(return_value=None)), TestClient(app) as client):
            self.park("p-close")
            for path, body in calls:
                gate.update(release=asyncio.Event(), closed=asyncio.Event())
                client.post(path, json=body, headers=headers)
                self.assertFalse(gate["closed"].is_set(), path)
                client.portal.call(let_it_close)

    def test_a_code_keeps_time_to_capture_the_session_it_opens(self):
        self.browser_answers("123456")
        clock = Clock()
        deadlines = {}

        async def signed_in(_page, _collector, deadline):
            deadlines["sign_in"] = deadline
            return True

        async def session(_page, _context, deadline):
            deadlines["capture"] = deadline
            return "{}"

        budget = main.SESSION_CAPTURE_SECONDS + 20
        with (patch.object(main, "_await_sign_in", signed_in), patch.object(main, "_session_state", session),
              patch.object(main, "COMPLETE_BUDGET_SECONDS", budget)):
            self.park("p-time")
            with patch.object(main, "time", clock):
                self.assertEqual(self.post("/complete", {"processId": "p-time", "code": "123456"}).status_code, 200)
        self.assertEqual(deadlines, {"sign_in": 20, "capture": budget})

    def test_the_pending_sweep_counts_against_the_initiation_budget(self):
        clock = Clock()
        self.login_page(on_poll=self.polls(clock))
        swept = []

        async def sweep():
            swept.append(clock.advance(main.INITIATE_BUDGET_SECONDS))

        with patch.object(main, "time", clock), patch.object(main._pending, "expire", sweep):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})
        self.assertIsNone(self.driver, "no driver is started without the time to use it")

    def test_a_second_factor_shown_after_the_budget_is_never_parked(self):
        clock = Clock()
        closed = self.login_page(show_code=lambda: clock.advance(main.INITIATE_BUDGET_SECONDS + 1))
        with patch.object(main, "time", clock):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))
        self.assertEqual(len(closed), 1, "the browser is closed, not handed to the pending store")

    def test_a_sign_in_without_a_second_factor_leaves_time_to_capture_its_session(self):
        clock = Clock()
        self.login_page(on_poll=self.polls(clock))
        deadlines = {}

        async def signed_in(_page, _collector, deadline):
            deadlines["sign_in"] = deadline
            return True

        async def session(_page, _context, deadline):
            deadlines["capture"] = deadline
            return "{}"

        with (patch.object(main, "time", clock),
              patch.object(main, "_await_sign_in", signed_in), patch.object(main, "_session_state", session)):
            response = self.post("/initiate", {"login": "investor", "password": "pw"})
        self.assertEqual(response.json()["sessionState"], "{}")
        budget = main.INITIATE_BUDGET_SECONDS
        self.assertEqual(deadlines, {"sign_in": budget - main.SESSION_CAPTURE_SECONDS, "capture": budget})

    def test_a_malformed_code_or_body_never_reaches_the_browser(self):
        self.assertEqual(self.post("/complete", {"processId": "p", "code": "12ab"}).json(),
                         {"detail": "INVALID_OTP"})
        self.assertEqual(self.post("/initiate", {"login": "", "password": "x"}).json(),
                         {"detail": "INVALID_DATA"})
        self.assertEqual(self.post("/accounts", {"sessionState": "not-json"}).json(),
                         {"detail": "INVALID_DATA"})


if __name__ == "__main__":
    unittest.main()
