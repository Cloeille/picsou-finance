"""The page stays on LPB, the export URL is taken only from LPB's own socket, and every
refusal maps to the shared sidecar error codes."""

import asyncio
import json
import os
import unittest
from datetime import date
from decimal import Decimal
from types import SimpleNamespace
from unittest.mock import AsyncMock, patch

from fastapi import HTTPException
from fastapi.testclient import TestClient
from picsou_sidecar import KEY_ENV, KEY_HEADER

import main
from export_parser import OPERATION_SHEET, SCHEDULE_SHEET
from test_export_parser import NOTE, OPERATION_HEADER, SCHEDULE_HEADER, instalment, loan, movement, wallet_export
from xlsx_fixture import workbook

KEY = "test-key"
EXPORT_URL = (
    "https://la-premiere-brique-production.s3.eu-west-1.amazonaws.com/store/export/1/document/abc.xlsx"
    "?X-Amz-Signature=x"
)


class AllowedUrlTest(unittest.TestCase):
    def test_lpb_its_recaptcha_and_the_cloudflare_challenge_are_allowed(self):
        for url in (
            "https://app.lapremierebrique.fr/fr/users/sign_in",
            "https://www.lapremierebrique.fr/",
            "https://www.recaptcha.net/recaptcha/api.js?render=x",
            "https://www.gstatic.com/recaptcha/releases/x/recaptcha__fr.js",
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/x",
        ):
            with self.subTest(url=url):
                self.assertTrue(main._is_allowed_url(url))

    def test_anything_else_is_refused(self):
        for url in (
            "http://app.lapremierebrique.fr/",
            "https://app.lapremierebrique.fr:8443/",
            "https://user:pw@app.lapremierebrique.fr/",
            "https://evillapremierebrique.fr/",
            "https://lapremierebrique.fr.example.com/",
            "https://gstatic.com/x.js",
            "https://d1.cloudfront.net/assets/app.js",
            "https://consent.cookiebot.com/uc.js",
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
    hop = None
    for url in urls:
        hop = Request(url, hop, resource_type, method, navigation)
    return hop


class GuardTest(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.context = SimpleNamespace(close=AsyncMock())
        self.guard = main._Guard(self.context)

    async def routed(self, req):
        route = SimpleNamespace(request=req, abort=AsyncMock(), continue_=AsyncMock())
        await self.guard.route(route)
        self.assertEqual(route.abort.await_count + route.continue_.await_count, 1)
        return "aborted" if route.abort.await_count else "continued"

    async def test_the_app_and_its_cdn_scripts_go_through_and_the_rest_is_dropped(self):
        self.assertEqual(await self.routed(request("https://app.lapremierebrique.fr/fr")), "continued")
        cdn = "https://d1jdllyufjkaos.cloudfront.net/assets/application.js"
        self.assertEqual(await self.routed(request(cdn, resource_type="script")), "continued")
        self.assertEqual(await self.routed(request("https://consent.cookiebot.com/uc.js", resource_type="script")),
                         "aborted")
        font = request("https://app.lapremierebrique.fr/f.woff2", resource_type="font")
        self.assertEqual(await self.routed(font), "aborted")

    async def test_the_cdn_only_serves_passive_loads(self):
        cdn = "https://d1jdllyufjkaos.cloudfront.net/collect"
        self.assertEqual(await self.routed(request(cdn, method="POST")), "aborted")
        self.assertEqual(await self.routed(request(cdn, resource_type="document", navigation=True)), "aborted")

    async def test_a_write_that_slipped_past_the_route_closes_the_browser(self):
        self.guard.observe(request("https://tracker.example/collect", method="POST"))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_a_passive_third_party_script_that_slipped_past_the_route_is_only_logged(self):
        self.guard.observe(request("https://static.cloudflareinsights.com/beacon.min.js", resource_type="script"))
        self.assertIsNone(self.guard.closing)


    async def test_an_unparsable_hop_closes_the_browser(self):
        self.guard.observe(request("https://app.lapremierebrique.fr/x", "https://[evil.example/", navigation=True))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_the_page_following_the_export_url_lpb_pushed_is_not_an_escape(self):
        self.guard.expect(EXPORT_URL)
        self.guard.observe(request(EXPORT_URL, resource_type="document", navigation=True))
        self.assertIsNone(self.guard.closing)

    async def test_any_other_off_list_navigation_still_closes_the_browser(self):
        self.guard.expect(EXPORT_URL)
        for escape in (
            request(EXPORT_URL.replace("abc.xlsx", "other.xlsx"), resource_type="document", navigation=True),
            request(EXPORT_URL, resource_type="fetch", method="POST"),
            request(EXPORT_URL, "https://tracker.example/next", resource_type="document", navigation=True),
        ):
            with self.subTest(url=escape.url, method=escape.method):
                guard = main._Guard(SimpleNamespace(close=AsyncMock()))
                guard.expect(EXPORT_URL)
                guard.observe(escape)
                await guard.closing
                guard.context.close.assert_awaited_once()

    async def test_the_export_url_matches_whatever_the_host_case_or_default_port(self):
        self.guard.expect(EXPORT_URL.replace("la-premiere-brique-production.s3", "LA-PREMIERE-BRIQUE-PRODUCTION.s3")
                          .replace(".amazonaws.com/", ".amazonaws.com:443/"))
        self.guard.observe(request(EXPORT_URL, resource_type="document", navigation=True))
        self.assertIsNone(self.guard.closing)

    async def test_an_off_list_hop_beyond_the_redirect_cap_still_closes_the_browser(self):
        self.guard.expect(EXPORT_URL)
        lpb = ["https://app.lapremierebrique.fr/r%d" % i for i in range(main.MAX_REDIRECTS)]
        self.guard.observe(request("https://tracker.example/collect", *lpb, EXPORT_URL,
                                   resource_type="document", navigation=True))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_without_the_push_the_export_url_is_an_escape(self):
        self.guard.observe(request(EXPORT_URL, resource_type="document", navigation=True))
        await self.guard.closing
        self.context.close.assert_awaited_once()

    async def test_closing_an_already_closed_browser_raises_nothing(self):
        self.context.close.side_effect = main.PlaywrightError("Target closed")
        self.guard.observe(request("https://tracker.example/collect", method="POST"))
        await self.guard.closing


class LaunchTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_browser_is_launched_with_the_outbound_proxy(self):
        page = SimpleNamespace()
        context = SimpleNamespace(route=AsyncMock(), on=lambda *_: None, new_page=AsyncMock(return_value=page))
        browser = SimpleNamespace(new_context=AsyncMock(return_value=context))
        launched = SimpleNamespace(__aenter__=AsyncMock(return_value=browser), __aexit__=AsyncMock())
        with patch.dict(os.environ, {"HTTPS_PROXY": "http://proxy.internal:3128"}), \
                patch.object(main, "AsyncCamoufox", return_value=launched) as camoufox:
            opened = await main._open()
        self.addAsyncCleanup(main._close_resources, opened[2], opened[1], opened[0])
        self.assertEqual(camoufox.call_args.kwargs["proxy"]["server"], "http://proxy.internal:3128")
        # A duration in seconds: the browser refuses the boolean `True` would become (#1206).
        self.assertIsInstance(camoufox.call_args.kwargs["humanize"], float)
        # The page's own copy of an export is cancelled: the sidecar downloads the file itself.
        self.assertIs(browser.new_context.call_args.kwargs["accept_downloads"], False)
        self.assertIs(opened[2].lpb_guard.context, context)


class MalformedProxyTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_malformed_proxy_fails_without_holding_the_browser_slot(self):
        with patch.object(main, "proxy_from_env", side_effect=ValueError("bad proxy")):
            with self.assertRaises(ValueError):
                await main._open()
        self.assertEqual(main._browsers, 0)


class TeardownTest(unittest.IsolatedAsyncioTestCase):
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


def frame(url, channel="ExportChannel"):
    return json.dumps({
        "identifier": json.dumps({"channel": channel, "profile_id": 1}),
        "message": {"export_url": url},
    })


class ExportFrameTest(unittest.TestCase):
    def test_the_signed_export_url_is_taken_from_the_export_channel(self):
        self.assertEqual(main.export_url_from_frame(frame(EXPORT_URL)), EXPORT_URL)

    def test_other_frames_and_other_hosts_are_ignored(self):
        for payload in (
            frame(EXPORT_URL, channel="DashboardChartsChannel"),
            frame("https://evil.example/store/export/1/document/a.xlsx"),
            frame("http://la-premiere-brique-production.s3.eu-west-1.amazonaws.com/store/export/1/a.xlsx"),
            frame("https://la-premiere-brique-production.s3.eu-west-1.amazonaws.com/other/a.xlsx"),
            json.dumps({"type": "ping", "message": 1}),
            "not json",
            b"\x00",
        ):
            with self.subTest(payload=payload):
                self.assertIsNone(main.export_url_from_frame(payload))


class SignInRefusalTest(unittest.TestCase):
    def test_each_message_lpb_shows_maps_to_its_code(self):
        for message, detail in (
            ("La vérification ReCaptcha à échoué, merci de réessayer", "CAPTCHA_BLOCKED"),
            ("E-mail ou mot de passe incorrect.", "INVALID_CREDENTIALS"),
            ("Votre compte est verrouillé.", "UPSTREAM_FORMAT_CHANGED"),
            ("", "UPSTREAM_FORMAT_CHANGED"),
        ):
            with self.subTest(message=message):
                self.assertEqual(main.sign_in_refusal(message).detail, detail)


class ExportWatchTest(unittest.IsolatedAsyncioTestCase):
    async def test_the_subscription_and_the_url_are_both_seen(self):
        watch = main._ExportWatch()
        watch.frame(json.dumps({"identifier": json.dumps({"channel": "ExportChannel", "profile_id": 1}),
                                "type": "confirm_subscription"}))
        self.assertTrue(watch.subscribed.done())
        watch.frame(frame(EXPORT_URL))
        self.assertEqual(await watch.url, EXPORT_URL)

    async def test_the_url_is_handed_on_as_soon_as_the_frame_carries_it(self):
        seen = []
        watch = main._ExportWatch(seen.append)
        watch.frame(frame(EXPORT_URL))
        self.assertEqual(seen, [EXPORT_URL])  # before anyone awaits the URL
        second = EXPORT_URL.replace("abc.xlsx", "def.xlsx")
        watch.frame(frame(second))
        self.assertEqual(seen, [EXPORT_URL, second])  # a later push is handed on too
        self.assertEqual(await watch.url, EXPORT_URL)  # the first is the one downloaded

    async def test_a_closed_page_fails_the_wait_at_once(self):
        watch = main._ExportWatch()
        watch.closed()
        with self.assertRaises(HTTPException) as caught:
            await watch.url
        self.assertEqual(caught.exception.detail, "UPSTREAM_UNAVAILABLE")

    def test_a_malformed_export_url_is_ignored(self):
        self.assertIsNone(main.export_url_from_frame(frame("https://[la-premiere-brique-production")))


class FakeTrigger:
    def __init__(self, page):
        self.page, self.first = page, self

    async def count(self):
        return 1

    async def dispatch_event(self, event):
        self.page.asked.append(("click", event))
        self.page.push()

    async def evaluate(self, script):
        self.page.asked.append(("submit", script))
        self.page.push()


class FakePage:
    """Just enough of a page: its socket confirms the subscription, then pushes the URL once asked."""

    url = "https://app.lapremierebrique.fr/fr/investissements"

    def __init__(self):
        self.listeners, self.asked = {}, []

    def on(self, event, listener):
        self.listeners.setdefault(event, []).append(listener)

    def remove_listener(self, event, listener):
        self.listeners[event].remove(listener)

    def locator(self, _selector):
        return FakeTrigger(self)

    def push(self):
        for listener in self.listeners.get("websocket", []):
            socket = SimpleNamespace(on=lambda _e, handler: handler(frame(EXPORT_URL)))
            listener(socket)


class DownloadExportTest(unittest.IsolatedAsyncioTestCase):
    async def download(self, **kwargs):
        page = FakePage()
        body = AsyncMock(return_value=b"xlsx")
        response = SimpleNamespace(status=200, headers={}, body=body)
        context = SimpleNamespace(request=SimpleNamespace(get=AsyncMock(return_value=response)))
        with patch.object(main, "_goto", AsyncMock()), patch.object(main, "SUBSCRIBE_TIMEOUT_SECONDS", 0.01):
            data = await main._download_export(page, context, main.WALLET_URL, "form", **kwargs)
        return page, context, data

    async def test_the_export_is_asked_only_once_the_page_listens(self):
        page = FakePage()
        confirmed = json.dumps({"identifier": json.dumps({"channel": "ExportChannel", "profile_id": 1}),
                                "type": "confirm_subscription"})

        asked_before_confirmation = []
        confirmation: list[asyncio.Task] = []

        async def goto(*_):
            async def confirm_later():
                await asyncio.sleep(0.05)
                asked_before_confirmation.extend(page.asked)
                for listener in page.listeners["websocket"]:
                    listener(SimpleNamespace(on=lambda _e, handler: handler(confirmed)))
            confirmation.append(asyncio.ensure_future(confirm_later()))

        response = SimpleNamespace(status=200, headers={}, body=AsyncMock(return_value=b"xlsx"))
        context = SimpleNamespace(request=SimpleNamespace(get=AsyncMock(return_value=response)))
        with patch.object(main, "_goto", side_effect=goto), patch.object(main, "SUBSCRIBE_TIMEOUT_SECONDS", 5):
            started = asyncio.get_running_loop().time()
            await main._download_export(page, context, main.INVESTMENTS_URL, "#export-button")
        await confirmation[0]  # the confirmation ran, so its record is complete
        self.assertEqual(asked_before_confirmation, [])  # nothing asked before the confirmation
        self.assertEqual(page.asked, [("click", "click")])
        self.assertLess(asyncio.get_running_loop().time() - started, 1)  # did not wait for the timeout

    async def test_a_link_is_clicked_and_a_form_submitted(self):
        page, _, _ = await self.download()
        self.assertEqual(page.asked, [("click", "click")])
        page, _, _ = await self.download(submit=True)
        self.assertEqual(page.asked, [("submit", "form => form.requestSubmit()")])

    async def test_the_guard_expects_the_pushed_url_before_the_download(self):
        page = FakePage()
        guard = main._Guard(SimpleNamespace(close=AsyncMock()))
        response = SimpleNamespace(status=200, headers={}, body=AsyncMock(return_value=b"xlsx"))

        async def get(url, **_):
            self.assertIn(main._url_key(url), guard.expected)
            return response

        context = SimpleNamespace(request=SimpleNamespace(get=get), lpb_guard=guard)
        with patch.object(main, "_goto", AsyncMock()), patch.object(main, "SUBSCRIBE_TIMEOUT_SECONDS", 0.01):
            await main._download_export(page, context, main.WALLET_URL, "form", submit=True)
        self.assertEqual(guard.expected, {main._url_key(EXPORT_URL)})

    async def test_the_pushed_file_is_downloaded_without_redirects_and_the_listeners_removed(self):
        page, context, data = await self.download()
        self.assertEqual(data, b"xlsx")
        context.request.get.assert_awaited_once()
        self.assertEqual(context.request.get.await_args.args[0], EXPORT_URL)
        self.assertEqual(context.request.get.await_args.kwargs["max_redirects"], 0)
        self.assertEqual((page.listeners["websocket"], page.listeners["close"]), ([], []))


class SessionStateTest(unittest.TestCase):
    def test_a_state_without_cookies_is_refused(self):
        for raw in ("not json", "[]", '{"origins": []}'):
            with self.subTest(raw=raw), self.assertRaises(HTTPException) as caught:
                main._decode_session(raw)
            self.assertEqual(caught.exception.detail, "INVALID_SESSION_STATE")


def export_bytes(owed_in_schedule=750.0):
    return workbook({
        OPERATION_SHEET: [[NOTE], OPERATION_HEADER, loan("Projet Alpha", "Finalisée", 1000.0, 250.0)],
        SCHEDULE_SHEET: [SCHEDULE_HEADER, instalment("Projet Alpha", "Programmée", owed_in_schedule, "01/07/2026")],
    })


class EndpointTest(unittest.TestCase):
    """The browser is mocked: these check the mapping, not LPB."""

    def setUp(self):
        os.environ[KEY_ENV] = KEY
        self.client = TestClient(main.app)
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)
        context = SimpleNamespace(cookies=AsyncMock(return_value=[{"name": "s"}]))
        opened = (object(), object(), context, object())
        self.open = patch.object(main, "_open", AsyncMock(return_value=opened)).start()
        self.close = patch.object(main, "_close_resources", AsyncMock()).start()
        patch.object(main, "_today", return_value=date(2026, 6, 15)).start()
        self.addCleanup(patch.stopall)

    def post(self, path, body):
        return self.client.post(path, json=body, headers={KEY_HEADER: KEY})

    def test_a_sign_in_returns_the_cookies_and_closes_the_browser(self):
        with patch.object(main, "_sign_in", AsyncMock()):
            response = self.post("/initiate", {"email": "a@example.com", "password": "pw"})
        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertEqual((body["mfaRequired"], body["processId"]), (False, None))
        self.assertEqual(json.loads(body["sessionState"]), {"cookies": [{"name": "s"}]})
        self.close.assert_awaited_once()

    def test_a_sign_in_refusal_keeps_its_code(self):
        for detail, status in (("CAPTCHA_BLOCKED", 403), ("INVALID_CREDENTIALS", 401)):
            with self.subTest(detail=detail), patch.object(
                main, "_sign_in", AsyncMock(side_effect=HTTPException(status_code=status, detail=detail)),
            ):
                response = self.post("/initiate", {"email": "a@example.com", "password": "pw"})
                self.assertEqual((response.status_code, response.json()["detail"]), (status, detail))

    def test_an_invalid_body_never_echoes_the_input(self):
        response = self.post("/initiate", {"email": "a@example.com"})
        self.assertEqual((response.status_code, response.json()["detail"]), (400, "INVALID_DATA"))

    def test_a_portfolio_read_returns_each_loan_and_the_wallet(self):
        wallet = wallet_export(movement("Crédit du compte", "20,00 €"), movement("CSG/CRDS", "-7,66 €"),
                               movement("Crédit du compte", "99,00 €", status="Échec"))
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("12.34"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), wallet])) as download:
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertEqual(len(body["loans"]), 1)
        self.assertEqual(Decimal(str(body["loans"][0]["valueEur"])), Decimal("750.00"))
        self.assertEqual(len(body["instalments"]), 1)
        self.assertEqual(Decimal(str(body["walletEur"])), Decimal("12.34"))
        self.assertEqual([op["kind"] for op in body["walletOperations"]], ["TOP_UP", "CSG_CRDS", "TOP_UP"])
        # The failed top-up is listed but not counted: 20.00 - 7.66 is the balance.
        self.assertEqual(Decimal(str(body["walletOperationsTotalEur"])), Decimal("12.34"))
        self.assertTrue(body["walletReconciled"])
        self.assertEqual(body["pendingSubscriptions"], [])
        self.assertTrue(body["snapshotComplete"])
        self.assertEqual([c.args[2] for c in download.await_args_list], [main.INVESTMENTS_URL, main.WALLET_URL])
        self.close.assert_awaited_once()

    def test_a_wallet_that_does_not_add_up_is_reported_not_refused(self):
        wallet = wallet_export(movement("Crédit du compte", "20,00 €"))
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("19.90"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), wallet])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual(response.status_code, 200)
        self.assertFalse(response.json()["walletReconciled"])

    def test_a_few_cents_of_rounding_still_reconcile(self):
        wallet = wallet_export(movement("Crédit du compte", "20,00 €"))
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("20.01"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), wallet])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertTrue(response.json()["walletReconciled"])

    def test_a_failed_wallet_export_still_returns_the_loans(self):
        failed = HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("12.34"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), failed])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual(response.status_code, 200)
        body = response.json()
        self.assertEqual(len(body["loans"]), 1)
        self.assertIsNone(body["walletOperations"])
        self.assertIsNone(body["walletReconciled"])
        self.assertFalse(body["snapshotComplete"])
        self.assertIsNone(body["pendingSubscriptions"])

    def test_a_wallet_renewal_survives_an_export_failure_but_never_an_expiry(self):
        cookie = {"name": "s", "value": "original", "domain": ".lapremierebrique.fr", "path": "/"}
        session = json.dumps({"cookies": [cookie]})
        context = self.open.return_value[2]
        for status, code in ((502, "UPSTREAM_UNAVAILABLE"), (401, "SESSION_EXPIRED"), (403, "CAPTCHA_BLOCKED")):
            context.cookies.return_value = [dict(cookie, value="renewed")]

            async def fail_export(*args):
                context.cookies.return_value = [dict(cookie, value="error-page")]
                raise HTTPException(status_code=status, detail=code)

            with self.subTest(code=code), patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("0"))), \
                    patch.object(main, "_download_export", fail_export):
                response = self.post("/portfolio", {"sessionState": session})
                if status != 502:
                    self.assertEqual((response.status_code, response.json()), (status, {"detail": code}))
                    continue
                self.assertEqual(response.status_code, 200)
                self.assertEqual(set(response.json()), {"sessionState", "collectionError"})
                self.assertEqual(response.json()["collectionError"], code)
                self.assertEqual(json.loads(response.json()["sessionState"]), {"cookies": [dict(cookie, value="renewed")]})

    def test_an_expired_session_during_the_wallet_export_fails_the_read(self):
        expired = HTTPException(status_code=401, detail="SESSION_EXPIRED")
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("0"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), expired])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual((response.status_code, response.json()["detail"]), (401, "SESSION_EXPIRED"))

    def test_a_browser_lost_after_the_read_keeps_the_loans_and_the_previous_session(self):
        lost = SimpleNamespace(cookies=AsyncMock(side_effect=main.PlaywrightError("Target closed")))
        self.open.return_value = (object(), object(), lost, object())
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("0"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), wallet_export()])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": [{"name": "old"}]}'})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json()["sessionState"], '{"cookies": [{"name": "old"}]}')
        self.assertEqual(len(response.json()["loans"]), 1)

    def test_browser_loss_after_export_keeps_the_verified_wallet_session(self):
        cookie = {"name": "s", "value": "original", "domain": "lapremierebrique.fr"}
        renewed = dict(cookie, value="renewed")
        self.open.return_value[2].cookies.side_effect = [[renewed], main.PlaywrightError("Target closed")]
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("0"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(), wallet_export()])):
            response = self.post("/portfolio", {"sessionState": json.dumps({"cookies": [cookie]})})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(json.loads(response.json()["sessionState"]), {"cookies": [renewed]})
        self.assertEqual(len(response.json()["loans"]), 1)

    def test_loans_that_disagree_with_the_schedule_are_not_returned(self):
        with patch.object(main, "_wallet_balance", AsyncMock(return_value=Decimal("0"))), \
                patch.object(main, "_download_export", AsyncMock(side_effect=[export_bytes(900.0), wallet_export()])):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual((response.status_code, response.json()["detail"]), (502, "PORTFOLIO_INCOMPLETE"))

    def test_an_expired_session_is_reported(self):
        expired = HTTPException(status_code=401, detail="SESSION_EXPIRED")
        with patch.object(main, "_wallet_balance", AsyncMock(side_effect=expired)):
            response = self.post("/portfolio", {"sessionState": '{"cookies": []}'})
        self.assertEqual((response.status_code, response.json()["detail"]), (401, "SESSION_EXPIRED"))

    def test_a_bad_session_state_never_opens_a_browser(self):
        response = self.post("/portfolio", {"sessionState": "[1]"})
        self.assertEqual((response.status_code, response.json()["detail"]), (400, "INVALID_SESSION_STATE"))
        self.open.assert_not_awaited()


if __name__ == "__main__":
    unittest.main()
