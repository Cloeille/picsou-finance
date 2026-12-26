"""The external connector contract in Python: what the models accept, and what they refuse.

The refusals mirror the backend's own tests (`connectors/snapshot/validate.rs`,
`connectors/snapshot/model.rs`, `connectors/external/manifest.rs`).
"""

import base64
import copy
import json
import logging
import os
import struct
import unittest
import zlib
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

from fastapi import HTTPException
from fastapi.testclient import TestClient
from pydantic import BaseModel, ValidationError

from picsou_sidecar import contract, external
from picsou_sidecar.app import KEY_ENV, KEY_HEADER
from picsou_sidecar.external import Account, Manifest, Snapshot, SyncAnswer

KEY = "external-kit-test-key"
HOLDING = {"id": "a", "name": "A", "quantity": "1", "value": "100.00"}
PORTFOLIO = {"id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
             "balance": "100.00", "holdings": [HOLDING]}
CASH = {"id": "cash", "name": "Cash", "type": "CHECKING", "currency": "EUR", "balance": "-5.00"}
OPERATION = {"externalId": "op-1", "date": "2026-01-15", "description": "Top-up", "amount": "50.00",
             "type": "TRANSFER"}
TRADE = {"externalId": "t-1", "date": "2026-01-15", "description": "Order", "amount": "-100.00", "type": "BUY",
         "holdingId": "a", "quantity": "1", "unitPrice": "100"}
MANIFEST = {
    "contractVersion": 1,
    "name": "Sample Source",
    "category": "investing",
    "accountTypes": ["BROKERAGE"],
    "login": {"type": "form", "fields": [{"id": "email", "type": "email", "label": {"en": "E-mail"}}]},
}


def png(width: int, height: int) -> bytes:
    """A PNG of one flat colour, written by hand: the tests need no imaging library."""
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = (b"\x00" + b"\x10\x80\xc0" * width) * height
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


LOGO = external.png_logo(png(64, 64))


def portfolio(account=None, holding=None) -> dict:
    document = {**PORTFOLIO, **(account or {})}
    if "holdings" not in (account or {}):
        document["holdings"] = [{**HOLDING, **(holding or {})}]
    return document


def snapshot(*accounts) -> dict:
    return {"contractVersion": 1, "snapshotComplete": True, "accounts": list(accounts)}


def changed(document: dict, path: str, value) -> dict:
    """A copy of `document` with the field at `path` (dots, list indexes) set, or removed for ...."""
    document = copy.deepcopy(document)
    *parents, last = path.split(".")
    target = document
    for key in parents:
        target = target[int(key)] if key.isdigit() else target[key]
    key = int(last) if last.isdigit() else last
    if value is ...:
        del target[key]
    else:
        target[key] = value
    return document


class ContractCase(unittest.TestCase):
    def assert_refused(self, model: type[BaseModel], document: dict, says: str):
        with self.assertRaises(ValidationError, msg=says) as refused:
            model.read(document)
        self.assertIn(says, str(refused.exception))


class SnapshotTest(ContractCase):
    def test_a_snapshot_is_read_and_written_back_as_it_was(self):
        document = snapshot(
            portfolio({"cash": "0", "transactions": [{**TRADE, "fees": "1.00"}]},
                      {"isin": "FR0019990001", "pnl": "-20.00", "priceDate": "2026-09-30"}),
            {**CASH, "transactions": [OPERATION],
             "history": [{"date": "2018-01-01", "balance": "1000.00", "invested": "1000.00"},
                         {"date": "2018-02-01", "balance": "-10.00", "invested": "-10.00"}]},
        )
        read = Snapshot.model_validate(document)
        self.assertEqual(read.document(), document)
        self.assertIsNone(read.refusal())
        # Built in Python, by field name, it is the same document.
        built = Snapshot(contract_version=1, snapshot_complete=True, accounts=read.accounts)
        self.assertEqual(built.document(), document)

    def test_an_amount_is_a_plain_decimal_string_and_nothing_else(self):
        for accepted in ("1234.56", "-12", "0.50", "999999999999.99999999", "10.000000000"):
            Snapshot.model_validate(snapshot({**CASH, "balance": accepted}))
        # The last four: a Decimal would round them into range, the backend reads every digit.
        for refused in (1234.56, 12, "+1", " 1", "1 ", "1_000", ".5", "1.", "1e3", "1,5", "", None, True,
                        "1000000000000", "0.000000001", "١٢", "1\n", "1.0000000000000000000000000001",
                        "123456789012.00000000000000001", "8.0000000000000000000000000000",
                        "999999999999.12345678000000000"):
            with self.subTest(refused=refused):
                self.assert_refused(Snapshot, snapshot({**CASH, "balance": refused}), "accounts.0.balance")

    def test_a_field_the_contract_does_not_name_is_refused_at_every_level(self):
        for document in (
            {**snapshot(), "currency": "EUR"},
            snapshot({**CASH, "invested": "1"}),
            snapshot({**CASH, "loans": []}),
            snapshot(portfolio(holding={"kind": "share"})),
            snapshot({**CASH, "transactions": [{**OPERATION, "pending": False}]}),
        ):
            self.assert_refused(Snapshot, document, "Extra inputs are not permitted")

    def test_nothing_is_coerced_and_the_version_and_currency_are_the_ones_read(self):
        for path, value in (("contractVersion", 2), ("contractVersion", "1"), ("contractVersion", True),
                            ("contractVersion", 1.0), ("contractVersion", ...), ("snapshotComplete", "true"),
                            ("snapshotComplete", 1),
                            ("snapshotComplete", ...), ("accounts", {}), ("accounts.0.currency", "usd"),
                            ("accounts.0.currency", ...), ("accounts.0.type", "REAL_ESTATE"),
                            ("accounts.0.id", "a b"), ("accounts.0.id", "x" * 65), ("accounts.0.name", " "),
                            ("accounts.0.name", "x" * 101), ("accounts.0.name", "a\nb")):
            with self.subTest(path=path, value=value):
                with self.assertRaises(ValidationError):
                    Snapshot.model_validate(changed(snapshot(CASH), path, value))

    def test_each_rule_of_an_account_is_the_backend_s(self):
        for account, says in (
            ({**CASH, "type": "SAVINGS"}, "only a CHECKING account is overdrawn"),
            ({**CASH, "cash": "1.00"}, "cash is only read with holdings"),
            ({**CASH, "balance": "1.00", "cash": "1.00", "holdings": []}, "cash is only read with holdings"),
            ({**CASH, "history": [{"date": (date.today() + timedelta(days=2)).isoformat(), "balance": "1"}]}, "must be before today"),
            ({**CASH, "openedAt": "1900-01-01"}, "must be a date from 1901 to today"),
            ({**CASH, "openedAt": (date.today() + timedelta(days=2)).isoformat()}, "must be a date from 1901 to today"),
            ({**CASH, "holdings": [HOLDING]}, "holdings must be empty on this account type"),
            (portfolio({"holdings": None}), "holdings is required on this account type"),
            (changed(PORTFOLIO, "holdings", ...), "holdings is required on this account type"),
            ({**CASH, "type": "OTHER", "balance": "5", "transactions": []},
             "transactions is only read on a CHECKING or SAVINGS account"),
            ({**CASH, "history": [{"date": "2018-01-01", "balance": "1"}] * 2}, "a history date must be unique"),
            ({**CASH, "type": "SAVINGS", "balance": "5", "history": [{"date": "2018-01-01", "balance": "-1"}]},
             "a history balance must be greater than or equal to 0"),
            ({**CASH, "history": [{"date": "2018-01-01", "balance": "1", "invested": "-1"}]},
             "invested must be greater than or equal to 0"),
            ({**CASH, "history": [{"date": "01/01/2018", "balance": "1"}]}, "must be a date between 1900 and 2100"),
            (portfolio({"cash": "-1"}), "must be greater than or equal to 0"),
            (portfolio({"type": "CRYPTO"}), "ticker is required on a CRYPTO account"),
            ({**CASH, "transactions": [OPERATION, OPERATION]}, "externalId must be unique"),
        ):
            with self.subTest(says=says):
                self.assert_refused(Snapshot, snapshot(account), says)
        # What the provider writes in a label is its own: only a manifest refuses what is not seen.
        for label in ("Soft\u00adhyphen", "zero\u200bwidth", "\U0001f469\u200d\U0001f4bb"):
            Snapshot.read(snapshot({**CASH, "name": label, "transactions": [{**OPERATION, "description": label}]}))
        for label in ("Soft\u00adhyphen", "zero\u200bwidth", "\u202eturned", "\u200d"):
            self.assert_refused(Manifest, {**MANIFEST, "name": label}, "printable characters")
        Manifest.read({**MANIFEST, "name": "Club \U0001f469\u200d\U0001f4bb"})
        # A day that is over in Picsou's time zone may not be over here.
        yesterday = (date.today() - timedelta(days=1)).isoformat()
        Snapshot.read(snapshot({**CASH, "openedAt": yesterday, "history": [{"date": yesterday, "balance": "1"}]}))
        # An empty list is read on every type; absent is read where an account is its balance.
        for account in ({**CASH, "holdings": []}, CASH, {**CASH, "type": "CROWDFUNDING", "balance": "5"}):
            Snapshot.model_validate(snapshot(account))

    def test_holdings_absent_is_not_holdings_empty(self):
        absent = Account.model_validate(CASH)
        empty = Account.model_validate({**CASH, "holdings": []})
        self.assertIsNone(absent.holdings)
        self.assertEqual(empty.holdings, [])
        self.assertNotIn("holdings", absent.document())
        self.assertEqual(empty.document()["holdings"], [])

    def test_each_rule_of_a_position_is_the_backend_s(self):
        for holding, says in (
            ({"name": ""}, "must be 1 to 255 printable characters"),
            ({"ticker": "A B"}, "must be 1 to 30 letters"),
            ({"ticker": "Unlisted-FUND"}, "must not start with UNLISTED-"),
            ({"ticker": "ACME\x1f"}, "must be 1 to 30 letters"),
            ({"isin": "FR001999000"}, "must be a 12-character ISIN"),
            ({"isin": "FR0019990001\x1f"}, "must be a 12-character ISIN"),
            ({"isin": "ß0019990001"}, "must be a 12-character ISIN"),
            ({"isin": "XF0001990001"}, "must be a 12-character ISIN"),
            ({"quantity": "600000", "averageBuyIn": "2000000"}, "cost more than 10^12 together"),
            ({"pnl": "-999999999999"}, "cost more than 10^12 together"),
            ({"quoteCurrency": "eur"}, "three-letter ISO 4217 code"),
            ({"pnl": "100.01"}, "pnl must not exceed value"),
            ({"pnl": "10.00", "averageBuyIn": "90"}, "a position states its cost once"),
            ({"priceDate": "1800-01-01"}, "must be a date between 1900 and 2100"),
            ({"priceDate": "2026-02-30"}, "must be a date between 1900 and 2100"),
            ({"priceDate": 20260101}, "Input should be a valid string"),
            ({"quantity": "-1"}, "must be greater than or equal to 0"),
            ({"value": ...}, "Field required"),
        ):
            with self.subTest(holding=holding):
                position = {key: value for key, value in {**HOLDING, **holding}.items() if value is not ...}
                self.assert_refused(Snapshot, snapshot(portfolio({"holdings": [position]})), says)
        # A ticker that is also the ISIN is one instrument, named once.
        for holding in ({"pnl": "-250.00", "ticker": "ACME"}, {"ticker": "FR0019990001", "isin": "fr0019990001"}):
            Snapshot.model_validate(snapshot(portfolio(holding=holding)))

    def test_an_instrument_and_an_id_appear_once_in_an_account(self):
        def two(first, second):
            other = {"id": "b", "name": "B", "quantity": "1", "value": "0", **second}
            return snapshot(portfolio({"holdings": [{**HOLDING, **first}, other]}))

        isin = {"isin": "FR0019990001"}
        for first, second in ((isin, isin), (isin, {"isin": "fr0019990001", "ticker": "ACME"}),
                              ({"ticker": "acme"}, {"ticker": "ACME"}),
                              # Priced under one key: the ticker of one is the ISIN of the other.
                              ({"ticker": "FR0019990001"}, {"ticker": "ACME", "isin": "FR0019990001"})):
            self.assert_refused(Snapshot, two(first, second), "name the same instrument")
        self.assert_refused(Snapshot, two({}, {"id": "a"}), "a position id must be unique")
        self.assert_refused(Snapshot, snapshot(CASH, CASH), "an account id must be unique")
        Snapshot.model_validate(two({}, {}))

    def test_each_rule_of_an_operation_is_the_backend_s(self):
        for operation, says in (
            ({"externalId": "op 1"}, "printable ASCII characters without spaces"),
            ({"externalId": "x" * 97}, "printable ASCII characters without spaces"),
            ({"amount": "0.00"}, "amount must not be zero"),
            ({"type": "CARD"}, "Input should be 'TRANSFER'"),
            ({"type": "BUY"}, "holdingId is required on a BUY or SELL"),
            ({"quantity": "1"}, "quantity is only read on a BUY or SELL"),
            ({"type": ...}, "Field required"),
            ({"date": "2026-1-5"}, "must be a date between 1900 and 2100"),
            ({"counterparty": ""}, "must be 1 to 255 printable characters"),
        ):
            with self.subTest(operation=operation):
                sent = {key: value for key, value in {**OPERATION, **operation}.items() if value is not ...}
                self.assert_refused(Snapshot, snapshot({**CASH, "transactions": [sent]}), says)

    def test_what_a_position_paid_or_cost_is_read_on_the_account_that_holds_it(self):
        paid = {**OPERATION, "type": "DIVIDEND"}
        for operation in (
            paid,
            {**paid, "holdingId": "a"},
            {**paid, "type": "INTEREST", "holdingId": "gone", "name": "Gone"},
            {**paid, "type": "TAX", "amount": "-5.00"},
            {**paid, "type": "FEE", "amount": "-1.00", "holdingId": "a"},
            OPERATION,
        ):
            with self.subTest(operation=operation):
                Snapshot.model_validate(snapshot(portfolio({"transactions": [operation]})))
        for operation, says in (
            ({**paid, "isin": "FR0019990001"}, "isin is only read with holdingId"),
            ({**paid, "holdingId": "a", "isin": "FR0019990001"}, "an operation's isin must be the one of the position"),
            ({**paid, "holdingId": "a", "fees": "1"}, "fees is only read on a BUY or SELL"),
            ({**OPERATION, "holdingId": "a"}, "holdingId is only read on what a position paid or cost"),
            ({**paid, "type": "INVESTMENT"}, "an operation must be TRANSFER, INTEREST, DIVIDEND, TAX, FEE, BUY or SELL"),
        ):
            with self.subTest(operation=operation):
                self.assert_refused(Snapshot, snapshot(portfolio({"transactions": [operation]})), says)
        # A cash account holds no position to name.
        self.assert_refused(Snapshot, snapshot({**CASH, "transactions": [{**paid, "holdingId": "a"}]}),
                            "holdingId is only read on an account that holds positions")

    def test_each_rule_of_a_trade_is_the_backend_s(self):
        for trade, says in (
            ({"holdingId": ...}, "holdingId is required on a BUY or SELL"),
            ({"quantity": ...}, "quantity is required on a BUY or SELL"),
            ({"unitPrice": ...}, "unitPrice is required on a BUY or SELL"),
            ({"quantity": "0"}, "quantity must not be zero"),
            ({"fees": "-1"}, "must be greater than or equal to 0"),
            ({"amount": "100.00"}, "amount must be negative on a BUY and positive on a SELL"),
            ({"type": "SELL"}, "amount must be negative on a BUY and positive on a SELL"),
            ({"isin": "FR0019990001"}, "an operation's isin must be the one of the position"),
            ({"ticker": "ACME"}, "an operation's ticker must be the one of the position"),
            ({"type": "DIVIDEND"}, "quantity is only read on a BUY or SELL"),
        ):
            with self.subTest(trade=trade):
                sent = {key: value for key, value in {**TRADE, **trade}.items() if value is not ...}
                self.assert_refused(Snapshot, snapshot(portfolio({"transactions": [sent]})), says)
        self.assert_refused(Snapshot, snapshot(portfolio({"transactions": [{**OPERATION, "type": "OTHER"}]})),
                            "an operation must be TRANSFER, INTEREST, DIVIDEND, TAX, FEE, BUY or SELL")
        self.assert_refused(Snapshot, snapshot({**CASH, "transactions": [TRADE]}),
                            "BUY and SELL are only read on an account that holds positions")
        # A position sold out is no longer listed: the trade says itself what it was.
        sold = {**TRADE, "type": "SELL", "amount": "100.00", "holdingId": "gone", "isin": "FR0019990001",
                "name": "Gone"}
        Snapshot.model_validate(snapshot(portfolio({"transactions": [sold]})))
        self.assert_refused(Snapshot, snapshot(portfolio({"type": "CRYPTO", "transactions": [sold]}, {"ticker": "BTC"})),
                            "ticker is required on a CRYPTO account")

    def test_a_position_says_where_it_belongs_each_axis_once(self):
        said = {"wealthTier": "EQUITY", "country": "FR", "logo": LOGO, "logoDark": LOGO,
                "sectors": [{"key": "technology", "weight": "60"}, {"key": "other", "weight": "40.5"}]}
        document = snapshot(portfolio(holding=said))
        self.assertEqual(Snapshot.model_validate(document).document(), document)
        Snapshot.model_validate(snapshot(portfolio(holding={
            "sector": "private_equity", "countries": [{"key": "FR", "weight": "50"}, {"key": "XU", "weight": "50"}]})))
        for holding, says in (
            ({"sector": "technology", "sectors": [{"key": "energy", "weight": "100"}]}, "sector must be left out"),
            ({"country": "FR", "countries": [{"key": "DE", "weight": "100"}]}, "country must be left out"),
            ({"sector": "software"}, "Input should be 'technology'"),
            ({"country": "fr"}, "must be an ISO 3166-1 code in two capitals"),
            ({"country": "FRA"}, "must be an ISO 3166-1 code in two capitals"),
            ({"wealthTier": "GROWTH"}, "Input should be 'SAFETY_NET'"),
            ({"sectors": []}, "sectors must hold at least one share"),
            ({"sectors": [{"key": "software", "weight": "100"}]}, "a key of sectors is not one this axis reads"),
            ({"countries": [{"key": "France", "weight": "100"}]}, "a key of countries is not one this axis reads"),
            ({"sectors": [{"key": "energy", "weight": "50"}] * 2}, "a key must appear once in sectors"),
            ({"sectors": [{"key": "energy", "weight": "0"}]}, "must be a share in percent"),
            ({"sectors": [{"key": "energy", "weight": "100.5"}]}, "must be a share in percent"),
            ({"sectors": [{"key": "energy", "weight": "1.0005"}]}, "must be a share in percent"),
            ({"sectors": [{"key": "energy", "weight": 50}]}, "Input should be a valid string"),
            ({"sectors": [{"key": "energy", "weight": "60"}, {"key": "utilities", "weight": "41.5"}]},
             "the weights of sectors must add up to 101 at most"),
            ({"logoDark": LOGO}, "logoDark is only read with logo"),
        ):
            with self.subTest(holding=holding):
                self.assert_refused(Snapshot, snapshot(portfolio(holding=holding)), says)

    def test_a_logo_is_a_small_png_in_base64_and_never_a_url(self):
        self.assertEqual(base64.b64decode(LOGO), png(64, 64))
        for side in (external.MIN_LOGO_SIDE, external.MAX_LOGO_SIDE):
            external.png_logo(png(side, side))
        for image, says in (
            (b"<svg xmlns='http://www.w3.org/2000/svg'/>", "must be a PNG image"),
            (b"\xff\xd8\xff\xe0 JFIF", "must be a PNG image"),
            (png(64, 64)[:20], "is not a PNG that can be read"),
            (png(64, 64)[:90], "is not a PNG that can be read"),
            (png(64, 64)[:-12], "is not a PNG that can be read"),
            (png(64, 64)[:60] + b"\x00" + png(64, 64)[61:], "is not a PNG that can be read"),
            (png(257, 64), "pixels a side"),
            (png(64, 31), "pixels a side"),
            (png(64, 64) + b"\x00" * external.MAX_LOGO_BYTES, "at most 48 KB"),
        ):
            with self.subTest(says=says), self.assertRaisesRegex(ValueError, says):
                external.png_logo(image)
        for logo, says in (("https://example.org/logo.png", "must be the base64 of a PNG image"),
                           ("data:image/png;base64,AAAA", "must be the base64 of a PNG image"),
                           (base64.b64encode(b"<svg/>").decode(), "must be a PNG image")):
            with self.subTest(logo=logo):
                self.assert_refused(Snapshot, snapshot(portfolio(holding={"logo": logo})), says)
                self.assert_refused(Manifest, {**MANIFEST, "logo": logo}, says)
        self.assert_refused(Manifest, {**MANIFEST, "logoDark": LOGO}, "logoDark is only read with logo")
        self.assertEqual(Manifest.model_validate({**MANIFEST, "logo": LOGO, "logoDark": LOGO}).logo, LOGO)

    def test_the_savings_books_read_like_savings_and_employee_savings_may_hold_positions(self):
        book = {**CASH, "type": "LIVRET_A", "balance": "1000.00", "openedAt": "2018-01-01",
                "transactions": [OPERATION]}
        document = snapshot(book, {**PORTFOLIO, "id": "plan", "type": "EMPLOYEE_SAVINGS"},
                            {**CASH, "id": "bare", "type": "EMPLOYEE_SAVINGS", "balance": "50.00"})
        self.assertEqual(Snapshot.model_validate(document).document(), document)
        for kind in ("LDDS", "LEP", "LIVRET_JEUNE", "PEL", "CEL"):
            Snapshot.model_validate(snapshot({**book, "type": kind}))
        self.assert_refused(Snapshot, snapshot({**book, "balance": "-1.00"}), "only a CHECKING account is overdrawn")
        self.assert_refused(Snapshot, snapshot({**book, "holdings": [HOLDING]}), "holdings must be empty")
        self.assert_refused(Snapshot, snapshot({**book, "openedAt": "01/01/2018"}), "must be a date between 1900 and 2100")

    def test_another_currency_is_read_on_an_account_that_is_a_balance_alone(self):
        pocket = {**CASH, "id": "pocket", "currency": "USD", "balance": "1000.00"}
        document = snapshot(pocket)
        self.assertEqual(Snapshot.model_validate(document).document(), document)
        for account, says in (
            ({**PORTFOLIO, "currency": "USD"}, "currency must be EUR on an account that holds positions"),
            ({**pocket, "type": "CROWDFUNDING"}, "currency must be EUR on an account that holds positions"),
            ({**pocket, "transactions": [OPERATION]}, "transactions is only read on an account in EUR"),
            ({**pocket, "history": [{"date": "2018-01-01", "balance": "1"}]}, "history is only read on an account in EUR"),
            ({**pocket, "currency": "Usd"}, "must be the ISO 4217 code of a currency"),
            ({**pocket, "currency": "XAU"}, "must be the ISO 4217 code of a currency"),
            ({**pocket, "currency": "XBT"}, "must be the ISO 4217 code of a currency"),
        ):
            with self.subTest(says=says):
                self.assert_refused(Snapshot, snapshot(account), says)

    def test_what_travels_has_the_names_of_the_contract_and_no_other(self):
        # Python's own names build a document; one read from the wire never has them.
        self.assert_refused(Snapshot, {"contract_version": 1, "snapshot_complete": True, "accounts": []},
                            "Extra inputs are not permitted")
        self.assert_refused(Snapshot, snapshot({**CASH, "opened_at": "2018-01-01"}), "Extra inputs are not permitted")
        self.assert_refused(SyncAnswer, {"session_state": "opaque", "snapshot": snapshot()},
                            "Extra inputs are not permitted")

    def test_a_snapshot_is_bounded_as_a_whole(self):
        def marked(count: int) -> dict:
            holdings = [{**HOLDING, "id": f"h{i}", "value": "0", "logo": LOGO, "logoDark": LOGO} for i in range(count)]
            return snapshot(portfolio({"balance": "0", "holdings": holdings}))

        Snapshot.read(marked(external.MAX_LOGOS // 2))
        self.assert_refused(Snapshot, marked(external.MAX_LOGOS // 2 + 1), "at most 100 images")
        many = [{**CASH, "id": f"a{account}",
                 "transactions": [{**OPERATION, "externalId": f"op-{i}", "description": "é" * 250}
                                  for i in range(1_000)]} for account in range(4)]
        self.assert_refused(SyncAnswer, {"sessionState": "opaque", "snapshot": snapshot(*many)},
                            "the snapshot must be at most 2097152 bytes")
        self.assert_refused(SyncAnswer, {"sessionState": "é" * (external.MAX_SESSION_BYTES // 2 + 1),
                                         "snapshot": snapshot()}, "sessionState must be 1 to 262144 bytes")

    def test_the_lists_are_capped(self):
        many = [{**CASH, "id": f"a{i}"} for i in range(external.MAX_ACCOUNTS + 1)]
        self.assert_refused(Snapshot, snapshot(*many), "at most 50 items")
        loans = [{**HOLDING, "id": f"loan-{i}"} for i in range(external.MAX_HOLDINGS + 1)]
        self.assert_refused(Snapshot, snapshot(portfolio({"holdings": loans})), "at most 2000 items")

    def test_a_snapshot_picsou_would_not_write_says_why(self):
        def loans(count: int, balance: str) -> Snapshot:
            holdings = [{"id": f"loan-{i}", "name": "Loan", "quantity": "1", "value": "10.00"} for i in range(count)]
            return Snapshot.model_validate(snapshot({"id": "loans", "name": "Loans", "type": "CROWDFUNDING",
                                                     "currency": "EUR", "balance": balance, "holdings": holdings}))

        # A cent a position, and never more than one unit over the account.
        for count, balance, written in ((3, "30.03", True), (3, "29.97", True), (3, "30.04", False),
                                        (0, "0.01", True), (0, "0.02", False), (500, "5001.00", True),
                                        (500, "5001.01", False)):
            with self.subTest(count=count, balance=balance):
                self.assertEqual(loans(count, balance).refusal() is None, written)
        self.assertIn("'loans' do not add up", loans(3, "31.00").refusal())
        partial = Snapshot.model_validate({**snapshot(CASH), "snapshotComplete": False})
        self.assertEqual(partial.refusal(), "the snapshot says it is incomplete")
        cash = Snapshot.model_validate(snapshot(portfolio({"balance": "150.00", "cash": "50.00"})))
        self.assertIsNone(cash.refusal())

    def test_a_refusal_never_repeats_the_value_it_refuses(self):
        with self.assertRaises(ValidationError) as refused:
            Snapshot.model_validate(snapshot({**CASH, "balance": "12 345,67", "name": "Marker name\n"}))
        self.assertNotIn("12 345,67", str(refused.exception))
        self.assertNotIn("Marker name", str(refused.exception))

    def test_a_sync_answers_the_snapshot_beside_the_session_to_store(self):
        answer = SyncAnswer.model_validate({"sessionState": "opaque", "snapshot": snapshot(CASH)})
        self.assertEqual(answer.document(), {"sessionState": "opaque", "snapshot": snapshot(CASH)})
        self.assert_refused(SyncAnswer, {"sessionState": "", "snapshot": snapshot()}, "sessionState")
        self.assert_refused(SyncAnswer, {"snapshot": snapshot()}, "sessionState")


class ManifestTest(ContractCase):
    def test_the_reference_manifest_is_inside_the_contract_and_unchanged_by_a_round_trip(self):
        path = Path(__file__).resolve().parents[1] / "example-auth" / "manifest.json"
        if not path.exists():  # the base image holds the kit alone
            self.skipTest("services/example-auth is not beside the kit here")
        document = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(Manifest.model_validate(document).document(), document)

    def test_a_minimal_manifest_is_accepted(self):
        self.assertEqual(Manifest.model_validate(MANIFEST).document(), MANIFEST)

    def test_each_rule_of_a_manifest_is_the_backend_s(self):
        select = {"id": "region", "type": "select", "label": {"en": "Region"}}
        factor = {"id": "OTP", "type": "code", "label": {"en": "Code"}}
        for path, value in (
            ("contractVersion", 2), ("contractVersion", True), ("contractVersion", 1.0), ("contractVersion", ...),
            ("logo", "data:"), ("name", " "), ("name", "x" * 41), ("name", ...),
            ("version", "x" * 21), ("description", {"fr": "Sans anglais"}), ("description", {"en": "x" * 201}),
            ("description", {"en": "ok", "it": "no"}), ("category", "insurance"), ("keywords", ["k"] * 11),
            ("keywords", ["x" * 31]), ("color", "teal"), ("color", "#0f766"), ("accountTypes", []),
            ("accountTypes", ["REAL_ESTATE"]), ("accountTypes", ["PEA", "PEA"]), ("name", "Trade\u200b Republic"), ("name", "Trade Republic\u061c"), ("login.type", "browser"), ("login.fields", []),
            ("login.fields", [MANIFEST["login"]["fields"][0]] * 2), ("login.fields.0.id", "Email"),
            ("login.fields.0.id", "e-mail"), ("login.fields.0.type", "checkbox"),
            ("login.fields.0.label", {"en": "x" * 61}), ("login.fields.0.required", "yes"),
            ("login.fields.0.minLength", -1), ("login.fields.0.options", [{"value": "a", "label": {"en": "A"}}]),
            ("login.fields.0", select), ("login.fields.0", {**select, "options": []}),
            ("login.fields.0", {**MANIFEST["login"]["fields"][0], "minLength": 9, "maxLength": 8}),
            ("login.fields.0.maxLength", 0), ("login.fields.0.maxLength", 1001), ("login.fields.0.minLength", 1001),
            ("login.fields.0", {**select, "options": [{"value": "a", "label": {"en": "A"}}] * 2}),
            ("login.fields.0", {**select, "minLength": 2, "options": [{"value": "a", "label": {"en": "A"}}]}),
            ("login.notice", {"en": "x" * 501}), ("login.secondFactors", [factor] * 5),
            ("login.secondFactors", [factor, factor]), ("login.secondFactors", [{**factor, "id": "otp"}]),
            ("login.secondFactors", [{**factor, "type": "sms"}]), ("login.secondFactors", [{**factor, "length": 13}]),
            ("capabilities", {"history": True}), ("capabilities", {"logout": 1}),
            ("timeouts", {"initiateSeconds": 181}), ("timeouts", {"completeSeconds": 0}),
            ("timeouts", {"syncSeconds": 601}),
        ):
            with self.subTest(path=path, value=value):
                with self.assertRaises(ValidationError):
                    Manifest.model_validate(changed(MANIFEST, path, value))
        accepted = changed(MANIFEST, "login.fields.0", {**select, "options": [{"value": "a", "label": {"en": "A"}}]})
        accepted = changed(accepted, "login.secondFactors", [factor, {"id": "APP", "type": "app", "label": {"en": "App"}}])
        accepted = changed(accepted, "timeouts", {"initiateSeconds": 180, "completeSeconds": 300, "syncSeconds": 600})
        self.assertEqual(Manifest.model_validate(accepted).document(), accepted)


class SidecarSideTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {KEY_ENV: KEY})
        key.start()
        self.addCleanup(key.stop)
        self.headers = {KEY_HEADER: KEY}

    def test_the_codes_are_constants_named_after_themselves(self):
        self.assertEqual(len(external.ERROR_CODES), 16)
        for code in external.ERROR_CODES:
            self.assertEqual(getattr(external, code), code)
            self.assertIn(external.STATUS[code], range(400, 600))

    def test_an_error_is_a_code_of_the_contract_with_its_usual_status(self):
        refused = external.error(external.INVALID_CREDENTIALS)
        self.assertIsInstance(refused, HTTPException)
        self.assertEqual((refused.status_code, refused.detail), (401, "INVALID_CREDENTIALS"))
        self.assertEqual(external.error(external.INVALID_DATA, 502).status_code, 502)
        with self.assertRaises(ValueError):
            external.error("The password is wrong")

    def test_a_session_state_is_read_back_and_anything_else_is_invalid(self):
        state = {"cookies": [{"name": "sid", "value": "é"}], "v": 1}
        self.assertEqual(external.decode_session(external.encode_session(state)), state)
        nested = base64.urlsafe_b64encode(b"[" * 100_000).decode()
        for unreadable in ("", "not base64!", "bm90IGpzb24=", "WzFd", "e30", "é", "bnVsbA==", nested):
            with self.subTest(unreadable=unreadable[:20]):
                with self.assertRaises(HTTPException) as refused:
                    external.decode_session(unreadable)
                self.assertEqual((refused.exception.status_code, refused.exception.detail),
                                 (400, "INVALID_SESSION_STATE"))

    def _app(self, manifest=MANIFEST):
        return external.create_connector_app(manifest, log=logging.getLogger("external-kit-test"))

    def test_the_app_serves_its_manifest_to_the_key_holder_only(self):
        with TestClient(self._app()) as client:
            self.assertEqual(client.get("/manifest").status_code, 401)
            served = client.get("/manifest", headers=self.headers)
        self.assertEqual((served.status_code, served.json()), (200, MANIFEST))
        self.assertEqual(self._app(Manifest.model_validate(MANIFEST)).routes[-1].path, "/manifest")

    def test_a_manifest_outside_the_contract_stops_the_connector_at_startup(self):
        with self.assertRaises(ValidationError):
            self._app({**MANIFEST, "logo": "data:image/png;base64,AAAA"})
        changed_since = Manifest.model_validate(MANIFEST)
        changed_since.name = " "
        with self.assertRaises(ValidationError):
            self._app(changed_since)
        # Inside every bound of a field, and larger than Picsou reads.
        with self.assertRaisesRegex(ValueError, "at most 163840 bytes"):
            label = {lang: "\U0001f600" * 60 for lang in ("en", "fr", "de", "es")}
            options = [{"value": str(i), "label": label} for i in range(30)]
            fields = [{"id": f"f{i}", "type": "select", "label": label, "options": options} for i in range(6)]
            self._app(changed(MANIFEST, "login.fields", fields))

    def test_a_malformed_body_and_an_unforeseen_failure_answer_a_code(self):
        class Call(BaseModel):
            sessionState: str

        app = self._app()

        @app.post("/sync")
        async def sync(call: Call) -> dict:
            raise RuntimeError("marker-secret in an exception")

        # The exception never reaches the server, which would log its message whole.
        with self.assertLogs("external-kit-test", level="ERROR") as logged:
            with TestClient(app) as client:
                malformed = [client.post("/sync", headers=self.headers, content=body)
                             for body in (b"{", b"[]", b"{}", b'{"sessionState": 1}')]
                failed = client.post("/sync", headers=self.headers, json={"sessionState": "x"})
        for response in malformed:
            self.assertEqual((response.status_code, response.json()), (400, {"detail": "INVALID_DATA"}))
        self.assertEqual((failed.status_code, failed.json()), (500, {"detail": "INTERNAL_ERROR"}))
        self.assertEqual(len(logged.output), 1)
        self.assertIn("error_type=RuntimeError", logged.output[0])
        self.assertNotIn("marker-secret", logged.output[0])

    def test_the_contract_test_types_a_wrong_code_only_where_this_login_asks_one(self):
        """Three connectors inside the contract: an approval in an app, a login that opens the
        session at once, and the second of two codes of different lengths."""
        class Start(BaseModel):
            fields: dict[str, str]
            locale: str

        class Finish(BaseModel):
            processId: str
            code: str | None = None

        class Stored(BaseModel):
            sessionState: str

        label = {"en": "Factor"}
        app_factor = {"id": "APP", "type": "app", "label": label}
        codes = [{"id": f"CODE{n}", "type": "code", "label": label, "length": n} for n in (6, 8)]
        session = {"sessionState": external.encode_session({"id": "s-1"})}

        def connector(factors, asked, code):
            app = self._app(changed(MANIFEST, "login.secondFactors", factors))

            @app.post("/initiate")
            async def initiate(start: Start) -> dict:
                if asked is None:
                    return {"mfaRequired": False, **session}
                return {"mfaRequired": True, "processId": "p-1", "mfaType": asked}

            @app.post("/complete")
            async def complete(finish: Finish) -> dict:
                if finish.processId != "p-1":
                    raise external.error(external.AUTH_ATTEMPT_EXPIRED)
                if len(finish.code or "") != len(code or ""):
                    raise external.error(external.INVALID_DATA)
                if finish.code != code:
                    raise external.error(external.INVALID_OTP)
                return session

            @app.post("/sync")
            @app.post("/logout")
            async def nothing(stored: Stored) -> dict:
                return {}

            return app

        for factors, asked, typed in (([app_factor], "APP", None), ([codes[0]], None, "242424"), (codes, "CODE8", "24242424")):
            with self.subTest(asked=asked):
                class Bound(contract.ExternalConnectorContract):
                    app = connector(factors, asked, typed)
                    login = {field["id"]: f"typed-{field['id']}-0001" for field in MANIFEST["login"]["fields"]}
                    code = typed

                result = unittest.TestResult()
                Bound("test_no_credential_is_echoed_in_an_answer_or_a_log").run(result)
                self.assertEqual((result.testsRun, result.errors + result.failures), (1, []))


if __name__ == "__main__":
    unittest.main()
