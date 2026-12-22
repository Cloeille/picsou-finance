import json
import os
import time
import unittest
from unittest.mock import AsyncMock, patch

from fastapi import HTTPException
from fastapi.testclient import TestClient

from positions_parser import parse_plans
from main import (
    DEFAULT_PORTAL,
    MAX_CONCURRENT_BROWSERS,
    InitiateRequest,
    PlanPayload,
    WRONG_PORTAL_DIALOG,
    _acquire_browser_slot,
    _app_validation_visible,
    _capture_session,
    _release_browser_slot,
    PENDING_TTL_SECONDS,
    TokenCollector,
    _close_resources,
    _decode_session,
    _encode_session,
    _new_browser,
    _pending,
    _sign_in,
    app,
    initiate,
)

TC_PORTAL = "epargnant.amundi-tc.com"


class FakeResource:
    def __init__(self, method: str):
        self.method = method
        self.calls = 0

    async def close(self):
        if self.method != "close":
            raise AssertionError("unexpected close")
        self.calls += 1

    async def stop(self):
        if self.method != "stop":
            raise AssertionError("unexpected stop")
        self.calls += 1


class FailingResource:
    async def close(self):
        raise RuntimeError("close failed")


class FakeRequest:
    def __init__(self, url: str, headers: dict):
        self.url = url
        self.headers = headers


class SessionEncodingTest(unittest.TestCase):
    def test_round_trips_the_storage_state_and_bearer(self):
        raw = _encode_session({"cookies": []}, "noeprd token", TC_PORTAL)
        self.assertEqual(_decode_session(raw), ({"cookies": []}, "noeprd token", TC_PORTAL))

    def test_a_session_stored_before_portals_belongs_to_the_default_one(self):
        raw = json.dumps({"storageState": {}, "token": "t"})
        self.assertEqual(_decode_session(raw), ({}, "t", DEFAULT_PORTAL))

    def test_the_bearer_never_goes_to_a_host_outside_the_portals(self):
        for portal in ("evil.example", "epargnant.amundi-tc.com.evil.example", "", None, 1):
            with self.subTest(portal=portal), self.assertRaises(HTTPException) as raised:
                _decode_session(json.dumps({"storageState": {}, "token": "t", "portal": portal}))
            self.assertEqual(raised.exception.detail, "INVALID_DATA")

    def test_a_session_without_a_bearer_is_unusable(self):
        for broken in ("not-json", "[]", '{"storageState": {}}', '{"token": "t"}'):
            with self.assertRaises(HTTPException) as raised:
                _decode_session(broken)
            self.assertEqual(raised.exception.detail, "INVALID_DATA")


class TokenCollectorTest(unittest.TestCase):
    def test_captures_the_bearer_off_an_authenticated_call(self):
        collector = TokenCollector()
        collector._on_request(FakeRequest(
            "https://epargnant.amundi-ee.com/api/individu/dispositifsMulti",
            {"x-noee-authorization": "noeprd token"},
        ))
        self.assertEqual(collector.token, "noeprd token")
        self.assertEqual(collector.portal, DEFAULT_PORTAL)

    def test_records_the_portal_that_served_the_call(self):
        for host, portal in ((TC_PORTAL, TC_PORTAL), ("api.example", DEFAULT_PORTAL)):
            collector = TokenCollector()
            collector._on_request(FakeRequest(
                f"https://{host}/api/individu/dispositifsMulti", {"x-noee-authorization": "t"}
            ))
            self.assertEqual((collector.token, collector.portal), ("t", portal))

    def test_ignores_unauthenticated_and_headerless_traffic(self):
        collector = TokenCollector()
        collector._on_request(FakeRequest(
            "https://epargnant.amundi-ee.com/public/config", {"x-noee-authorization": "x"}
        ))
        collector._on_request(FakeRequest(
            "https://epargnant.amundi-ee.com/api/individu/operations", {}
        ))
        self.assertIsNone(collector.token)

    def test_keeps_the_first_bearer_it_saw(self):
        collector = TokenCollector()
        for value in ("first", "second"):
            collector._on_request(FakeRequest(
                "https://epargnant.amundi-ee.com/api/individu/dispositifsMulti",
                {"x-noee-authorization": value},
            ))
        self.assertEqual(collector.token, "first")


class ResponseModelTest(unittest.TestCase):
    """The parser feeds PlanPayload directly, so its output must validate.

    Shaped like a real dispositifsMulti response: most fund lines are catalogue
    entries the employee does not hold, carrying nulls throughout.
    """

    def test_parser_output_satisfies_the_response_model(self):
        held = {
            "libelleFonds": "Amundi Label Actions Solidaires ESR",
            "codeIsin": "FR0010405035", "nbParts": 12.3456, "vl": 100.0,
            "mtBrut": 1234.56, "mtPMV": 34.56,
        }
        catalogue = {
            "libelleFonds": "Fonds proposé non détenu", "codeIsin": None,
            "nbParts": None, "vl": None, "mtBrut": None, "mtPMV": None,
        }
        payload = {"count": 2, "listPositionsSalarieDispositifsDto": [
            {"codeDispositif": "PEG001", "libelleDispositif": "Plan d'Épargne Groupe",
             "typeDispositif": "PEG", "nomEntreprise": "ACME SA", "mtBrut": 1234.56,
             "positionsSalarieFondsDto": [catalogue, held, catalogue]},
            {"codeDispositif": "OLD", "libelleDispositif": "PERCO ancien",
             "typeDispositif": "PERCO", "nomEntreprise": "OLDCO", "mtBrut": 0,
             "positionsSalarieFondsDto": [catalogue]},
        ]}

        plans = [PlanPayload.model_validate(plan) for plan in parse_plans(payload)]

        self.assertEqual(len(plans), 1)
        self.assertEqual(plans[0].externalId, "PEG001")
        self.assertEqual(plans[0].planKind, "PEG")
        self.assertTrue(plans[0].snapshotComplete)
        self.assertEqual(len(plans[0].positions), 1)
        self.assertEqual(plans[0].positions[0].isin, "FR0010405035")


class BrowserSlotTest(unittest.IsolatedAsyncioTestCase):
    """A refused slot must not be given back, or capacity leaks upward."""

    async def test_capacity_is_bounded_and_returned(self):
        for _ in range(MAX_CONCURRENT_BROWSERS):
            await _acquire_browser_slot()

        with self.assertRaises(HTTPException) as raised:
            await _acquire_browser_slot()
        self.assertEqual(raised.exception.status_code, 503)
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")

        for _ in range(MAX_CONCURRENT_BROWSERS):
            await _release_browser_slot()
        await _acquire_browser_slot()
        await _release_browser_slot()

    async def test_releasing_more_than_was_taken_does_not_create_capacity(self):
        for _ in range(MAX_CONCURRENT_BROWSERS + 3):
            await _release_browser_slot()
        for _ in range(MAX_CONCURRENT_BROWSERS):
            await _acquire_browser_slot()
        with self.assertRaises(HTTPException):
            await _acquire_browser_slot()
        for _ in range(MAX_CONCURRENT_BROWSERS):
            await _release_browser_slot()


class FakeContext:
    def __init__(self):
        self.handlers = {}

    async def route(self, pattern, handler):
        pass

    def on(self, event, handler):
        self.handlers[event] = handler


class FakeBrowser:
    async def new_context(self, **kwargs):
        return FakeContext()


class FakeChromium:
    def __init__(self):
        self.launch_kwargs = None

    async def launch(self, **kwargs):
        self.launch_kwargs = kwargs
        return FakeBrowser()


class FakePlaywright:
    def __init__(self):
        self.chromium = FakeChromium()


class BrowserProxyTest(unittest.IsolatedAsyncioTestCase):
    """The positions call is a `context.request`, which ignores HTTPS_PROXY
    unless the browser was launched with the proxy."""

    async def launch_kwargs(self, env):
        pw = FakePlaywright()
        with patch.dict(os.environ, env):
            await _new_browser(pw)
        await _release_browser_slot()
        return pw.chromium.launch_kwargs

    async def test_the_browser_is_launched_with_the_environment_proxy(self):
        kwargs = await self.launch_kwargs({"HTTPS_PROXY": "http://egress:3128", "NO_PROXY": "localhost"})
        self.assertEqual(kwargs["proxy"], {"server": "http://egress:3128", "bypass": "localhost"})

    async def test_no_proxy_variable_means_a_direct_browser(self):
        cleared = {name: "" for name in ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy")}
        kwargs = await self.launch_kwargs(cleared)
        self.assertIsNone(kwargs["proxy"])


class FakeLocator:
    def __init__(self, text: str | None):
        self.first = self
        self.text = text

    async def is_visible(self, timeout=None):
        return self.text is not None

    async def inner_text(self):
        return self.text


class FakePage:
    """A page showing `shown`, a map of selector to text."""

    def __init__(self, shown: dict[str, str]):
        self.shown = shown

    def locator(self, selector):
        return FakeLocator(self.shown.get(selector))


def wrong_portal_page(host: str) -> FakePage:
    # The application's own wording, as its French translations serve it.
    return FakePage({WRONG_PORTAL_DIALOG: (
        "VOUS NE POUVEZ PAS VOUS CONNECTER SUR CE SITE\n"
        f"Cliquez sur le bouton ci-dessous pour être redirigé vers votre portail\nhttps://{host}\nPoursuivre"
    )})


@patch("main.MFA_PROMPT_TIMEOUT_SECONDS", 1)
class WrongPortalTest(unittest.IsolatedAsyncioTestCase):
    """#1277: the account is held by another portal of the same application, which the site names."""

    async def sign_in(self, *pages):
        """Runs /initiate with one page per sign-in; returns the portals the credentials went to."""
        page, portals, remaining = FakePage({}), [], list(pages)

        async def sign_in(current, portal, login, password):
            self.assertEqual((login, password), ("12345678", "synthetic"))
            portals.append(portal)
            current.shown = remaining.pop(0).shown

        context = AsyncMock()
        context.new_page.return_value = page
        with (
            patch("main.async_playwright") as driver,
            patch("main._new_browser", return_value=(None, context, TokenCollector())),
            patch("main._sign_in", sign_in),
        ):
            driver.return_value.start = AsyncMock()
            try:
                result = await initiate(InitiateRequest(login="12345678", password="synthetic"))
            except HTTPException as exc:
                result = exc.detail
        await _pending.close_all()
        return result, portals

    async def test_signs_in_on_the_portal_the_site_names_then_waits_for_the_push(self):
        result, portals = await self.sign_in(wrong_portal_page(TC_PORTAL), FakePage({"#push2fa": "Accès"}))
        self.assertEqual(portals, [DEFAULT_PORTAL, TC_PORTAL])
        self.assertEqual(result["mfaType"], "APP_PUSH")

    async def test_the_sign_in_opens_the_portal_it_is_given(self):
        page = AsyncMock()
        with patch("main._wait_for_visible", return_value=None), self.assertRaises(HTTPException):
            await _sign_in(page, TC_PORTAL, "12345678", "synthetic")
        page.goto.assert_awaited_once()
        self.assertEqual(page.goto.await_args.args[0], f"https://{TC_PORTAL}/#/connexion")

    async def test_the_session_keeps_the_portal_that_served_it(self):
        collector, context = TokenCollector(), AsyncMock()
        context.storage_state.return_value = {"cookies": []}
        collector._on_request(FakeRequest(
            f"https://{TC_PORTAL}/api/individu/dispositifsMulti", {"x-noee-authorization": "synthetic"},
        ))
        session = await _capture_session(context, collector, 1)
        self.assertEqual(_decode_session(session), ({"cookies": []}, "synthetic", TC_PORTAL))

    async def test_credentials_never_follow_a_portal_outside_the_list(self):
        for host in ("evil.example", "epargnant.amundi-tc.com.evil.example", DEFAULT_PORTAL):
            with self.subTest(host=host):
                result, portals = await self.sign_in(wrong_portal_page(host))
                self.assertEqual((result, portals), ("UPSTREAM_FORMAT_CHANGED", [DEFAULT_PORTAL]))

    async def test_two_portals_naming_each_other_stop_after_one_follow(self):
        result, portals = await self.sign_in(wrong_portal_page(TC_PORTAL), wrong_portal_page(DEFAULT_PORTAL))
        self.assertEqual((result, portals), ("UPSTREAM_FORMAT_CHANGED", [DEFAULT_PORTAL, TC_PORTAL]))

    async def test_a_dialog_that_names_no_portal_is_not_a_second_factor(self):
        result, portals = await self.sign_in(FakePage({WRONG_PORTAL_DIALOG: "", "#push2fa": "Accès"}))
        self.assertEqual((result, portals), ("UPSTREAM_FORMAT_CHANGED", [DEFAULT_PORTAL]))

    async def test_a_notice_on_the_login_page_is_not_the_push_prompt(self):
        page = FakePage({"text=/notification/i": "Nouveau", "text=/Mon Épargne/i": "L'application mobile Mon Épargne"})
        self.assertFalse(await _app_validation_visible(page))
        page.shown["mat-dialog-container >> text=/notification/i"] = "Validez la notification"
        self.assertTrue(await _app_validation_visible(page))


class PendingAuthenticationLifecycleTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        await _pending.close_all()

    async def asyncTearDown(self):
        await _pending.close_all()

    async def test_expired_attempts_are_swept_and_their_browsers_closed(self):
        context, browser, playwright = FakeResource("close"), FakeResource("close"), FakeResource("stop")
        await _pending.put("stale", {
            "context": context, "browser": browser, "playwright": playwright,
            "created_at": time.time() - PENDING_TTL_SECONDS - 1,
        })

        await _pending.expire()

        self.assertNotIn("stale", _pending)
        self.assertEqual((context.calls, browser.calls, playwright.calls), (1, 1, 1))

    async def test_a_browser_that_refuses_to_close_does_not_break_cleanup(self):
        await _close_resources(FailingResource(), None, None)


class ContractTest(unittest.TestCase):
    def setUp(self):
        key_patch = patch.dict(os.environ, {"APP_SIDECAR_API_KEY": "test-key"})
        key_patch.start()
        self.addCleanup(key_patch.stop)
        self.client = TestClient(app, headers={"X-Picsou-Sidecar-Key": "test-key"})

    def test_a_gateway_outage_can_be_retried_unless_the_bank_asks_us_to_wait(self):
        session = _encode_session({"cookies": []}, "synthetic", DEFAULT_PORTAL)
        context = AsyncMock()
        failed = context.request.get.return_value
        failed.ok = False
        failed.status = 503
        with (
            patch("main.async_playwright") as driver,
            patch("main._new_browser", return_value=(None, context, TokenCollector())),
        ):
            driver.return_value.start = AsyncMock()
            for headers in ({}, {"retry-after": "120"}):
                failed.headers = headers
                response = self.client.post("/positions", json={"sessionState": session})
                self.assertEqual(response.status_code, 502)
                self.assertEqual("X-Picsou-Upstream-Transient" in response.headers, not headers)

    def test_positions_are_read_from_the_portal_of_the_session(self):
        for portal in (DEFAULT_PORTAL, TC_PORTAL):
            context = AsyncMock()
            context.request.get.return_value.ok = False
            context.request.get.return_value.status = 401
            with (
                patch("main.async_playwright") as driver,
                patch("main._new_browser", return_value=(None, context, TokenCollector())),
            ):
                driver.return_value.start = AsyncMock()
                self.client.post("/positions", json={"sessionState": _encode_session({}, "synthetic", portal)})
            self.assertTrue(context.request.get.call_args.args[0].startswith(f"https://{portal}/api/individu/"))

    def test_an_unknown_attempt_reports_an_expired_authentication(self):
        response = self.client.post("/complete", json={"processId": "gone"})
        self.assertEqual(response.status_code, 410)
        self.assertEqual(response.json()["detail"], "AUTH_ATTEMPT_EXPIRED")

    def test_a_malformed_code_is_reported_as_an_invalid_otp(self):
        response = self.client.post("/complete", json={"processId": "p", "code": "12"})
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json()["detail"], "INVALID_OTP")

    def test_unexpected_fields_are_refused(self):
        response = self.client.post(
            "/initiate", json={"login": "a", "password": "b", "website": "tc"}
        )
        self.assertEqual(response.status_code, 400)
        self.assertEqual(response.json()["detail"], "INVALID_DATA")


if __name__ == "__main__":
    unittest.main()
