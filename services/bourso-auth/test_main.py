"""The sidecar's own glue: page extractors and the accounts flow end to end.

`_collect_accounts` is driven through an `httpx.MockTransport` so the whole
chain -- home page, dashboard, trading board, response model -- is exercised
without touching BoursoBank.
"""

import asyncio
import json
import re
import socket
import time
import unittest
from datetime import date
from decimal import Decimal
from unittest import mock

import httpx
from fastapi import HTTPException
from pydantic import ValidationError

from accounts_parser import AccountsFormatError
from fixtures import DASHBOARD_HTML, MOVEMENTS_HTML, PER_HTML, PER_ID, RIB_HTML, dashboard_with_per
from main import (
    BASE_URL,
    AccountsRequest,
    InitiateRequest,
    SkippedAccount,
    _collect_accounts,
    _json_success,
    _new_client,
    _strong_auth_params,
    accounts,
    extract_brs_config,
    extract_form_token,
    initiate,
    is_fraud_education_page,
    notice_dismiss_link,
    redirects_to_identity_selector,
    redirects_to_profile_notice,
    restore_cookies,
    serialize_cookies,
)
from test_accounts_parser import (
    BUSINESS_TOKEN,
    PERSONAL_AND_BUSINESS,
    PERSONAL_TOKEN,
    identity_card,
    identity_selector_html,
)

API_URL = "https://api.boursobank.com/services/api/v1.7"
USER_HASH = "61d55b52615fbdf"
PEA_ID = "9651d8edd5975de1b9eff3865505f15f"
# Fixed reference date inside the 90-day window of MOVEMENTS_HTML ("2 octobre 2026").
TODAY = date(2026, 10, 6)

HOME_HTML = (
    '<html><head><script>window.BRS_CONFIG = {"API_HOST": "api.boursobank.com",'
    '"API_URL": "https:\\/\\/api.boursobank.com\\/services\\/api\\/v1.7",'
    '"USER_HASH": "61d55b52615fbdf"};</script></head>'
    '<body><a href="/se-deconnecter">Se déconnecter</a></body></html>'
)


def money(value, currency="EUR"):
    return {"value": value, "decimals": 2, "currency": currency}


# Two view sections, as BoursoBank actually serves it: the account summary in
# one, the position rows in another, each line carrying its own ISIN.
TRADING_SUMMARY = [
    {
        "id": "summary",
        "label": "Synthèse",
        "account": {
            "name": "PEA DOE",
            "currency": "EUR",
            "cash": money("3088.89"),
            "valuation": money("140000.00"),
            "total": money("143088.89"),
            "gainLoss": money("12000.00"),
        },
        "actions": [],
    },
    {
        "id": "positions",
        "label": "Positions",
        "actions": [],
        "count": 1,
        "positions": [
            {
                "symbol": "1rTCW8",
                "label": "Amundi MSCI World UCITS ETF",
                "isin": "IE00B4L5Y983",
                "permalink": "/cours/1rTCW8/",
                "exchangeCode": "XPAR",
                "currency": "EUR",
                "quantity": {"value": "1000", "decimals": 4, "currency": None},
                "buyingPrice": money("128.00"),
                "amount": money("140000.00"),
                "last": money("140.00"),
            }
        ],
    },
]


def build_client(handler) -> httpx.AsyncClient:
    return httpx.AsyncClient(
        base_url=BASE_URL,
        transport=httpx.MockTransport(handler),
        follow_redirects=False,
    )


def default_handler(
    *, home=HOME_HTML, dashboard=DASHBOARD_HTML, trading=None, trading_status=200, movement_status=200
):
    def handler(request: httpx.Request) -> httpx.Response:
        path = request.url.path
        if request.url.host == "clients.boursobank.com" and path == "/":
            return httpx.Response(200, text=home)
        if path == "/dashboard/liste-comptes":
            return httpx.Response(200, text=dashboard)
        if path.endswith("/rib"):
            # Like BoursoBank, only the untyped /compte/<id>/rib serves the RIB:
            # the card's typed /compte/cav/<id>/rib answers 404 (#772).
            if re.fullmatch(r"/compte/[a-f0-9]{32}/rib", path):
                return httpx.Response(200, text=RIB_HTML)
            return httpx.Response(404, text="<html>page introuvable</html>")
        if "/trading/accounts/summary/" in path:
            if trading_status != 200:
                return httpx.Response(trading_status, json={})
            return httpx.Response(200, json=trading if trading is not None else TRADING_SUMMARY)
        if path.endswith("/mouvements"):
            if movement_status != 200:
                return httpx.Response(movement_status, text="temporary upstream error")
            return httpx.Response(
                200,
                text=MOVEMENTS_HTML.replace(' data-operations-next-pagination="fixture-next"', ""),
            )
        # No instrument-quote call: the trading board ships the ISIN itself, so
        # any extra upstream request here is a regression.
        raise AssertionError(f"unexpected request: {request.url}")

    return handler


class ExtractorTest(unittest.TestCase):
    def test_reads_the_form_token_whichever_order_the_attributes_come_in(self):
        self.assertEqual(
            extract_form_token('<input type="hidden" name="form[_token]" value="abc.def" >'),
            "abc.def",
        )
        self.assertEqual(
            extract_form_token('<input value="abc.def" name="form[_token]">'), "abc.def"
        )

    def test_a_login_page_without_a_token_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            extract_form_token("<html></html>")
        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_unescapes_the_api_url_boursobank_embeds(self):
        api_url, user_hash = extract_brs_config(HOME_HTML)
        self.assertEqual(api_url, API_URL)
        self.assertEqual(user_hash, USER_HASH)

    def test_a_page_without_brs_config_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            extract_brs_config("<html></html>")
        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_reads_the_html_escaped_strong_authentication_payload(self):
        payload = {
            "challenges": [
                {
                    "parameters": {
                        "formScreen": {
                            "actions": {
                                "check": {
                                    "api": {
                                        "params": {
                                            "resourceId": "otp-42",
                                            "formState": "state-xyz",
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        }
        escaped = json.dumps(payload).replace('"', "&quot;")
        markup = f'<div data-strong-authentication-payload="{escaped}"></div>'
        self.assertEqual(_strong_auth_params(markup), ("otp-42", "state-xyz"))

    def test_an_unknown_challenge_shape_is_refused(self):
        markup = '<div data-strong-authentication-payload="{&quot;challenges&quot;: []}"></div>'
        with self.assertRaises(AccountsFormatError) as raised:
            _strong_auth_params(markup)
        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_only_an_explicit_success_counts_as_success(self):
        self.assertTrue(_json_success(httpx.Response(200, json={"success": True})))
        self.assertFalse(_json_success(httpx.Response(200, json={"success": False})))
        self.assertFalse(_json_success(httpx.Response(200, json={})))
        self.assertFalse(_json_success(httpx.Response(200, text="<html>")))


class CookieStateTest(unittest.TestCase):
    def test_round_trips_cookies_with_their_own_domain(self):
        # The trading board is on api.boursobank.com while the login is on
        # clients.boursobank.com; collapsing the domain would stop
        # authenticating half the calls.
        source = httpx.Client(base_url=BASE_URL)
        source.cookies.set("brsxds_x", "jwt", domain=".boursobank.com", path="/")
        source.cookies.set("navSessionId", "nav", domain="clients.boursobank.com", path="/")

        restored = httpx.Client(base_url=BASE_URL)
        restore_cookies(restored, serialize_cookies(source))

        by_name = {cookie.name: cookie for cookie in restored.cookies.jar}
        self.assertEqual(by_name["brsxds_x"].domain, ".boursobank.com")
        self.assertEqual(by_name["navSessionId"].domain, "clients.boursobank.com")

    def test_a_malformed_session_is_refused(self):
        for broken in ("not-json", "[]", "{}", '{"cookies": []}', '{"cookies": [1]}'):
            with self.assertRaises(HTTPException) as raised:
                restore_cookies(httpx.Client(), broken)
            self.assertEqual(raised.exception.detail, "INVALID_DATA")

    def test_the_session_blob_satisfies_the_request_model(self):
        source = httpx.Client(base_url=BASE_URL)
        source.cookies.set("brsxds_x", "jwt", domain=".boursobank.com", path="/")
        AccountsRequest(sessionState=serialize_cookies(source))


class ProxySettingTest(unittest.TestCase):
    def test_models_accept_a_null_or_string_proxy(self):
        self.assertIsNone(InitiateRequest(customerId="1", password="p").proxy)
        self.assertIsNone(InitiateRequest(customerId="1", password="p", proxy=None).proxy)
        self.assertIsNone(InitiateRequest(customerId="1", password="p", proxy="  ").proxy)
        self.assertEqual(
            InitiateRequest(customerId="1", password="p", proxy="http://127.0.0.1:8080").proxy,
            "http://127.0.0.1:8080",
        )
        self.assertIsNone(AccountsRequest(sessionState="ab").proxy)
        self.assertEqual(
            AccountsRequest(sessionState="ab", proxy=" https://proxy.example:8443 ").proxy,
            "https://proxy.example:8443",
        )

    def test_models_refuse_a_non_http_proxy(self):
        for build in (
            lambda **kw: InitiateRequest(customerId="1", password="p", **kw),
            lambda **kw: AccountsRequest(sessionState="ab", **kw),
        ):
            with self.assertRaises(ValidationError):
                build(proxy="socks5://proxy:1080")

    def test_models_refuse_a_malformed_http_proxy(self):
        for build in (
            lambda **kw: InitiateRequest(customerId="1", password="p", **kw),
            lambda **kw: AccountsRequest(sessionState="ab", **kw),
        ):
            for proxy in ("http://", "http://[::1", "http://proxy:bad", "http://proxy/path"):
                with self.assertRaises(ValidationError):
                    build(proxy=proxy)

    def test_models_refuse_a_proxy_over_512_characters(self):
        for build in (
            lambda **kw: InitiateRequest(customerId="1", password="p", **kw),
            lambda **kw: AccountsRequest(sessionState="ab", **kw),
        ):
            with self.assertRaises(ValidationError):
                build(proxy="http://" + "a" * 512)

    def test_a_null_proxy_leaves_the_client_to_the_environment(self):
        with mock.patch("main.httpx.AsyncClient") as async_client:
            _new_client(None)
        self.assertNotIn("proxy", async_client.call_args.kwargs)

    def test_a_proxy_is_handed_to_httpx(self):
        with mock.patch("main.httpx.AsyncClient") as async_client:
            _new_client("http://127.0.0.1:8080")
        self.assertEqual(
            async_client.call_args.kwargs["proxy"], "http://127.0.0.1:8080"
        )


class UnreachableProxyTest(unittest.IsolatedAsyncioTestCase):
    """An unreachable proxy is an upstream outage, never a page-format change."""

    def closed_proxy(self) -> str:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        return f"http://127.0.0.1:{port}"

    async def test_initiate_reports_an_unreachable_proxy_as_upstream_unavailable(self):
        with self.assertRaises(HTTPException) as raised:
            await initiate(
                InitiateRequest(
                    customerId="12345678",
                    password="246810",
                    proxy=self.closed_proxy(),
                )
            )
        self.assertEqual(raised.exception.status_code, 502)
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")

    async def test_accounts_reports_an_unreachable_proxy_as_upstream_unavailable(self):
        source = httpx.AsyncClient(base_url=BASE_URL)
        source.cookies.set("brsxds_x", "jwt", domain=".boursobank.com", path="/")
        try:
            with self.assertRaises(HTTPException) as raised:
                await accounts(
                    AccountsRequest(
                        sessionState=serialize_cookies(source),
                        proxy=self.closed_proxy(),
                    )
                )
        finally:
            await source.aclose()
        self.assertEqual(raised.exception.status_code, 502)
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")


class CollectAccountsTest(unittest.IsolatedAsyncioTestCase):
    async def test_aggregated_third_party_accounts_are_reported_without_an_id(self):
        skipped = []
        async with build_client(default_handler()) as client:
            await _collect_accounts(client, today=TODAY, skipped=skipped)

        # The fixture's dashboard aggregates two accounts from other banks.
        self.assertEqual(skipped, [SkippedAccount(kind="THIRD_PARTY", reason="OUT_OF_SCOPE")] * 2)

    async def test_builds_the_full_account_payload(self):
        async with build_client(default_handler()) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        self.assertEqual(len(accounts), 3)
        by_type = {account.type: account for account in accounts}

        checking = by_type["CHECKING"]
        self.assertEqual(checking.externalId, "bourso_e2f509c466f5294f15abd873dbbf8a62")
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertIsNone(checking.cashBalance)
        self.assertEqual(checking.positions, [])
        self.assertEqual(checking.iban, "FR7630006000011234567890189")
        self.assertEqual([tx["externalId"] for tx in checking.transactions], ["fixture-op-1", "fixture-op-2"])
        self.assertIsNone(checking.transactionWarning)

        # The fixture's passbook is a real LDDS, so it must arrive typed as one
        # rather than as the generic SAVINGS the sidecar used to send.
        self.assertEqual(by_type["LDDS"].balanceEur, Decimal("11010.00"))

        pea = by_type["PEA"]
        self.assertEqual(pea.externalId, f"bourso_{PEA_ID}")
        # The trading board is authoritative over the dashboard tile.
        self.assertEqual(pea.balanceEur, Decimal("143088.89"))
        self.assertEqual(pea.cashBalance, Decimal("3088.89"))
        self.assertEqual(len(pea.positions), 1)
        self.assertEqual(pea.transactions, [])
        self.assertEqual(pea.positions[0].isin, "IE00B4L5Y983")
        self.assertEqual(pea.positions[0].currentValueEur, Decimal("140000.00"))
        self.assertTrue(pea.snapshotComplete)

    async def test_lep_transactions_are_harvested_but_holdings_are_not(self):
        lep_dashboard = DASHBOARD_HTML.replace(
            "LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE", "LIVRET D'ÉPARGNE POPULAIRE"
        )
        async with build_client(default_handler(dashboard=lep_dashboard)) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        lep = next(account for account in accounts if account.type == "LEP")
        self.assertEqual(len(lep.transactions), 2)
        self.assertEqual(lep.positions, [])

    async def test_every_livret_has_its_transactions_and_iban_harvested(self):
        # Issue #167: only CHECKING and LEP used to read /mouvements, so a
        # Livret A, an LDDS or a Livret Bourso+ synced its balance and no history.
        for label, kind in (
            ("LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE", "LDDS"),
            ("LIVRET A", "LIVRET_A"),
            ("LIVRET D'EPARGNE POPULAIRE", "LEP"),
            ("LIVRET JEUNE", "LIVRET_JEUNE"),
            ("PLAN EPARGNE LOGEMENT", "PEL"),
            ("COMPTE EPARGNE LOGEMENT", "CEL"),
            ("LIVRET BOURSO+", "SAVINGS"),
        ):
            with self.subTest(kind=kind):
                dashboard = DASHBOARD_HTML.replace("LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE", label)
                async with build_client(default_handler(dashboard=dashboard)) as client:
                    accounts = await _collect_accounts(client, today=TODAY)

                livret = next(account for account in accounts if account.type == kind)
                self.assertEqual(
                    [tx["externalId"] for tx in livret.transactions], ["fixture-op-1", "fixture-op-2"]
                )
                self.assertIsNone(livret.transactionWarning)
                self.assertEqual(livret.iban, "FR7630006000011234567890189")
                self.assertEqual(livret.positions, [])

    async def test_an_unread_iban_warns_with_a_fixed_code_and_keeps_the_account(self):
        # #772: the RIB read failed on every account with nothing in the logs.
        normal_handler = default_handler()
        for case, rib in (
            ("not found", httpx.Response(404, text="<html>FR7630006000011234567890189</html>")),
            ("no IBAN on the page", httpx.Response(200, text="<html>no rib</html>")),
        ):
            with self.subTest(case=case):

                def handler(request: httpx.Request, rib=rib) -> httpx.Response:
                    if request.url.path.endswith("/rib"):
                        return rib
                    return normal_handler(request)

                with self.assertLogs("bourso-auth", level="WARNING") as captured:
                    async with build_client(handler) as client:
                        accounts = await _collect_accounts(client, today=TODAY)

                by_type = {account.type: account for account in accounts}
                self.assertIsNone(by_type["CHECKING"].iban)
                self.assertIsNone(by_type["LDDS"].iban)
                self.assertEqual(by_type["CHECKING"].balanceEur, Decimal("20810.50"))
                self.assertEqual(len(by_type["CHECKING"].transactions), 2)
                self.assertEqual(
                    [line for line in captured.output if "IBAN" in line],
                    ["WARNING:bourso-auth:BoursoBank IBAN: IBAN_UNAVAILABLE"] * 2,
                )
                for leak in ("FR763", "/rib", "/compte", "e2f509c4", "http"):
                    self.assertFalse(any(leak in line for line in captured.output), leak)

    async def test_history_past_the_deadline_never_costs_a_balance(self):
        requested = []
        normal_handler = default_handler()

        async def handler(request: httpx.Request) -> httpx.Response:
            requested.append(request.url.path)
            if request.url.path.endswith("/mouvements"):
                await asyncio.sleep(10)
            return normal_handler(request)

        started = time.monotonic()
        with (
            mock.patch("main.ACCOUNTS_HISTORY_DEADLINE_SECONDS", 0.5),
            self.assertLogs("bourso-auth", level="WARNING") as captured,
        ):
            async with build_client(handler) as client:
                accounts = await _collect_accounts(client, today=TODAY)
        elapsed = time.monotonic() - started

        self.assertLess(elapsed, 5.0)
        by_type = {account.type: account for account in accounts}

        checking = by_type["CHECKING"]
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertEqual(checking.transactions, [])
        self.assertEqual(checking.transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        # The IBAN was read before the movements stalled: nothing to discard.
        self.assertEqual(checking.iban, "FR7630006000011234567890189")

        # The deadline had passed by the time the livret came up: it got no
        # request of its own, only the warning and its dashboard balance.
        ldds = by_type["LDDS"]
        self.assertEqual(ldds.balanceEur, Decimal("11010.00"))
        self.assertEqual(ldds.transactions, [])
        self.assertIsNone(ldds.iban)
        self.assertEqual(ldds.transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertFalse(any("/compte/epargne/" in path for path in requested))

        # Holdings come from the first pass, before any history read.
        pea = by_type["PEA"]
        self.assertEqual(pea.balanceEur, Decimal("143088.89"))
        self.assertEqual(len(pea.positions), 1)
        self.assertIsNone(pea.transactionWarning)

        self.assertEqual(len(captured.output), 1)
        self.assertIn("deadline reached, 2 account(s) without history", captured.output[0])
        for leak in ("20810.50", "11010.00", "FR763", "/mouvements", "/rib", "http"):
            self.assertNotIn(leak, captured.output[0])

    async def test_timeout_firing_before_the_clock_reaches_the_deadline_skips_later_accounts(self):
        # asyncio fires a timer due within the loop's clock resolution (~15.6 ms
        # on Windows), so timeout_at(deadline) can raise TimeoutError while
        # loop.time() is still below deadline.
        requested = []
        normal_handler = default_handler()
        loop = asyncio.get_running_loop()
        real_call_at = loop.call_at
        scheduled_timeouts = []
        deadlines = []

        def record_call_at(when, callback, *args, **kwargs):
            handle = real_call_at(when, callback, *args, **kwargs)
            scheduled_timeouts.append((handle, callback, args, kwargs))
            deadlines.append(when)
            return handle

        async def handler(request: httpx.Request) -> httpx.Response:
            requested.append(request.url.path)
            if request.url.path.endswith("/mouvements"):
                handle, callback, args, kwargs = scheduled_timeouts.pop()
                handle.cancel()
                loop.call_soon(callback, *args, **kwargs)
                await asyncio.Future()
            return normal_handler(request)

        with (
            mock.patch.object(loop, "call_at", side_effect=record_call_at),
            self.assertLogs("bourso-auth", level="WARNING") as captured,
        ):
            async with build_client(handler) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        self.assertLess(loop.time(), deadlines[0])
        by_type = {account.type: account for account in accounts}

        checking = by_type["CHECKING"]
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertEqual(checking.transactions, [])
        self.assertEqual(checking.transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertEqual(checking.iban, "FR7630006000011234567890189")

        ldds = by_type["LDDS"]
        self.assertEqual(ldds.balanceEur, Decimal("11010.00"))
        self.assertEqual(ldds.transactions, [])
        self.assertIsNone(ldds.iban)
        self.assertEqual(ldds.transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertFalse(any("/compte/epargne/" in path for path in requested))

        self.assertEqual(len(deadlines), 1)
        self.assertEqual(len(captured.output), 1)
        self.assertIn("deadline reached, 2 account(s) without history", captured.output[0])

    async def test_deadline_counts_from_the_start_of_the_accounts_read(self):
        requested = []
        normal_handler = default_handler()

        async def handler(request: httpx.Request) -> httpx.Response:
            requested.append(request.url.path)
            if request.url.path == "/dashboard/liste-comptes":
                await asyncio.sleep(0.3)
            return normal_handler(request)

        with (
            mock.patch("main.ACCOUNTS_HISTORY_DEADLINE_SECONDS", 0.2),
            self.assertLogs("bourso-auth", level="WARNING"),
        ):
            async with build_client(handler) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        # The slow first pass used the whole budget: no history request at all,
        # yet every balance and the PEA holdings are intact.
        self.assertFalse(any(p.endswith(("/rib", "/mouvements")) for p in requested))
        by_type = {account.type: account for account in accounts}
        self.assertEqual(by_type["CHECKING"].balanceEur, Decimal("20810.50"))
        self.assertEqual(by_type["CHECKING"].transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertEqual(by_type["LDDS"].transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertEqual(len(by_type["PEA"].positions), 1)

    async def test_movement_outage_keeps_the_balance_and_emits_a_safe_warning(self):
        with self.assertLogs("bourso-auth", level="WARNING") as captured:
            async with build_client(default_handler(movement_status=503)) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        self.assertTrue(any("TRANSACTIONS_UNAVAILABLE" in line for line in captured.output))
        self.assertFalse(any("20810.50" in line or "FR763" in line for line in captured.output))

        checking = next(account for account in accounts if account.type == "CHECKING")
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertEqual(checking.transactions, [])
        self.assertEqual(checking.transactionWarning, "TRANSACTIONS_UNAVAILABLE")

    async def test_repeated_movement_token_keeps_the_balance_and_warns_incomplete(self):
        movement_requests = []
        normal_handler = default_handler()

        def handler(request):
            if request.url.path.endswith("/mouvements"):
                movement_requests.append(request)
                return httpx.Response(
                    200,
                    text='<ul class="list__movement"><li class="list__movement__range-summary" '
                    'data-operations-next-pagination="loop"></li></ul>',
                )
            return normal_handler(request)

        with self.assertLogs("bourso-auth", level="WARNING") as captured:
            async with httpx.AsyncClient(
                base_url=BASE_URL, transport=httpx.MockTransport(handler), follow_redirects=True
            ) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        self.assertTrue(any("TRANSACTIONS_INCOMPLETE" in line for line in captured.output))
        self.assertFalse(any("loop" in line or "/mouvements" in line for line in captured.output))
        checking = next(account for account in accounts if account.type == "CHECKING")
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertEqual(checking.transactionWarning, "TRANSACTIONS_INCOMPLETE")
        checking_requests = [r for r in movement_requests if "/compte/cav/" in r.url.path]
        self.assertEqual(len(checking_requests), 2)

    async def test_cross_origin_redirect_is_not_followed_and_warns_unavailable(self):
        foreign_requests = []
        normal_handler = default_handler()

        def handler(request):
            if request.url.path.endswith(("/rib", "/mouvements")):
                return httpx.Response(302, headers={"Location": "https://evil.example/collect"})
            if request.url.host == "evil.example":
                foreign_requests.append(request)
                return httpx.Response(200, text="unexpected")
            return normal_handler(request)

        async with httpx.AsyncClient(
            base_url=BASE_URL, transport=httpx.MockTransport(handler), follow_redirects=True
        ) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        checking = next(account for account in accounts if account.type == "CHECKING")
        self.assertEqual(checking.balanceEur, Decimal("20810.50"))
        self.assertEqual(checking.transactionWarning, "TRANSACTIONS_UNAVAILABLE")
        self.assertEqual(foreign_requests, [])

    async def test_a_line_without_an_isin_still_syncs(self):
        stripped = json.loads(json.dumps(TRADING_SUMMARY))
        del stripped[1]["positions"][0]["isin"]
        async with build_client(default_handler(trading=stripped)) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        pea = next(account for account in accounts if account.type == "PEA")
        self.assertIsNone(pea.positions[0].isin)
        self.assertEqual(pea.positions[0].symbol, "1rTCW8")
        # Losing the ISIN must not lose the money.
        self.assertEqual(pea.positions[0].currentValueEur, Decimal("140000.00"))

    async def test_a_single_fund_contract_passes_the_sidecar_contract(self):
        single_fund = [
            {
                "account": {
                    "name": "CONTRAT DOE",
                    "currency": "EUR",
                    "balance": money("350.00"),
                    "gainLoss": money("50.00"),
                }
            },
            {
                "fund": {
                    "isin": "FR0010315770",
                    "label": "Lyxor MSCI World",
                    "quantity": "3.5",
                    "price": money("100.00"),
                }
            },
        ]
        async with build_client(default_handler(trading=single_fund)) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        contract = next(account for account in accounts if account.type == "PEA")
        # A zero cash leg, not null: the backend refuses a securities account
        # without one, which is how this contract first failed (#154).
        self.assertEqual(contract.cashBalance, Decimal("0"))
        self.assertEqual(contract.balanceEur, Decimal("350.00"))
        self.assertEqual(len(contract.positions), 1)
        self.assertEqual(contract.positions[0].symbol, "FR0010315770")
        self.assertEqual(contract.positions[0].currentValueEur, Decimal("350.00"))

    async def test_home_outages_do_not_expire_the_session(self):
        for status, headers, retry in (
            (503, {}, True), (502, {}, True), (504, {}, True),
            (503, {"Retry-After": "90"}, False), (429, {}, False), (500, {}, False), (408, {}, False),
        ):
            with self.subTest(status=status, headers=headers):
                def unavailable(request):
                    self.assertEqual(request.url.path, "/")
                    return httpx.Response(status, headers=headers, text="<html>Unavailable</html>")

                async with build_client(unavailable) as client:
                    with self.assertRaises(HTTPException) as raised:
                        await _collect_accounts(client, today=TODAY)
                self.assertEqual(raised.exception.status_code, 502)
                self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")
                self.assertEqual(raised.exception.headers, {"X-Picsou-Upstream-Transient": "1"} if retry else None)

    async def test_a_logged_out_home_page_reports_an_expired_session(self):
        async with build_client(default_handler(home="<html>Connexion</html>")) as client:
            with self.assertRaises(HTTPException) as raised:
                await _collect_accounts(client, today=TODAY)
        self.assertEqual(raised.exception.status_code, 401)
        self.assertEqual(raised.exception.detail, "SESSION_EXPIRED")

    async def test_a_trading_board_401_expires_the_session_rather_than_emptying_the_pea(self):
        async with build_client(default_handler(trading_status=401)) as client:
            with self.assertRaises(HTTPException) as raised:
                await _collect_accounts(client, today=TODAY)
        self.assertEqual(raised.exception.detail, "SESSION_EXPIRED")

    async def test_a_redirect_to_the_sign_in_or_logout_page_expires_the_session(self):
        for location in ("/se-deconnecter?expire=1", "https://clients.boursobank.com/connexion/"):
            for page in ("/trading/accounts/summary/", "/positions"):
                with self.subTest(location=location, page=page):
                    usual = per_handler()

                    def handler(request, page=page, location=location, usual=usual):
                        if page in request.url.path:
                            return httpx.Response(302, headers={"Location": location})
                        return usual(request)

                    async with build_client(handler) as client:
                        with self.assertRaises(HTTPException) as raised:
                            await _collect_accounts(client, today=TODAY)
                    self.assertEqual(raised.exception.detail, "SESSION_EXPIRED")

    async def test_a_trading_board_outage_fails_the_whole_sync(self):
        # Not "the PEA is worth its cash now": that would write a false loss
        # into the net-worth series.
        async with build_client(default_handler(trading_status=503)) as client:
            with self.assertRaises(HTTPException) as raised:
                await _collect_accounts(client, today=TODAY)
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")
        self.assertEqual(raised.exception.headers, {"X-Picsou-Upstream-Transient": "1"})

    async def test_an_unreadable_securities_account_is_skipped_and_the_other_accounts_still_sync(self):
        truncated = json.loads(json.dumps(TRADING_SUMMARY))
        truncated[1]["positions"] = []
        cases = (
            ("PORTFOLIO_INCOMPLETE", default_handler(trading=truncated)),
            ("UPSTREAM_FORMAT_CHANGED", default_handler(trading={"unexpected": True})),
            ("UPSTREAM_FORMAT_CHANGED", default_handler(trading_status=404)),
        )
        for reason, handler in cases:
            with self.subTest(reason=reason):
                skipped = []
                with self.assertLogs("bourso-auth", level="WARNING") as logs:
                    async with build_client(handler) as client:
                        accounts = await _collect_accounts(client, today=TODAY, skipped=skipped)
                # Never a PEA emptied or worth its cash: the backend keeps the last values.
                self.assertEqual({"CHECKING", "LDDS"}, {account.type for account in accounts})
                self.assertIn(
                    SkippedAccount(kind="ACCOUNT_UNREADABLE", reason=reason, externalId=f"bourso_{PEA_ID}"),
                    skipped,
                )
                self.assertFalse(any("143" in line or "140 000" in line for line in logs.output))

    async def test_collect_accounts_uses_injected_today_for_movement_window(self):
        # MOVEMENTS_HTML carries "2 octobre 2026": even when the wall clock is
        # well past the 90-day window, an explicit `today` fixes the window
        # instead of falling back to date.today().
        class FutureDate(date):
            @classmethod
            def today(cls):
                return cls(2027, 12, 31)

        movement_queries: list[dict[str, str]] = []
        normal_handler = default_handler()

        def recording(request: httpx.Request) -> httpx.Response:
            if request.url.path.endswith("/mouvements"):
                movement_queries.append(dict(request.url.params))
            return normal_handler(request)

        with mock.patch("main.date", FutureDate):
            async with build_client(recording) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        checking = next(account for account in accounts if account.type == "CHECKING")
        self.assertEqual(
            [tx["externalId"] for tx in checking.transactions], ["fixture-op-1", "fixture-op-2"]
        )
        self.assertEqual(movement_queries[0]["movementSearch[fromDate]"], "08/07/2026")
        self.assertEqual(movement_queries[0]["movementSearch[toDate]"], "06/10/2026")

        # Shifting the injected date a year ahead drops movements outside the
        # 90-day window, proving the parameter drives both the query and filter.
        movement_queries.clear()
        async with build_client(recording) as client:
            future_accounts = await _collect_accounts(client, today=date(2027, 12, 31))

        future_checking = next(account for account in future_accounts if account.type == "CHECKING")
        self.assertEqual(future_checking.transactions, [])
        self.assertEqual(movement_queries[0]["movementSearch[fromDate]"], "02/10/2027")
        self.assertEqual(movement_queries[0]["movementSearch[toDate]"], "31/12/2027")


def per_handler(*, page=PER_HTML, status=200):
    """The default dashboard plus one PER, whose positions page answers `status`."""
    fallback = default_handler(dashboard=dashboard_with_per())

    def handler(request: httpx.Request) -> httpx.Response:
        path = request.url.path
        if path == f"/compte/per/{PER_ID}/positions":
            return httpx.Response(status, text=page if status == 200 else "upstream error")
        if PER_ID in path:
            # Neither the trading board (it 404s on a PER) nor a history page.
            raise AssertionError(f"unexpected request for the PER: {request.url}")
        return fallback(request)

    return handler


class PerCollectTest(unittest.IsolatedAsyncioTestCase):
    async def test_a_per_is_read_from_its_positions_page(self):
        async with build_client(per_handler()) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        plan = next(account for account in accounts if account.type == "PER")
        self.assertEqual(plan.externalId, f"bourso_{PER_ID}")
        self.assertEqual(plan.balanceEur, Decimal("2230.00"))
        self.assertEqual(plan.cashBalance, Decimal("30.00"))
        self.assertEqual(len(plan.positions), 2)
        self.assertEqual(plan.valuationLineCount, 4)
        self.assertEqual(plan.transactions, [])

    async def test_an_unreadable_per_is_skipped_and_the_other_accounts_still_sync(self):
        page = PER_HTML.replace("2 230,00 €", "9 999,99 €")
        skipped = []
        with self.assertLogs("bourso-auth", level="WARNING") as logs:
            async with build_client(per_handler(page=page)) as client:
                accounts = await _collect_accounts(client, today=TODAY, skipped=skipped)

        self.assertNotIn("PER", [account.type for account in accounts])
        # Reported with its id, so the backend can name the account it keeps stale.
        self.assertIn(
            SkippedAccount(kind="PER_UNREADABLE", reason="PORTFOLIO_INCOMPLETE", externalId=f"bourso_{PER_ID}"),
            skipped,
        )
        self.assertEqual({"CHECKING", "LDDS", "PEA"}, {account.type for account in accounts})
        self.assertTrue(any("PER" in line and "skipped" in line for line in logs.output))
        # The log names the failure, never an amount.
        self.assertFalse(any("9 999" in line or "2 230" in line for line in logs.output))

    async def test_an_amount_out_of_range_skips_the_per_rather_than_the_sync(self):
        skipped = []
        with mock.patch("main.parse_per", side_effect=ArithmeticError):
            async with build_client(per_handler()) as client:
                accounts = await _collect_accounts(client, today=TODAY, skipped=skipped)

        self.assertNotIn("PER", [account.type for account in accounts])
        self.assertIn("INVALID_DATA", [entry.reason for entry in skipped])
        self.assertIn("PEA", [account.type for account in accounts])

    async def test_a_per_page_that_is_gone_is_skipped(self):
        skipped = []
        async with build_client(per_handler(status=404)) as client:
            accounts = await _collect_accounts(client, today=TODAY, skipped=skipped)

        self.assertNotIn("PER", [account.type for account in accounts])
        self.assertIn("UPSTREAM_FORMAT_CHANGED", [entry.reason for entry in skipped])
        self.assertIn("PEA", [account.type for account in accounts])

    async def test_a_per_page_outage_fails_the_whole_sync(self):
        # An outage is "try again later", not "this page cannot be read": skipping
        # it would hide a BoursoBank outage behind stale values.
        async with build_client(per_handler(status=503)) as client:
            with self.assertRaises(HTTPException) as raised:
                await _collect_accounts(client, today=TODAY)
        self.assertEqual(raised.exception.detail, "UPSTREAM_UNAVAILABLE")
        self.assertEqual(raised.exception.headers, {"X-Picsou-Upstream-Transient": "1"})

    async def test_a_per_page_401_expires_the_session(self):
        async with build_client(per_handler(status=401)) as client:
            with self.assertRaises(HTTPException) as raised:
                await _collect_accounts(client, today=TODAY)
        self.assertEqual(raised.exception.detail, "SESSION_EXPIRED")


def multi_identity_handler(selector, requested, *, switch_sticks=True):
    """The #153 flow: the dashboard 302s to the selector until the switch link,
    which chains through /feature-redirect, has picked an identity."""
    chosen = []
    fallback = default_handler()

    def handler(request: httpx.Request) -> httpx.Response:
        path = request.url.path
        requested.append(path)
        if path == "/dashboard/liste-comptes" and not chosen:
            return httpx.Response(302, headers={"Location": "/connexion/lister-identites"})
        if path == "/connexion/lister-identites":
            return httpx.Response(200, text=selector)
        if path.startswith("/connexion/changer-identite/"):
            if switch_sticks:
                chosen.append(path)
            return httpx.Response(
                302, headers={"Location": "/feature-redirect?featureId=customer.dashboard_home"}
            )
        if path == "/feature-redirect":
            return httpx.Response(302, headers={"Location": "/"})
        return fallback(request)

    return handler


class IdentitySelectorFlowTest(unittest.IsolatedAsyncioTestCase):
    async def test_switches_to_the_personal_identity_then_reads_the_dashboard(self):
        requested = []
        with self.assertLogs(level="INFO") as logs:
            async with build_client(multi_identity_handler(PERSONAL_AND_BUSINESS, requested)) as client:
                accounts = await _collect_accounts(client, today=TODAY)

        self.assertEqual(len(accounts), 3)
        self.assertEqual(
            requested[:7],
            [
                "/",
                "/dashboard/liste-comptes",
                "/connexion/lister-identites",
                f"/connexion/changer-identite/{PERSONAL_TOKEN}",
                "/feature-redirect",
                "/",
                "/dashboard/liste-comptes",
            ],
        )
        self.assertNotIn(f"/connexion/changer-identite/{BUSINESS_TOKEN}", requested)
        self.assertNotIn(PERSONAL_TOKEN, "\n".join(logs.output))

    async def test_a_business_only_selector_is_refused_without_switching(self):
        requested = []
        selector = identity_selector_html(identity_card(BUSINESS_TOKEN, "Exemple SARL"))
        async with build_client(multi_identity_handler(selector, requested)) as client:
            with self.assertRaises(AccountsFormatError) as raised:
                await _collect_accounts(client, today=TODAY)

        self.assertEqual(raised.exception.code, "IDENTITY_SELECTION_UNSUPPORTED")
        self.assertFalse(any(path.startswith("/connexion/changer-identite/") for path in requested))

    async def test_a_selector_that_comes_back_after_the_switch_is_not_retried(self):
        requested = []
        handler = multi_identity_handler(PERSONAL_AND_BUSINESS, requested, switch_sticks=False)
        async with build_client(handler) as client:
            with self.assertRaises(AccountsFormatError) as raised:
                await _collect_accounts(client, today=TODAY)

        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")
        switches = [path for path in requested if path.startswith("/connexion/changer-identite/")]
        self.assertEqual(switches, [f"/connexion/changer-identite/{PERSONAL_TOKEN}"])

    async def test_a_single_identity_access_never_sees_the_selector(self):
        requested = []
        handler = default_handler()

        def recording(request: httpx.Request) -> httpx.Response:
            requested.append(request.url.path)
            return handler(request)

        async with build_client(recording) as client:
            await _collect_accounts(client, today=TODAY)

        self.assertEqual(
            requested,
            [
                "/",
                "/dashboard/liste-comptes",
                f"/services/api/v1.7/_user_/_{USER_HASH}_/trading/accounts/summary/{PEA_ID}",
                f"/compte/{'e2f509c466f5294f15abd873dbbf8a62'}/rib",
                f"/compte/cav/{'e2f509c466f5294f15abd873dbbf8a62'}/mouvements",
                f"/compte/{'a8a23172b7e7c91c538831578242112e'}/rib",
                f"/compte/epargne/ldd/{'a8a23172b7e7c91c538831578242112e'}/mouvements",
            ],
        )

    def test_only_a_redirect_to_the_selector_counts_as_one(self):
        def redirect(location):
            return httpx.Response(302, headers={"Location": location})

        self.assertTrue(redirects_to_identity_selector(redirect("/connexion/lister-identites")))
        self.assertTrue(
            redirects_to_identity_selector(
                redirect("https://clients.boursobank.com/connexion/lister-identites/")
            )
        )
        self.assertFalse(redirects_to_identity_selector(redirect("/connexion/")))
        self.assertFalse(
            redirects_to_identity_selector(redirect("https://evil.example/connexion/lister-identites"))
        )
        self.assertFalse(redirects_to_identity_selector(httpx.Response(200, text="<html></html>")))


NOTICE_PATH = "/infos-profil/renouvellement-carte-exemple/0a1b2c3d4e5f6/1"
DISMISS_PATH = "/ignorer-bloquante/renouvellement-carte-exemple"


def notice_html(*, postponable=True):
    later = f'<a class="c-button" href="{DISMISS_PATH}">Voir plus tard</a>' if postponable else ""
    return (
        "<html><body><h1>Votre carte arrive à échéance</h1>"
        f'<a class="c-button" href="/cartes/commande">Continuer</a>{later}</body></html>'
    )


def profile_notice_handler(page, requested, *, dismiss_sticks=True):
    """The dashboard 302s to a notice under /infos-profil/ until its "later" link
    has been followed, which redirects to the home page."""
    dismissed = []
    fallback = default_handler()

    def handler(request: httpx.Request) -> httpx.Response:
        path = request.url.path
        requested.append(path)
        if path == "/dashboard/liste-comptes" and not dismissed:
            return httpx.Response(302, headers={"Location": "/infos-profil/"})
        if path == "/infos-profil/":
            return httpx.Response(302, headers={"Location": NOTICE_PATH})
        if path == NOTICE_PATH:
            return httpx.Response(200, text=page)
        if path == DISMISS_PATH:
            if dismiss_sticks:
                dismissed.append(path)
            return httpx.Response(302, headers={"Location": "/"})
        return fallback(request)

    return handler


class ProfileNoticeFlowTest(unittest.IsolatedAsyncioTestCase):
    async def test_postpones_the_notice_then_reads_the_dashboard(self):
        requested = []
        async with build_client(profile_notice_handler(notice_html(), requested)) as client:
            accounts = await _collect_accounts(client, today=TODAY)

        self.assertEqual(len(accounts), 3)
        self.assertEqual(
            requested[:7],
            ["/", "/dashboard/liste-comptes", "/infos-profil/", NOTICE_PATH, DISMISS_PATH, "/",
             "/dashboard/liste-comptes"],
        )
        self.assertNotIn("/cartes/commande", requested)

    async def test_a_notice_without_a_later_link_is_reported_not_clicked_through(self):
        requested = []
        page = notice_html(postponable=False)
        async with build_client(profile_notice_handler(page, requested)) as client:
            with self.assertRaises(AccountsFormatError) as raised:
                await _collect_accounts(client, today=TODAY)

        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")
        self.assertIn("renouvellement-carte-exemple", str(raised.exception))
        self.assertNotIn("/cartes/commande", requested)

    async def test_a_notice_that_comes_back_after_postponing_is_not_retried(self):
        requested = []
        handler = profile_notice_handler(notice_html(), requested, dismiss_sticks=False)
        async with build_client(handler) as client:
            with self.assertRaises(AccountsFormatError) as raised:
                await _collect_accounts(client, today=TODAY)

        self.assertEqual(raised.exception.code, "UPSTREAM_FORMAT_CHANGED")
        self.assertEqual(requested.count(DISMISS_PATH), 1)

    def test_only_a_same_origin_redirect_under_infos_profil_counts_as_a_notice(self):
        def redirect(location):
            return httpx.Response(302, headers={"Location": location})

        self.assertTrue(redirects_to_profile_notice(redirect("/infos-profil/")))
        self.assertTrue(redirects_to_profile_notice(redirect(f"https://clients.boursobank.com{NOTICE_PATH}")))
        self.assertFalse(redirects_to_profile_notice(redirect("/connexion/lister-identites")))
        self.assertFalse(redirects_to_profile_notice(redirect("https://evil.example/infos-profil/")))
        self.assertFalse(redirects_to_profile_notice(httpx.Response(200, text="<html></html>")))

    def test_the_later_link_is_found_whatever_its_quotes_and_entities(self):
        self.assertEqual(notice_dismiss_link(notice_html()), DISMISS_PATH)
        self.assertEqual(
            notice_dismiss_link("<a href='/ignorer-bloquante/x?a=1&amp;b=2'>Plus tard</a>"),
            "/ignorer-bloquante/x?a=1&b=2",
        )
        self.assertIsNone(notice_dismiss_link(notice_html(postponable=False)))


class FraudEducationPageTest(unittest.TestCase):
    def test_a_fraud_education_landing_is_not_a_wrong_password(self):
        home = (
            '<html><body><a href="/infos-profil/pedagogie-fraude/abc123/1">'
            "J'ai pris connaissance des consignes</a></body></html>"
        )
        self.assertTrue(is_fraud_education_page(home))

    def test_the_dashboard_is_not_a_fraud_landing(self):
        self.assertFalse(is_fraud_education_page(HOME_HTML))

    def test_the_securisation_page_is_not_a_fraud_landing(self):
        self.assertFalse(is_fraud_education_page("<html>/securisation/validation</html>"))

    def test_a_wrong_password_page_is_not_a_fraud_landing(self):
        self.assertFalse(
            is_fraud_education_page("<html>Identifiant ou mot de passe invalide</html>")
        )


if __name__ == "__main__":
    unittest.main()
