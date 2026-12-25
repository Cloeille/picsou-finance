"""Current-account operations through detail-dav: the hop against the fake bank, and the parsers."""

import json
import unittest
from datetime import date
from decimal import Decimal
from unittest.mock import patch

import httpx

import bank
import dav
import fixtures
from fixtures import number_body, operation, synthesis_item
from test_accounts import session_state
from test_login import ALL_KINDS, BankTestCase


class HopTest(BankTestCase):
    def setUp(self):
        super().setUp()
        self.bank.logged_in = True

    def read(self):
        response = self.post("/accounts", {"sessionState": session_state()})
        self.assertEqual(response.status_code, 200, response.text)
        return response.json()

    def current(self, body):
        return next(a for a in body["accounts"] if a["kind"] == "CURRENT_ACCOUNT")

    def warning(self, body):
        # Only current accounts carry one.
        self.assertEqual({a["kind"] for a in body["accounts"] if "transactionWarning" in a}, {"CURRENT_ACCOUNT"})
        return self.current(body)["transactionWarning"]

    def check_not_read(self, stage):
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertNotIn("transactions", self.current(body))
        self.assertEqual(self.current(body)["balance"], "1234.56")
        self.assertIn(f"stage={stage}", "\n".join(logs.output))
        return body

    def test_the_current_account_carries_its_booked_operations(self):
        # The journey config holds a float: read as text, never re-serialised.
        with self.assertLogs(level="DEBUG") as logs:
            body = self.read()
        self.assertIsNone(self.warning(body))
        rows = self.current(body)["transactions"]
        self.assertEqual([{k: v for k, v in r.items() if k != "externalId"} for r in rows], [
            {"date": "2026-12-07", "description": "PRLV SEPA EXEMPLE – REF 0001", "amount": "-42.1",
             "kind": "PRELEVEMENT"},
            {"date": "2026-12-07", "description": "Salaire Exemple – REF 0001", "amount": "1500.0",
             "kind": "PRELEVEMENT"},
            {"date": "2026-12-04", "description": "CB EXEMPLE – REF 0001", "amount": "-3.99", "kind": "PRELEVEMENT"},
        ])
        ids = [r["externalId"] for r in rows]
        self.assertEqual(len(set(ids)), 3)
        for ident in ids:
            self.assertRegex(ident, r"^c[0-9a-f]{32}-0$")
            self.assertNotIn("0000000000a", ident)
        self.assertNotIn("transactions", next(a for a in body["accounts"] if a["kind"] == "LIVRET_A"))
        sso = self.bank.paths("/bff/api/context/sso/v1")[0][5]
        self.assertEqual(sso["id_parcours"], "DETAIL-COMPTE-DAV")
        self.assertEqual(json.loads(sso["nav_context"]),
                         {"contexte_specifique": {"numero_compte": "00000000001", "id_element_contrat": "ec-0001"}})
        # The journey's own cookies stay in the hop; CA-Connect's session goes on to the next sync's hop.
        self.assertNotIn("DAVSID", body["sessionState"])
        self.assertIn("MAUI_J_SESSION_ID", body["sessionState"])
        text = "\n".join(logs.output)
        for secret in ("PRLV", "Salaire", "42.1", "0000000000a1", "00000000001", "2026", fixtures.DAV_CODE,
                       fixtures.DAV_STATE, fixtures.CONTEXT_ID, "dav-xsrf-0001", "fake-dav-session"):
            self.assertNotIn(secret, text)
        self.assertIn("pending operations not imported: 2", text)
        order = [c[2].removeprefix("/ca-test/bff/") for c in self.bank.calls if c[2].startswith("/ca-test/bff/")]
        self.assertEqual(order, ["security/standalonelogout", "security/user", "security/login", "context",
                                 "compte/detail", "operations/a-venir/information", "operations/imputees",
                                 "operations/a-venir/detail"])

    def test_a_connect_base_url_in_the_config_works_too(self):
        self.bank.dav_config = {**fixtures.DAV_CONFIG, "xConnectUrl": "https://client.ca-connect.credit-agricole.fr"}
        self.assertEqual(len(self.current(self.read())["transactions"]), 3)

    def test_a_sitemap_keyed_by_id(self):
        self.bank.sitemap = {"entries": [{"id": "DETAIL-COMPTE-DAV", "remote": {"url_parcours": fixtures.DAV_PAGE}}]}
        self.assertEqual(len(self.current(self.read())["transactions"]), 3)

    def test_a_refused_silent_sso_keeps_the_balances(self):
        self.bank.dav_authorize = "page"
        self.check_not_read("journey_authorize")
        self.assertEqual(self.bank.paths("/ca-test/bff/security/login"), [])

    def test_a_state_mismatch_on_the_journey_keeps_the_balances(self):
        self.bank.dav_authorize = "bad_state"
        self.check_not_read("journey_authorize")
        self.assertEqual(self.bank.paths("/ca-test/bff/security/login"), [])

    def test_a_journey_page_on_another_host_keeps_the_balances(self):
        self.bank.journey_elsewhere = True
        self.check_not_read("journey_page_host")

    def test_a_refused_logout_keeps_the_balances(self):
        self.bank.logout_status = 403
        self.check_not_read("standalonelogout")

    def test_a_pending_action_skips_the_hop(self):
        self.bank.interstitials = fixtures.FIRST_VISIT
        body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertNotIn("transactions", self.current(body))
        self.assertEqual(self.bank.paths("/bff/api/context/sso/v1"), [])

    def test_a_bank_error_flag_or_an_empty_read_marks_a_partial_list(self):
        for change in ({"hasError": True}, {"operationBlocs": None, "nombreOperations": 3}):
            with self.subTest(change=change):
                self.bank.dav_pages = [{**fixtures.operations_page(), **change}]
                body = self.read()
                self.assertEqual(self.warning(body), dav.INCOMPLETE)
                self.assertIn("transactions", self.current(body))

    def test_the_cap_marks_a_partial_list(self):
        with patch.object(dav, "MAX_OPERATIONS", 2), self.assertLogs("credit-agricole-auth", "WARNING") as logs:
            body = self.read()
        self.assertEqual(self.warning(body), dav.INCOMPLETE)
        self.assertEqual(len(self.current(body)["transactions"]), 2)
        self.assertIn("past the cap dropped: 1", "\n".join(logs.output))

    def test_no_time_left_for_the_second_account(self):
        self.bank.synthesis["COMPTES"] = number_body("COMPTES", [
            synthesis_item("00001", "COMPTES", "ec-0001", None, numero="00000000001"),
            synthesis_item("00001", "COMPTES", "ec-0005", None, numero="00000000005"),
        ], ["1", "2"])
        offset = [0.0]
        real = dav._now

        def late():  # the first hop takes the whole budget but its last seconds
            offset[0] = bank.ACCOUNTS_SECONDS - 5
        self.bank.on_imputees = late
        with patch.object(dav, "_now", lambda: real() + offset[0]):
            body = self.read()
        currents = [a for a in body["accounts"] if a["kind"] == "CURRENT_ACCOUNT"]
        self.assertEqual(["transactions" in a for a in currents], [True, False])
        # Each account says for itself what is missing.
        self.assertEqual([a["transactionWarning"] for a in currents], [None, dav.UNAVAILABLE])
        self.assertEqual(len(self.bank.paths("/bff/api/context/sso/v1")), 1)

    def test_the_returned_session_opens_the_next_hop(self):
        body = self.post("/accounts", {"sessionState": self.read()["sessionState"]}).json()
        self.assertIsNone(self.warning(body))
        self.assertIn("transactions", self.current(body))

    def test_an_unsendable_cookie_from_the_hop_never_spoils_the_session(self):
        self.bank.dav_cookie = "BAD=café; Domain=.credit-agricole.fr; Path=/; Secure"
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            body = self.read()
        self.assertNotIn("BAD", body["sessionState"])
        self.assertIn("journey_login set cookies that cannot be sent back (BAD)", "\n".join(logs.output))
        # Dropped at once: neither this journey nor the next account's trips on it.
        self.assertIsNone(self.warning(body))
        self.assertEqual(len(self.current(body)["transactions"]), 3)

    def test_a_session_the_hop_overfills_goes_back_as_it_was(self):
        kept = {c["name"] for c in json.loads(session_state())["cookies"] if c["domain"] != fixtures.CAC}
        self.bank.ec_cookies = tuple(f"EXTRA{n}=x; Path=/; Secure" for n in range(bank.MAX_COOKIES))
        body = self.read()
        self.assertEqual(self.current(body)["balance"], "1234.56")
        self.assertEqual({c["name"] for c in json.loads(body["sessionState"])["cookies"]}, kept)

    def test_the_count_of_pending_operations_cannot_take_the_budget(self):
        self.read()
        self.assertLessEqual(self.bank.read_timeouts["/ca-test/bff/operations/a-venir/detail"],
                             dav.UNUSED_READ_SECONDS)
        self.assertGreater(self.bank.read_timeouts["/ca-test/bff/operations/imputees"], dav.UNUSED_READ_SECONDS)

    def test_an_empty_value_that_is_not_a_list_is_not_an_empty_list(self):
        for value in ({}, "", 0, False):
            with self.subTest(blocks=value), self.assertLogs("credit-agricole-auth", level="WARNING"):
                self.bank.dav_pages = [{"operationBlocs": value}]
                body = self.read()
                self.assertEqual(self.warning(body), dav.UNAVAILABLE)
                self.assertNotIn("transactions", self.current(body))
            with self.subTest(details=value), self.assertLogs("credit-agricole-auth", level="WARNING"):
                self.bank.dav_pages = [{"operationBlocs": [{"operationDetails": value}]}]
                self.assertEqual(self.warning(self.read()), dav.INCOMPLETE)
        for page in ({}, {"operationBlocs": None}, {"operationBlocs": []},
                     {"operationBlocs": [{"operationDetails": None}]}):
            with self.subTest(page=page):
                self.bank.dav_pages = [page]
                body = self.read()
                self.assertIsNone(self.warning(body))
                self.assertEqual(self.current(body)["transactions"], [])

    def test_no_cookie_a_journey_sets_leaves_in_the_session(self):
        before = {(c["name"], c["domain"]) for c in json.loads(session_state())["cookies"]
                  if c["domain"] != fixtures.CAC}
        self.bank.dav_cookie = [f"JOURNEY{n}=x; Domain=.credit-agricole.fr; Path=/; Secure" for n in range(150)]
        self.bank.dav_cookie += [f"JOURNEY{n}=y; Domain=.credit-agricole.fr; Path=/other; Secure" for n in range(150)]
        body = self.read()  # more than MAX_COOKIES: still no failure
        self.assertIsNone(self.warning(body))
        self.assertEqual({(c["name"], c["domain"]) for c in json.loads(body["sessionState"])["cookies"]}, before)

    def test_a_mangled_journey_id_never_costs_the_balances(self):
        for journey in (["DETAIL-COMPTE-DAV"], {"id": 1}, 7, None, ""):
            with self.subTest(journey=journey):
                item = dict(synthesis_item("00001", "COMPTES", "ec-0001", None, numero="00000000001"), id_parcours=journey)
                self.bank.synthesis["COMPTES"] = number_body("COMPTES", [item], ["1234.56"])
                body = self.read()  # the default journey
                self.assertEqual(self.current(body)["balance"], "1234.56")
                self.assertEqual(len(self.current(body)["transactions"]), 3)

    def test_a_shape_change_or_missing_operations_mark_a_partial_list(self):
        def blocks(page, value):
            page["operationBlocs"][0] = value

        def details(page, value):
            page["operationBlocs"][0]["operationDetails"] = value
        for change in (lambda p: blocks(p, "x"), lambda p: details(p, {"0": {}}), lambda p: details(p, ["x"]),
                       lambda p: p.update(nombreOperations=50)):
            page = fixtures.operations_page()
            change(page)
            self.bank.dav_pages = [page]
            with self.subTest(page=str(page)[:80]), self.assertLogs("credit-agricole-auth", level="WARNING"):
                body = self.read()
                self.assertEqual(self.warning(body), dav.INCOMPLETE)
                self.assertTrue(self.current(body)["transactions"])

    def test_a_failure_of_an_unused_read_keeps_the_operations(self):
        self.bank.unused_read_error = httpx.ReadError("connection reset")
        with self.assertLogs("credit-agricole-auth", level="WARNING"):
            body = self.read()
        self.assertIsNone(self.warning(body))
        self.assertEqual(len(self.current(body)["transactions"]), 3)

    def test_a_nav_context_id_travels_when_given(self):
        self.bank.nav_context_id = "00000000-0000-4000-8000-0000000000c3"
        self.assertEqual(len(self.current(self.read())["transactions"]), 3)

    def test_cumulative_pages_are_read_while_more_and_bounded(self):
        self.bank.dav_pages = [fixtures.operations_page(has_next=True)]
        body = self.read()
        self.assertEqual(len(self.current(body)["transactions"]), 3)  # deduplicated by id
        self.assertEqual(self.warning(body), dav.INCOMPLETE)  # still more after the bound
        self.assertEqual(len(self.bank.paths("/ca-test/bff/operations/imputees")), dav.MAX_PAGES)

    def test_a_later_page_that_cannot_be_read_keeps_the_ones_before(self):
        for later in ({"operationBlocs": {}}, ["not", "an object"]):
            with self.subTest(later=later), self.assertLogs("credit-agricole-auth", level="WARNING"):
                self.bank.calls.clear()
                self.bank.dav_pages = [fixtures.operations_page(has_next=True), later]
                body = self.read()
                self.assertEqual(self.warning(body), dav.INCOMPLETE)
                self.assertEqual(len(self.current(body)["transactions"]), 3)
                self.assertEqual(len(self.bank.paths("/ca-test/bff/operations/imputees")), 2)

    def test_a_second_page_adds_operations(self):
        more = fixtures.operations_page()
        more["operationBlocs"].append({"dateOperationAffichee": "mardi 1er décembre 2026", "operationDetails": [
            operation("00000000-0000-4000-8000-0000000000a4", -1, "FRAIS EXEMPLE", "mardi 1er décembre 2026")]})
        self.bank.dav_pages = [fixtures.operations_page(has_next=True), more]
        rows = self.current(self.read())["transactions"]
        self.assertEqual([r["date"] for r in rows][-1], "2026-12-01")
        self.assertEqual(len(self.bank.paths("/ca-test/bff/operations/imputees")), 2)

    def test_a_pending_interstitial_keeps_the_balances(self):
        self.bank.sso_status = 403
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertEqual(self.current(body)["balance"], "1234.56")
        self.assertNotIn("transactions", self.current(body))
        self.assertIn("stage=sso_v1, status=403", "\n".join(logs.output))
        self.assertFalse([c for c in self.bank.calls if c[1] == fixtures.DAV])

    def test_a_journey_missing_from_the_sitemap_keeps_the_balances(self):
        self.bank.sitemap = [{"id_parcours": "TITR", "url_parcours": "https://titr.credit-agricole.fr/"}]
        body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS)  # every balance is still returned
        self.assertEqual(self.bank.paths("/bff/api/context/sso/v1"), [])

    def test_a_malformed_journey_address_keeps_the_balances(self):
        self.bank.sitemap = [{"id_parcours": "DETAIL-COMPTE-DAV", "url_parcours": "https://["}]
        body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS)  # every balance is still returned
        self.assertEqual(self.bank.paths("/bff/api/context/sso/v1"), [])

    def test_a_journey_config_without_client_keeps_the_balances(self):
        self.bank.dav_config = {k: v for k, v in fixtures.DAV_CONFIG.items() if k != "clientId"}
        body = self.read()
        self.assertEqual(self.warning(body), dav.UNAVAILABLE)
        self.assertNotIn("transactions", self.current(body))

    def test_no_current_account_means_no_hop(self):
        self.bank.synthesis["COMPTES"] = b""
        self.read()
        self.assertEqual(self.bank.paths("/bff/api/navigation/sitemap"), [])

    def test_two_current_accounts_each_get_their_hop(self):
        self.bank.synthesis["COMPTES"] = number_body("COMPTES", [
            synthesis_item("00001", "COMPTES", "ec-0001", None, numero="00000000001"),
            synthesis_item("00001", "COMPTES", "ec-0005", None, numero="00000000005"),
        ], ["1", "2"])
        body = self.read()
        currents = [a for a in body["accounts"] if a["kind"] == "CURRENT_ACCOUNT"]
        self.assertEqual([len(a["transactions"]) for a in currents], [3, 3])
        specs = [json.loads(c[5]["nav_context"])["contexte_specifique"]["numero_compte"]
                 for c in self.bank.paths("/bff/api/context/sso/v1")]
        self.assertEqual(specs, ["00000000001", "00000000005"])
        self.assertEqual(len(self.bank.paths("/ca-test/bff/security/login")), 2)

    def test_unreadable_operations_are_skipped_and_counted(self):
        page = fixtures.operations_page()
        page["operationBlocs"][0]["operationDetails"].append(
            dict(operation("00000000-0000-4000-8000-0000000000a9", None, "SANS MONTANT")))
        page["operationBlocs"][1]["operationDetails"].append(
            operation("00000000-0000-4000-8000-0000000000a8", 5, "SANS DATE", "bientôt"))
        page["operationBlocs"][1]["dateOperationAffichee"] = "plus tard"
        self.bank.dav_pages = [page]
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            body = self.read()
        rows = self.current(body)["transactions"]
        self.assertEqual(self.warning(body), dav.INCOMPLETE)
        self.assertEqual(len(rows), 3)  # the operation's own date wins over its block's
        self.assertIn("{'date': 1, 'montant': 1}", "\n".join(logs.output))


class DateTest(unittest.TestCase):
    def test_every_month_with_and_without_accents(self):
        months = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre",
                  "octobre", "novembre", "décembre"]
        for number, month in enumerate(months, start=1):
            for spelled in {month, month.replace("é", "e").replace("û", "u"), month.capitalize()}:
                with self.subTest(month=spelled):
                    self.assertEqual(dav.french_date(f"lundi 7 {spelled} 2026"), date(2026, number, 7))

    def test_forms(self):
        cases = {
            "lundi 7 décembre 2026": date(2026, 12, 7),
            "lundi 7 décembre 2026 à 14h05": date(2026, 12, 7),
            "mardi 1er décembre 2026": date(2026, 12, 1),
            "31 janvier 2026": date(2026, 1, 31),
            "  jeudi 15 octobre 2026  ": date(2026, 10, 15),
            "lundi 7 de\u0301cembre 2026": date(2026, 12, 7),  # decomposed accent
        }
        for text, expected in cases.items():
            with self.subTest(text=text):
                self.assertEqual(dav.french_date(text), expected)

    def test_bad_dates(self):
        for text in ("lundi 31 février 2026", "lundi 7 brumaire 2026", "2026-12-07", "lundi décembre 2026",
                     "lundi 7 décembre 2026 à midi", "", None, 20261207):
            with self.subTest(text=text):
                self.assertIsNone(dav.french_date(text))


class OperationsParserTest(unittest.TestCase):
    def test_amounts_keep_every_digit_and_ids_deduplicate(self):
        op = operation("x", Decimal("-0.30000000000000004"), "EXEMPLE")
        rows, skipped, cut = dav.operations([{"operationBlocs": [{"operationDetails": [op, op]}]}])
        self.assertEqual([r["amount"] for r in rows], ["-0.30000000000000004"])
        self.assertEqual((skipped, cut), ({}, 0))

    def test_the_complement_is_added_once(self):
        cases = [({"libelleOperation": "PRLV SEPA", "libelleComplementaire": " EXEMPLE  SA "},
                  "PRLV SEPA – EXEMPLE SA"),
                 ({"libelleOperation": "PRLV SEPA EXEMPLE", "libelleComplementaire": "EXEMPLE"}, "PRLV SEPA EXEMPLE"),
                 ({"libelleEnrichi": "Exemple", "libelleOperation": "X", "libelleComplementaire": ""}, "Exemple"),
                 ({"libelleComplementaire": "SEUL"}, "SEUL"), ({}, None)]
        for op, expected in cases:
            with self.subTest(op=op):
                self.assertEqual(dav._description(op), expected)

    def test_pages_merge_by_key_even_if_the_bank_renews_the_ids(self):
        def page(prefix, count):
            return {"operationBlocs": [{"operationDetails": [
                operation(f"{prefix}{n}", Decimal("-2.2"), "CB CAFE") for n in range(count)]}]}
        rows, _, _ = dav.operations([page("a", 2), page("b", 3)])
        self.assertEqual([r["externalId"][-2:] for r in rows], ["-0", "-1", "-2"])

    def test_missing_id_is_skipped(self):
        rows, skipped, _ = dav.operations([{"operationBlocs": [{"operationDetails": [operation("", 1, "X")]}]}])
        self.assertEqual((rows, skipped), ([], {"id": 1}))

    def test_null_blocks_give_nothing(self):
        self.assertEqual(dav.operations([{"operationBlocs": None, "hasNext": False}]), ([], {}, 0))

    def test_journeys_found_at_any_depth(self):
        self.assertEqual(dav.journeys({"menu": [{"items": fixtures.SITEMAP}]}),
                         {"DETAIL-COMPTE-DAV": fixtures.DAV_PAGE, "TITR": "https://titr.credit-agricole.fr/"})


class OperationKeyTest(unittest.TestCase):
    """Live, the bank gives the same operation a new uuid in every session: keys follow the content."""

    def key(self, *ops):
        rows, _, _ = dav.operations([{"hasNext": False, "operationBlocs": [{
            "dateOperationAffichee": "lundi 7 décembre 2026", "operationDetails": list(ops)}]}])
        keys = [r["externalId"] for r in rows]
        self.assertEqual(len(keys), len(ops))
        return keys

    def test_a_new_session_uuid_keeps_the_key(self):
        first = self.key(fixtures.operation("00000000-0000-4000-8000-0000000000b1", Decimal("-9.5"), "CB EXEMPLE"))
        second = self.key(fixtures.operation("00000000-0000-4000-8000-0000000000b2", Decimal("-9.5"), "CB EXEMPLE"))
        self.assertEqual(first, second)

    def test_enrichment_after_booking_keeps_the_key(self):
        plain = self.key(fixtures.operation("u1", Decimal("-9.5"), "CB EXEMPLE"))
        enriched = self.key(dict(fixtures.operation("u2", Decimal("-9.5"), "CB EXEMPLE"), libelleEnrichi="Boulangerie",
                                 dateImputationAffichee="mardi 8 décembre 2026 à 09h00"))
        self.assertEqual(plain, enriched)

    def test_identical_operations_get_successive_ranks(self):
        keys = self.key(fixtures.operation("u1", Decimal("-2.2"), "CB CAFE"), fixtures.operation("u2", Decimal("-2.2"), "CB CAFE"))
        self.assertEqual([k[-2:] for k in keys], ["-0", "-1"])
        self.assertEqual(keys[0][:-2], keys[1][:-2])
        # A later session listing them under other uuids gives the same two keys.
        again = self.key(fixtures.operation("u9", Decimal("-2.2"), "CB CAFE"), fixtures.operation("u8", Decimal("-2.2"), "CB CAFE"))
        self.assertEqual(sorted(keys), sorted(again))

    def test_the_key_is_the_documented_digest(self):
        # Pinned: another digest would import every operation again under a new key.
        self.assertEqual(self.key(fixtures.operation("u1", Decimal("-9.5"), "CB EXEMPLE")),
                         ["c3c151adbd0497e6ce6256fc8ec0cc323-0"])
        self.assertEqual(self.key(fixtures.operation("u1", Decimal("1500.0"), "CB EXEMPLE")), ["c9cd4cdde108bf928c4a1986ddb0180f3-0"])

    def test_the_spelling_of_an_amount_does_not_change_the_key(self):
        self.assertEqual(len({self.key(fixtures.operation("u", amount, "X"))[0]
                              for amount in (1500, Decimal("1500.0"), Decimal("1500.00"))}), 1)
        self.assertEqual([dav._number(Decimal(v)) for v in ("100", "-0.50", "12.34", "1E+3")],
                         ["100.0", "-0.5", "12.34", "1000.0"])

    def test_a_different_amount_or_label_changes_the_key(self):
        base = self.key(fixtures.operation("u1", Decimal("-2.2"), "CB CAFE"))
        self.assertNotEqual(base, self.key(fixtures.operation("u1", Decimal("-2.3"), "CB CAFE")))
        self.assertNotEqual(base, self.key(fixtures.operation("u1", Decimal("-2.2"), "CB THE")))


if __name__ == "__main__":
    unittest.main()
