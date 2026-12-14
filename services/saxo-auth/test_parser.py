"""Saxo OpenAPI answers to the accounts payload. Synthetic figures only."""

import itertools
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


_ids = itertools.count(1)


def position(**overrides):
    line = {
        "PositionId": f"p-{next(_ids)}",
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


def balance(cash, positions_total=0):
    """A /balances answer: the cash and Saxo's own total of the account's non-margin lines."""
    return {"Currency": "EUR", "CashBalance": cash, "NonMarginPositionsValue": positions_total}


class DecimalTest(unittest.TestCase):
    def test_numbers_are_exact_and_nothing_else_is_a_number(self):
        self.assertEqual(decimal_value(Decimal("0.1")), Decimal("0.1"))
        self.assertEqual(decimal_value(12), Decimal("12"))
        for raw in (None, True, "12", float("nan"), Decimal("Infinity")):
            self.assertIsNone(decimal_value(raw), raw)

    def test_a_number_out_of_any_plausible_range_is_invalid_data(self):
        for raw in ("1e1000000", "-1e1000000", "1e-1000000", "1e16"):
            with self.assertRaises(SaxoFormatError) as raised:
                decimal_value(Decimal(raw))
            self.assertEqual(raised.exception.code, "INVALID_DATA", raw)
        self.assertEqual(decimal_value(Decimal("0e1000000")).as_tuple().exponent, 0)
        self.assertEqual(decimal_value(Decimal("999999999999999.99")), Decimal("999999999999999.99"))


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
        account = build_account(ACCOUNT, balance(Decimal("250.50"), Decimal("1840.25")), [exact(position())])
        self.assertEqual(account["externalId"], "ak-1")
        self.assertEqual(account["name"], "Saxo 9000001")
        self.assertEqual(account["type"], "COMPTE_TITRES")
        self.assertEqual(account["cashBalance"], Decimal("250.50"))
        self.assertEqual(account["balanceEur"], Decimal("2090.75"))
        self.assertEqual(account["providerPositionsValueEur"], Decimal("1840.25"))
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
            exact(position(PositionBase={"AssetType": "FxSpot"})),
            exact(position(PositionBase={"Status": "Closed", "AssetType": None})),
            exact(position(PositionBase={"Status": "Closed"})),
            exact(position(PositionBase={"Amount": 0})),
        ]
        account = build_account(ACCOUNT, balance(100), lines)
        self.assertEqual(account["positions"], [])
        self.assertEqual(account["balanceEur"], Decimal("100"))

    def test_a_share_without_a_value_fails_the_snapshot_instead_of_lowering_the_balance(self):
        unvalued = exact(position(PositionView={"MarketValueInBaseCurrency": None,
                                                "ExposureInBaseCurrency": None}))
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, balance(100), [unvalued])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_an_account_without_its_cash_or_key_is_refused(self):
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, {"Currency": "EUR", "NonMarginPositionsValue": 0}, [])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")
        with self.assertRaises(SaxoFormatError) as raised:
            build_account({"Currency": "EUR"}, balance(1), [])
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
        lines = build_account(ACCOUNT, balance(0), [etf, bond])["positions"]
        self.assertEqual(lines[0]["symbol"], "CW8.PA")
        self.assertEqual(lines[0]["currentPrice"], Decimal("500"))
        self.assertEqual(lines[0]["buyingPriceEur"], Decimal("450"))
        self.assertEqual(lines[1]["currentValueEur"], Decimal("396"))
        self.assertIsNone(lines[1]["buyingPriceEur"])

    def test_exposure_values_a_foreign_share_when_the_market_value_is_missing(self):
        line = exact(position(PositionView={"MarketValueInBaseCurrency": None,
                                            "ExposureInBaseCurrency": 920}))
        self.assertEqual(build_account(ACCOUNT, balance(0), [line])["positions"][0]["currentValueEur"],
                         Decimal("920"))

    def test_a_pea_is_recognised_by_its_subtype_only(self):
        for subtype in ("Pea", "PEA", "PEA_PME", "PeaPme"):
            self.assertEqual(account_type({"AccountSubType": subtype}), "PEA", subtype)
        # A nickname or a number never makes a PEA, and PEA_PME is not a securities account.
        self.assertEqual(account_type({"DisplayName": "Mon PEA", "AccountId": "PEA-1"}), "COMPTE_TITRES")
        self.assertEqual(account_type({"AccountSubType": "None", "DisplayName": "PEA"}), "COMPTE_TITRES")
        self.assertEqual(account_type({}), "COMPTE_TITRES")

    def test_currency_and_activity_filters(self):
        self.assertTrue(is_eur_account({"Currency": "eur"}))
        self.assertFalse(is_eur_account({"Currency": "USD"}))
        self.assertTrue(is_active_account({}))
        self.assertFalse(is_active_account({"Active": False}))

    def test_an_account_without_a_readable_currency_is_invalid_not_left_out(self):
        for row in ({}, {"Currency": None}, {"Currency": ""}, {"Currency": 978}, {"Currency": "EURO"}):
            with self.assertRaises(SaxoFormatError) as raised:
                is_eur_account(row)
            self.assertEqual(raised.exception.code, "INVALID_DATA", row)

    def test_a_balance_not_in_eur_or_without_saxos_lines_total_is_refused(self):
        for answer in ({"CashBalance": 1, "NonMarginPositionsValue": 0},
                       {**balance(1), "Currency": "USD"}):
            with self.assertRaises(SaxoFormatError) as raised:
                build_account(ACCOUNT, answer, [])
            self.assertEqual(raised.exception.code, "INVALID_DATA")
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, {"Currency": "EUR", "CashBalance": 1}, [])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_a_position_listed_twice_is_refused_but_two_lots_of_one_ticker_are_not(self):
        first, second = position(), position()
        lots = build_account(ACCOUNT, balance(0, 3680.5), [exact(first), exact(second)])
        self.assertEqual(len(lots["positions"]), 2)
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, balance(0, 3680.5), [exact(first), exact(first)])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_a_position_without_a_readable_id_is_refused_unless_it_is_left_out(self):
        for unreadable in (None, "", 7):
            with self.assertRaises(SaxoFormatError) as raised:
                build_account(ACCOUNT, balance(0, 1840.25), [exact({**position(), "PositionId": unreadable})])
            self.assertEqual(raised.exception.code, "INVALID_DATA", unreadable)
        cfd = {**position(PositionBase={"AssetType": "CfdOnStock"}), "PositionId": None}
        self.assertEqual(build_account(ACCOUNT, balance(0), [exact(cfd)])["positions"], [])

    def test_a_position_without_its_type_is_invalid_and_an_unknown_type_incomplete(self):
        for missing in (None, "", 7):
            with self.assertRaises(SaxoFormatError) as raised:
                build_account(ACCOUNT, balance(0), [exact(position(PositionBase={"AssetType": missing}))])
            self.assertEqual(raised.exception.code, "INVALID_DATA", missing)
        no_base = exact(position())
        del no_base["PositionBase"]["AssetType"]
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, balance(0), [no_base])
        self.assertEqual(raised.exception.code, "INVALID_DATA")
        with self.assertRaises(SaxoFormatError) as raised:
            build_account(ACCOUNT, balance(0), [exact(position(PositionBase={"AssetType": "Warrant"}))])
        self.assertEqual(raised.exception.code, "PORTFOLIO_INCOMPLETE")

if __name__ == "__main__":
    unittest.main()
