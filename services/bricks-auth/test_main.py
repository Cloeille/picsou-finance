"""The page stays on Bricks, and a wrong code keeps the login open while a spent one closes it."""

import asyncio
import json
import os
import time
import unittest
from types import SimpleNamespace
from unittest.mock import AsyncMock, patch

from fastapi.testclient import TestClient
from picsou_sidecar import KEY_ENV, KEY_HEADER

import main

KEY = "test-key"


class AllowedUrlTest(unittest.TestCase):
    def test_bricks_and_the_cloudflare_challenge_are_allowed(self):
        for url in (
            "https://app.bricks.co/",
            "https://api.bricks.co/api/auth/get-session",
            "https://bricks.co/",
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/x",
        ):
            with self.subTest(url=url):
                self.assertTrue(main._is_allowed_url(url))

    def test_anything_else_is_refused(self):
        for url in (
            "http://app.bricks.co/",
            "https://app.bricks.co:8443/",
            "https://user:pw@app.bricks.co/",
            "https://@app.bricks.co/",
            "https://[app.bricks.co/",
            "https://evilbricks.co/",
            "https://bricks.co.example.com/",
            "https://example.com/?next=https://app.bricks.co/",
            "data:text/html,hi",
            "not a url",
        ):
            with self.subTest(url=url):
                self.assertFalse(main._is_allowed_url(url))


class Request:
    """Hashable by identity, like Playwright's Request (a SimpleNamespace is not)."""

    def __init__(self, url, redirected_from, resource_type, method="GET", navigation=False):
        self.url, self.redirected_from, self.resource_type = url, redirected_from, resource_type
        self.method, self.navigation, self.post_data = method, navigation, None

    def is_navigation_request(self):
        return self.navigation


def request(*urls, resource_type="fetch", method="GET", navigation=False):
    """A request whose redirect chain went through `urls`, in order."""
    hop = None
    for url in urls:
        hop = Request(url, hop, resource_type, method, navigation)
    return hop


class GuardTest(unittest.IsolatedAsyncioTestCase):
    """Firefox may not route every redirect hop: what went out is checked again afterwards."""

    def setUp(self):
        self.context = SimpleNamespace(close=AsyncMock())
        self.guard = main._Guard(self.context)

    async def routed(self, req):
        route = SimpleNamespace(request=req, abort=AsyncMock(), continue_=AsyncMock())
        await self.guard.route(route)
        # Exactly one of the two: a route that does neither stalls the browser's request.
        self.assertEqual(route.abort.await_count + route.continue_.await_count, 1)
        return "aborted" if route.abort.await_count else "continued"

    async def test_the_route_lets_bricks_through_and_drops_the_rest(self):
        self.assertEqual(await self.routed(request("https://api.bricks.co/x")), "continued")
        self.assertEqual(await self.routed(request("https://tracker.example/p.js")), "aborted")
        self.assertEqual(await self.routed(request("https://app.bricks.co/f.woff2", resource_type="font")), "aborted")
        hops = ["https://app.bricks.co/%d" % i for i in range(main.MAX_REDIRECTS + 2)]
        self.assertEqual(await self.routed(request(*hops)), "aborted")

    async def test_a_request_the_guard_refused_does_not_close_the_browser(self):
        # A write that would close the browser had it gone out.
        req = request("https://tracker.example/collect", method="POST")
        self.assertEqual(await self.routed(req), "aborted")
        self.guard.observe(req)
        self.assertIsNone(self.guard.closing)

    async def test_a_redirect_that_left_bricks_closes_the_browser(self):
        self.guard.observe(request(
            "https://api.bricks.co/x", "https://evil.example/", "https://api.bricks.co/y", navigation=True,
        ))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_a_write_that_slipped_past_the_route_closes_the_browser(self):
        self.guard.observe(request("https://tracker.example/collect", method="POST"))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_a_passive_third_party_script_that_slipped_past_the_route_is_only_logged(self):
        # Seen on a real login: Bricks' page loads static.cloudflareinsights.com/beacon.min.js.
        self.guard.observe(request("https://static.cloudflareinsights.com/beacon.min.js", resource_type="script"))
        self.assertIsNone(self.guard.closing)

    async def test_a_beacon_with_a_query_that_slipped_past_the_route_closes_the_browser(self):
        self.guard.observe(request("https://cdp-eu.customer.io/p?user=x", resource_type="image"))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_a_script_configured_by_its_query_is_only_logged(self):
        self.guard.observe(request("https://www.googletagmanager.com/gtm.js?id=GTM-X", resource_type="script"))
        self.assertIsNone(self.guard.closing)

    async def test_an_unreadable_request_is_judged_strictly(self):
        unreadable = Request("https://tracker.example/p.js", None, "script")
        del unreadable.method  # reading it raises, as on a closed page
        self.guard.observe(unreadable)
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_an_unparsable_hop_closes_the_browser(self):
        self.guard.observe(request("https://api.bricks.co/x", "https://[evil.example/", navigation=True))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_closing_an_already_closed_browser_raises_nothing(self):
        self.context.close.side_effect = main.PlaywrightError("Target closed")
        self.guard.observe(request("https://tracker.example/collect", method="POST"))
        await self.guard.closing

    async def test_a_chain_that_stayed_on_bricks_is_fine(self):
        self.guard.observe(request("https://app.bricks.co/", "https://api.bricks.co/x"))
        self.assertIsNone(self.guard.closing)

    async def test_guard_requests_closes_every_websocket(self):
        context = SimpleNamespace(
            route=AsyncMock(),
            route_web_socket=AsyncMock(),
            on=lambda _event, _listener: None,
        )
        await main._guard_requests(context)
        context.route_web_socket.assert_awaited_once()
        pattern, handler = context.route_web_socket.await_args.args
        self.assertEqual(pattern, "**/*")
        ws = SimpleNamespace(close=AsyncMock())
        closing = handler(ws)
        # Playwright awaits the handler only when it returns a coroutine; a Task would let
        # the mock open before the close.
        self.assertTrue(asyncio.iscoroutine(closing))
        await closing
        ws.close.assert_awaited_once()


class ChallengedCallTest(unittest.IsolatedAsyncioTestCase):
    """Cloudflare's challenge has no CORS header: the page sees a failed fetch, Playwright the 403."""

    class Page:
        def __init__(self, challenged):
            self.challenged, self.listeners = challenged, []

        def on(self, _event, listener):
            self.listeners.append(listener)

        def remove_listener(self, _event, listener):
            self.listeners.remove(listener)

        async def evaluate(self, _script, args):
            response = SimpleNamespace(url=args[0], headers={"cf-mitigated": "challenge"} if self.challenged else {})
            for listener in list(self.listeners):
                listener(response)
            raise main.PlaywrightError("TypeError: Failed to fetch")

    async def test_a_challenged_call_is_captcha_blocked(self):
        page = self.Page(challenged=True)
        with self.assertRaises(main.HTTPException) as caught:
            await main._call(page, "POST", main.SIGN_IN_PATH, {})
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (403, "CAPTCHA_BLOCKED"))
        self.assertEqual(page.listeners, [])

    async def test_a_resolved_challenged_call_is_captcha_blocked(self):
        class Page(self.Page):
            async def evaluate(self, _script, args):
                response = SimpleNamespace(url=args[0], headers={"cf-mitigated": "challenge"})
                for listener in list(self.listeners):
                    listener(response)
                return {"status": 403, "body": None, "parsed": False, "challenged": False}

        page = Page(challenged=True)
        with self.assertRaises(main.HTTPException) as caught:
            await main._call(page, "POST", main.VERIFY_OTP_PATH, {"code": "123456"})
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (403, "CAPTCHA_BLOCKED"))
        self.assertEqual(page.listeners, [])

    async def test_the_fetch_refuses_redirects_and_a_stalled_body_stays_a_timeout(self):
        scripts = []

        class Page(self.Page):
            async def evaluate(self, script, args):
                scripts.append(script)
                return {"timedOut": True}

        with self.assertRaises(main.HTTPException) as caught:
            await main._call(Page(challenged=False), "GET", main.SESSION_PATH)
        self.assertEqual(caught.exception.detail, "UPSTREAM_UNAVAILABLE")
        self.assertIn("redirect: 'error'", scripts[0])
        self.assertIn("if (controller.signal.aborted) throw e;", scripts[0])

    async def test_a_challenged_call_whose_body_stalls_is_captcha_blocked(self):
        class Page(self.Page):
            async def evaluate(self, _script, args):
                response = SimpleNamespace(url=args[0], headers={"cf-mitigated": "challenge"})
                for listener in list(self.listeners):
                    listener(response)
                return {"timedOut": True}

        page = Page(challenged=True)
        with self.assertRaises(main.HTTPException) as caught:
            await main._call(page, "POST", main.SIGN_IN_PATH, {})
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (403, "CAPTCHA_BLOCKED"))
        self.assertEqual(page.listeners, [])

    async def test_any_other_failed_fetch_stays_a_browser_error(self):
        page = self.Page(challenged=False)
        with self.assertRaises(main.PlaywrightError):
            await main._call(page, "POST", main.SIGN_IN_PATH, {})
        self.assertEqual(page.listeners, [])


class PastChallengeTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_reload_that_ends_the_challenge_is_waited_out(self):
        titles = AsyncMock(side_effect=["Just a moment...", main.PlaywrightError("context destroyed"), "Bricks"])
        with patch.object(main.asyncio, "sleep", AsyncMock()):
            self.assertTrue(await main._past_challenge(SimpleNamespace(title=titles, is_closed=lambda: False)))
        self.assertEqual(titles.await_count, 3)

    async def test_a_closed_page_is_a_browser_failure_not_a_challenge(self):
        titles = AsyncMock(side_effect=main.PlaywrightError("Target closed"))
        with self.assertRaises(main.PlaywrightError):
            await main._past_challenge(SimpleNamespace(title=titles, is_closed=lambda: True))
        self.assertEqual(titles.await_count, 1)


class SignedInTest(unittest.IsolatedAsyncioTestCase):
    """Only Bricks saying there is no session expires it: the member must then sign in again."""

    async def signed_in(self, status, body):
        with patch.object(main, "_call", AsyncMock(return_value=(status, body))):
            return await main._signed_in(object())

    async def test_a_live_session_is_signed_in(self):
        self.assertTrue(await self.signed_in(200, {"session": {"id": "s"}}))

    async def test_no_session_or_a_rejected_cookie_is_signed_out(self):
        for status, body in ((200, None), (200, {"session": None}), (401, None)):
            with self.subTest(status=status, body=body):
                self.assertFalse(await self.signed_in(status, body))

    async def test_a_non_json_page_is_not_an_expired_session(self):
        class Page(ChallengedCallTest.Page):
            def __init__(self, parsed):
                super().__init__(challenged=False)
                self.parsed = parsed

            async def evaluate(self, _script, _args):
                return {"status": 200, "body": None, "parsed": self.parsed}

        self.assertFalse(await main._signed_in(Page(parsed=True)))  # a JSON `null`
        with self.assertRaises(main.HTTPException) as caught:
            await main._signed_in(Page(parsed=False))  # an HTML page
        self.assertEqual(caught.exception.detail, "UPSTREAM_FORMAT_CHANGED")

    async def test_any_other_answer_is_not_an_expired_session(self):
        for status, body in ((404, None), (200, {"unexpected": True}), (403, {})):
            with self.subTest(status=status, body=body):
                with self.assertRaises(main.HTTPException) as caught:
                    await self.signed_in(status, body)
                self.assertEqual(caught.exception.detail, "UPSTREAM_FORMAT_CHANGED")


class OpenTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_stored_session_is_restored_from_its_cookies_only(self):
        context = SimpleNamespace(new_page=AsyncMock(return_value=SimpleNamespace(goto=AsyncMock())))
        browser = SimpleNamespace(new_context=AsyncMock(return_value=context))
        camoufox = SimpleNamespace(__aenter__=AsyncMock(return_value=browser))
        cookies = [{"name": "session", "value": "s", "domain": "api.bricks.co", "path": "/"}]
        with patch.object(main, "AsyncCamoufox", return_value=camoufox), \
                patch.object(main, "_guard_requests", AsyncMock()), \
                patch.object(main, "_past_challenge", AsyncMock(return_value=True)), \
                patch.object(main, "_acquire_browser_slot", AsyncMock()):
            await main._open({"cookies": cookies, "origins": [{"origin": main.APP_URL, "localStorage": []}]})
        self.assertEqual(browser.new_context.await_args.kwargs["storage_state"], {"cookies": cookies})


class SavedSessionTest(unittest.IsolatedAsyncioTestCase):
    async def test_only_the_cookies_are_saved(self):
        cookies = [{"name": "session", "value": "s", "domain": "api.bricks.co", "path": "/"}]
        context = SimpleNamespace(storage_state=AsyncMock(return_value={
            "cookies": cookies, "origins": [{"origin": main.APP_URL, "localStorage": [{"name": "k", "value": "v"}]}],
        }))
        self.assertEqual(json.loads(await main._session_state(context)), {"cookies": cookies})


class BrowserSlotTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_browser_that_fails_to_construct_frees_its_slot(self):
        with patch.object(main, "AsyncCamoufox", side_effect=RuntimeError("no display")), \
                self.assertRaises(RuntimeError):
            await main._open()
        self.assertEqual(main._browsers, 0)

    async def test_a_cancelled_close_finishes_before_the_slot_is_freed(self):
        await main._acquire_browser_slot()
        closing, release = asyncio.Event(), asyncio.Event()

        async def settle():
            release.set()
            await asyncio.gather(*main._closing)

        self.addAsyncCleanup(settle)  # a failed assertion must not leave the slot taken

        async def close():
            closing.set()
            await release.wait()

        context = SimpleNamespace(close=close)
        browser = SimpleNamespace(close=AsyncMock())
        camoufox = SimpleNamespace(__aexit__=AsyncMock())
        caller = asyncio.ensure_future(main._close_resources(context, browser, camoufox))
        await closing.wait()
        caller.cancel()  # the client hung up while the context was closing
        with self.assertRaises(asyncio.CancelledError):
            await caller
        self.assertEqual(main._browsers, 1)  # Firefox is still alive: its slot stays taken
        release.set()
        await asyncio.gather(*main._closing)
        browser.close.assert_awaited_once()
        camoufox.__aexit__.assert_awaited_once()
        self.assertEqual(main._browsers, 0)

    async def test_a_browser_that_does_not_exit_is_reported(self):
        await main._acquire_browser_slot()
        camoufox = SimpleNamespace(__aexit__=AsyncMock(side_effect=TimeoutError))
        with self.assertLogs(main.log, "WARNING") as logs:
            await main._close_resources(None, None, camoufox)
        self.assertTrue(any("may still be running" in line for line in logs.output))
        self.assertEqual(main._browsers, 0)

    async def test_a_second_browser_is_refused_while_one_runs(self):
        await main._acquire_browser_slot()
        self.addAsyncCleanup(main._release_browser_slot)
        with self.assertRaises(main.HTTPException) as caught:
            await main._acquire_browser_slot()
        self.assertEqual((caught.exception.status_code, caught.exception.detail), (503, "UPSTREAM_UNAVAILABLE"))


class SessionStateTest(unittest.TestCase):
    def test_a_storage_state_is_required(self):
        for raw in ("not json", "[]", '{"origins": []}', '{"cookies": "x"}'):
            with self.subTest(raw=raw), self.assertRaises(main.HTTPException) as caught:
                main._decode_session(raw)
            self.assertEqual(caught.exception.detail, "INVALID_SESSION_STATE")
        self.assertEqual(main._decode_session('{"cookies": [], "origins": []}'), {"cookies": [], "origins": []})


class RequestReprTest(unittest.TestCase):
    def test_a_request_never_prints_its_secrets(self):
        for model in (
            main.InitiateRequest(email="member@example.com", password="pw-secret"),
            main.CompleteRequest(processId="p", code="123456"),
            main.SessionRequest(sessionState='{"cookies":[]}'),
        ):
            with self.subTest(model=type(model).__name__):
                for secret in ("member@example.com", "pw-secret", "123456", "cookies"):
                    self.assertNotIn(secret, repr(model))


class CompleteTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {KEY_ENV: KEY})
        key.start()
        self.addCleanup(key.stop)
        self.client = TestClient(main.app, headers={KEY_HEADER: KEY})
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)
        self.addCleanup(self.client.portal.call, main._pending.close_all)

    def park(self, process_id):
        # No browser: disposing this state closes nothing and frees no slot.
        state = {"page": object(), "context": None, "created_at": time.time()}
        self.client.portal.call(main._pending.put, process_id, state)

    def complete(self, process_id, code="123456"):
        return self.client.post("/complete", json={"processId": process_id, "code": code})

    def test_an_unknown_attempt_has_expired(self):
        response = self.complete("nope")
        self.assertEqual((response.status_code, response.json()), (410, {"detail": "AUTH_ATTEMPT_EXPIRED"}))

    def test_a_malformed_code_is_an_invalid_otp_without_spending_the_attempt(self):
        self.park("p")
        for code in ("12ab", "١٢٣٤٥٦"):  # Arabic-Indic digits are not a code either
            with self.subTest(code=code):
                response = self.complete("p", code=code)
                self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_OTP"}))
        self.assertIn("p", main._pending)

    def test_a_wrong_code_keeps_the_attempt_for_another_try(self):
        self.park("p")
        with patch.object(main, "_call", AsyncMock(return_value=(401, {"code": "INVALID_CODE"}))):
            response = self.complete("p")
        self.assertEqual((response.status_code, response.json()), (401, {"detail": "INVALID_OTP"}))
        self.assertIn("p", main._pending)

    def test_too_many_wrong_codes_close_the_attempt(self):
        self.park("p")
        with patch.object(main, "_call", AsyncMock(return_value=(403, None))):
            response = self.complete("p")
        self.assertEqual((response.status_code, response.json()), (410, {"detail": "AUTH_ATTEMPT_EXPIRED"}))
        self.assertNotIn("p", main._pending)

    def test_a_right_code_returns_the_browser_state(self):
        self.park("p")
        calls = AsyncMock(side_effect=[(200, {"token": "t"}), (200, {"session": {"id": "s"}})])
        state = AsyncMock(return_value='{"cookies":[]}')
        with patch.object(main, "_call", calls), patch.object(main, "_session_state", state):
            response = self.complete("p")
        self.assertEqual((response.status_code, response.json()), (200, {"sessionState": '{"cookies":[]}'}))
        self.assertEqual(calls.await_args_list[0].args[1:], ("POST", main.VERIFY_OTP_PATH, {"code": "123456"}))
        self.assertNotIn("p", main._pending)


class EndpointTest(unittest.TestCase):
    """`/initiate` and `/portfolio` on a fake page: what Bricks answers becomes which detail."""

    def setUp(self):
        key = patch.dict(os.environ, {KEY_ENV: KEY})
        key.start()
        self.addCleanup(key.stop)
        self.client = TestClient(main.app, headers={KEY_HEADER: KEY})
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)
        self.addCleanup(self.client.portal.call, main._pending.close_all)
        # No browser: closing these resources does nothing and frees no slot.
        opened = patch.object(main, "_open", AsyncMock(return_value=(None, None, None, object())))
        opened.start()
        self.addCleanup(opened.stop)
        state = patch.object(main, "_session_state", AsyncMock(return_value='{"cookies":[]}'))
        state.start()
        self.addCleanup(state.stop)

    def initiate(self, *answers):
        with patch.object(main, "_call", AsyncMock(side_effect=list(answers))):
            return self.client.post("/initiate", json={"email": "member@example.com", "password": "pw"})

    def test_a_wrong_password_is_invalid_credentials(self):
        for status in (400, 401):
            with self.subTest(status=status):
                response = self.initiate((status, {"code": "INVALID_EMAIL_OR_PASSWORD"}))
                self.assertEqual((response.status_code, response.json()), (401, {"detail": "INVALID_CREDENTIALS"}))

    def test_an_authenticator_app_code_is_unsupported(self):
        response = self.initiate((200, {"twoFactorRedirect": True, "twoFactorMethods": ["totp"]}))
        self.assertEqual((response.status_code, response.json()), (400, {"detail": "MFA_TYPE_UNSUPPORTED"}))

    def test_an_e_mailed_code_parks_the_browser(self):
        response = self.initiate((200, {"twoFactorRedirect": True, "twoFactorMethods": ["otp"]}), (200, {"status": True}))
        body = response.json()
        self.assertEqual((response.status_code, body["mfaRequired"], body["mfaType"]), (200, True, "OTP"))
        self.assertIn(body["processId"], main._pending)

    def test_an_account_without_two_factor_returns_the_session_at_once(self):
        response = self.initiate((200, {"redirect": False}), (200, {"session": {"id": "s"}}))
        self.assertEqual(response.json()["sessionState"], '{"cookies":[]}')

    def portfolio(self, read):
        with patch.object(main, "_read_portfolio", read):
            return self.client.post("/portfolio", json={"sessionState": '{"cookies":[]}'})

    def test_a_portfolio_that_does_not_add_up_is_refused_with_its_code(self):
        response = self.portfolio(AsyncMock(side_effect=main.PortfolioFormatError("PORTFOLIO_INCOMPLETE")))
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "PORTFOLIO_INCOMPLETE"}))

    def test_expired_logins_are_swept_before_a_portfolio_read_takes_the_browser(self):
        with patch.object(main._pending, "expire", AsyncMock()) as expire:
            self.portfolio(AsyncMock(side_effect=main.PortfolioFormatError("PORTFOLIO_INCOMPLETE")))
        expire.assert_awaited_once()

    def test_a_read_that_runs_out_of_time_is_upstream_unavailable(self):
        async def stalled(_page):
            await asyncio.sleep(60)

        with patch.object(main, "PORTFOLIO_READ_BUDGET_SECONDS", 0.01):
            response = self.portfolio(stalled)
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "UPSTREAM_UNAVAILABLE"}))

    def test_a_snapshot_that_breaks_the_payload_is_invalid_data(self):
        response = self.portfolio(AsyncMock(return_value={"currency": "EUR"}))
        self.assertEqual((response.status_code, response.json()), (502, {"detail": "INVALID_DATA"}))


if __name__ == "__main__":
    unittest.main()
