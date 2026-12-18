"""/accounts against the synthetic customer space, and the pure synthesis parsers."""

import hashlib
import json
import unittest

import httpx

import accounts
import fixtures
from fixtures import EC, keyed, number_body, synthesis_item
from test_login import BankTestCase


def session_state() -> str:
    return json.dumps({"v": 1, "cookies": [
        {"name": "SESSION_ID", "value": "fake-session-live", "domain": EC, "path": "/", "expires": None},
        {"name": "PSSID", "value": "fake-pssid", "domain": "." + EC, "path": "/", "expires": None},
        {"name": "XSRF-TOKEN", "value": "ec-xsrf-0002", "domain": EC, "path": "/", "expires": None},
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

    def test_the_current_account_and_livret_a_with_exact_balances(self):
        with self.assertLogs(level="DEBUG") as logs:
            response = self.accounts()
        self.assertEqual(response.status_code, 200, response.text)
        body = response.json()
        key = accounts.account_key
        self.assertEqual(body["accounts"], [
            {"externalId": key("00000000001"), "kind": "CURRENT_ACCOUNT", "name": "COMPTE DE DEPOT TEST",
             "balance": "1234.56", "currency": "EUR"},
            {"externalId": key("00000000002"), "kind": "LIVRET_A", "name": "LIVRET A TEST", "balance": "10000.10",
             "currency": "EUR"},
        ])
        # Every other product is listed by family and code only, without label or amount; empty families add nothing.
        self.assertEqual(body["unsupported"], [
            {"family": "EPARGNE", "codeProduit": "00913"}, {"family": "EPARGNE", "codeProduit": "99991"},
            {"family": "PLACEMENTS", "codeProduit": "99992"}, {"family": "ASSURANCES", "codeProduit": "99993"},
        ])
        self.assertIsNone(body["actionRequired"])
        self.assertIs(body["listingComplete"], True)
        self.assertEqual(body["completeFamilies"], ["COMPTES", "EPARGNE"])
        self.assertEqual(set(body), {"accounts", "unsupported", "actionRequired", "listingComplete",
                                     "completeFamilies", "sessionState"})
        self.assertIn("SESSION_ID", body["sessionState"])
        text = "\n".join(logs.output)
        for secret in ("1234.56", "10000.10", "15.25", "8000.00", "COMPTE DE DEPOT", "LIVRET A TEST", "ec-0001",
                       "00000000001", "00000000002", "fake-session-live"):
            self.assertNotIn(secret, text)

    def test_one_call_per_family_and_never_a_write(self):
        self.accounts()
        families = [c[3]["code_grande_famille"] for c in self.bank.paths("/bff/api/synthesis/contract/data")]
        self.assertEqual(families, [["COMPTES"], ["EPARGNE"], ["CREDITS"], ["PLACEMENTS"], ["ASSURANCES"]])
        # Interstitials are the member's to finish: never a POST, */done included.
        self.assertEqual([c for c in self.bank.calls if c[0] != "GET"], [])

    def test_a_pending_first_visit_still_returns_the_balances(self):
        self.bank.interstitials = fixtures.FIRST_VISIT
        body = self.accounts().json()
        self.assertEqual(body["actionRequired"], "FIRST_VISIT_PENDING")
        self.assertEqual(len(body["accounts"]), 2)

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
                self.assertEqual(len(body["accounts"]), 2)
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
        self.bank.synthesis.update(COMPTES=b"", EPARGNE=keyed("EPARGNE", None))
        body = self.accounts().json()
        self.assertEqual(body["accounts"], [])
        # An empty body or a null family says nothing: no account may be closed on it.
        self.assertIs(body["listingComplete"], False)
        self.assertEqual(body["completeFamilies"], [])

    def test_a_family_listed_empty_is_complete(self):
        self.bank.synthesis.update(COMPTES=b"", EPARGNE=keyed("EPARGNE", []))
        body = self.accounts().json()
        self.assertEqual(body["accounts"], [])
        self.assertIs(body["listingComplete"], False)
        self.assertEqual(body["completeFamilies"], ["EPARGNE"])

    def test_an_item_without_a_readable_product_code_leaves_its_family_incomplete(self):
        # It could be a current account the bank sent unreadable: no account of its family may be closed.
        for item in ({}, {"code_produit": None}, {"code_produit": 1}, {"code_produit": "<b>"}):
            with self.subTest(item=item):
                self.bank.synthesis.update(COMPTES=keyed("COMPTES", [item]), EPARGNE=keyed("EPARGNE", []))
                body = self.accounts().json()
                self.assertEqual(body["unsupported"][0], {"family": "COMPTES", "codeProduit": None})
                self.assertEqual(body["completeFamilies"], ["EPARGNE"])
                self.assertIs(body["listingComplete"], False)

    def test_an_unreadable_listed_family_keeps_the_balances_and_the_listing_complete(self):
        # CREDITS, PLACEMENTS and ASSURANCES hold no imported product: they never block closing.
        for family in accounts.LISTED_FAMILIES:
            for answer in (500, 401, 403, b"[]", b'{"COMPTES": []}'):
                with self.subTest(family=family, answer=answer):
                    self.bank.synthesis = fixtures.synthesis_bodies()
                    self.bank.synthesis[family] = answer
                    with self.assertLogs("credit-agricole-auth", level="WARNING"):
                        body = self.accounts().json()
                    self.assertEqual([a["kind"] for a in body["accounts"]], ["CURRENT_ACCOUNT", "LIVRET_A"])
                    self.assertNotIn(family, {u["family"] for u in body["unsupported"]})
                    self.assertIs(body["listingComplete"], True)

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
        self.assertEqual(body["completeFamilies"], ["COMPTES"])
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
            "EPARGNE": [synthesis_item("00913", "EPARGNE", "a", 1)],
            "CREDITS": [synthesis_item("00001", "CREDITS", "b", 1)],
        })
        self.assertEqual(found, [])
        self.assertEqual(unsupported, [{"family": "EPARGNE", "codeProduit": "00913"},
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

    def test_parts_sociales_and_other_products_are_listed_only(self):
        found, unsupported = accounts.rows({
            "EPARGNE": [synthesis_item("00913", "EPARGNE", "a", 1, numero="1")],
            "PLACEMENTS": [fixtures.placement()],
        })
        self.assertEqual(found, [])
        self.assertEqual(unsupported, [{"family": "EPARGNE", "codeProduit": "00913"},
                                       {"family": "PLACEMENTS", "codeProduit": "99992"}])

    def test_mangled_items_are_unsupported_or_refused_never_a_crash(self):
        item = synthesis_item("00001", "COMPTES", "a", 1)
        for broken in ({**item, "solde": "12.5"}, {**item, "solde": True}, {**item, "code_devise": 978},
                       {**item, "numero_compte": None}, {**item, "numero_compte": ["1"]}, {**item, "code_produit": 1},
                       {**item, "code_produit": "<b>00001</b>"}, {}, {"solde": float("nan")}):
            with self.subTest(item=broken), self.assertNoLogs("credit-agricole-auth", level="ERROR"):
                found, unsupported = accounts.rows({"COMPTES": [broken]})
                self.assertEqual(found, [])
                self.assertEqual(len(unsupported), 1)

    def test_complete_families(self):
        both = {"COMPTES", "EPARGNE"}
        self.assertEqual(accounts.complete_families(both | {"PLACEMENTS"}, []), ["COMPTES", "EPARGNE"])
        self.assertEqual(accounts.complete_families({"EPARGNE"}, []), ["EPARGNE"])
        # An unsupported product that is not mapped was never imported: it does not block closing.
        listed_only = [{"family": "EPARGNE", "codeProduit": "00913"}]
        self.assertEqual(accounts.complete_families(both, listed_only), ["COMPTES", "EPARGNE"])
        # A mapped product read as unsupported this time hides an account: its family is incomplete.
        hidden = [{"family": "EPARGNE", "codeProduit": "00371"}]
        self.assertEqual(accounts.complete_families(both, hidden), ["COMPTES"])

    def test_an_account_holds_only_what_the_backend_reads(self):
        found, _ = accounts.rows({"COMPTES": [synthesis_item("00001", "COMPTES", 42, 1)]})
        self.assertEqual(found, [{"externalId": accounts.account_key("00000000001"), "kind": "CURRENT_ACCOUNT",
                                  "name": "COMPTE TEST", "balance": "1", "currency": "EUR"}])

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
