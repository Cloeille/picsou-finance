"""E*TRADE's `/accounts` parsing and the read path, against synthetic HTTP responses."""

import json
import os
import unittest
from decimal import Decimal
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient
from picsou_sidecar import KEY_HEADER

import main
import session

KEY = "test-key"
CLIENT_HEADERS = {KEY_HEADER: KEY}

PAGE = "<html><script>pageConfig['uaa_vt'] = \"tok-synthetic\";</script></html>"


def overview(accounts: list[dict] | None = None) -> dict:
    return {
        "success": True,
        "data": {
            "SPAccountsOverviewDisplay": {
                "selectedEmployeeId": "emp-synthetic",
                "selectedIndex": 0,
                "accountsList": accounts if accounts is not None else [account()],
            }
        },
    }


def account(account_id: int = 401, name: str = "Example Corp ESPP") -> dict:
    return {
        "accountId": account_id,
        "accountDetailsList": [
            {
                "accountLongName": name,
                "accountIndex": 0,
                "encryptedEmployeeId": "emp-synthetic",
            }
        ],
    }


def holding(tab: dict) -> dict:
    return {"success": True, "data": {"SPPlanTabDisplay": tab}}


def tab(
    espp: list[dict] | None = None, gsps: list[dict] | None = None, **extra
) -> dict:
    return {
        "espp": {"list": espp if espp is not None else [lot("EXMP", "10", "8")]},
        "gsps": {"list": gsps if gsps is not None else []},
        "rs": None,
        "ps": None,
        "options": None,
        "sars": None,
        "pse": {"count": 0, "list": []},
        "cash": None,
        "ospc": {"count": 0, "totalAmount": 0, "list": None},
        **extra,
    }


def lot(
    ticker: str,
    shares: str,
    price: str,
    historical: int = 0,
    *,
    plan_id: str | int | None = None,
    plan_date: str = "01-JAN-2024",
    source: str | None = "Employee Contribution",
) -> dict:
    payload = {
        "tickerSymbol": ticker,
        "sharesObtained": shares,
        "price": price,
        "isHistorical": historical,
        "planDate": plan_date,
        "contributionSource": source,
    }
    if plan_id is not None:
        payload["planId"] = plan_id
    return payload


def transport(
    *,
    page: str = PAGE,
    page_status: int = 200,
    account_payload: dict | None = None,
    account_status: int = 200,
    holdings_payload: dict | None = None,
    holdings_status: int = 200,
    seen_requests: list | None = None,
) -> httpx.MockTransport:
    def handler(request: httpx.Request) -> httpx.Response:
        if seen_requests is not None:
            seen_requests.append(request)
        if request.url.path == session.STOCKPLAN_PATH:
            if page_status == 200:
                return httpx.Response(200, text=page)
            return httpx.Response(
                page_status, headers={"location": "https://us.etrade.com/etx/pxy/login"}
            )
        if request.headers.get(session.TOKEN_HEADER) != "tok-synthetic":
            return httpx.Response(401, json={"message_type": "UNAUTHORIZED"})
        if request.url.path == session.ACCOUNT_LIST_PATH:
            if account_status != 200:
                return httpx.Response(account_status)
            return httpx.Response(
                200, json=account_payload if account_payload is not None else overview()
            )
        if request.url.path == session.HOLDINGS_PATH:
            if holdings_status != 200:
                return httpx.Response(holdings_status)
            return httpx.Response(
                200,
                json=holdings_payload
                if holdings_payload is not None
                else holding(tab()),
            )
        return httpx.Response(404)

    return httpx.MockTransport(handler)


def session_state(cookies: list | None = None) -> str:
    if cookies is None:
        cookies = [
            {
                "name": "SMSESSION",
                "value": "sid-synthetic",
                "domain": ".etrade.com",
                "path": "/",
            }
        ]
    return json.dumps({"cookies": cookies})


class AccountsTest(unittest.TestCase):
    def call(self, mock_transport, state: str | None = None):
        original = session.new_client
        with (
            patch.dict(os.environ, {"APP_SIDECAR_API_KEY": KEY}),
            patch.object(
                session,
                "new_client",
                lambda cookies, transport=None: original(cookies, mock_transport),
            ),
            TestClient(main.app) as client,
        ):
            return client.post(
                "/accounts",
                json={"sessionState": state or session_state()},
                headers=CLIENT_HEADERS,
            )

    def test_espp_and_drip_lots_are_merged_by_ticker_with_a_weighted_usd_cost(self):
        raw = holding(
            tab(
                espp=[
                    lot("exmp", "10", "8"),
                    lot("EXMP", "5", "12"),
                    lot("EXMP", "99", "1", historical=1),
                    lot("ZERO", "0", "5"),
                ],
                gsps=[lot("EXMP", "3", "9")],
            )
        )
        response = self.call(transport(holdings_payload=raw))
        self.assertEqual(response.status_code, 200, response.text)
        accounts = response.json()
        self.assertEqual(len(accounts), 1)
        account_payload = accounts[0]
        self.assertEqual(account_payload["externalId"], "401")
        self.assertEqual(account_payload["name"], "Example Corp ESPP")
        self.assertEqual(account_payload["type"], "BROKERAGE")
        self.assertEqual(account_payload["currency"], "USD")
        self.assertTrue(account_payload["snapshotComplete"])
        self.assertEqual(len(account_payload["positions"]), 1)
        position = account_payload["positions"][0]
        self.assertEqual(position["symbol"], "EXMP")
        self.assertEqual(position["label"], "EXMP")
        self.assertEqual(Decimal(str(position["quantity"])), Decimal("18"))
        self.assertEqual(
            Decimal(str(position["buyingPriceUsd"])), Decimal(167) / Decimal(18)
        )
        self.assertEqual(position["quoteCurrency"], "USD")

    def test_active_lots_expose_their_purchase_date_and_cost(self):
        raw = holding(
            tab(
                espp=[
                    lot(
                        "EXMP",
                        "10",
                        "8",
                        plan_id=101,
                        plan_date="01-JAN-2024",
                        source="Employee Contribution",
                    ),
                    lot(
                        "EXMP",
                        "2",
                        "8",
                        plan_id=102,
                        plan_date="01-JAN-2024",
                        source="Company Match",
                    ),
                ],
                gsps=[
                    {
                        **lot(
                            "EXMP",
                            "1",
                            "9",
                            plan_id=201,
                            plan_date="01-JAN-2025",
                            source=None,
                        ),
                        "shareType": "DRIP",
                    }
                ],
            )
        )
        response = self.call(transport(holdings_payload=raw))
        self.assertEqual(response.status_code, 200, response.text)
        lots = response.json()[0]["lots"]
        self.assertEqual(
            [
                (
                    entry["externalId"],
                    entry["symbol"],
                    entry["acquiredDate"],
                    Decimal(str(entry["quantity"])),
                    entry["source"],
                )
                for entry in lots
            ],
            [
                ("plan-101", "EXMP", "2024-01-01", Decimal("10"), "Employee Contribution"),
                ("plan-102", "EXMP", "2024-01-01", Decimal("2"), "Company Match"),
                ("plan-201", "EXMP", "2025-01-01", Decimal("1"), "DRIP"),
            ],
        )
        self.assertEqual(Decimal(str(lots[0]["buyingPriceUsd"])), Decimal("8"))

    def test_a_malformed_date_or_duplicate_lot_id_fails_the_snapshot(self):
        for raw_lots in (
            [lot("EXMP", "1", "8", plan_id=1, plan_date="2024-01-01")],
            [lot("EXMP", "1", "8", plan_id=1), lot("EXMP", "2", "8", plan_id=1)],
        ):
            with self.subTest(raw_lots=raw_lots):
                response = self.call(
                    transport(holdings_payload=holding(tab(espp=raw_lots)))
                )
                self.assertEqual(response.status_code, 502)
                self.assertEqual(
                    response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"}
                )

    def test_the_page_token_is_never_stored_and_is_sent_on_both_json_calls(self):
        seen: list[httpx.Request] = []
        response = self.call(transport(seen_requests=seen))
        self.assertEqual(response.status_code, 200, response.text)
        self.assertNotIn("tok-synthetic", response.text)
        api_calls = [r for r in seen if r.url.path != session.STOCKPLAN_PATH]
        self.assertEqual(len(api_calls), 2)
        for request in api_calls:
            self.assertEqual(request.headers[session.TOKEN_HEADER], "tok-synthetic")

    def test_multiple_plan_accounts_each_read_their_own_holdings(self):
        accounts = [account(401, "Plan A"), account(402, "Plan B")]
        response = self.call(transport(account_payload=overview(accounts)))
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual([a["externalId"] for a in response.json()], ["401", "402"])
        self.assertEqual([a["name"] for a in response.json()], ["Plan A", "Plan B"])

    def test_login_redirect_or_refused_session_is_session_expired(self):
        for page_status in (302, 401):
            with self.subTest(status=page_status):
                response = self.call(transport(page_status=page_status))
                self.assertEqual(response.status_code, 401)
                self.assertEqual(response.json(), {"detail": "SESSION_EXPIRED"})
        response = self.call(transport(account_status=403))
        self.assertEqual(
            (response.status_code, response.json()),
            (401, {"detail": "SESSION_EXPIRED"}),
        )

    def test_only_another_cookie_or_a_malformed_state_is_refused(self):
        other = session_state(
            [{"name": "ETSESSION", "value": "x", "domain": ".etrade.com", "path": "/"}]
        )
        response = self.call(transport(), state=other)
        self.assertEqual(
            (response.status_code, response.json()),
            (401, {"detail": "SESSION_EXPIRED"}),
        )
        response = self.call(transport(), state="{}")
        self.assertEqual(
            (response.status_code, response.json()), (400, {"detail": "INVALID_DATA"})
        )

    def test_a_changed_page_or_json_shape_is_upstream_format_changed(self):
        for mock_transport in (
            transport(page="<html>changed</html>"),
            transport(account_payload={"success": False}),
            transport(
                holdings_payload=holding(
                    tab(
                        espp=[{"tickerSymbol": "", "sharesObtained": "1", "price": "1"}]
                    )
                )
            ),
            transport(
                holdings_payload=holding(
                    tab(
                        espp=[
                            {
                                "tickerSymbol": "EXMP",
                                "sharesObtained": "x",
                                "price": "1",
                            }
                        ]
                    )
                )
            ),
        ):
            with self.subTest():
                response = self.call(mock_transport)
                self.assertEqual(response.status_code, 502)
                self.assertIn(
                    response.json()["detail"],
                    ("UPSTREAM_FORMAT_CHANGED", "PORTFOLIO_INCOMPLETE"),
                )

    def test_a_partial_supported_lot_container_is_upstream_format_changed(self):
        base = tab(espp=[lot("EXMP", "1", "8")])
        for extra in (
            {"espp": {"count": 1, "list": None}},
            {"espp": {"count": 1, "list": []}},
            {"espp": {"count": 2, "list": [lot("EXMP", "1", "8")]}},
            {"gsps": {"count": 1, "list": None}},
            {"gsps": {"totalAmount": 10, "list": []}},
        ):
            with self.subTest(extra=extra):
                response = self.call(
                    transport(holdings_payload=holding({**base, **extra}))
                )
                self.assertEqual(response.status_code, 502)
                self.assertEqual(
                    response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"}
                )

    def test_a_non_object_json_root_is_upstream_format_changed(self):
        for mock_transport in (
            transport(account_payload=["not", "an", "object"]),
            transport(holdings_payload=["not", "an", "object"]),
        ):
            with self.subTest():
                response = self.call(mock_transport)
                self.assertEqual(response.status_code, 502)
                self.assertEqual(
                    response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"}
                )

    def test_an_unsupported_holding_class_makes_the_snapshot_incomplete(self):
        for extra in (
            {"rs": {"list": [{"tickerSymbol": "EXMP", "sharesObtained": "1"}]}},
            {"options": {"list": [{"tickerSymbol": "EXMP"}]}},
            {"cash": {"balance": 10}},
            {"cash": {"count": 0, "list": [], "balance": 10}},
            {"ospc": {"count": 1, "totalAmount": 10, "list": None}},
            {"futureClass": {"list": [{"tickerSymbol": "EXMP"}]}},
            {"futureClass": {"holdings": [{"tickerSymbol": "EXMP"}]}},
            {"futureClass": {"count": 0, "balance": 10}},
        ):
            with self.subTest(extra=extra):
                response = self.call(transport(holdings_payload=holding(tab(**extra))))
                self.assertEqual(response.status_code, 502)
                self.assertEqual(response.json(), {"detail": "PORTFOLIO_INCOMPLETE"})

    def test_unknown_metadata_does_not_fail_the_snapshot(self):
        response = self.call(
            transport(
                holdings_payload=holding(
                    tab(planName="Example Corp ESPP", planMeta={"count": 0, "list": []})
                )
            )
        )
        self.assertEqual(response.status_code, 200, response.text)

    def test_non_finite_numbers_are_upstream_format_changed(self):
        for raw_lots in (
            [lot("EXMP", "NaN", "8")],
            [lot("EXMP", "1", "Infinity")],
            [lot("EXMP", "1", "NaN")],
        ):
            with self.subTest(raw_lots=raw_lots):
                response = self.call(
                    transport(holdings_payload=holding(tab(espp=raw_lots)))
                )
                self.assertEqual(response.status_code, 502)
                self.assertEqual(
                    response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"}
                )

    def test_an_empty_account_list_is_a_complete_empty_portfolio(self):
        payload = overview([])
        response = self.call(transport(account_payload=payload))
        self.assertEqual(response.status_code, 200, response.text)
        self.assertEqual(response.json(), [])

    def test_a_lot_without_a_broker_id_keeps_its_id_when_quantity_changes(self):
        lot_id = main._lot_id(
            lot("EXMP", "10", "8"),
            "EXMP",
            main._plan_date("01-JAN-2024"),
            "Employee Contribution",
            Decimal("8"),
        )
        for shares in ("6", "4", "1"):
            self.assertEqual(
                lot_id,
                main._lot_id(
                    lot("EXMP", shares, "8"),
                    "EXMP",
                    main._plan_date("01-JAN-2024"),
                    "Employee Contribution",
                    Decimal("8"),
                ),
            )

    def test_a_rate_limit_or_outage_is_upstream_unavailable(self):
        for status in (429, 503):
            with self.subTest(status=status):
                response = self.call(transport(account_status=status))
                self.assertEqual(response.status_code, 503)
                self.assertEqual(response.json(), {"detail": "UPSTREAM_UNAVAILABLE"})


if __name__ == "__main__":
    unittest.main()
