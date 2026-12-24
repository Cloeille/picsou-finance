"""The httpx caller: the harvest contract, the 401 retry that re-reads the profile, and no writes."""

import unittest

import httpx

import harvest
import session

COOKIE = {"name": "token", "value": "old-secret", "domain": "app.revolut.com", "path": "/", "expires": -1,
          "httpOnly": True, "secure": True}
DEVICE = {"name": "revo_device_id", "value": "device-1", "domain": ".revolut.com", "path": "/", "expires": -1,
          "httpOnly": False, "secure": True}


class Reloader:
    def __init__(self, cookies):
        self.cookies = cookies
        self.calls = 0

    async def __call__(self):
        self.calls += 1
        return self.cookies


def recording(answers):
    """A transport answering the list of statuses in order, and recording each request."""
    requests = []
    remaining = list(answers)

    def handler(request: httpx.Request) -> httpx.Response:
        requests.append(request)
        status = remaining.pop(0)
        return httpx.Response(status, json={"ok": status == 200})

    return httpx.MockTransport(handler), requests


class ProfileCallerTest(unittest.IsolatedAsyncioTestCase):
    async def caller(self, answers, reloaded=None):
        transport, requests = recording(answers)
        reloader = Reloader(reloaded if reloaded is not None else [COOKIE, DEVICE])
        caller = session.ProfileCaller([COOKIE, DEVICE], reloader, transport)
        self.addAsyncCleanup(caller.aclose)
        return caller, requests, reloader

    async def test_a_200_returns_status_and_data_with_the_browser_headers_and_cookies(self):
        caller, requests, reloader = await self.caller([200])
        response = await caller.call("/api/retail/wallets", "device-1", "GET", {"to": 5, "none": None})
        self.assertEqual(response, {"status": 200, "data": {"ok": True}})
        request = requests[0]
        self.assertEqual(str(request.url), "https://app.revolut.com/api/retail/wallets?to=5")
        self.assertEqual(request.headers["x-device-id"], "device-1")
        self.assertEqual(request.headers["x-browser-application"], "WEB_CLIENT")
        self.assertIn("token=old-secret", request.headers["cookie"])
        self.assertEqual(reloader.calls, 0)

    async def test_a_401_rereads_the_profile_once_and_retries_that_call(self):
        rotated = dict(COOKIE, value="new-secret")
        caller, requests, reloader = await self.caller([401, 200], reloaded=[rotated, DEVICE])
        response = await caller.call("/api/retail/wallets", "device-1")
        self.assertEqual(response["status"], 200)
        self.assertEqual(reloader.calls, 1)
        self.assertEqual(len(requests), 2)
        self.assertIn("token=old-secret", requests[0].headers["cookie"])
        self.assertIn("token=new-secret", requests[1].headers["cookie"])
        self.assertNotIn("old-secret", requests[1].headers["cookie"])

    async def test_a_second_401_is_session_expired(self):
        caller, requests, reloader = await self.caller([401, 401])
        with self.assertRaises(session.SessionExpiredError):
            await caller.call("/api/retail/wallets", "device-1")
        self.assertEqual((len(requests), reloader.calls), (2, 1))

    async def test_each_call_gets_its_own_single_retry(self):
        caller, requests, reloader = await self.caller([401, 200, 401, 200])
        await caller.call("/a", "device-1")
        await caller.call("/b", "device-1")
        self.assertEqual((len(requests), reloader.calls), (4, 2))

    async def test_other_statuses_are_returned_not_retried(self):
        caller, requests, reloader = await self.caller([403, 500])
        self.assertEqual((await caller.call("/a", "device-1"))["status"], 403)
        self.assertEqual((await caller.call("/b", "device-1"))["status"], 500)
        self.assertEqual((len(requests), reloader.calls), (2, 0))

    async def test_a_network_error_is_status_0(self):
        def handler(request):
            raise httpx.ConnectError("down")

        caller = session.ProfileCaller([COOKIE, DEVICE], Reloader([]), httpx.MockTransport(handler))
        self.addAsyncCleanup(caller.aclose)
        self.assertEqual(await caller.call("/a", "device-1"), {"status": 0, "data": None})

    async def test_a_body_that_is_not_json_has_no_data(self):
        transport = httpx.MockTransport(lambda request: httpx.Response(200, text="<html>"))
        caller = session.ProfileCaller([COOKIE, DEVICE], Reloader([]), transport)
        self.addAsyncCleanup(caller.aclose)
        self.assertEqual(await caller.call("/a", "device-1"), {"status": 200, "data": None})

    async def test_it_only_reads_so_the_token_is_never_renewed_from_here(self):
        caller, requests, _ = await self.caller([200])
        with self.assertRaises(ValueError):
            await caller.call("/api/retail/token", "device-1", "PUT")
        self.assertEqual(requests, [])

    async def test_it_is_the_page_contract_of_the_harvest(self):
        caller, requests, _ = await self.caller([200])
        response = await harvest.api_call(caller, "/api/retail/wallets", "device-1", params={"x": "1"})
        self.assertEqual(response["status"], 200)
        self.assertEqual(requests[0].url.params["x"], "1")


class CookieHelpersTest(unittest.TestCase):
    def test_the_device_id_is_the_revo_device_id_cookie(self):
        self.assertEqual(session.device_id_from_cookies([COOKIE, DEVICE]), "device-1")
        self.assertEqual(session.device_id_from_cookies([COOKIE]), "")


class TokenIsValidTest(unittest.IsolatedAsyncioTestCase):
    async def test_only_a_200_counts(self):
        for status, expected in ((200, True), (401, False), (403, False), (500, False)):
            with self.subTest(status=status):
                transport = httpx.MockTransport(lambda request, status=status: httpx.Response(status, json={}))
                self.assertIs(await session.token_is_valid([COOKIE, DEVICE], transport), expected)

    async def test_no_device_cookie_or_a_network_error_is_not_valid(self):
        transport = httpx.MockTransport(lambda request: httpx.Response(200, json={}))
        self.assertFalse(await session.token_is_valid([COOKIE], transport))

        def failing(request):
            raise httpx.ConnectError("down")

        self.assertFalse(await session.token_is_valid([COOKIE, DEVICE], httpx.MockTransport(failing)))


if __name__ == "__main__":
    unittest.main()
