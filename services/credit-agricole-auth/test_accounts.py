"""/accounts against the synthetic customer space, and the pure synthesis parsers."""

import hashlib
import json
import unittest
from decimal import Decimal

import httpx

import accounts
import fixtures
from fixtures import EC, keyed, number_body, synthesis_item
from test_login import ALL_KINDS, BankTestCase


def session_state() -> str:
    return json.dumps({"v": 1, "cookies": [
        {"name": "SESSION_ID", "value": "fake-session-live", "domain": EC, "path": "/", "expires": None},
        {"name": "PSSID", "value": "fake-pssid", "domain": "." + EC, "path": "/", "expires": None},
        {"name": "XSRF-TOKEN", "value": "ec-xsrf-0002", "domain": EC, "path": "/", "expires": None},
        {"name": "XSRF-TOKEN", "value": "cac-xsrf-0001", "domain": fixtures.CAC, "path": "/", "expires": None},
        {"name": "MAUI_J_SESSION_ID", "value": "fake-maui-0001", "domain": ".credit-agricole.fr", "path": "/",
         "expires": None},
    ]})


def mangle(raw: bytes) -> list[bytes]:
    """The body truncated, a character removed, multi-byte and markup characters inserted."""
    middle = len(raw) // 2
    return [raw[:middle], raw[:-1], raw[1:], raw[:middle] + raw[middle + 1:],
            raw[:middle] + "é€😀".encode() + raw[middle:], raw[:middle] + b"<script>" + raw[middle:],
            raw.replace(b'"', b"'", 1), raw.replace(b":", b"", 1), b"\xff\xfe" + raw]


class AccountsRouteTest(BankTestCase):
    def setUp(self):
        super().setUp()
        self.bank.logged_in = True

    def accounts(self, state=None):
        return self.post("/accounts", {"sessionState": state or session_state()})

    def test_every_mapped_product_with_exact_balances(self):
        with self.assertLogs(level="DEBUG") as logs:
            response = self.accounts()
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()

        family = {"CURRENT_ACCOUNT": "COMPTES", "LIVRET_A": "EPARGNE", "CEL": "EPARGNE"}

        def account(number, kind, name, balance, **extra):
            return {"externalId": accounts.account_key(number), "kind": kind, "family": family.get(kind, "PLACEMENTS"),
                    "name": name, "balance": balance, "currency": "EUR", **extra}

        # The current account's operations are checked in test_operations.py.
        balances = [{k: v for k, v in a.items() if not k.startswith("transaction")} for a in body["accounts"]]
        self.assertEqual(balances, [
            account("00000000001", "CURRENT_ACCOUNT", "COMPTE DE DEPOT TEST", "1234.56"),
            account("00000000002", "LIVRET_A", "LIVRET A TEST", "10000.10"),
            account("00000000005", "CEL", "CEL TEST", "2500.00"),
            account("00000000007", "PEL", "PEL TEST", "8000.00"),
            account("00000000008", "COMPTE_TITRES", "COMPTE TITRES TEST", "1520.35"),
            # Parts sociales do not keep the PEA from its cash account.
            account("00000000003", "COOPERATIVE_SHARES", "PARTS SOCIALES TEST", "15.25"),
            # The PEA-PME and its cash account add up, under the PEA-PME's number.
            account("00000000009", "PEA", "PEA PME TEST", "3120.75", cashBalance="120.25"),
        ])
        # Every other product is listed by family and code only, without label or amount; empty families add nothing.
        self.assertEqual(body["unsupported"], [{"family": "EPARGNE", "codeProduit": "99991"},
                                               {"family": "ASSURANCES", "codeProduit": "99993"}])
        self.assertIsNone(body["actionRequired"])
        self.assertIs(body["listingComplete"], True)
        self.assertEqual(body["completeFamilies"], ["COMPTES", "EPARGNE", "PLACEMENTS"])
        self.assertEqual(set(body), {"accounts", "unsupported", "actionRequired", "listingComplete",
                                     "completeFamilies", "sessionState"})
        self.assertIn("SESSION_ID", body["sessionState"])
        text = "\n".join(logs.output)
        for secret in ("1234.56", "10000.10", "2500.00", "15.25", "8000.00", "1520.35", "3000.50", "120.25",
                       "3120.75", "COMPTE DE DEPOT", "LIVRET A TEST", "PEA PME TEST", "ec-0001", "ec-0009",
                       *(f"000000000{n:02d}" for n in range(1, 12)), "fake-session-live"):
            self.assertNotIn(secret, text)

    def test_one_call_per_family_and_never_a_write(self):
        self.accounts()
        families = [c[3]["code_grande_famille"] for c in self.bank.paths("/bff/api/synthesis/contract/data")]
        # The families carrying balances first, then the families only listed.
        self.assertEqual(families, [["COMPTES"], ["EPARGNE"], ["PLACEMENTS"], ["CREDITS"], ["ASSURANCES"]])
        writes = sorted({(c[1], c[2]) for c in self.bank.calls if c[0] != "GET"})
        # Only the journey hop writes: the customer space's SSO context and the journey's own login.
        self.assertEqual(writes, [(fixtures.DAV, "/ca-test/bff/security/login"),
                                  (fixtures.DAV, "/ca-test/bff/security/standalonelogout"),
                                  (EC, "/bff/api/context/sso/v1")])
        # Interstitials are the member's to finish: never */done.
        self.assertFalse([c for c in self.bank.calls if c[2].endswith("/done")])

    def test_a_pending_first_visit_still_returns_the_balances(self):
        self.bank.interstitials = fixtures.FIRST_VISIT
        body = self.accounts().json()
        self.assertEqual(body["actionRequired"], "FIRST_VISIT_PENDING")
        self.assertEqual(len(body["accounts"]), len(ALL_KINDS))

    def test_a_pending_kyc_is_an_action_required(self):
        self.bank.interstitials = fixtures.KYC
        self.assertEqual(self.accounts().json()["actionRequired"], "ACTION_REQUIRED")

    def test_an_unreadable_interstitial_sequence_keeps_the_balances(self):
        for answer in (500, 429, 404, b"<html>", b"[]", b""):
            with self.subTest(answer=answer):
                original = self.bank.customer_space

                def customer_space(request, path, query, cookies, answer=answer, original=original):
                    if path.endswith("/post_authentication_journey_sequence"):
                        if isinstance(answer, int):
                            return httpx.Response(answer)
                        return httpx.Response(200, content=answer)
                    return original(request, path, query, cookies)

                self.bank.customer_space = customer_space
                body = self.accounts().json()
                self.bank.customer_space = original
                self.assertEqual(len(body["accounts"]), len(ALL_KINDS))
                self.assertIsNone(body["actionRequired"])

    def test_a_mangled_synthesis_never_crashes_the_read(self):
        clean = fixtures.synthesis_bodies()["EPARGNE"]
        for mangled in mangle(clean):
            with self.subTest(mangled=mangled[:40]):
                self.bank.synthesis = fixtures.synthesis_bodies()
                self.bank.synthesis["EPARGNE"] = mangled
                response = self.accounts()
                self.assertIn(response.status_code, (200, 502), response.text)
                if response.status_code == 502:
                    self.assertEqual(response.json(), {"detail": "UPSTREAM_FORMAT_CHANGED"})

    def test_a_mangled_session_state_is_refused_before_any_call(self):
        for mangled in mangle(session_state().encode()):
            with self.subTest(mangled=mangled[:40]):
                response = self.post("/accounts", {"sessionState": mangled.decode("utf-8", "replace") or "{}"})
                if response.status_code != 200:
                    self.assertIn(response.json()["detail"], ("INVALID_SESSION_STATE", "SESSION_EXPIRED"))

    def test_a_rejected_session_is_expired(self):
        for status in (401, 403):
            with self.subTest(status=status):
                self.bank.session_status = status
                self.assert_error(self.accounts(), 401, "SESSION_EXPIRED")

    def test_an_anonymous_answer_is_an_expired_session(self):
        self.bank.logged_in = False
        self.assert_error(self.accounts(), 401, "SESSION_EXPIRED")
        self.assertEqual(self.bank.paths("/bff/api/synthesis/contract/data"), [])

    def test_empty_and_null_families_are_no_accounts_and_close_nothing(self):
        self.bank.synthesis.update(COMPTES=b"", EPARGNE=keyed("EPARGNE", None), PLACEMENTS=b"")
        body = self.accounts().json()
        self.assertEqual(body["accounts"], [])
        # An empty body or a null family says nothing: no account may be closed on it.
        self.assertIs(body["listingComplete"], False)
        self.assertEqual(body["completeFamilies"], [])

    def test_a_family_listed_empty_is_complete(self):
        self.bank.synthesis.update(COMPTES=b"", EPARGNE=keyed("EPARGNE", []))
        body = self.accounts().json()
        self.assertEqual([a["kind"] for a in body["accounts"]], ["PEL", "COMPTE_TITRES", "COOPERATIVE_SHARES", "PEA"])
        self.assertIs(body["listingComplete"], False)
        self.assertEqual(body["completeFamilies"], ["EPARGNE", "PLACEMENTS"])

    def test_an_item_without_a_readable_product_code_leaves_its_family_incomplete(self):
        # It could be a current account the bank sent unreadable: no account of its family may be closed.
        for item in ({}, {"code_produit": None}, {"code_produit": 1}, {"code_produit": "<b>"}):
            with self.subTest(item=item):
                self.bank.synthesis.update(COMPTES=keyed("COMPTES", [item]), EPARGNE=keyed("EPARGNE", []))
                body = self.accounts().json()
                self.assertEqual(body["unsupported"][0], {"family": "COMPTES", "codeProduit": None})
                self.assertEqual(body["completeFamilies"], ["EPARGNE", "PLACEMENTS"])
                self.assertIs(body["listingComplete"], False)

    def test_an_unreadable_listed_family_keeps_the_balances_and_the_listing_complete(self):
        # CREDITS and ASSURANCES hold no imported product: they never block closing.
        for family in accounts.LISTED_FAMILIES:
            for answer in (500, 401, 403, b"[]", b'{"COMPTES": []}'):
                with self.subTest(family=family, answer=answer):
                    self.bank.synthesis = fixtures.synthesis_bodies()
                    self.bank.synthesis[family] = answer
                    with self.assertLogs("credit-agricole-auth", level="WARNING"):
                        body = self.accounts().json()
                    self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS)
                    self.assertNotIn(family, {u["family"] for u in body["unsupported"]})
                    self.assertIs(body["listingComplete"], True)

    def test_an_unreadable_placements_family_keeps_the_other_balances_and_closes_none_of_its_accounts(self):
        for answer in (500, 401, 403, b"[]", b'{"COMPTES": []}'):
            with self.subTest(answer=answer):
                self.bank.synthesis["PLACEMENTS"] = answer
                with self.assertLogs("credit-agricole-auth", level="WARNING"):
                    body = self.accounts().json()
                self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS[:3])
                self.assertIs(body["listingComplete"], False)
                self.assertEqual(body["completeFamilies"], ["COMPTES", "EPARGNE"])

    def test_an_empty_placements_answer_says_nothing_and_a_listed_one_is_complete(self):
        # LIVE: an empty family answers an empty body. It says nothing: nothing in PLACEMENTS may be closed.
        for answer, complete in ((b"", False), (keyed("PLACEMENTS", None), False), (keyed("PLACEMENTS", []), True)):
            with self.subTest(answer=answer):
                self.bank.synthesis["PLACEMENTS"] = answer
                # Most members hold no placement: an incomplete listing for that alone is not a warning.
                with self.assertNoLogs("credit-agricole-auth", level="WARNING"):
                    body = self.accounts().json()
                self.assertEqual([a["kind"] for a in body["accounts"]], ALL_KINDS[:3])
                self.assertIs(body["listingComplete"], complete)
                self.assertEqual("PLACEMENTS" in body["completeFamilies"], complete)

    def test_an_unreadable_placement_or_pea_cash_closes_nothing_in_placements(self):
        for soldes, gone in ((["8000.00", "null", "15.25", "3000.50", "120.25"], "COMPTE_TITRES"),
                             (["8000.00", "1520.35", "15.25", "3000.50", "-1.20"], "PEA")):
            with self.subTest(gone=gone):
                self.bank.synthesis["PLACEMENTS"] = number_body("PLACEMENTS", fixtures.placements(), soldes)
                with self.assertLogs("credit-agricole-auth", level="WARNING"):
                    body = self.accounts().json()
                self.assertNotIn(gone, [a["kind"] for a in body["accounts"]])
                self.assertIs(body["listingComplete"], False)
                self.assertEqual(body["completeFamilies"], ["COMPTES", "EPARGNE"])

    def test_a_refused_imported_family_is_an_expired_session(self):
        self.bank.synthesis["EPARGNE"] = 401
        self.assert_error(self.accounts(), 401, "SESSION_EXPIRED")

    def test_an_unreadable_account_does_not_hide_the_others(self):
        self.bank.synthesis["EPARGNE"] = number_body("EPARGNE", [
            dict(synthesis_item("00371", "EPARGNE", "ec-0002", None, numero="00000000002"), motif_non_valorisation="X"),
            synthesis_item("00371", "EPARGNE", "ec-0005", None),  # the current account's number again
        ], ["null", "5"])
        with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
            body = self.accounts().json()
        self.assertEqual([a["externalId"] for a in body["accounts"] if a["kind"] in ("CURRENT_ACCOUNT", "LIVRET_A")],
                         [accounts.account_key("00000000001")])
        self.assertEqual(body["unsupported"][:2], [{"family": "EPARGNE", "codeProduit": "00371"}] * 2)
        # The Livret A was not read: it must not be closed.
        self.assertIs(body["listingComplete"], False)
        self.assertEqual(body["completeFamilies"], ["COMPTES", "PLACEMENTS"])
        text = "\n".join(logs.output)
        self.assertIn("(solde)", text)
        self.assertIn("(numero_compte_duplicate)", text)
        self.assertNotIn("00000000001", text)

    def test_an_unreadable_imported_family_is_a_format_change(self):
        self.bank.synthesis["COMPTES"] = b"[]"
        self.assert_error(self.accounts(), 502, "UPSTREAM_FORMAT_CHANGED")

    def test_a_cookie_that_cannot_be_sent_as_a_header_is_refused(self):
        for name, value in (("XSRF-TOKEN", "é"), ("SESSION_ID", "fake\r\nX-Evil: 1"), ("PSSID", "a\x00b"),
                            ("XSRF-TOKEN", " ec-xsrf-0002"), ("XSRF-TOKEN", "ec-xsrf-0002 "), ("PSSID", "a\tb")):
            with self.subTest(name=name):
                state = json.loads(session_state())
                for cookie in state["cookies"]:
                    if cookie["name"] == name:
                        cookie["value"] = value
                self.assert_error(self.accounts(json.dumps(state)), 400, "INVALID_SESSION_STATE")
        self.assertEqual(self.bank.calls, [])

    def test_a_session_state_that_is_not_ours_is_refused(self):
        for state in ("{}", '{"v":1,"cookies":[]}', json.dumps({"v": 1, "cookies": [
                {"name": "a", "value": "b", "domain": "evil.example", "path": "/", "expires": None}]})):
            with self.subTest(state=state):
                self.assert_error(self.accounts(state), 400, "INVALID_SESSION_STATE")
        self.assertEqual(self.bank.calls, [])


class SynthesisParserTest(unittest.TestCase):
    def test_a_keyed_answer_gives_the_requested_family(self):
        items = accounts.family_items("COMPTES", keyed("COMPTES", [{"code_produit": "00001"}]))
        self.assertEqual(items, [{"code_produit": "00001"}])

    def test_empty_body_and_null_family_give_no_item(self):
        self.assertEqual(accounts.family_items("CREDITS", b""), [])
        self.assertEqual(accounts.family_items("CREDITS", keyed("CREDITS", None)), [])

    def test_a_missing_family_or_another_shape_is_refused(self):
        for raw in (b"[]", b'{"EPARGNE": []}', b'{"COMPTES": {}}', b"<html>"):
            with self.subTest(raw=raw), self.assertRaises(accounts.FormatError):
                accounts.family_items("COMPTES", raw)

    def test_balances_keep_every_digit(self):
        items = accounts.family_items("COMPTES", number_body(
            "COMPTES", [synthesis_item("00001", "COMPTES", "a", None),
                        synthesis_item("00001", "COMPTES", "b", None, numero="00000000002")],
            ["0.30000000000000004", "-12.5"]))
        found, _ = accounts.rows({"COMPTES": items})
        self.assertEqual([row["balance"] for row in found], ["0.30000000000000004", "-12.5"])

    def test_a_mapped_product_without_balance_is_unsupported(self):
        with self.assertLogs("credit-agricole-auth", level="WARNING"):
            found, unsupported = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", "a", None)]})
        self.assertEqual((found, unsupported), ([], [{"family": "COMPTES", "codeProduit": "00001"}]))

    def test_unknown_products_and_listed_families_are_unsupported(self):
        found, unsupported = accounts.rows({
            "EPARGNE": [synthesis_item("99991", "EPARGNE", "a", 1)],
            "CREDITS": [synthesis_item("00001", "CREDITS", "b", 1)],
        })
        self.assertEqual(found, [])
        self.assertEqual(unsupported, [{"family": "EPARGNE", "codeProduit": "99991"},
                                       {"family": "CREDITS", "codeProduit": "00001"}])

    def test_products_are_keyed_by_family_and_code(self):
        found, unsupported = accounts.rows({
            "COMPTES": [synthesis_item("00001", "COMPTES", "a", 1, numero="1"),
                        synthesis_item("00371", "COMPTES", "b", 1, numero="2")],
            "EPARGNE": [synthesis_item("00371", "EPARGNE", "c", 1, numero="3"),
                        synthesis_item("00001", "EPARGNE", "d", 1, numero="4")],
        })
        self.assertEqual([row["kind"] for row in found], ["CURRENT_ACCOUNT", "LIVRET_A"])
        self.assertEqual(unsupported, [{"family": "COMPTES", "codeProduit": "00371"},
                                       {"family": "EPARGNE", "codeProduit": "00001"}])

    def test_each_account_carries_the_family_it_was_read_in(self):
        # Parts sociales are keyed in two families: only the row's family tells where to close.
        for family in ("EPARGNE", "PLACEMENTS"):
            with self.subTest(family=family):
                found, _ = accounts.rows({family: [synthesis_item("00913", family, 5, 1)]})
                self.assertEqual([(row["kind"], row["family"]) for row in found], [("COOPERATIVE_SHARES", family)])

    def test_the_savings_and_placements_are_keyed_by_family_and_code(self):
        found, unsupported = accounts.rows({
            "EPARGNE": [synthesis_item("00913", "EPARGNE", "a", 1, numero="1"),
                        synthesis_item("00009", "EPARGNE", "b", 1, numero="2"),
                        synthesis_item("00011", "EPARGNE", "c", 1, numero="3")],
            "PLACEMENTS": [synthesis_item("00011", "PLACEMENTS", "d", 1, numero="4"),
                           synthesis_item("00026", "PLACEMENTS", "e", 1, numero="5"),
                           synthesis_item("00913", "PLACEMENTS", "f", 1, numero="6"), fixtures.placement()],
        })
        self.assertEqual([row["kind"] for row in found],
                         ["COOPERATIVE_SHARES", "CEL", "PEL", "COMPTE_TITRES", "COOPERATIVE_SHARES"])
        self.assertEqual(unsupported, [{"family": "EPARGNE", "codeProduit": "00011"},
                                       {"family": "PLACEMENTS", "codeProduit": "99992"}])
        # Products never mapped hide no account: the listing stays complete.
        self.assertEqual(accounts.complete_families(self.ALL_LISTED, unsupported), list(accounts.IMPORTED_FAMILIES))

    def test_mangled_items_are_unsupported_or_refused_never_a_crash(self):
        item = synthesis_item("00001", "COMPTES", "a", 1)
        for broken in ({**item, "solde": "12.5"}, {**item, "solde": True}, {**item, "code_devise": 978},
                       {**item, "numero_compte": None}, {**item, "numero_compte": ["1"]}, {**item, "code_produit": 1},
                       {**item, "code_produit": "<b>00001</b>"}, {}, {"solde": float("nan")}):
            with self.subTest(item=broken), self.assertNoLogs("credit-agricole-auth", level="ERROR"):
                found, unsupported = accounts.rows({"COMPTES": [broken]})
                self.assertEqual(found, [])
                self.assertEqual(len(unsupported), 1)

    ALL_LISTED = dict.fromkeys(accounts.IMPORTED_FAMILIES, accounts.LISTED)

    def test_complete_families(self):
        complete, listed, empty = accounts.complete_families, self.ALL_LISTED, accounts.EMPTY
        self.assertEqual(complete(listed, []), ["COMPTES", "EPARGNE", "PLACEMENTS"])
        self.assertEqual(complete({"EPARGNE": accounts.LISTED}, []), ["EPARGNE"])
        # Every imported family must answer a list: an empty body or null says nothing.
        self.assertEqual(complete({**listed, "EPARGNE": empty}, []), ["COMPTES", "PLACEMENTS"])
        self.assertEqual(complete({**listed, "PLACEMENTS": empty}, []), ["COMPTES", "EPARGNE"])
        self.assertEqual(complete({**listed, "COMPTES": empty, "PLACEMENTS": empty}, []), ["EPARGNE"])
        self.assertEqual(complete({**listed, "PLACEMENTS": accounts.UNREADABLE}, []), ["COMPTES", "EPARGNE"])
        # An unsupported product that is not mapped was never imported: it does not block closing.
        listed_only = [{"family": "EPARGNE", "codeProduit": "99991"}, {"family": "PLACEMENTS", "codeProduit": "00052"}]
        self.assertEqual(complete(listed, listed_only), ["COMPTES", "EPARGNE", "PLACEMENTS"])
        # A mapped product read as unsupported this time hides an account: its family is incomplete.
        for hidden in ({"family": "EPARGNE", "codeProduit": "00913"}, {"family": "PLACEMENTS", "codeProduit": "00934"}):
            with self.subTest(hidden=hidden):
                self.assertNotIn(hidden["family"], complete(listed, [hidden]))

    @staticmethod
    def pea(code, solde, numero, **extra):
        return dict(synthesis_item(code, "PLACEMENTS", numero, solde, numero=numero), **extra)

    def test_the_pea_and_its_cash_account_add_up(self):
        found, unsupported = accounts.rows({"PLACEMENTS": [self.pea("00052", Decimal("0.1"), "20"),
                                                           self.pea("00934", Decimal("1000.2"), "10")]})
        self.assertEqual([(row["externalId"], row["kind"], row["balance"], row["cashBalance"]) for row in found],
                         [(accounts.account_key("10"), "PEA", "1000.3", "0.1")])
        self.assertEqual(unsupported, [])

    def test_the_pea_sum_keeps_every_digit(self):
        found, _ = accounts.rows({"PLACEMENTS": [self.pea("00052", Decimal("0.01"), "20"),
                                                 self.pea("00934", Decimal("1e27"), "10")]})
        self.assertEqual(found[0]["balance"], "1000000000000000000000000000.01")

    def test_a_pea_without_cash_account_or_with_several_peas_keeps_its_balance(self):
        found, unsupported = accounts.rows({"PLACEMENTS": [self.pea("00934", 10, "10"), self.pea("00934", 20, "11")]})
        self.assertEqual([(row["balance"], "cashBalance" in row) for row in found], [("10", False), ("20", False)])
        self.assertEqual(unsupported, [])

    def test_a_pea_whose_cash_cannot_be_added_is_unsupported_with_it(self):
        # Never the securities value alone: the PEA keeps its last balance, and PLACEMENTS is incomplete.
        pea, cash = self.pea("00934", 10, "10"), self.pea("00052", 5, "20")
        for problem, items in (
            ("count", [pea, self.pea("00934", 20, "11"), cash]),
            ("count", [pea, cash, self.pea("00052", 2, "21")]),
            ("count", [dict(pea, solde=None), cash]),  # an unreadable PEA takes no cash
            ("unknown_placement", [pea, cash, self.pea("09998", 2, "30")]),  # it could be another PEA
            ("code_devise", [pea, dict(cash, code_devise="USD")]),
            ("solde", [pea, dict(cash, solde=None)]),
            ("negative", [pea, dict(cash, solde=-5)]),
        ):
            with self.subTest(problem=problem, items=len(items)):
                with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
                    found, unsupported = accounts.rows({"PLACEMENTS": items})
                self.assertNotIn("PEA", [row["kind"] for row in found])
                self.assertIn({"family": "PLACEMENTS", "codeProduit": "00052"}, unsupported)
                self.assertNotIn("PLACEMENTS", accounts.complete_families(self.ALL_LISTED, unsupported))
                self.assertIn(f"PEA or its cash not imported ({problem};", "\n".join(logs.output))

    def test_a_pea_without_cash_beside_an_unknown_placement_is_unsupported(self):
        # The unknown item could be its cash account under another code: never the securities value alone.
        pea = self.pea("00934", 10, "10")
        for items in ([pea, self.pea("09998", 2, "30")], [pea, dict(self.pea("09997", 2, "31"), code_produit=None)]):
            with self.subTest(other=items[1]["code_produit"]):
                with self.assertLogs("credit-agricole-auth", level="WARNING") as logs:
                    found, unsupported = accounts.rows({"PLACEMENTS": items})
                self.assertEqual(found, [])
                self.assertIn({"family": "PLACEMENTS", "codeProduit": "00934"}, unsupported)
                self.assertNotIn("PLACEMENTS", accounts.complete_families(self.ALL_LISTED, unsupported))
                self.assertIn("PEA or its cash not imported (unknown_placement; 1 PEA, 0 cash accounts)",
                              "\n".join(logs.output))

    def test_without_cash_an_unknown_placement_withholds_every_pea_and_an_unreadable_one_is_never_imported(self):
        pea, other = self.pea("00934", 10, "10"), self.pea("09998", 2, "30")
        for items, imported in (([pea, self.pea("00934", 20, "11"), other], 0),
                                ([dict(pea, solde=None)], 0),
                                ([dict(pea, solde=None), other], 0),
                                ([pea, dict(self.pea("00934", 20, "11"), solde=None)], 1)):
            with self.subTest(items=len(items), imported=imported):
                with self.assertLogs("credit-agricole-auth", level="WARNING"):
                    found, unsupported = accounts.rows({"PLACEMENTS": items})
                self.assertEqual(len([row for row in found if row["kind"] == "PEA"]), imported)
                self.assertIn({"family": "PLACEMENTS", "codeProduit": "00934"}, unsupported)
                self.assertNotIn("PLACEMENTS", accounts.complete_families(self.ALL_LISTED, unsupported))

    def test_a_cash_account_without_pea_is_unsupported_and_blocks_nothing(self):
        with self.assertLogs("credit-agricole-auth", level="WARNING"):
            found, unsupported = accounts.rows({"PLACEMENTS": [self.pea("00052", 5, "20")]})
        self.assertEqual((found, unsupported), ([], [{"family": "PLACEMENTS", "codeProduit": "00052"}]))
        self.assertIn("PLACEMENTS", accounts.complete_families(self.ALL_LISTED, unsupported))

    def test_an_account_holds_only_what_the_backend_reads(self):
        found, _ = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", 42, 1)]})
        self.assertEqual(found[0]["numero_compte"], "00000000001")
        self.assertEqual(accounts.public(found[0]), {
            "externalId": accounts.account_key("00000000001"), "kind": "CURRENT_ACCOUNT", "family": "COMPTES",
            "name": "COMPTE TEST", "balance": "1", "currency": "EUR"})

    def test_the_account_key_is_the_documented_digest(self):
        # README and feature note: "n" + the first 32 hex characters of SHA-256("credit-agricole:" + numero_compte).
        expected = "n" + hashlib.sha256(b"credit-agricole:00000000001").hexdigest()[:32]
        self.assertEqual(accounts.account_key("00000000001"), expected)

    def test_the_account_key_follows_the_number_not_the_contract_id(self):
        first, _ = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", "id-a", 1)]})
        second, _ = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", "id-b", 1)]})
        other, _ = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", "id-a", 1, numero="00000000009")]})
        self.assertEqual(first[0]["externalId"], second[0]["externalId"])
        self.assertNotEqual(first[0]["externalId"], other[0]["externalId"])
        self.assertNotIn("00000000001", first[0]["externalId"])

    def test_interstitials(self):
        self.assertIsNone(accounts.action_required(fixtures.NO_INTERSTITIAL))
        self.assertEqual(accounts.action_required(fixtures.FIRST_VISIT), "FIRST_VISIT_PENDING")
        for pending in ({"interstitials": ["EAI"]}, {"isKYCRequired": True}, {"isMpeRequired": True}):
            with self.subTest(pending=pending):
                self.assertEqual(accounts.action_required({**fixtures.NO_INTERSTITIAL, **pending}), "ACTION_REQUIRED")


if __name__ == "__main__":
    unittest.main()
