"""The page stays on Bricks, and a wrong code keeps the login open while a spent one closes it."""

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
        return "aborted" if route.abort.await_count else "continued"

    async def test_the_route_lets_bricks_through_and_drops_the_rest(self):
        self.assertEqual(await self.routed(request("https://api.bricks.co/x")), "continued")
        self.assertEqual(await self.routed(request("https://tracker.example/p.js")), "aborted")
        self.assertEqual(await self.routed(request("https://app.bricks.co/f.woff2", resource_type="font")), "aborted")
        hops = ["https://app.bricks.co/%d" % i for i in range(main.MAX_REDIRECTS + 2)]
        self.assertEqual(await self.routed(request(*hops)), "aborted")

    async def test_a_request_the_guard_refused_does_not_close_the_browser(self):
        req = request("https://tracker.example/p.js")
        await self.routed(req)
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

    async def test_an_unreadable_request_is_judged_strictly(self):
        unreadable = Request("https://tracker.example/p.js", None, "script")
        del unreadable.method  # reading it raises, as on a closed page
        self.guard.observe(unreadable)
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_a_chain_that_stayed_on_bricks_is_fine(self):
        self.guard.observe(request("https://app.bricks.co/", "https://api.bricks.co/x"))
        self.assertIsNone(self.guard.closing)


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

    async def test_any_other_failed_fetch_stays_a_browser_error(self):
        page = self.Page(challenged=False)
        with self.assertRaises(main.PlaywrightError):
            await main._call(page, "POST", main.SIGN_IN_PATH, {})
        self.assertEqual(page.listeners, [])


class SessionStateTest(unittest.TestCase):
    def test_a_storage_state_is_required(self):
        for raw in ("not json", "[]", '{"origins": []}', '{"cookies": "x"}'):
            with self.subTest(raw=raw), self.assertRaises(main.HTTPException) as caught:
                main._decode_session(raw)
            self.assertEqual(caught.exception.detail, "INVALID_SESSION_STATE")
        self.assertEqual(main._decode_session('{"cookies": [], "origins": []}'), {"cookies": [], "origins": []})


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
        response = self.complete("p", code="12ab")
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


if __name__ == "__main__":
    unittest.main()
