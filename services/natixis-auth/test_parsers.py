"""The savings mapping, on synthetic responses shaped after the real saver space."""

import copy
import unittest
from decimal import Decimal

from fixtures import EMPLOYEE_ID, FUND_DETAIL, INSURER_PER, INSURER_PER_PRODUCT, PRODUCTS, SAVINGS
from savings_parser import SavingsFormatError, fund_code, fund_ids, money_close, parse_plans


def plans(savings=SAVINGS, products=PRODUCTS, codes=None):
    return parse_plans(copy.deepcopy(savings), copy.deepcopy(products), EMPLOYEE_ID, codes or {})


def with_insurer_per():
    """The saver also holds a PER an insurer manages: one more plan and product, counted
    in the internal total but not in Natixis' own."""
    savings, products = copy.deepcopy(SAVINGS), copy.deepcopy(PRODUCTS)
    savings["items"].append(copy.deepcopy(INSURER_PER))
    products["items"].append(copy.deepcopy(INSURER_PER_PRODUCT))
    info = products["additionalInformation"]
    held = INSURER_PER["amount"]["value"]
    for block in ("globalAmounts", "internalAmounts"):
        info[block]["total"]["value"] += held
    info["internalAmountsManagedByInsurer"] = {"total": {"value": held, "currencyCode": "EUR"}}
    return savings, products


def allocation(savings):
    return savings["items"][2]["compartments"][0]["investmentOptions"][1]


class ParsePlansTest(unittest.TestCase):
    def test_captured_plans_reconcile(self):
        result = plans()
        self.assertEqual([p["planKind"] for p in result], ["PEE", "PER"])
        pee, perco = result
        self.assertEqual(pee["externalId"], f"natixis_{EMPLOYEE_ID}_PEE-4242")
        self.assertEqual(pee["name"], "Plan d'Épargne Entreprise")
        self.assertEqual(pee["employer"], "UES ACME")
        self.assertEqual(len(pee["positions"]), 6)
        self.assertTrue(money_close(sum(p["valueEur"] for p in pee["positions"]), pee["balanceEur"]))
        self.assertEqual(perco["balanceEur"], Decimal("0.0"))
        self.assertEqual(perco["positions"], [])

    def test_position_fields(self):
        line = next(p for p in plans(codes={1002: "QS0000001002"})[0]["positions"]
                    if p["label"] == "FONDS ACTIONS EUROPE I")
        self.assertIsNone(line["isin"])
        self.assertEqual(line["fundCode"], "QS0000001002")
        self.assertGreater(line["quantity"], 0)
        self.assertEqual(line["unitValue"], Decimal("25.5"))
        self.assertIsNotNone(line["pnlEur"])
        self.assertTrue(money_close(line["quantity"] * line["unitValue"], line["valueEur"]))

    def test_fund_held_in_two_compartments_is_one_line(self):
        savings = copy.deepcopy(SAVINGS)
        pee = savings["items"][0]
        employee, voluntary = pee["compartments"]
        moved = copy.deepcopy(employee["investmentOptions"][0])
        half = moved["amount"]["value"] / 2
        employee["investmentOptions"][0]["amount"]["value"] = half
        employee["investmentOptions"][0]["units"] = moved["units"] / 2
        moved["amount"]["value"] = half
        moved["units"] = moved["units"] / 2
        voluntary["investmentOptions"] = [moved]
        result = plans(savings)[0]["positions"]
        self.assertEqual(len(result), 6)
        merged = next(p for p in result if p["label"] == moved["label"])
        self.assertTrue(money_close(merged["valueEur"], Decimal(str(half * 2))))

    def test_missing_line_is_incomplete(self):
        savings = copy.deepcopy(SAVINGS)
        savings["items"][0]["compartments"][0]["investmentOptions"].pop()
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_missing_plan_against_products_is_incomplete(self):
        savings = copy.deepcopy(SAVINGS)
        savings["items"].pop(0)
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_a_plan_at_zero_can_be_missing_from_savings(self):
        savings = copy.deepcopy(SAVINGS)
        empty = savings["items"].pop(1)
        self.assertEqual(empty["amount"]["value"], 0.0)
        self.assertEqual([p["externalId"] for p in plans(savings)], [plans()[0]["externalId"]])

        # One plan at 0 explains one missing plan, not two, and a total nobody can read explains none.
        two_missing = copy.deepcopy(PRODUCTS)
        two_missing["items"].append({**two_missing["items"][0], "id": "extra"})
        no_total = copy.deepcopy(PRODUCTS)
        no_total["items"][1]["amounts"] = {}
        for products in (two_missing, no_total):
            with self.assertRaises(SavingsFormatError) as caught:
                plans(savings, products)
            self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_a_listed_plan_at_zero_does_not_excuse_a_small_missing_one(self):
        # 0.50 is inside the tolerance on the total: only the count can tell it is missing.
        products = copy.deepcopy(PRODUCTS)
        small = copy.deepcopy(products["items"][0])
        small["id"] = "small"
        small["amounts"]["total"]["value"] = 0.5
        products["items"].append(small)
        products["additionalInformation"]["internalAmounts"]["total"]["value"] += 0.5
        with self.assertRaises(SavingsFormatError) as caught:
            plans(products=products)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")
        self.assertIn("(2 and 3)", str(caught.exception))

    def test_a_missing_plan_at_zero_does_not_hide_an_extra_one(self):
        savings = copy.deepcopy(SAVINGS)
        savings["items"].append({**copy.deepcopy(savings["items"][1]), "id": "extra"})
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_drift_within_tolerance_is_accepted(self):
        savings = copy.deepcopy(SAVINGS)
        savings["items"][0]["compartments"][0]["investmentOptions"][0]["amount"]["value"] += 0.04
        self.assertEqual(len(plans(savings)), 2)

    def test_unexpected_shape_is_format_changed(self):
        for mutate in (
            lambda s: s.pop("items"),
            lambda s: s["items"][0].pop("amount"),
            lambda s: s["items"][0]["compartments"][0]["investmentOptions"][0].update(units="many"),
            lambda s: s["items"][0]["compartments"][0]["investmentOptions"][0].update(type="CASH"),
            lambda s: s["items"][0].pop("id"),
        ):
            savings = copy.deepcopy(SAVINGS)
            mutate(savings)
            with self.subTest(mutate=mutate), self.assertRaises(SavingsFormatError) as caught:
                plans(savings)
            self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_amount_not_in_eur_is_format_changed(self):
        def set_currency(node, code):
            if isinstance(node, dict):
                if "currencyCode" in node:
                    if code is None:
                        node.pop("currencyCode")
                    else:
                        node["currencyCode"] = code
                for child in node.values():
                    set_currency(child, code)
            elif isinstance(node, list):
                for child in node:
                    set_currency(child, code)

        for code in ("USD", None):
            for target in ("savings", "products"):
                payloads = {"savings": copy.deepcopy(SAVINGS), "products": copy.deepcopy(PRODUCTS)}
                set_currency(payloads[target], code)
                with self.subTest(code=code, target=target):
                    with self.assertRaises(SavingsFormatError) as caught:
                        plans(payloads["savings"], payloads["products"])
                    self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")
                    self.assertIn("not in EUR", str(caught.exception))

    def test_optional_amount_without_value_is_none(self):
        savings = copy.deepcopy(SAVINGS)
        option = savings["items"][0]["compartments"][0]["investmentOptions"][0]
        option["gainsOrLossesAmount"] = {"value": None}
        line = next(p for p in plans(savings)[0]["positions"] if p["label"] == option["label"])
        self.assertIsNone(line["pnlEur"])

    def test_funds_in_sub_compartments_are_read(self):
        savings = copy.deepcopy(SAVINGS)
        pee = savings["items"][0]
        moved = pee["compartments"][0]["investmentOptions"].pop()
        pee["compartments"][1]["subCompartments"][0]["investmentOptions"] = [moved]
        lines = plans(savings)[0]["positions"]
        self.assertIn(moved["label"], [p["label"] for p in lines])

    def test_plan_missing_within_tolerance_is_incomplete(self):
        products = copy.deepcopy(PRODUCTS)
        products["items"].append({**products["items"][0], "id": "extra"})
        with self.assertRaises(SavingsFormatError) as caught:
            plans(products=products)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_same_label_without_fund_id_is_rejected(self):
        savings = copy.deepcopy(SAVINGS)
        options = savings["items"][0]["compartments"][0]["investmentOptions"]
        for option in options[:2]:
            option.pop("fundId")
            option["label"] = "SAME FUND"
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings)
        self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_boolean_fund_id_is_not_used_as_a_numeric_id(self):
        for value in (True, False):
            savings = copy.deepcopy(SAVINGS)
            option = savings["items"][0]["compartments"][0]["investmentOptions"][0]
            option["fundId"] = value
            with self.subTest(value=value):
                line = next(p for p in plans(savings)[0]["positions"] if p["label"] == option["label"])
                self.assertIsNone(line["fundCode"])

    def test_fund_without_code_keeps_its_natixis_id(self):
        line = plans()[0]["positions"][0]
        self.assertTrue(line["fundCode"].startswith("NIE-"))

    def test_too_long_plan_id_is_rejected_not_truncated(self):
        savings = copy.deepcopy(SAVINGS)
        savings["items"][0]["id"] = "P" * 120
        with self.assertRaises(SavingsFormatError):
            plans(savings)

    def test_no_plan_left_is_a_valid_empty_portfolio(self):
        products = copy.deepcopy(PRODUCTS)
        products["items"] = []
        for amounts in products["additionalInformation"].values():
            amounts["total"]["value"] = 0
        self.assertEqual(plans(savings={"items": []}, products=products), [])

    def test_products_without_totals_is_format_changed(self):
        with self.assertRaises(SavingsFormatError) as caught:
            plans(products={"items": []})
        self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")


class ManagedAllocationTest(unittest.TestCase):
    def test_its_funds_are_the_lines(self):
        result = plans(*with_insurer_per(), codes={2001: "QS0000002001"})
        self.assertEqual([p["planKind"] for p in result], ["PEE", "PER", "PER"])
        per = result[2]
        self.assertEqual(per["name"], "PER Obligatoire")
        self.assertEqual(per["balanceEur"], Decimal("2000.0"))
        self.assertEqual([p["label"] for p in per["positions"]],
                         ["FONDS ACTIONS EUROPE ISR R", "FONDS OBLIGATIONS EURO A"])
        held_twice, through_allocation = per["positions"]
        # Held on its own (20 units) and through the allocation (30 units): one holding.
        self.assertEqual(held_twice["fundCode"], "NIE-1001")
        self.assertEqual(held_twice["quantity"], Decimal("50.0"))
        self.assertEqual(held_twice["valueEur"], Decimal("500.0"))
        self.assertEqual(through_allocation["fundCode"], "QS0000002001")
        self.assertEqual(through_allocation["quantity"], Decimal("60.0"))
        self.assertEqual(through_allocation["unitValue"], Decimal("25.0"))
        self.assertEqual(through_allocation["valueEur"], Decimal("1500.0"))

    def test_its_funds_are_asked_for_their_codes(self):
        savings, _ = with_insurer_per()
        ids = fund_ids(savings)
        self.assertEqual(len(ids), 7)
        self.assertEqual(ids.count(1001), 1)
        self.assertEqual(ids[-1], 2001)

    def test_fund_without_a_usable_id_is_told_by_its_label(self):
        for raw in ("FUND--2001", "20 01", "+2001", "", "\uff12\uff10\uff10\uff11", "1" * 17, 2.5, None):
            savings, products = with_insurer_per()
            allocation(savings)["adhesionFundList"][1]["id"] = raw
            with self.subTest(raw=raw):
                line = plans(savings, products)[2]["positions"][1]
                self.assertIsNone(line["fundCode"])
                self.assertEqual(line["label"], "FONDS OBLIGATIONS EURO A")

    def test_fund_id_field_comes_first(self):
        savings, products = with_insurer_per()
        allocation(savings)["adhesionFundList"][1]["fundId"] = 2002
        self.assertEqual(plans(savings, products)[2]["positions"][1]["fundCode"], "NIE-2002")

    def test_boolean_fund_id_falls_back_to_the_digit_string_id(self):
        savings, products = with_insurer_per()
        fund = allocation(savings)["adhesionFundList"][1]
        fund["fundId"] = True
        fund["id"] = "002002"
        self.assertEqual(plans(savings, products)[2]["positions"][1]["fundCode"], "NIE-2002")

    def test_fund_id_in_digits_is_read_as_a_number(self):
        for raw, code in (("002001", "NIE-2001"), ("1" * 16, "NIE-" + "1" * 16)):
            savings, products = with_insurer_per()
            allocation(savings)["adhesionFundList"][1]["id"] = raw
            with self.subTest(raw=raw):
                self.assertEqual(plans(savings, products)[2]["positions"][1]["fundCode"], code)

    def test_funds_not_adding_up_to_the_allocation_are_incomplete(self):
        def moved_to_the_fund_held_on_its_own(savings):
            # The plan still adds up: only the allocation's own amount tells.
            allocation(savings)["adhesionFundList"].pop()
            savings["items"][2]["compartments"][0]["investmentOptions"][0]["amount"]["value"] += 1500.0

        for mutate in (
            lambda savings: allocation(savings)["adhesionFundList"].pop(),
            lambda savings: allocation(savings).update(adhesionFundList=[]),
            moved_to_the_fund_held_on_its_own,
        ):
            savings, products = with_insurer_per()
            mutate(savings)
            with self.subTest(mutate=mutate), self.assertRaises(SavingsFormatError) as caught:
                plans(savings, products)
            self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_unexpected_shape_is_format_changed(self):
        for mutate in (
            lambda option: option.pop("adhesionFundList"),
            lambda option: option.update(adhesionFundList={}),
            lambda option: option["adhesionFundList"].append("FUND"),
            lambda option: option["adhesionFundList"][0].update(type="DIRECTED_SCHEME"),
            lambda option: option["adhesionFundList"][0].pop("units"),
            lambda option: option["adhesionFundList"][0].pop("label"),
            lambda option: option.pop("amount"),
            lambda option: option.update(type="BCA"),
        ):
            savings, products = with_insurer_per()
            mutate(allocation(savings))
            with self.subTest(mutate=mutate):
                with self.assertRaises(SavingsFormatError) as caught:
                    plans(savings, products)
                self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")


class InsurerManagedPlanTest(unittest.TestCase):
    def test_plans_are_checked_against_the_whole_internal_total(self):
        savings, products = with_insurer_per()
        info = products["additionalInformation"]
        self.assertNotEqual(info["internalAmounts"]["total"], info["internalAmountsManagedByNIE"]["total"])
        self.assertEqual(len(plans(savings, products)), 3)

    def test_plan_missing_from_savings_is_incomplete(self):
        savings, products = with_insurer_per()
        savings["items"].pop()
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings, products)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_plan_missing_from_the_total_is_incomplete(self):
        savings, products = with_insurer_per()
        info = products["additionalInformation"]
        info["internalAmounts"]["total"]["value"] = info["internalAmountsManagedByNIE"]["total"]["value"]
        with self.assertRaises(SavingsFormatError) as caught:
            plans(savings, products)
        self.assertEqual(caught.exception.code, "PORTFOLIO_INCOMPLETE")

    def test_natixis_own_total_stands_in_when_the_internal_one_is_absent(self):
        products = copy.deepcopy(PRODUCTS)
        products["additionalInformation"].pop("internalAmounts")
        self.assertEqual(len(plans(products=products)), 2)


class FundTest(unittest.TestCase):
    def test_fund_ids_once_in_order(self):
        ids = fund_ids(SAVINGS)
        self.assertEqual(len(ids), 6)
        self.assertEqual(len(set(ids)), 6)

    def test_fund_code(self):
        self.assertEqual(fund_code(FUND_DETAIL), "QS0000001002")
        self.assertIsNone(fund_code({"identifiers": [{"type": "ISIN", "value": "FR0000000000"}]}))
        self.assertIsNone(fund_code({}))


if __name__ == "__main__":
    unittest.main()
