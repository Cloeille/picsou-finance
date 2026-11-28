"""Saxo OpenAPI answers to the accounts payload. Synthetic figures only."""

import json
import unittest
from decimal import Decimal

from saxo_parser import (
    SaxoFormatError,
    account_type,
    build_account,
    decimal_value,
    is_active_account,
    is_eur_account,
    yahoo_ticker,
)


def position(**overrides):
    line = {
        "PositionBase": {"AssetType": "Stock", "Status": "Open", "Amount": 10, "OpenPrice": 150},
        "PositionView": {"MarketValue": 2000, "MarketValueInBaseCurrency": 1840.25,
                         "MarketValueOpenInBaseCurrency": 1380, "ProfitLossOnTradeInBaseCurrency": 460.25},
        "DisplayAndFormat": {"Symbol": "AAPL:xnas", "Description": "Apple Inc.", "Currency": "USD"},
    }
    for group, values in overrides.items():
        line[group] = {**line.get(group, {}), **values} if values is not None else None
    return line


def exact(raw):
    """A position as the sidecar reads it: JSON parsed with exact decimals."""
    return json.loads(json.dumps(raw), parse_float=Decimal)


ACCOUNT = {"AccountKey": "ak-1", "AccountId": "9000001", "Currency": "EUR", "Active": True}


class DecimalTest(unittest.TestCase):
    def test_numbers_are_exact_and_nothing_else_is_a_number(self):
        self.assertEqual(decimal_value(Decimal("0.1")), Decimal("0.1"))
        self.assertEqual(decimal_value(12), Decimal("12"))
        for raw in (None, True, "12", float("nan"), Decimal("Infinity")):
            self.assertIsNone(decimal_value(raw), raw)


class TickerTest(unittest.TestCase):
    def test_symbols_take_the_yahoo_suffix_of_their_exchange(self):
        cases = {
            "AAPL:xnas": "AAPL", "BRK.B:xnys": "BRK-B", "MC:xpar": "MC.PA", "iwda:xams": "IWDA.AS",
            "EUNL:XETR": "EUNL.DE", "700:xhkg": "0700.HK", "NPN:xjse": "NPN:XJSE", "FUND1": "FUND1",
        }
        for symbol, ticker in cases.items():
            self.assertEqual(yahoo_ticker(symbol), ticker, symbol)
        self.assertIsNone(yahoo_ticker(" "))
        self.assertIsNone(yahoo_ticker("A" * 31))


class AccountTest(unittest.TestCase):
    def test_an_eur_account_carries_saxo_values_per_unit(self):
        account = build_account(ACCOUNT, {"CashBalance": Decimal("250.50")}, [exact(position())])
        self.assertEqual(account["externalId"], "ak-1")
        self.assertEqual(account["name"], "Saxo 9000001")
        self.assertEqual(account["type"], "COMPTE_TITRES")
        self.assertEqual(account["cashBalance"], Decimal("250.50"))
        self.assertEqual(account["balanceEur"], Decimal("2090.75"))
        self.assertTrue(account["snapshotComplete"])
        line = account["positions"][0]
        self.assertEqual(line["symbol"], "AAPL")
        self.assertEqual(line["quantity"], Decimal("10"))
        self.assertEqual(line["currentValueEur"], Decimal("1840.25"))
        self.assertEqual(line["currentPrice"], Decimal("184.025"))
        self.assertEqual(line["buyingPriceEur"], Decimal("138"))
        self.assertEqual(line["pnlEur"], Decimal("460.25"))
        self.assertEqual(line["quoteCurrency"], "EUR")

    def test_derivatives_closed_and_empty_lines_are_left_out(self):
        lines = [
            exact(position(PositionBase={"AssetType": "CfdOnStock"})),
            exact(position(PositionBase={"Status": "Closed"})),
            exact(position(PositionBase={"Amount": 0})),
        ]
        account = build_account(ACCOUNT, {"CashBalance": 100}, lines)
        self.assertEqual(account["positions"], [])
        self.assertEqual(account["balanceEur"], Decimal("100"))

    def test_a_share_without_a_value_fails_the_snapshot_instead_of_lowering_the_balance(self):
        unvalued = exact(position(PositionView={"MarketValueInBaseCurrency": None,
                                                "ExposureInBaseCurrency": None}))
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, {"CashBalance": 100}, [unvalued])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_an_account_without_its_cash_or_key_is_refused(self):
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, {}, [])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")
        with self.assertRaises(SaxoFormatError) as raised:
            build_account({"Currency": "EUR"}, {"CashBalance": 1}, [])
        self.assertEqual(raised.exception.code, "INVALID_DATA")

    def test_an_eur_instrument_falls_back_to_its_own_figures_except_a_bond_price(self):
        etf = exact(position(
            PositionBase={"AssetType": "Etf", "OpenPrice": 450, "Amount": 4},
            PositionView={"MarketValueInBaseCurrency": None, "MarketValueOpenInBaseCurrency": None,
                          "MarketValue": 2000},
            DisplayAndFormat={"Symbol": "CW8:xpar", "Currency": "EUR"},
        ))
        bond = exact(position(
            PositionBase={"AssetType": "Bond", "OpenPrice": 98.5, "Amount": 4},
            PositionView={"MarketValueInBaseCurrency": None, "MarketValueOpenInBaseCurrency": None,
                          "MarketValue": 396, "ExposureInBaseCurrency": 400},
            DisplayAndFormat={"Symbol": "FR0000:xpar", "Currency": "EUR"},
        ))
        lines = build_account(ACCOUNT, {"CashBalance": 0}, [etf, bond])["positions"]
        self.assertEqual(lines[0]["symbol"], "CW8.PA")
        self.assertEqual(lines[0]["currentPrice"], Decimal("500"))
        self.assertEqual(lines[0]["buyingPriceEur"], Decimal("450"))
        self.assertEqual(lines[1]["currentValueEur"], Decimal("396"))
        self.assertIsNone(lines[1]["buyingPriceEur"])

    def test_exposure_values_a_foreign_share_when_the_market_value_is_missing(self):
        line = exact(position(PositionView={"MarketValueInBaseCurrency": None,
                                            "ExposureInBaseCurrency": 920}))
        self.assertEqual(build_account(ACCOUNT, {"CashBalance": 0}, [line])["positions"][0]["currentValueEur"],
                         Decimal("920"))

    def test_a_pea_is_recognised_by_its_name(self):
        self.assertEqual(account_type({"DisplayName": "Mon PEA"}), "PEA")
        self.assertEqual(account_type({"AccountSubType": "Pea"}), "PEA")
        self.assertEqual(account_type({"DisplayName": "Compte titres"}), "COMPTE_TITRES")
        self.assertEqual(account_type({"DisplayName": "PEAK fund"}), "COMPTE_TITRES")

    def test_currency_and_activity_filters(self):
        self.assertTrue(is_eur_account({"Currency": "eur"}))
        self.assertFalse(is_eur_account({"Currency": "USD"}))
        self.assertFalse(is_eur_account({}))
        self.assertTrue(is_active_account({}))
        self.assertFalse(is_active_account({"Active": False}))


if __name__ == "__main__":
    unittest.main()
