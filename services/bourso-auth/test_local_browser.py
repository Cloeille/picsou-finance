"""Synthetic exchanges for the operator-owned browser and its authenticated routes."""

import asyncio
import os
import json
import unittest
from unittest.mock import patch
from urllib.parse import urlsplit

import httpx
from fastapi.testclient import TestClient

import main
from local_browser import BrowserSession, BrowserTransport, browser_env, companion_app
from fastapi import HTTPException
from accounts_parser import AccountsFormatError


ORIGIN = "https://clients.boursobank.com"
ACCOUNT = "a" * 32


class BankPage:
    def __init__(self):
        self.url = ORIGIN + "/dashboard/"
        self.user = "abcdef"
        self.flip_after_dashboard = False
        self.closed = False
        self.calls = []
        self.redirect = False

    def is_closed(self):
        return self.closed

    async def evaluate(self, script, request):
        self.calls.append(request)
        path = urlsplit(request["url"]).path
        if path == "/":
            return {"home": True, "api": "https://api.boursobank.com/services/api/v1.7", "user": self.user}
        if self.redirect:
            return {"reauth": True}
        if path == "/dashboard/liste-comptes":
            if self.flip_after_dashboard:
                self.user = "deadbeef"
            body = ('<div data-summary-bank><a href="/compte/cav/' + ACCOUNT + '/" '
                    'aria-label="Solde : 23,50 €"><span class="c-info-box__account-label">Essai</span>'
                    '<span class="c-info-box__account-sub-label">BoursoBank</span></a></div>')
        else:
            body = ""
        return {"status": 200, "body": body}


class PairingTest(unittest.TestCase):
    def setUp(self):
        self.page = BankPage()
        self.browser = BrowserSession(self.page)
        self.auth = {"X-Picsou-Sidecar-Key": "synthetic-sidecar-key"}
        self.env = patch.dict("os.environ", {"APP_SIDECAR_API_KEY": "synthetic-sidecar-key"})
        self.env.start()
        self.addCleanup(self.env.stop)
        self.api = TestClient(companion_app(self.browser), base_url="http://127.0.0.1")
        self.addCleanup(self.api.close)

    def pair(self, code, **kwargs):
        return self.api.post("/browser-pair", json={"pairingCode": code}, headers=self.auth, **kwargs)

    def test_only_local_approval_creates_one_exchange_and_readable_accounts(self):
        self.assertEqual(self.pair("1234567890ABCDEF1234").status_code, 409)
        code = asyncio.run(self.browser.confirm())
        resp = self.api.post("/browser-pair", json={"pairingCode": code})
        self.assertEqual(resp.status_code, 401)
        self.assertEqual(self.pair("0" * 20).status_code, 401)
        ok = self.pair(code)
        self.assertEqual(ok.status_code, 200)
        handle = ok.json()["sessionState"]
        self.assertRegex(handle, r"^local-browser-v1:[a-zA-Z0-9_-]{32,}$")
        self.assertEqual(self.pair(code).status_code, 401)
        def accounts(state):
            return self.api.post("/accounts", json={"sessionState": state}, headers=self.auth)
        self.assertEqual(accounts(handle + "x").status_code, 428)
        self.assertEqual(len(self.page.calls), 1)
        got = accounts(handle)
        self.assertEqual(got.status_code, 200, got.text)
        self.assertEqual([a["name"] for a in got.json()["accounts"]], ["Essai"])
        self.page.redirect = True
        self.assertEqual(accounts(handle).status_code, 428)
        self.page.closed = True
        self.assertEqual(accounts(handle).status_code, 428)

    def test_expired_code_and_closed_window_are_refused(self):
        code = asyncio.run(self.browser.confirm())
        with patch.object(self.browser, "deadline", 0):
            self.assertEqual(self.pair(code).status_code, 401)
        self.page.closed = True
        self.assertNotEqual(self.pair(code).status_code, 200)


    def test_unknown_origin_and_login_page_produce_no_code(self):
        for url in ["https://unrelated.example/", ORIGIN + "/securisation", ORIGIN + "/connexion/"]:
            self.page.url = url
            with self.assertRaises(HTTPException):
                asyncio.run(self.browser.confirm())
            self.assertIsNone(self.browser.code)
            self.assertEqual(self.page.calls, [])

    def test_server_identity_change_discards_the_snapshot_and_invalidates_handle(self):
        code = asyncio.run(self.browser.confirm())
        state = self.pair(code).json()
        self.page.flip_after_dashboard = True
        result = self.api.post("/accounts", json=state, headers=self.auth)
        self.assertEqual(result.status_code, 428, result.text)
        self.assertNotIn("accounts", result.json())
        self.page.user = "abcdef"
        self.assertEqual(self.api.post("/accounts", json=state, headers=self.auth).status_code, 428)

    def test_only_read_and_pair_routes_and_loopback_host(self):
        for path in ["/initiate", "/complete", "/docs", "/openapi.json"]:
            self.assertEqual(self.api.post(path, headers=self.auth).status_code, 404)
        self.assertEqual(self.api.get("/health", headers={"Host": "arbitrary.example"}).status_code, 400)
        with patch.dict("os.environ", {"BOURSO_LOCAL_BROWSER_KEY": "test-key", "APP_SIDECAR_API_KEY": "other"}):
            self.assertNotIn("BOURSO_LOCAL_BROWSER_KEY", browser_env())
            self.assertNotIn("APP_SIDECAR_API_KEY", browser_env())


class ReadPolicyTest(unittest.IsolatedAsyncioTestCase):
    async def test_unrelated_requests_never_reach_the_browser(self):
        page = BankPage()
        async with httpx.AsyncClient(transport=BrowserTransport(page)) as client:
            for url in [
                ORIGIN.replace("https", "http") + "/",
                "https://clients.boursobank.com.evil.example/",
                "https://name@clients.boursobank.com/",
                ORIGIN + ":444/",
                ORIGIN + "/securisation/validation",
                ORIGIN + "/se-deconnecter",
                ORIGIN + "/dashboard/liste-comptes?redirect=elsewhere",
                ORIGIN + "/compte/cav/" + ACCOUNT + "/virement",
                ORIGIN + "/compte/cav/" + ACCOUNT + "/mouvements?operation=virement",
                "https://api.boursobank.com/services/api/v1.7/session/challenge/check",
            ]:
                with self.subTest(url=url), self.assertRaises(AccountsFormatError):
                    await client.get(url)
            with self.assertRaises(AccountsFormatError):
                await client.post(ORIGIN + "/")
        self.assertEqual(page.calls, [])

@unittest.skipUnless(os.environ.get("PICSOU_TEST_LOCAL_BROWSER"), "requires an installed local Chrome")
class BrowserJavascriptTest(unittest.IsolatedAsyncioTestCase):
    async def test_real_browser_performs_scoped_reads_and_refuses_a_stale_tab(self):
        from playwright.async_api import async_playwright

        user = "abcdef"
        async def route_bank(route):
            url = urlsplit(route.request.url)
            if url.netloc != "clients.boursobank.com":
                await route.abort()
                return
            if url.path in {"/", "/dashboard/"}:
                config = {"API_URL": "https://api.boursobank.com/services/api/v1.7", "USER_HASH": user}
                await route.fulfill(content_type="text/html", body=(
                    '<a href="/se-deconnecter">Sign out</a><script>window.BRS_CONFIG = ' +
                    json.dumps(config) + ';</script>'
                ))
            elif url.path == "/dashboard/liste-comptes":
                await route.fulfill(content_type="text/html", body="synthetic account list")
            else:
                await route.abort()

        async with async_playwright() as pw:
            browser = await pw.chromium.launch(channel="chrome", headless=True, chromium_sandbox=True,
                                               args=["--host-resolver-rules=MAP * ~NOTFOUND"], env=browser_env(),
                                               timeout=30_000)
            try:
                context = await browser.new_context(service_workers="block")
                await context.route("**/*", route_bank)
                page = await context.new_page()
                await page.goto(ORIGIN + "/dashboard/")
                session = BrowserSession(page)
                handle = session.pair(await session.confirm())
                async def collector(client, *, skipped):
                    # Mirror the real collector's first read, followed by its dashboard read.
                    await client.get("/")
                    data = await client.get(main.ACCOUNTS_PATH)
                    return [data.text]
                result = await session.collect(handle, collector)
                self.assertEqual(result["accounts"], ["synthetic account list"])
                user = "654321"
                # An unrelated tab has changed the server identity; this visible
                # tab and its BRS_CONFIG still belong to "abcdef".
                with self.assertRaises(HTTPException) as changed:
                    await session.collect(handle, collector)
                self.assertEqual(changed.exception.status_code, 428)
                self.assertIsNone(session.handle)
            finally:
                await browser.close()
