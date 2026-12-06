"""The snapshot is written only when the contracts add up to Bricks' own total. Synthetic data."""

import copy
import unittest
from decimal import Decimal

from portfolio_parser import PortfolioFormatError, parse_snapshot

PROPERTIES = {
    "ongoing": [
        {"propertyId": "p-1", "propertyName": "Résidence A", "brickCount": 50, "brickPrice": 1000},
        {"propertyId": "p-2", "propertyName": "Immeuble B", "brickCount": 20, "brickPrice": 1000},
    ],
    "refunded": [
        {"propertyId": "p-3", "propertyName": "Maison C", "brickCount": 10, "brickPrice": 1000},
    ],
    "total": {"brickCount": 70, "value": 61_234},
}
DETAILS = {
    "p-1": {"investedCurrentValue": 45_000},
    "p-2": {"investedCurrentValue": 16_234},
}
METRICS = {"portfolioCurrentValue": 61_234, "balanceAvailable": 1_500, "giftBalance": 0}
BALANCES = {"totalBalance": 2_005, "availableWithdrawableBalance": 1_500}


def snapshot(**overrides):
    args = copy.deepcopy({"properties": PROPERTIES, "details": DETAILS, "metrics": METRICS, "balances": BALANCES})
    args.update(overrides)
    return parse_snapshot(args["properties"], args["details"], args["metrics"], args["balances"])


class ParseSnapshotTest(unittest.TestCase):
    def assert_refused(self, code, **overrides):
        with self.assertRaises(PortfolioFormatError) as caught:
            snapshot(**overrides)
        self.assertEqual(caught.exception.code, code)

    def test_cents_become_euros_and_a_refunded_contract_is_worth_zero(self):
        result = snapshot()
        self.assertEqual(result["contracts"], [
            {"propertyId": "p-1", "name": "Résidence A", "refunded": False, "valueEur": Decimal("450.00")},
            {"propertyId": "p-2", "name": "Immeuble B", "refunded": False, "valueEur": Decimal("162.34")},
            {"propertyId": "p-3", "name": "Maison C", "refunded": True, "valueEur": Decimal("0.00")},
        ])
        self.assertEqual(result["contractsTotalEur"], Decimal("612.34"))
        self.assertEqual(result["walletEur"], Decimal("20.05"))
        self.assertTrue(result["snapshotComplete"])

    def test_contracts_that_miss_the_declared_total_by_a_cent_are_refused(self):
        # Both declared totals agree, so only the sum of the contract details can miss them.
        self.assert_refused(
            "PORTFOLIO_INCOMPLETE",
            metrics={**METRICS, "portfolioCurrentValue": 61_235},
            properties={**PROPERTIES, "total": {**PROPERTIES["total"], "value": 61_235}},
        )

    def test_a_list_total_that_disagrees_is_refused(self):
        self.assert_refused("PORTFOLIO_INCOMPLETE", properties={**PROPERTIES, "total": {"value": 61_000}})

    def test_an_ongoing_contract_without_its_detail_is_refused(self):
        self.assert_refused("PORTFOLIO_INCOMPLETE", details={"p-1": DETAILS["p-1"]})

    def test_the_same_contract_twice_is_refused(self):
        properties = copy.deepcopy(PROPERTIES)
        properties["refunded"][0]["propertyId"] = "p-1"
        self.assert_refused("UPSTREAM_FORMAT_CHANGED", properties=properties)

    def test_an_id_that_is_not_one_path_segment_is_refused(self):
        # `main` puts each id in a URL path: `.` and `..` would walk up it with the member's cookies.
        for property_id in ("", " ", ".", "..", " .. ", "x" * 101):
            with self.subTest(property_id=property_id):
                properties = copy.deepcopy(PROPERTIES)
                properties["ongoing"][0]["propertyId"] = property_id
                self.assert_refused("UPSTREAM_FORMAT_CHANGED", properties=properties)

    def test_a_missing_list_is_refused(self):
        self.assert_refused("UPSTREAM_FORMAT_CHANGED", properties={"ongoing": [], "total": {"value": 0}})

    def test_a_missing_list_total_is_refused_rather_than_skipped(self):
        properties = {key: value for key, value in PROPERTIES.items() if key != "total"}
        self.assert_refused("UPSTREAM_FORMAT_CHANGED", properties=properties)

    def test_a_long_name_is_capped_instead_of_failing_the_sync(self):
        properties = copy.deepcopy(PROPERTIES)
        properties["ongoing"][0]["propertyName"] = "x" * 230
        self.assertEqual(len(snapshot(properties=properties)["contracts"][0]["name"]), 200)

    def test_an_amount_that_is_not_whole_non_negative_cents_is_refused(self):
        for bad in (True, -1, 12.5, "45000", None):
            with self.subTest(value=bad):
                self.assert_refused("INVALID_DATA", details={**DETAILS, "p-1": {"investedCurrentValue": bad}})
        self.assert_refused("INVALID_DATA", balances={"totalBalance": None})

    def test_an_empty_portfolio_with_a_zero_total_is_complete(self):
        result = snapshot(
            properties={"ongoing": [], "refunded": [], "total": {"value": 0}},
            details={},
            metrics={"portfolioCurrentValue": 0},
        )
        self.assertEqual(result["contracts"], [])
        self.assertEqual(result["contractsTotalEur"], Decimal("0.00"))


if __name__ == "__main__":
    unittest.main()
