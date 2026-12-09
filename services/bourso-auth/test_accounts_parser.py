"""Parsing rules for the dashboard HTML and the trading board's JSON.

Every case here is a way a partial or misread response could quietly replace a
correct portfolio. The dashboard cases run against `fixtures.DASHBOARD_HTML`,
which is markup BoursoBank actually served.
"""

import unittest
from decimal import Decimal
from typing import get_args

from accounts_parser import (
    FORMAT_CHANGED,
    INCOMPLETE,
    INVALID_DATA,
    AccountKind,
    AccountsFormatError,
    _SAVINGS_PATTERNS,
    account_type,
    choose_personal_identity,
    guard_symbol_collisions,
    describe_payload,
    is_own_account,
    money_close,
    parse_amount,
    parse_dashboard,
    parse_trading_summary,
    text_value,
)
from fixtures import DASHBOARD_HTML


def money(value, currency="EUR"):
    return {"value": value, "decimals": 2, "currency": currency}


def summary(cash="100.00", valuation="900.00", total="1000.00", positions=None):
    """The real shape: a list of view sections, the account in one and the lines
    in another. Reading both off the first section is what reported a funded PEA
    as having no positions."""
    return [
        {
            "id": "summary",
            "label": "Synthèse",
            "headings": [{"id": "h1"}],
            "account": {
                "name": "PEA DOE",
                "reference": "0123",
                "currency": "EUR",
                "balance": money(0),
                "cash": money(cash),
                "valuation": money(valuation),
                "total": money(total),
                "gainLoss": money("120.00"),
            },
            "actions": [],
        },
        {
            "id": "positions",
            "label": "Positions",
            "headings": [{"id": "h1"}],
            "actions": [],
            "positions": positions if positions is not None else [position()],
            "count": 1,
        },
    ]


def position(symbol: str | None = "1rTCW8", quantity="10", amount="900.00", currency="EUR", **overrides):
    raw = {
        "symbol": symbol,
        "label": "Amundi MSCI World",
        "isin": "IE00B4L5Y983",
        "permalink": f"/cours/{symbol}/",
        "exchangeCode": "XPAR",
        "currency": "EUR",
        "quantity": {"value": quantity, "decimals": 4, "currency": None},
        "buyingPrice": money("75.00"),
        "amount": money(amount, currency),
        "last": money("90.00"),
        "gainLoss": money("150.00"),
    }
    raw.update(overrides)
    return raw


class AmountTest(unittest.TestCase):
    def test_parses_french_formatting(self):
        self.assertEqual(parse_amount("11 010,00"), Decimal("11010.00"))
        self.assertEqual(parse_amount("143 088,89 €"), Decimal("143088.89"))
        self.assertEqual(parse_amount("1 234,5"), Decimal("1234.5"))
        self.assertEqual(parse_amount("42"), Decimal("42"))

    def test_reads_the_unicode_minus_boursobank_renders(self):
        # U+2212, not ASCII '-': a loan parsed as positive would flip a debt
        # into an asset.
        self.assertEqual(parse_amount("− 94 959,82"), Decimal("-94959.82"))

    def test_refuses_rather_than_defaulting_to_zero(self):
        for bad in ("", "   ", "n/a", "-", "€"):
            self.assertIsNone(parse_amount(bad))


class AccountTypeTest(unittest.TestCase):
    def test_maps_trading_accounts_onto_their_envelope(self):
        self.assertEqual(account_type("trading", "PEA DOE"), "PEA")
        self.assertEqual(account_type("trading", "PEA-PME"), "PEA")
        self.assertEqual(account_type("trading", "Compte titres ordinaire"), "COMPTE_TITRES")

    def test_maps_savings_accounts(self):
        self.assertEqual(account_type("savings", "LEP"), "LEP")
        self.assertEqual(account_type("savings", "Livret d'Épargne Populaire"), "LEP")

    def test_maps_each_regulated_passbook_onto_its_own_type(self):
        self.assertEqual(account_type("savings", "Livret A"), "LIVRET_A")
        self.assertEqual(account_type("savings", "LIVRET DEVELOPPEMENT DURABLE"), "LDDS")
        self.assertEqual(account_type("savings", "LDD"), "LDDS")
        self.assertEqual(account_type("savings", "LDDS"), "LDDS")
        self.assertEqual(account_type("savings", "Livret Jeune"), "LIVRET_JEUNE")
        self.assertEqual(account_type("savings", "Plan d'Épargne Logement"), "PEL")
        self.assertEqual(account_type("savings", "PLAN EPARGNE LOGEMENT"), "PEL")
        self.assertEqual(account_type("savings", "Compte d'Épargne Logement"), "CEL")

    def test_a_house_passbook_stays_the_generic_savings_type(self):
        self.assertEqual(account_type("savings", "Livret Bourso+"), "SAVINGS")

    def test_a_savings_label_merely_containing_lep_is_not_an_lep(self):
        self.assertEqual(account_type("savings", "Livret Leplus"), "SAVINGS")

    def test_a_livret_whose_name_merely_starts_with_a_is_not_a_livret_a(self):
        self.assertEqual(account_type("savings", "Livret Avenir"), "SAVINGS")

    def test_banking_is_the_default(self):
        self.assertEqual(account_type("banking", "BoursoBank"), "CHECKING")

    def test_every_kind_the_parser_emits_is_in_the_sidecar_contract(self):
        """AccountPayload.type is AccountKind, so a kind missing from it is not a
        type quibble: pydantic rejects the account and the whole sync fails.
        That is exactly how the regulated passbooks shipped -- the parser learned
        to emit LDDS while the contract still allowed five kinds. CI runs no type
        checker, so the annotation alone would not have caught it; this does.
        """
        emitted = {kind for kind, _ in _SAVINGS_PATTERNS}
        emitted.update({"CHECKING", "SAVINGS", "PEA", "COMPTE_TITRES", "ASSURANCE_VIE", "PER"})
        self.assertEqual(emitted, set(get_args(AccountKind)))


class OwnAccountTest(unittest.TestCase):
    def test_recognises_the_bank_under_both_names(self):
        self.assertTrue(is_own_account("BoursoBank"))
        self.assertTrue(is_own_account("Boursorama Banque"))

    def test_aggregated_banks_are_not_ours(self):
        self.assertFalse(is_own_account("Crédit Agricole"))
        self.assertFalse(is_own_account("CIC"))


def insurance_panel(marker, card_id, name, balance):
    return f"""<div class="c-panel c-panel--primary">
    <div class="c-panel__header ">
        <span class="c-panel__title">
            Mes assurances
        </span>
    </div>
    <div class="c-panel__body ">
        <div class="c-panel__no-animation-glitch ">
            <ul class="c-info-box " role="list" data-brs-list-header {marker}>
                <li class="c-panel__item c-info-box__item" data-brs-filterable>
                    <a class="c-info-box__link-wrapper" href="/compte/assurance/{card_id}/"
                        aria-label="Détails du compte {name} - Solde : {balance} €" title="{name}">
                        <span class="c-info-box__account">
                            <span class="c-info-box__account-label"
                                data-account-label="{card_id}" data-brs-list-item-label>
                                {name}
                            </span>
                            <span class="c-info-box__account-balance c-info-box__account-balance--positive">
                                {balance} €
                            </span>
                        </span>
                        <span class="c-info-box__account-sub-label" data-brs-list-item-label>
                            BoursoBank
                        </span>
                    </a>
                </li>
            </ul>
        </div>
    </div>
</div>"""


def other_accounts_dashboard():
    def card(path, name, bank="BoursoBank", attached_products=""):
        return f'''<li><a href="{path}" aria-label="Solde : 10,00 €">
            <span class="c-info-box__account-label">{name}</span>
            <span class="c-info-box__account-sub-label">{bank}</span>
            {attached_products}
        </a></li>'''

    return (
        '<ul data-summary-others class="c-info-box">'
        + card(f"/compte/cav/{'1' * 32}/", "Compte courant", attached_products="<ul><li>Carte</li></ul>")
        + card(f"/compte/epargne/livret-a/{'2' * 32}/", "Livret A")
        + card(f"/compte/epargne/ldd/{'3' * 32}/", "LDD")
        + card(f"/budget/compte/{'4' * 32}/", "Compte externe", bank="CIC")
        + "</ul>"
    )


class DashboardTest(unittest.TestCase):
    def test_parses_a_real_dashboard(self):
        accounts, third_party = parse_dashboard(DASHBOARD_HTML)

        self.assertEqual(third_party, 2)
        self.assertEqual(
            [(account["type"], account["name"]) for account in accounts],
            [
                ("CHECKING", "BoursoBank"),
                ("LDDS", "LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE"),
                ("PEA", "PEA DOE"),
            ],
        )
        self.assertEqual(accounts[0]["balanceEur"], Decimal("20810.50"))
        self.assertEqual(accounts[2]["balanceEur"], Decimal("143088.89"))
        self.assertEqual(
            accounts[0]["href"],
            "/compte/cav/e2f509c466f5294f15abd873dbbf8a62/",
        )

    def test_account_names_are_stored_with_their_entities_decoded(self):
        # BoursoBank escapes apostrophes and ampersands in the card markup; the
        # raw entity used to end up in account.name and on every screen.
        escaped = DASHBOARD_HTML.replace(
            "LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE\n",
            "LIVRET D&#039;EPARGNE &amp; CO\n",
        )
        accounts, _ = parse_dashboard(escaped)
        self.assertEqual(accounts[1]["name"], "LIVRET D'EPARGNE & CO")

    def test_an_entity_escaping_a_tag_is_decoded_only_once(self):
        self.assertEqual(text_value("A &amp;lt;b&amp;gt; <i>x</i>", 200), "A &lt;b&gt; x")

    def test_the_loan_is_excluded_without_failing_the_completeness_check(self):
        accounts, _ = parse_dashboard(DASHBOARD_HTML)
        self.assertNotIn("Prêt personnel", [account["name"] for account in accounts])

    def test_a_card_that_stops_parsing_fails_the_whole_sync(self):
        # Silently dropping it would delete a real account's holdings and write
        # a wrong net worth; the previous connector did exactly that.
        broken = DASHBOARD_HTML.replace("c-info-box__account-sub-label", "c-info-box__bank", 1)
        with self.assertRaises(AccountsFormatError) as raised:
            parse_dashboard(broken)
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_page_without_any_section_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_dashboard("<html><body>Maintenance</body></html>")
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_dashboard_of_only_third_party_accounts_is_incomplete(self):
        foreign = DASHBOARD_HTML.replace("BoursoBank", "Crédit Mutuel")
        with self.assertRaises(AccountsFormatError) as raised:
            parse_dashboard(foreign)
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_insurance_contracts_are_skipped_without_failing_the_sync(self):
        # Assurance-vie and Bourso Protect cards are account-shaped links in
        # their own sections. They are out of scope like loans, so they must
        # not trip the completeness check that guards real format changes.
        html = (
            DASHBOARD_HTML
            + insurance_panel(
                "data-summary-insurance",
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "Assurance Vie **01",
                "45 210,30",
            )
            + insurance_panel(
                "data-summary-assurance",
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "Bourso Protect",
                "150,00",
            )
        )
        accounts, third_party = parse_dashboard(html)
        self.assertEqual(
            [(account["type"], account["name"]) for account in accounts],
            [
                ("CHECKING", "BoursoBank"),
                ("LDDS", "LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE"),
                ("PEA", "PEA DOE"),
            ],
        )
        self.assertEqual(third_party, 2)

    def test_children_accounts_are_skipped_without_failing_the_sync(self):
        # A holder who manages a minor's accounts gets a "Comptes de mes
        # enfants" panel. Its cards are BoursoBank accounts, so before this
        # section was known they read as parse failures and failed the whole
        # sync, the holder's own PEA included.
        html = DASHBOARD_HTML + insurance_panel(
            "data-summary-child",
            "dddddddddddddddddddddddddddddddd",
            "LIVRET A (M. DOE Junior)",
            "2 476,41",
        )
        accounts, third_party = parse_dashboard(html)
        self.assertEqual(
            [(account["type"], account["name"]) for account in accounts],
            [
                ("CHECKING", "BoursoBank"),
                ("LDDS", "LIVRET DEVELOPPEMENT DURABLE SOLIDAIRE"),
                ("PEA", "PEA DOE"),
            ],
        )
        self.assertEqual(third_party, 2)

    def test_other_account_lists_keep_the_types_and_paths_of_bank_accounts(self):
        # The checking card contains a nested list for its attached products.
        # The other accounts after it must still be read and classified.
        accounts, third_party = parse_dashboard(other_accounts_dashboard())
        self.assertEqual(third_party, 1)
        self.assertEqual(
            [(account["type"], account["section"]) for account in accounts],
            [("CHECKING", "banking"), ("LIVRET_A", "savings"), ("LDDS", "savings")],
        )
        self.assertEqual(accounts[0]["href"], f"/compte/cav/{'1' * 32}/")
        self.assertEqual(accounts[1]["href"], f"/compte/epargne/livret-a/{'2' * 32}/")
        self.assertEqual(accounts[2]["href"], f"/compte/epargne/ldd/{'3' * 32}/")

    def test_an_unknown_boursobank_product_in_other_accounts_fails_the_sync(self):
        html = other_accounts_dashboard().replace("/compte/cav/", "/compte/unknown/", 1)
        with self.assertRaises(AccountsFormatError) as raised:
            parse_dashboard(html)
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_section_with_an_unknown_marker_still_fails_the_sync(self):
        html = DASHBOARD_HTML + insurance_panel(
            "data-summary-foobar",
            "cccccccccccccccccccccccccccccccc",
            "Produit Inconnu",
            "10,00",
        )
        with self.assertRaises(AccountsFormatError) as raised:
            parse_dashboard(html)
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)


class TradingSummaryTest(unittest.TestCase):
    def test_normalises_an_account_and_its_positions(self):
        parsed = parse_trading_summary(summary(), "acc")

        self.assertEqual(parsed["cashEur"], Decimal("100.00"))
        self.assertEqual(parsed["totalEur"], Decimal("1000.00"))
        self.assertEqual(len(parsed["positions"]), 1)
        line = parsed["positions"][0]
        self.assertEqual(line["symbol"], "1rTCW8")
        self.assertEqual(line["quantity"], Decimal("10"))
        self.assertEqual(line["buyingPriceEur"], Decimal("75.00"))
        self.assertEqual(line["currentPrice"], Decimal("90.00"))
        self.assertEqual(line["quoteCurrency"], "EUR")
        self.assertEqual(line["currentValueEur"], Decimal("900.00"))
        self.assertEqual(line["pnlEur"], Decimal("150.00"))

    def test_accepts_a_difference_inside_the_tolerance(self):
        parsed = parse_trading_summary(summary(total="1000.04"), "acc")
        self.assertEqual(parsed["totalEur"], Decimal("1000.04"))

    def test_a_total_that_does_not_reconcile_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(summary(total="1500.00"), "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_lines_that_do_not_add_up_to_the_valuation_are_refused(self):
        # The failure mode this exists for: a truncated position list still
        # looks like a valid portfolio, just a smaller one.
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(summary(positions=[position(amount="400.00")]), "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_an_empty_portfolio_of_pure_cash_reconciles(self):
        parsed = parse_trading_summary(
            summary(cash="1000.00", valuation="0", total="1000.00", positions=[]), "acc"
        )
        self.assertEqual(parsed["positions"], [])

    def test_a_fully_sold_line_is_dropped_without_breaking_reconciliation(self):
        parsed = parse_trading_summary(
            summary(positions=[position(), position(symbol="1rTX", quantity="0", amount="0")]),
            "acc",
        )
        self.assertEqual(len(parsed["positions"]), 1)

    def test_a_position_valued_in_a_foreign_currency_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(summary(positions=[position(currency="USD")]), "acc")
        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_a_position_whose_gain_is_in_a_foreign_currency_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(
                summary(positions=[position(gainLoss=money("150.00", "USD"))]), "acc"
            )
        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_a_gain_in_lowercase_eur_or_without_a_currency_is_kept(self):
        for currency in ("eur", None):
            parsed = parse_trading_summary(
                summary(positions=[position(gainLoss=money("150.00", currency))]), "acc"
            )
            self.assertEqual(parsed["positions"][0]["pnlEur"], Decimal("150.00"))

    def test_a_native_quote_keeps_its_currency_and_drops_the_cost_basis(self):
        # A USD cost basis recorded as EUR reports a gain the size of the FX
        # spread; null is the honest answer.
        parsed = parse_trading_summary(
            summary(
                positions=[
                    position(last=money("90.00", "USD"), buyingPrice=money("75.00", "USD"))
                ]
            ),
            "acc",
        )
        self.assertEqual(parsed["positions"][0]["quoteCurrency"], "USD")
        self.assertIsNone(parsed["positions"][0]["buyingPriceEur"])

    def test_reads_the_isin_the_trading_board_ships_with_each_line(self):
        parsed = parse_trading_summary(summary(), "acc")
        self.assertEqual(parsed["positions"][0]["isin"], "IE00B4L5Y983")

    def test_a_line_without_a_usable_isin_still_syncs(self):
        # The ISIN only resolves a Yahoo ticker; the money is in `amount`.
        for broken in (None, "", "NOT-AN-ISIN"):
            parsed = parse_trading_summary(summary(positions=[position(isin=broken)]), "acc")
            self.assertIsNone(parsed["positions"][0]["isin"])
            self.assertEqual(parsed["positions"][0]["currentValueEur"], Decimal("900.00"))

    def test_an_unlisted_line_without_a_symbol_syncs_under_its_isin(self):
        # Crowdfunding lines on a PEA-PME have an ISIN but no ticker (#573).
        unlisted = position(
            symbol=None, exchangeCode=None, isin="fr0013505062", amount="400.00",
            label="Homunity Projet A",
        )
        listed = position(amount="500.00")
        parsed = parse_trading_summary(summary(positions=[listed, unlisted]), "acc")

        line = parsed["positions"][1]
        self.assertEqual(line["symbol"], "FR0013505062")
        self.assertEqual(line["isin"], "FR0013505062")
        self.assertEqual(line["currentValueEur"], Decimal("400.00"))
        self.assertEqual(parsed["positions"][0]["symbol"], "1rTCW8")

    def test_an_unlisted_line_still_has_to_reconcile(self):
        unlisted = position(symbol=None, isin="FR0013505062", amount="300.00")
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(summary(positions=[position(amount="500.00"), unlisted]), "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_a_line_with_neither_symbol_nor_usable_isin_is_refused(self):
        for symbol in (None, ""):
            for isin in (None, "", "NOT-AN-ISIN"):
                with self.assertRaises(AccountsFormatError) as raised:
                    parse_trading_summary(
                        summary(positions=[position(symbol=symbol, isin=isin)]), "acc"
                    )
                self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_finds_the_lines_whichever_section_carries_them(self):
        reordered = list(reversed(summary()))
        self.assertEqual(len(parse_trading_summary(reordered, "acc")["positions"]), 1)

    def test_an_empty_positions_section_does_not_mask_a_populated_one(self):
        sections = summary()
        sections.insert(1, {"id": "other", "positions": [], "count": 0})
        self.assertEqual(len(parse_trading_summary(sections, "acc")["positions"]), 1)

    def test_lines_split_across_two_sections_are_read_from_both(self):
        # #361: a securities account can spread its lines over two sections. The
        # richest list alone is short of the valuation and failed the whole sync.
        sections = summary(
            positions=[position(symbol="1rTA", amount="600.00"), position(symbol="1rTB", isin="FR0000000001", amount="200.00")]
        )
        sections.append(
            {"id": "positions-2", "positions": [position(symbol="1rTC", isin="FR0000000002", amount="100.00")], "count": 1}
        )
        parsed = parse_trading_summary(sections, "acc")
        self.assertEqual(
            [line["symbol"] for line in parsed["positions"]], ["1rTA", "1rTB", "1rTC"]
        )

    def test_two_sections_repeating_the_same_lines_are_not_counted_twice(self):
        sections = summary()
        sections.append({"id": "positions-copy", "positions": [position()], "count": 1})
        parsed = parse_trading_summary(sections, "acc")
        self.assertEqual(len(parsed["positions"]), 1)

    def test_repeated_partial_sections_cannot_hide_a_missing_holding(self):
        # A is worth 450; B is missing. Counting A twice must not prove that
        # the account's 900 valuation is complete, even with a valid ISIN.
        for isin in ("IE00B4L5Y983", None):
            with self.subTest(isin=isin):
                sections = summary(positions=[position(quantity="5", amount="450.00", isin=isin)])
                sections.append({"positions": [position(quantity="5", amount="450.00", isin=isin)]})
                with self.assertRaises(AccountsFormatError) as raised:
                    parse_trading_summary(sections, "acc")
                self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_repeated_partial_sections_with_mixed_isin_availability_are_refused(self):
        # A repeated under its broker symbol cannot stand in for missing B,
        # even if resolving the valid ISIN would give A a different ticker.
        for broken_isin in (None, "NOT-AN-ISIN"):
            for symbol in ("1rTCW8", "1rtcw8"):
                for reverse in (False, True):
                    with self.subTest(isin=broken_isin, symbol=symbol, reverse=reverse):
                        rows = [
                            position(quantity="5", amount="450.00"),
                            position(symbol=symbol, quantity="5", amount="450.00", isin=broken_isin),
                        ]
                        if reverse:
                            rows.reverse()
                        sections = summary(positions=[rows[0]])
                        sections.append({"positions": [rows[1]]})
                        with self.assertRaises(AccountsFormatError) as raised:
                            parse_trading_summary(sections, "acc")
                        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_overlapping_sections_reconcile_using_each_holding_once(self):
        for isin in ("IE00B4L5Y983", None):
            with self.subTest(isin=isin):
                a = position(quantity="5", amount="450.00", isin=isin)
                b = position(symbol="1rTB", isin="FR0000000001", amount="250.00")
                c = position(symbol="1rTC", isin="FR0000000002", amount="200.00")
                sections = summary(positions=[a, b])
                # Display-only metadata and decimal formatting do not change a holding.
                sections.append({"positions": [dict(a, amount=money("450.0"), headings=[]), c]})
                parsed = parse_trading_summary(sections, "acc")
                guard_symbol_collisions(parsed["positions"])
                self.assertEqual(parsed["positions"][0]["quantity"], Decimal("5"))
                self.assertEqual(
                    [line["symbol"] for line in parsed["positions"]], ["1rTCW8", "1rTB", "1rTC"]
                )

    def test_conflicting_duplicates_are_refused_even_if_the_sum_reconciles(self):
        for isin, overrides in (
            ("IE00B4L5Y983", {"quantity": money("6")}),
            ("IE00B4L5Y983", {"amount": money("500.00")}),
            ("IE00B4L5Y983", {"last": money("91.00")}),
            ("IE00B4L5Y983", {"symbol": "1rTOTHER"}),
            (None, {"quantity": money("6")}),
        ):
            with self.subTest(isin=isin, overrides=overrides):
                a = position(quantity="5", amount="450.00", isin=isin)
                changed = dict(a, **overrides)
                valuation = str(Decimal("450") + Decimal(changed["amount"]["value"]))
                sections = summary(valuation=valuation, total=str(Decimal(valuation) + 100), positions=[a])
                sections.append({"positions": [changed]})
                with self.assertRaises(AccountsFormatError) as raised:
                    parse_trading_summary(sections, "acc")
                self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_sections_that_still_fall_short_together_are_refused(self):
        sections = summary(positions=[position(amount="400.00")])
        sections.append(
            {"id": "positions-2", "positions": [position(symbol="1rTC", isin="FR0000000002", amount="100.00")], "count": 1}
        )
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(sections, "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_managed_pea_with_empty_positions_and_populated_funds_reconciles(self):
        # #398: a managed/profiled PEA returns an empty `positions` section and
        # its holding(s) in a separate `funds` list, without `gainLoss`.
        fund = position(
            symbol="0P0000TEST",
            label="Managed Synthetic Fund",
            isin="FR0010315770",
            quantity="9",
            amount="900.00",
            delay=0,
            alerts=[],
        )
        del fund["gainLoss"]
        sections = summary(cash="100.00", valuation="900.00", total="1000.00", positions=[])
        sections.append({"id": "funds", "funds": [fund]})

        parsed = parse_trading_summary(sections, "acc")

        self.assertEqual(parsed["cashEur"], Decimal("100.00"))
        self.assertEqual(parsed["totalEur"], Decimal("1000.00"))
        self.assertEqual(len(parsed["positions"]), 1)
        line = parsed["positions"][0]
        self.assertEqual(line["symbol"], "0P0000TEST")
        self.assertEqual(line["isin"], "FR0010315770")
        self.assertEqual(line["label"], "Managed Synthetic Fund")
        self.assertEqual(line["quantity"], Decimal("9"))
        self.assertEqual(line["currentValueEur"], Decimal("900.00"))
        self.assertIsNone(line["pnlEur"])

    def test_funds_mismatching_valuation_are_refused(self):
        fund = position(symbol="0P0000TEST", isin="FR0010315770", amount="400.00")
        del fund["gainLoss"]
        sections = summary(cash="100.00", valuation="900.00", total="1000.00", positions=[])
        sections.append({"id": "funds", "funds": [fund]})

        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(sections, "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)
        self.assertIn("1 of 1 line(s)", str(raised.exception))

    def test_positions_and_funds_are_combined_without_double_counting(self):
        a = position(symbol="1rTA", isin="IE00B4L5Y983", quantity="5", amount="450.00")
        b = position(symbol="1rTB", isin="FR0000000001", quantity="5", amount="250.00")
        c = position(symbol="0P0000TEST", isin="FR0000000002", quantity="2", amount="200.00")

        # Disjoint positions + funds sections reconcile together.
        disjoint = summary(valuation="650.00", total="750.00", positions=[a])
        disjoint.append({"id": "funds", "funds": [c]})
        parsed = parse_trading_summary(disjoint, "acc")
        self.assertEqual([line["symbol"] for line in parsed["positions"]], ["1rTA", "0P0000TEST"])

        # Overlapping positions + funds deduplicate the shared holding.
        overlapping = summary(valuation="900.00", total="1000.00", positions=[a, b])
        overlapping.append({"id": "funds", "funds": [dict(a, amount=money("450.0")), c]})
        parsed_overlap = parse_trading_summary(overlapping, "acc")
        self.assertEqual(
            [line["symbol"] for line in parsed_overlap["positions"]],
            ["1rTA", "1rTB", "0P0000TEST"],
        )

        # Identical holding repeated across positions and funds cannot fake a missing holding.
        repeated_partial = summary(valuation="900.00", total="1000.00", positions=[a])
        repeated_partial.append({"id": "funds", "funds": [dict(a)]})
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(repeated_partial, "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

        # Same complete holding repeated in both lists is counted once.
        repeated_full = summary(valuation="450.00", total="550.00", positions=[a])
        repeated_full.append({"id": "funds", "funds": [dict(a)]})
        parsed_full = parse_trading_summary(repeated_full, "acc")
        self.assertEqual(len(parsed_full["positions"]), 1)

    def test_a_missing_valuation_field_is_refused(self):
        broken = summary()
        del broken[0]["account"]["valuation"]
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(broken, "acc")
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_non_finite_amount_cannot_slip_through(self):
        with self.assertRaises(AccountsFormatError):
            parse_trading_summary(summary(positions=[position(amount=float("nan"))]), "acc")


def single_fund(balance="350.00", quantity="3.5", **fund_overrides):
    """A contract invested in one fund: the account reports a balance only, and
    the fund sits in its own section instead of a positions list (#154)."""
    fund = {
        "isin": "FR0010315770",
        "label": "Lyxor MSCI World",
        "quantity": quantity,
        "priceDate": "2026-09-18",
        "price": money("100.00"),
        "headings": [],
        "permalink": "/bourse/opcvm/cours/0P0000Z1B6/",
        "actions": [],
        "composition": [],
    }
    fund.update(fund_overrides)
    return [
        {
            "account": {
                "name": "CONTRAT DOE",
                "reference": "0123",
                "currency": "EUR",
                "typeCategory": "LIFE_INSURANCE",
                "activationDate": "2021-03-01",
                "profile": "FREE",
                "balance": money(balance),
                "gainLoss": money("50.00"),
            }
        },
        {"fund": fund},
    ]


class SingleFundContractTest(unittest.TestCase):
    def test_the_contract_is_fully_invested_in_its_fund(self):
        parsed = parse_trading_summary(single_fund(), "acc")

        self.assertEqual(parsed["cashEur"], Decimal("0"))
        self.assertEqual(parsed["totalEur"], Decimal("350.00"))
        self.assertEqual(len(parsed["positions"]), 1)
        line = parsed["positions"][0]
        self.assertEqual(line["isin"], "FR0010315770")
        self.assertEqual(line["symbol"], "FR0010315770")
        self.assertEqual(line["label"], "Lyxor MSCI World")
        self.assertEqual(line["quantity"], Decimal("3.5"))
        self.assertIsNone(line["buyingPriceEur"])
        self.assertEqual(line["currentPrice"], Decimal("100.00"))
        self.assertEqual(line["quoteCurrency"], "EUR")
        self.assertEqual(line["currentValueEur"], Decimal("350.00"))
        self.assertEqual(line["pnlEur"], Decimal("50.00"))

    def test_the_line_reconciles_with_total_minus_cash(self):
        # The same equation the backend re-runs before it writes anything.
        parsed = parse_trading_summary(single_fund(), "acc")
        lines = sum(line["currentValueEur"] for line in parsed["positions"])
        self.assertEqual(lines, parsed["totalEur"] - parsed["cashEur"])

    def test_the_fund_is_found_whichever_section_carries_it(self):
        parsed = parse_trading_summary(list(reversed(single_fund())), "acc")
        self.assertEqual(parsed["positions"][0]["isin"], "FR0010315770")

    def test_a_contract_without_its_fund_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(single_fund()[:1], "acc")
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_contract_with_two_funds_is_refused_rather_than_half_read(self):
        sections = single_fund()
        sections.append({"fund": dict(sections[1]["fund"], isin="LU0274208692")})
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(sections, "acc")
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_fund_node_that_is_not_an_object_is_refused(self):
        sections = single_fund()
        sections[1]["fund"] = None
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(sections, "acc")
        self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_payload_mixing_both_shapes_is_refused(self):
        # Neither reading is safe: the fund could be one line among the
        # positions, or the cash could be a pocket beside the fund.
        with_cash = single_fund()
        with_cash[0]["account"]["cash"] = money("10.00")
        with_positions = single_fund() + [{"positions": [position()]}]
        with_funds = single_fund() + [{"funds": [position()]}]
        for mixed in (with_cash, with_positions, with_funds):
            with self.assertRaises(AccountsFormatError) as raised:
                parse_trading_summary(mixed, "acc")
            self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_null_securities_field_beside_a_fund_is_refused(self):
        # A PEA with blanked figures and a stray fund would otherwise sync at its
        # zero balance.
        for field in ("cash", "valuation", "total"):
            sections = single_fund()
            sections[0]["account"][field] = None
            with self.assertRaises(AccountsFormatError) as raised:
                parse_trading_summary(sections, "acc")
            self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_an_empty_positions_section_beside_a_fund_is_tolerated(self):
        sections = single_fund() + [
            {"id": "positions", "positions": [], "count": 0},
            {"id": "funds", "funds": []},
        ]
        parsed = parse_trading_summary(sections, "acc")
        self.assertEqual(parsed["positions"][0]["currentValueEur"], Decimal("350.00"))

    def test_a_fund_without_a_valid_isin_is_refused(self):
        # A fund carries no BoursoBank symbol: its ISIN is its only identity.
        for broken in (None, "", "NOT-AN-ISIN"):
            with self.assertRaises(AccountsFormatError) as raised:
                parse_trading_summary(single_fund(isin=broken), "acc")
            self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_fund_without_a_label_or_quantity_is_refused(self):
        for broken in ({"label": None}, {"quantity": None}, {"quantity": "abc"}):
            with self.assertRaises(AccountsFormatError) as raised:
                parse_trading_summary(single_fund(**broken), "acc")
            self.assertEqual(raised.exception.code, FORMAT_CHANGED)

    def test_a_negative_quantity_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(single_fund(quantity="-1"), "acc")
        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_an_emptied_contract_syncs_with_no_line(self):
        parsed = parse_trading_summary(single_fund(balance="0", quantity="0"), "acc")
        self.assertEqual(parsed["totalEur"], Decimal("0"))
        self.assertEqual(parsed["positions"], [])

    def test_a_balance_without_units_does_not_reconcile(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(single_fund(quantity="0"), "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_units_without_a_balance_do_not_reconcile(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(single_fund(balance="0"), "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)

    def test_a_negative_balance_is_refused(self):
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(single_fund(balance="-350"), "acc")
        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_a_contract_in_a_foreign_currency_is_refused(self):
        for field in ("balance", "currency"):
            sections = single_fund()
            account = sections[0]["account"]
            account[field] = money("350.00", "USD") if field == "balance" else "USD"
            with self.assertRaises(AccountsFormatError) as raised:
                parse_trading_summary(sections, "acc")
            self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_a_gain_in_a_foreign_currency_is_refused(self):
        # The backend derives the cost basis as value - gain.
        sections = single_fund()
        sections[0]["account"]["gainLoss"] = money("50.00", "USD")
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(sections, "acc")
        self.assertEqual(raised.exception.code, INVALID_DATA)

    def test_a_gain_whose_currency_is_lowercase_or_absent_is_eur(self):
        for currency in ("eur", None):
            sections = single_fund()
            sections[0]["account"]["gainLoss"] = money("50.00", currency)
            parsed = parse_trading_summary(sections, "acc")
            self.assertEqual(parsed["positions"][0]["pnlEur"], Decimal("50.00"))

    def test_a_native_quote_keeps_its_currency(self):
        parsed = parse_trading_summary(single_fund(price=money("110.00", "USD")), "acc")
        self.assertEqual(parsed["positions"][0]["quoteCurrency"], "USD")
        self.assertEqual(parsed["positions"][0]["currentValueEur"], Decimal("350.00"))

    def test_a_fund_without_a_price_still_syncs_on_the_balance(self):
        parsed = parse_trading_summary(single_fund(price=None), "acc")
        self.assertIsNone(parsed["positions"][0]["currentPrice"])
        self.assertEqual(parsed["positions"][0]["currentValueEur"], Decimal("350.00"))


class SymbolCollisionTest(unittest.TestCase):
    def test_lines_carrying_their_own_isin_never_collide(self):
        guard_symbol_collisions([
            {"symbol": "1rTCW8", "isin": "IE00B4L5Y983"},
            {"symbol": "1rTCW8", "isin": "IE00BJ0KDQ92"},
        ])

    def test_one_isin_less_line_is_fine(self):
        guard_symbol_collisions([{"symbol": "1rTCW8", "isin": None}])

    def test_two_isin_less_positions_sharing_a_symbol_are_refused(self):
        # They would merge into one holding downstream, silently halving the
        # portfolio.
        with self.assertRaises(AccountsFormatError) as raised:
            guard_symbol_collisions([
                {"symbol": "1rTCW8", "isin": None}, {"symbol": "1rtcw8", "isin": None},
            ])
        self.assertEqual(raised.exception.code, INVALID_DATA)


class DescribePayloadTest(unittest.TestCase):
    """The diagnostic that says where a field moved to. It must never leak a value."""

    def test_reports_containers_and_key_names(self):
        described = describe_payload(
            [{"id": "x", "account": {"cash": {"value": 1}}, "positions": None}]
        )
        self.assertEqual(described, "list[1]({id,account:{cash},positions:null})")

    def test_never_prints_a_value(self):
        described = describe_payload(
            [{"account": {"name": "PEA DOE", "total": {"value": 143088.89}}}]
        )
        self.assertNotIn("143088", described)
        self.assertNotIn("PEA DOE", described)

    def test_bounds_long_collections(self):
        self.assertTrue(describe_payload([{"a": 1}] * 40).startswith("list[40]("))
        self.assertIn("…", describe_payload([{"a": 1}] * 40))

    def test_a_zero_line_account_says_where_the_positions_went(self):
        payload = [{"id": "acc", "account": summary()[0]["account"], "lines": []}]
        with self.assertRaises(AccountsFormatError) as raised:
            parse_trading_summary(payload, "acc")
        self.assertEqual(raised.exception.code, INCOMPLETE)
        self.assertIn("payload=", str(raised.exception))
        self.assertIn("lines:list[0]", str(raised.exception))


class ToleranceTest(unittest.TestCase):
    def test_absolute_tolerance_covers_rounding(self):
        self.assertTrue(money_close(Decimal("100.04"), Decimal("100.00")))
        self.assertFalse(money_close(Decimal("100.20"), Decimal("100.00")))

    def test_relative_tolerance_scales_with_the_amount(self):
        self.assertTrue(money_close(Decimal("100050"), Decimal("100000")))
        self.assertFalse(money_close(Decimal("100200"), Decimal("100000")))


PERSONAL_TOKEN = "c3ludGhldGljLXBlcnNvbmFs.v1"
BUSINESS_TOKEN = "c3ludGhldGljLWJ1c2luZXNz.v1"


def identity_card(token, name, kind=""):
    return (
        f'<a class="c-identity" href="/connexion/changer-identite/{token}">'
        f'<span class="c-identity__name">{name}</span>'
        f'<span class="c-identity__type">{kind}</span></a>'
    )


def identity_selector_html(*cards):
    """Synthetic: modelled on the #153 description, not captured from BoursoBank."""
    return (
        "<html><body><h1>Choisissez votre espace</h1><ul>"
        + "".join(f"<li>{card}</li>" for card in cards)
        + '</ul><a href="/se-deconnecter">Se déconnecter</a></body></html>'
    )


PERSONAL_AND_BUSINESS = identity_selector_html(
    identity_card(PERSONAL_TOKEN, "Camille Exemple"),
    identity_card(BUSINESS_TOKEN, "Camille Exemple", "Entrepreneur individuel"),
)


class IdentitySelectorTest(unittest.TestCase):
    def assert_refused(self, html, code):
        with self.assertRaises(AccountsFormatError) as raised:
            choose_personal_identity(html)
        self.assertEqual(raised.exception.code, code)
        self.assertNotIn(PERSONAL_TOKEN, str(raised.exception))
        self.assertNotIn(BUSINESS_TOKEN, str(raised.exception))

    def test_picks_the_only_identity_without_a_business_marker(self):
        self.assertEqual(
            choose_personal_identity(PERSONAL_AND_BUSINESS),
            f"/connexion/changer-identite/{PERSONAL_TOKEN}",
        )

    def test_recognises_business_identities_however_they_are_labelled(self):
        for kind in ("EI", "Espace Pro", "Professionnel", "SASU", "Auto-entrepreneur", "Société"):
            with self.subTest(kind=kind):
                html = identity_selector_html(
                    identity_card(BUSINESS_TOKEN, "Camille Exemple", kind),
                    identity_card(PERSONAL_TOKEN, "Camille Exemple"),
                )
                self.assertTrue(choose_personal_identity(html).endswith(PERSONAL_TOKEN))

    def test_recognises_inflected_business_markers(self):
        kinds = (
            "Professionnelle", "Professionnels", "Professionnelles", "Entreprises",
            "Entrepreneurs", "Entrepreneuse", "Société", "Sociétés", "Association",
            "Associations", "Artisane", "Artisans", "Commerçante", "Commerçants",
            "Indépendante", "Indépendants", "Libérale", "Libéraux", "Profession libérale",
            "Micro-entrepreneur", "E.I.", "EIRL",
        )
        for kind in kinds:
            with self.subTest(kind=kind):
                html = identity_selector_html(
                    identity_card(BUSINESS_TOKEN, "Camille Exemple", kind),
                    identity_card(PERSONAL_TOKEN, "Camille Exemple"),
                )
                self.assertTrue(choose_personal_identity(html).endswith(PERSONAL_TOKEN))

    def test_a_marker_inside_a_personal_name_does_not_mark_it_business(self):
        for name in ("Dominique Liberali", "Camille Partisan", "Sasha Prost", "Eli Societano"):
            with self.subTest(name=name):
                self.assert_refused(
                    identity_selector_html(
                        identity_card(PERSONAL_TOKEN, name),
                        identity_card(BUSINESS_TOKEN, "Atelier Bois Flotté"),
                    ),
                    "IDENTITY_SELECTION_UNSUPPORTED",
                )

    def test_an_absolute_link_and_a_repeated_link_count_as_one_identity(self):
        html = identity_selector_html(
            identity_card(PERSONAL_TOKEN, "Camille Exemple"),
            f'<a href="https://clients.boursobank.com/connexion/changer-identite/{PERSONAL_TOKEN}">'
            "Accéder</a>",
            identity_card(BUSINESS_TOKEN, "Camille Exemple", "EI"),
        )
        self.assertTrue(choose_personal_identity(html).endswith(PERSONAL_TOKEN))

    def test_a_business_only_selector_is_refused(self):
        self.assert_refused(
            identity_selector_html(identity_card(BUSINESS_TOKEN, "Exemple SARL")),
            "IDENTITY_SELECTION_UNSUPPORTED",
        )

    def test_two_unmarked_identities_are_ambiguous(self):
        self.assert_refused(
            identity_selector_html(
                identity_card(PERSONAL_TOKEN, "Camille Exemple"),
                identity_card(BUSINESS_TOKEN, "Atelier Exemple"),
            ),
            "IDENTITY_SELECTION_UNSUPPORTED",
        )

    def test_a_lone_unmarked_identity_is_not_assumed_personal(self):
        # Nothing on the page says what it is, so nothing says it is not a
        # business whose label merely lacks a known marker.
        self.assert_refused(
            identity_selector_html(identity_card(PERSONAL_TOKEN, "Camille Exemple")),
            "IDENTITY_SELECTION_UNSUPPORTED",
        )

    def test_a_switch_link_outside_an_anchor_fails_rather_than_shrinking_the_choice(self):
        html = PERSONAL_AND_BUSINESS.replace(
            "</ul>",
            '<li data-href="/connexion/changer-identite/c3ludGhldGljLXRoaXJk">Atelier</li></ul>',
        )
        self.assert_refused(html, FORMAT_CHANGED)

    def test_a_page_without_switch_links_is_a_format_change(self):
        self.assert_refused("<html><body>Choisissez votre espace</body></html>", FORMAT_CHANGED)

    def test_a_link_that_could_leave_the_switch_path_is_refused(self):
        html = identity_selector_html(
            identity_card("../../virement", "Camille Exemple"),
            identity_card(BUSINESS_TOKEN, "Camille Exemple", "EI"),
        )
        self.assert_refused(html, FORMAT_CHANGED)


if __name__ == "__main__":
    unittest.main()
