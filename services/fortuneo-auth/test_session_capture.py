import asyncio
import json
import unittest
from unittest.mock import AsyncMock, MagicMock, patch

from main import (
    BASE_URL,
    _attach_client_id_capture,
    _restore_session_storage_before_load,
    _wait_for_session_settled,
)


class FakeStoragePage:
    """A page whose web storage reads come from a scripted sequence."""

    def __init__(self, reads):
        self.reads = list(reads)
        self.calls = 0

    async def evaluate(self, _script):
        self.calls += 1
        if len(self.reads) > 1:
            return self.reads.pop(0)
        return self.reads[0]


class SessionSettleTest(unittest.IsolatedAsyncioTestCase):
    # Before, the session was saved as soon as the token request fired, before
    # its response had been stored by the SPA, and /accounts then got a 401.
    async def test_waits_for_the_token_response_before_reading_storage(self):
        holder = {"value": "client", "token_status": None}
        page = FakeStoragePage(["stable"])

        async def answer_later():
            await asyncio.sleep(0.3)
            self.assertEqual(page.calls, 0)
            holder["token_status"] = 200

        with patch("main.STORAGE_SETTLE_INTERVAL_SECONDS", 0.01):
            await asyncio.gather(answer_later(), _wait_for_session_settled(page, holder))

        self.assertGreaterEqual(page.calls, 2)

    async def test_waits_until_storage_stops_changing(self):
        holder = {"value": "client", "token_status": 200}
        page = FakeStoragePage(["empty", "tokens", "tokens+profile", "tokens+profile"])

        with patch("main.STORAGE_SETTLE_INTERVAL_SECONDS", 0.01):
            await _wait_for_session_settled(page, holder)

        self.assertEqual(page.calls, 4)

    async def test_gives_up_after_its_bounds_instead_of_failing_the_login(self):
        holder = {"value": "client", "token_status": None}
        counter = iter(range(1000))
        page = MagicMock()
        page.evaluate = AsyncMock(side_effect=lambda _s: str(next(counter)))

        with (
            patch("main.TOKEN_RESPONSE_TIMEOUT_SECONDS", 0.05),
            patch("main.STORAGE_SETTLE_TIMEOUT_SECONDS", 0.05),
            patch("main.STORAGE_SETTLE_INTERVAL_SECONDS", 0.01),
            self.assertLogs("fortuneo-auth", level="WARNING") as captured,
        ):
            await _wait_for_session_settled(page, holder)

        self.assertTrue(any("response not seen" in line for line in captured.output))
        self.assertTrue(any("kept changing" in line for line in captured.output))


class TokenCaptureTest(unittest.TestCase):
    def test_records_the_client_id_and_the_token_response_status(self):
        handlers = {}
        context = MagicMock()
        context.on = lambda event, handler: handlers.setdefault(event, handler)
        holder = _attach_client_id_capture(context)

        request = MagicMock(method="POST", url="https://example.test/oauth-pkce/token")
        request.post_data = "grant_type=authorization_code&client_id=synthetic-client"
        handlers["request"](request)
        self.assertEqual(holder["value"], "synthetic-client")
        self.assertIsNone(holder["token_status"])

        response = MagicMock(url=request.url, status=200, request=request)
        handlers["response"](response)
        self.assertEqual(holder["token_status"], 200)

    def test_ignores_other_responses(self):
        handlers = {}
        context = MagicMock()
        context.on = lambda event, handler: handlers.setdefault(event, handler)
        holder = _attach_client_id_capture(context)

        other = MagicMock(method="GET")
        handlers["response"](MagicMock(url="https://example.test/oauth-pkce/token", status=200, request=other))
        handlers["response"](MagicMock(url="https://example.test/other", status=200, request=MagicMock(method="POST")))
        self.assertIsNone(holder["token_status"])


class RestoreBeforeLoadTest(unittest.IsolatedAsyncioTestCase):
    # The SPA reads sessionStorage when it boots; restored after the page load,
    # it found none, treated the visitor as signed out and dropped the session.
    async def test_registers_the_saved_storage_before_any_page_script(self):
        context = MagicMock()
        context.add_init_script = AsyncMock()

        await _restore_session_storage_before_load(context, {"synthetic-key": "synthetic-value"})

        script = context.add_init_script.await_args.kwargs["script"]
        self.assertIn(json.dumps(BASE_URL), script)
        self.assertIn(json.dumps({"synthetic-key": "synthetic-value"}), script)
        self.assertIn("getItem(key) === null", script)

    async def test_adds_nothing_without_saved_storage(self):
        context = MagicMock()
        context.add_init_script = AsyncMock()

        await _restore_session_storage_before_load(context, {})

        context.add_init_script.assert_not_awaited()


if __name__ == "__main__":
    unittest.main()
