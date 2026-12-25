"""What the example connector answers, call by call."""

import copy
import json
import os
import unittest
from datetime import date
from decimal import Decimal
from pathlib import Path
from unittest.mock import patch

from fastapi.testclient import TestClient
from picsou_sidecar.app import KEY_ENV, KEY_HEADER
from picsou_sidecar.external import MAX_LOGOS, Manifest, SyncAnswer, decode_session, encode_session

import main
import snapshot

KEY = "example-connector-test-key"
PROVIDER = json.loads((Path(main.__file__).parent / "provider.json").read_text(encoding="utf-8"))
LOGIN = {"email": "ada@example.org", "password": main.PASSWORD}


class ExampleConnectorTest(unittest.TestCase):
    def setUp(self):
        key = patch.dict(os.environ, {KEY_ENV: KEY})
        key.start()
        self.addCleanup(key.stop)
        client = TestClient(main.app)
        client.headers[KEY_HEADER] = KEY
        self.client = self.enterContext(client)

    def post(self, path, body, code=None, status=200):
        response = self.client.post(path, json=body)
        self.assertEqual(response.status_code, status, response.text)
        if code is not None:
            self.assertEqual(response.json(), {"detail": code})
        return response

    def sign_in(self, email=LOGIN["email"]) -> str:
        started = self.post("/initiate", {"fields": {**LOGIN, "email": email}}).json()
        if not started["mfaRequired"]:
            return started["sessionState"]
        return self.post("/complete", {"processId": started["processId"], "code": main.CODE}).json()["sessionState"]

    def test_the_manifest_is_the_file_beside_the_code(self):
        served = self.client.get("/manifest").json()
        self.assertEqual(served, json.loads((Path(main.__file__).parent / "manifest.json").read_text("utf-8")))
        manifest = Manifest.model_validate(served)
        self.assertEqual([factor.id for factor in manifest.login.second_factors], [main.SECOND_FACTOR])

    def test_a_sign_in_asks_for_the_code_then_answers_a_session(self):
        started = self.post("/initiate", {"fields": LOGIN, "locale": "fr"}).json()
        self.assertEqual(set(started), {"mfaRequired", "processId", "mfaType"})
        self.assertEqual((started["mfaRequired"], started["mfaType"]), (True, "OTP"))
        finished = self.post("/complete", {"processId": started["processId"], "code": main.CODE}).json()
        self.assertEqual(set(finished), {"sessionState"})
        # The session holds what lets the connector in again, and nothing of the login.
        self.assertEqual(set(decode_session(finished["sessionState"])), {"v", "until"})
        # A used attempt is over.
        self.post("/complete", {"processId": started["processId"], "code": main.CODE}, "AUTH_ATTEMPT_EXPIRED", 410)

    def test_a_trusted_member_is_signed_in_without_a_second_factor(self):
        started = self.post("/initiate", {"fields": {**LOGIN, "email": "trusted@example.org"}}).json()
        self.assertEqual(set(started), {"mfaRequired", "sessionState"})
        self.assertIs(started["mfaRequired"], False)
        self.post("/sync", {"sessionState": started["sessionState"]})

    def test_a_wrong_login_is_refused_whatever_is_wrong(self):
        for fields in ({**LOGIN, "password": "wrong"}, {**LOGIN, "email": "not-an-address"}, {}, {"email": "a@b"}):
            with self.subTest(fields=sorted(fields)):
                self.post("/initiate", {"fields": fields}, "INVALID_CREDENTIALS", 401)

    def test_a_wrong_code_can_be_tried_again_three_times_in_all(self):
        process_id = self.post("/initiate", {"fields": LOGIN}).json()["processId"]
        self.post("/complete", {"processId": process_id, "code": "000000"}, "INVALID_OTP", 401)
        self.post("/complete", {"processId": process_id}, "INVALID_OTP", 401)
        self.post("/complete", {"processId": process_id, "code": main.CODE})
        process_id = self.post("/initiate", {"fields": LOGIN}).json()["processId"]
        for _ in range(main.MAX_CODE_TRIES):
            self.post("/complete", {"processId": process_id, "code": "000000"}, "INVALID_OTP", 401)
        self.post("/complete", {"processId": process_id, "code": main.CODE}, "AUTH_ATTEMPT_EXPIRED", 410)

    def test_an_attempt_is_released_once_however_it_ends(self):
        released = []

        async def release(attempt):
            released.append(attempt)

        with patch.object(main, "_release", release), patch.object(main._pending, "_dispose", release):
            for codes in ((main.CODE,), ("000000", main.CODE), ("000000",) * main.MAX_CODE_TRIES):
                process_id = self.post("/initiate", {"fields": LOGIN}).json()["processId"]
                for code in codes:
                    self.client.post("/complete", json={"processId": process_id, "code": code})
        self.assertEqual(len(released), 3)

    def test_an_attempt_left_too_long_has_expired(self):
        process_id = self.post("/initiate", {"fields": LOGIN}).json()["processId"]
        with patch("time.time", return_value=main.time.time() + main._pending.ttl_seconds + 1):
            self.post("/complete", {"processId": process_id, "code": main.CODE}, "AUTH_ATTEMPT_EXPIRED", 410)

    def test_a_sync_answers_the_whole_snapshot_and_the_session_to_keep(self):
        session = self.sign_in()
        with patch("time.time", return_value=main.time.time() + 3600):
            answer = SyncAnswer.model_validate(self.post("/sync", {"sessionState": session, "history": True}).json())
        self.assertGreater(decode_session(answer.session_state)["until"], decode_session(session)["until"])
        portfolio, wallet = answer.snapshot.accounts
        self.assertEqual((portfolio.id, portfolio.type, portfolio.balance), ("portfolio", "BROKERAGE", "18450.00"))
        self.assertEqual(
            [h.document() for h in portfolio.holdings],
            [
                {"id": "deal-2041", "name": "Acme Robotics (Series B)", "quantity": "100", "value": "12500.00",
                 "pnl": "2500.00", "priceDate": "2026-03-31", "wealthTier": "EQUITY", "sector": "technology",
                 "countries": [{"key": "FR", "weight": "70"}, {"key": "DE", "weight": "30"}],
                 "logo": PROVIDER["deals"][0]["badge_png"]},
                # Listed: beyond its place in the pyramid, where it belongs is Picsou's own to say.
                {"id": "deal-2188", "name": "Northwind Energy", "isin": "FR0019990001", "quantity": "48",
                 "averageBuyIn": "100.00", "value": "5950.00", "wealthTier": "EQUITY"},
            ],
        )
        self.assertEqual((wallet.id, wallet.type, wallet.balance, wallet.holdings), ("wallet", "CHECKING", "320.50", None))
        self.assertEqual(
            [(o.external_id, o.amount, o.type) for o in wallet.transactions],
            [("mv-1001", "10000.00", "TRANSFER"), ("mv-1002", "-10000.00", "INVESTMENT"),
             ("mv-1003", "5100.00", "TRANSFER"), ("mv-1004", "-5000.00", "INVESTMENT"),
             ("mv-1005-capital", "200.00", "INVESTMENT"), ("mv-1005-interest", "52.50", "INTEREST"),
             ("mv-1006", "-12.00", "TAX"), ("mv-1007", "-20.00", "FEE")],
        )
        self.assertEqual(
            [o.document() for o in portfolio.transactions][1:3],
            [{"externalId": "or-3002", "date": "2026-02-03", "description": "Buy order or-3002",
              "amount": "-5000.00", "type": "BUY", "holdingId": "deal-2188",
              "isin": "FR0019990001", "name": "Northwind Energy", "quantity": "50", "unitPrice": "100.00", "fees": "0.00"},
             {"externalId": "or-3003", "date": "2026-03-02", "description": "Sell order or-3003",
              "amount": "200.00", "type": "SELL", "holdingId": "deal-2188",
              "isin": "FR0019990001", "name": "Northwind Energy", "quantity": "2", "unitPrice": "100.00", "fees": "0.00"}],
        )
        # What the positions paid or cost, each under its position when the provider names one,
        # and the cash taken out.
        self.assertEqual(
            [(o.external_id, o.amount, o.type, o.holding_id) for o in portfolio.transactions][3:],
            [("st-4001", "100.00", "DIVIDEND", "deal-2188"), ("st-4002", "-30.00", "TAX", "deal-2188"),
             ("st-4003", "50.00", "INTEREST", "deal-2041"), ("st-4004", "-10.00", "FEE", None),
             ("st-4005", "-110.00", "TRANSFER", None)],
        )
        self.assertEqual(
            [p.document() for p in portfolio.history],
            [{"date": "2026-01-31", "balance": "10000.00", "invested": "10000.00"},
             {"date": "2026-02-28", "balance": "15000.00", "invested": "15000.00"},
             # The provider did not say what the portfolio had cost that day: left out.
             {"date": "2026-03-31", "balance": "18450.00"}],
        )
        self.assertEqual((portfolio.opened_at, wallet.opened_at), ("2026-01-05", "2026-01-05"))

    def test_a_session_that_is_over_or_unreadable_says_which(self):
        expired = self.sign_in("expired@example.org")
        self.post("/sync", {"sessionState": expired}, "SESSION_EXPIRED", 401)
        session = self.sign_in()
        with patch("time.time", return_value=main.time.time() + main.SESSION_SECONDS + 1):
            self.post("/sync", {"sessionState": session}, "SESSION_EXPIRED", 401)
        for not_ours in ({}, {"v": 2, "until": 1}, {"v": 1, "until": "1"}, {"v": 1, "until": True}):
            self.post("/sync", {"sessionState": encode_session(not_ours)}, "INVALID_SESSION_STATE", 400)
        # Removing a connection whose session is over still answers.
        self.assertEqual(self.post("/logout", {"sessionState": expired}, status=204).content, b"")
        self.post("/logout", {"sessionState": encode_session({})}, "INVALID_SESSION_STATE", 400)

    def test_a_provider_that_changed_its_answer_stops_the_sync_without_a_snapshot(self):
        session = self.sign_in()
        for broken in ("{}", '{"wallet": {"balance_cents": 1.5, "movements": []}, "portfolio_cents": 0, "deals": []}', "not json",
                       json.dumps({**PROVIDER, "deals": [{**PROVIDER["deals"][0], "units": "n/a"}]}),
                       json.dumps({**PROVIDER, "deals": [{**PROVIDER["deals"][0], "footprint": ["FR"]}]})):
            with self.subTest(broken=broken), patch.object(Path, "read_text", return_value=broken):
                with self.assertLogs("example-connector", level="WARNING") as logged:
                    self.post("/sync", {"sessionState": session}, "UPSTREAM_FORMAT_CHANGED", 502)
                self.assertIn("error_type=", logged.output[0])

    def test_positions_that_do_not_add_up_to_the_provider_s_total_are_never_sent(self):
        session = self.sign_in()
        misread = copy.deepcopy(PROVIDER)
        misread["deals"][0]["valued_cents"] -= 500
        with patch.object(Path, "read_text", return_value=json.dumps(misread)):
            self.post("/sync", {"sessionState": session}, "PORTFOLIO_INCOMPLETE", 502)


    def test_a_snapshot_too_large_for_picsou_says_the_data_cannot_be_read(self):
        session = self.sign_in()
        large = copy.deepcopy(PROVIDER)
        large["wallet"]["movements"] = [
            {"ref": f"mv-{i}", "on": "2026-01-05", "label": "é" * 250, "kind": "TOP_UP", "cents": 100} for i in range(4500)]
        with patch.object(Path, "read_text", return_value=json.dumps(large)):
            self.post("/sync", {"sessionState": session}, "INVALID_DATA", 502)


class SnapshotTest(unittest.TestCase):
    def test_cents_become_a_decimal_string_and_nothing_else_is_an_amount(self):
        self.assertEqual([snapshot.euros(cents) for cents in (0, 5, -1200, 1250000)],
                         ["0.00", "0.05", "-12.00", "12500.00"])
        for wrong in (12.5, "1200", None, True):
            with self.subTest(wrong=wrong), self.assertRaises(TypeError):
                snapshot.euros(wrong)

    def test_a_movement_the_connector_does_not_know_is_other_by_choice(self):
        provider = copy.deepcopy(PROVIDER)
        provider["wallet"]["movements"] = [
            {"ref": "mv-2001", "on": "2026-04-01", "label": "Welcome gift", "kind": "GIFT", "cents": 1000}]
        (operation,) = snapshot.read(provider).accounts[1].transactions
        self.assertEqual((operation.type, operation.amount), ("OTHER", "10.00"))

    def test_a_member_who_holds_nothing_has_an_empty_list_of_positions(self):
        provider = {"wallet": {"balance_cents": 0, "movements": []}, "portfolio_cents": 0, "deals": []}
        portfolio, wallet = snapshot.read(provider).accounts
        self.assertEqual(portfolio.document()["holdings"], [])
        self.assertEqual(wallet.document()["transactions"], [])
        # What the provider does not say is left out of the snapshot, never guessed.
        self.assertNotIn("openedAt", wallet.document())

    def test_an_industry_the_connector_does_not_know_is_left_out(self):
        provider = copy.deepcopy(PROVIDER)
        provider["deals"][0].update(industry="AEROSPACE", footprint=None, badge_png=None)
        acme, northwind = (h.document() for h in snapshot.read(provider).accounts[0].holdings)
        self.assertEqual(acme["wealthTier"], "EQUITY")
        for field in ("sector", "sectors", "country", "countries", "logo"):
            self.assertNotIn(field, acme)
            self.assertNotIn(field, northwind)
        self.assertEqual(northwind["wealthTier"], "EQUITY")

    def test_what_the_provider_leaves_at_zero_or_unsaid_never_stops_a_sync(self):
        provider = copy.deepcopy(PROVIDER)
        # A repayment of capital alone, a position given for free, and today among the past days.
        provider["wallet"]["movements"][4]["interest_cents"] = 0
        del provider["deals"][1]["unit_cost_cents"]
        provider["month_ends"].append({"on": date.today().isoformat(), "valued_cents": 1845000})
        portfolio, wallet = snapshot.read(provider).accounts
        self.assertEqual([o.external_id for o in wallet.transactions if o.external_id.startswith("mv-1005")],
                         ["mv-1005-capital"])
        self.assertEqual((portfolio.holdings[1].pnl, portfolio.holdings[1].average_buy_in), (None, None))
        self.assertEqual(len(portfolio.history), 3)

    def test_a_position_sold_out_is_still_named_by_its_orders(self):
        provider = copy.deepcopy(PROVIDER)
        del provider["deals"][1]
        order = snapshot.read(provider).accounts[0].transactions[2]
        self.assertEqual((order.holding_id, order.isin, order.name), ("deal-2188", "FR0019990001", "Northwind Energy"))

    def test_a_fee_of_the_whole_account_names_no_position(self):
        provider = copy.deepcopy(PROVIDER)
        provider["statement"][3]["deal"] = None
        self.assertIsNone(snapshot.read(provider).accounts[0].transactions[6].holding_id)

    def test_what_is_optional_and_unreadable_is_left_out_and_the_figures_stay(self):
        provider = copy.deepcopy(PROVIDER)
        provider["deals"][0].update(isin=None, badge_png="bm90IGEgcG5n", footprint={"FR": 0, "DE": Decimal("33.33333")},
                                    units=Decimal("0.00000001"), paid_cents=None)
        provider["orders"][0]["cents"] = provider["statement"][3]["cents"] = 0
        provider["wallet"]["movements"][6]["cents"] = 0
        portfolio, wallet = snapshot.read(provider).accounts
        acme = portfolio.holdings[0].document()
        self.assertEqual((acme["quantity"], acme["sector"], acme["countries"]),
                         ("0.00000001", "technology", [{"key": "DE", "weight": "33.333"}]))
        self.assertNotIn("logo", acme)
        sent = [o.external_id for account in (portfolio, wallet) for o in account.transactions]
        for zero in ("or-3001", "st-4004", "mv-1007"):
            self.assertNotIn(zero, sent)

    def test_a_badge_of_another_type_leaves_the_position_without_a_logo(self):
        for badge in ({"url": "https://club.example/a.png"}, 12):
            with self.subTest(badge=badge):
                provider = copy.deepcopy(PROVIDER)
                provider["deals"][0].update(isin=None, badge_png=badge)
                self.assertNotIn("logo", snapshot.read(provider).accounts[0].holdings[0].document())

    def test_heavy_logos_leave_room_for_the_figures(self):
        heavy = "A" * 60_000
        with patch.object(snapshot, "_mark", return_value=heavy), patch("picsou_sidecar.external.png_logo"):
            provider = copy.deepcopy(PROVIDER)
            provider["deals"] = [{**provider["deals"][0], "id": i} for i in range(40)]
            held = snapshot.read(provider).accounts[0].holdings
        self.assertEqual(sum(h.logo is not None for h in held), 1024 * 1024 // 60_000)

    def test_no_more_logos_are_sent_than_a_snapshot_carries(self):
        provider = copy.deepcopy(PROVIDER)
        provider["deals"] = [{**provider["deals"][0], "id": i} for i in range(MAX_LOGOS + 1)]
        held = snapshot.read(provider).accounts[0].holdings
        self.assertEqual([h.logo is not None for h in held], [True] * MAX_LOGOS + [False])


if __name__ == "__main__":
    unittest.main()
