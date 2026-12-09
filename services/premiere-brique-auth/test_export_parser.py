"""The export becomes one balance per loan, checked against LPB's own instalment schedule.

Synthetic workbooks only, shaped like LPB's export: a note line, a header line, then rows.
"""

import io
import unittest
import zipfile
from datetime import date
from decimal import Decimal

from export_parser import (
    OPERATION_SHEET,
    parse_wallet_export,
    pending_subscriptions,
    RENTAL_SHEET,
    SCHEDULE_SHEET,
    PortfolioFormatError,
    parse_portfolio_export,
    parse_wallet_balance,
)
from xlsx import XlsxError, read_sheets
from xlsx_fixture import workbook

TODAY = date(2026, 6, 15)
NOTE = "Ces informations sont susceptibles d'évoluer."
OPERATION_HEADER = [
    "Date de collecte (JJ/MM/AAAA)", "Nom du projet", "Statut", "Montant investi (€)",
    "Taux annuel total (%)", "Date de signature (JJ/MM/AAAA)",
    "Date de remboursement minimale (JJ/MM/AAAA)", "Date de remboursement maximale (JJ/MM/AAAA)",
    "Remboursement total brut à ce jour (€)", "Dont capital (€)", "Dont intérêts (€)",
]
RENTAL_HEADER = [
    "Date de collecte (JJ/MM/AAAA)", "Nom du projet", "Statut", "Montant investi (€)",
    "Rendement cible annuel (%)", "Rendement réalisé à ce jour (%)", "Date de signature (JJ/MM/AAAA)",
    "Date de fin prévisionnelle (JJ/MM/AAAA)", "Revenu total brut à ce jour (€)", "Dont coupon (€)",
    "Dont capital remboursé (€)",
]
SCHEDULE_HEADER = [
    "Type de projet", "Projet", "Échéance", "Statut", "Montant à payer (€)",
    "Capital restant dû avant paiement (€)", "Part des intérêts / coupon (€)", "Part du capital (€)",
    "Part du bonus (€)", "Part de la pénalité (€)", "Intérêts échus (début de période) (€)",
    "Intérêts échus (fin de période) (€)", "Intérêts / coupons remboursés cumulés (€)",
    "Bonus versé cumulé (€)", "Capital remboursé cumulé (€)", "Prolongation ?",
    "Date d'échéance (JJ/MM/AAAA)", "Date de paiement (JJ/MM/AAAA)",
]


def loan(name, status, invested, capital, collected="01/02/2025", rate=10.5, end="01/02/2027"):
    total = capital + 12.5 if isinstance(capital, float) else ""
    return [collected, name, status, invested, rate, "15/02/2025", "01/08/2026", end, total, capital, 12.5]


def instalment(project, status, owed, due):
    return ["Opération", project, 1, status, 50.0, owed, 50.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            "Non", due, ""]


def export(loans, schedule, rentals=()):
    return workbook({
        OPERATION_SHEET: [[NOTE], OPERATION_HEADER, *loans],
        RENTAL_SHEET: [[NOTE], RENTAL_HEADER, *rentals],
        SCHEDULE_SHEET: [SCHEDULE_HEADER, *schedule],
    })


class PortfolioExportTest(unittest.TestCase):
    def test_a_running_loan_is_worth_its_capital_still_owed(self):
        data = export(
            [loan("Projet Alpha", "Finalisée", 1000.0, 250.0)],
            [instalment("Projet Alpha", "Payée", 1000.0, "01/03/2026"),
             instalment("Projet Alpha", "Programmée", 750.0, "01/07/2026"),
             instalment("Projet Alpha", "Programmée", 500.0, "01/10/2026")],
        )
        snapshot = parse_portfolio_export(data, TODAY)
        [only] = snapshot["loans"]
        self.assertEqual(only["valueEur"], Decimal("750.00"))
        self.assertEqual(only["investedEur"], Decimal("1000.00"))
        self.assertEqual(only["collectedOn"], date(2025, 2, 1))
        self.assertEqual(only["maturityOn"], date(2027, 2, 1))
        self.assertEqual(only["ratePercent"], Decimal("10.50"))
        self.assertEqual((only["kind"], only["repaid"], only["late"]), ("OPERATION", False, False))
        self.assertEqual(snapshot["loansTotalEur"], Decimal("750.00"))
        self.assertTrue(snapshot["scheduleMatches"])

    def test_a_repaid_loan_is_kept_at_zero(self):
        data = export([loan("Projet Beta", "Remboursée", 500.0, 500.0)], [])
        [only] = parse_portfolio_export(data, TODAY)["loans"]
        self.assertEqual((only["valueEur"], only["repaid"]), (Decimal("0.00"), True))

    def test_a_loan_disagreeing_with_its_schedule_is_flagged(self):
        data = export(
            [loan("Projet Alpha", "Finalisée", 1000.0, 250.0)],
            [instalment("Projet Alpha", "Programmée", 900.0, "01/07/2026")],
        )
        self.assertFalse(parse_portfolio_export(data, TODAY)["scheduleMatches"])

    def test_an_overdue_instalment_marks_the_loan_late_and_out_of_the_check(self):
        # LPB keeps "Finalisée" on a project that missed a payment; its schedule drifts.
        data = export(
            [loan("Projet Gamma", "Finalisée", 1000.0, 0.0)],
            [instalment("Projet Gamma", "Programmée", 2400.0, "01/06/2026")],
        )
        snapshot = parse_portfolio_export(data, TODAY)
        [only] = snapshot["loans"]
        self.assertTrue(only["late"])
        self.assertEqual(only["valueEur"], Decimal("1000.00"))
        self.assertTrue(snapshot["scheduleMatches"])

    def test_a_status_saying_late_marks_the_loan_late(self):
        data = export([loan("Projet Delta", "En retard", 800.0, 0.0)], [])
        [only] = parse_portfolio_export(data, TODAY)["loans"]
        self.assertTrue(only["late"])

    def test_the_due_date_decides_against_the_day_given(self):
        data = export(
            [loan("Projet Gamma", "Finalisée", 1000.0, 0.0)],
            [instalment("Projet Gamma", "Programmée", 1000.0, "01/07/2026")],
        )
        self.assertFalse(parse_portfolio_export(data, date(2026, 7, 1))["loans"][0]["late"])
        self.assertTrue(parse_portfolio_export(data, date(2026, 7, 2))["loans"][0]["late"])

    def test_two_subscriptions_to_one_project_on_one_day_are_one_loan(self):
        data = export(
            [loan("Projet Alpha", "Finalisée", 100.0, 0.0), loan("Projet Alpha", "Finalisée", 50.0, 0.0)],
            [instalment("Projet Alpha", "Programmée", 150.0, "01/07/2026")],
        )
        snapshot = parse_portfolio_export(data, TODAY)
        [only] = snapshot["loans"]
        self.assertEqual(only["valueEur"], Decimal("150.00"))
        self.assertTrue(snapshot["scheduleMatches"])

    def test_two_loans_on_one_project_on_different_days_keep_their_own_ids(self):
        data = export(
            [loan("Projet Alpha", "Finalisée", 100.0, 0.0, collected="01/02/2025"),
             loan("Projet Alpha", "Finalisée", 50.0, 0.0, collected="03/02/2025")],
            [instalment("Projet Alpha", "Programmée", 150.0, "01/07/2026")],
        )
        snapshot = parse_portfolio_export(data, TODAY)
        self.assertEqual(len({entry["loanId"] for entry in snapshot["loans"]}), 2)
        self.assertTrue(snapshot["scheduleMatches"])

    def test_a_loan_id_is_stable_across_exports(self):
        first = parse_portfolio_export(export([loan("Projet Alpha", "Finalisée", 100.0, 0.0)], []), TODAY)
        second = parse_portfolio_export(export([loan("Projet Alpha", "Finalisée", 100.0, 40.0)], []), TODAY)
        self.assertEqual(first["loans"][0]["loanId"], second["loans"][0]["loanId"])

    def test_rental_loans_are_read_from_their_own_sheet(self):
        rental = ["01/01/2025", "Résidence Epsilon", "En cours", 300.0, 6.0, 5.5, "05/01/2025",
                  "01/01/2030", 40.0, 30.0, 10.0]
        snapshot = parse_portfolio_export(export([], [], rentals=[rental]), TODAY)
        [only] = snapshot["loans"]
        self.assertEqual((only["kind"], only["valueEur"]), ("RENTAL", Decimal("290.00")))

    def test_a_running_loan_with_no_scheduled_instalment_does_not_block_the_read(self):
        # A loan whose capital is back but that LPB still shows as "Finalisée" has no instalment
        # left to compare with. (A project still collecting is not in this export at all.)
        data = export(
            [loan("Projet Alpha", "Finalisée", 1000.0, 250.0), loan("Projet Zeta", "Finalisée", 500.0, 0.0)],
            [instalment("Projet Alpha", "Programmée", 750.0, "01/07/2026")],
        )
        snapshot = parse_portfolio_export(data, TODAY)
        self.assertTrue(snapshot["scheduleMatches"])
        self.assertEqual(snapshot["loansTotalEur"], Decimal("1250.00"))

    def test_a_rental_sheet_without_its_note_line_still_counts(self):
        rental = ["01/01/2025", "Résidence Epsilon", "En cours", 300.0, 6.0, 5.5, "05/01/2025",
                  "01/01/2030", 40.0, 30.0, 10.0]
        data = workbook({
            OPERATION_SHEET: [],
            RENTAL_SHEET: [RENTAL_HEADER, rental],
            SCHEDULE_SHEET: [SCHEDULE_HEADER],
        })
        [only] = parse_portfolio_export(data, TODAY)["loans"]
        self.assertEqual((only["kind"], only["valueEur"]), ("RENTAL", Decimal("290.00")))

    def test_rows_under_an_unknown_header_are_a_format_change(self):
        data = workbook({
            OPERATION_SHEET: [[NOTE], ["Autre", "Entête"], ["x", "y"]],
            SCHEDULE_SHEET: [SCHEDULE_HEADER],
        })
        with self.assertRaises(PortfolioFormatError):
            parse_portfolio_export(data, TODAY)

    def test_columns_are_found_by_header_not_position(self):
        header = list(reversed(OPERATION_HEADER))
        row = list(reversed(loan("Projet Alpha", "Finalisée", 1000.0, 250.0)))
        data = workbook({
            OPERATION_SHEET: [[NOTE], header, row],
            SCHEDULE_SHEET: [SCHEDULE_HEADER],
        })
        self.assertEqual(parse_portfolio_export(data, TODAY)["loans"][0]["valueEur"], Decimal("750.00"))

    def test_french_formatted_amounts_are_read(self):
        row = loan("Projet Alpha", "Finalisée", "1 000,00 €", "250,50")
        [only] = parse_portfolio_export(export([row], []), TODAY)["loans"]
        self.assertEqual(only["valueEur"], Decimal("749.50"))

    def test_a_missing_column_or_sheet_is_a_format_change(self):
        broken = workbook({OPERATION_SHEET: [[NOTE], OPERATION_HEADER[:3]], SCHEDULE_SHEET: [SCHEDULE_HEADER]})
        for data in (broken, workbook({OPERATION_SHEET: [[NOTE], OPERATION_HEADER]})):
            with self.subTest(), self.assertRaises(PortfolioFormatError) as caught:
                parse_portfolio_export(data, TODAY)
            self.assertEqual(caught.exception.code, "UPSTREAM_FORMAT_CHANGED")

    def test_an_unreadable_amount_or_date_is_a_format_change(self):
        for row in (loan("Projet Alpha", "Finalisée", "beaucoup", 0.0),
                    loan("Projet Alpha", "Finalisée", 10.0, 0.0, collected="2025-02-01")):
            with self.subTest(row=row), self.assertRaises(PortfolioFormatError):
                parse_portfolio_export(export([row], []), TODAY)

    def test_an_amount_too_large_to_round_is_a_format_change(self):
        with self.assertRaises(PortfolioFormatError):
            parse_portfolio_export(export([loan("Projet Alpha", "Finalisée", "1E+30", 0.0)], []), TODAY)

    def test_a_negative_amount_is_invalid(self):
        with self.assertRaises(PortfolioFormatError) as caught:
            parse_portfolio_export(export([loan("Projet Alpha", "Finalisée", -5.0, 0.0)], []), TODAY)
        self.assertEqual(caught.exception.code, "INVALID_DATA")

    def test_bytes_that_are_not_a_workbook_are_a_format_change(self):
        with self.assertRaises(PortfolioFormatError):
            parse_portfolio_export(b"<html>not a file</html>", TODAY)


WALLET_HEADER = ["Nature de la transaction", "Moyen de paiement", "Détails", "Montant", "Statut", "Date d’exécution"]


def wallet_export(*rows):
    return workbook({"Feuil1": [WALLET_HEADER, *rows]})


def movement(label, amount, when="10/03/2026 09:15:00", status="Réussi", method="Transfert"):
    return [label, method, "", amount, status, when]


class WalletExportTest(unittest.TestCase):
    def test_each_nature_gets_its_kind(self):
        operations = parse_wallet_export(wallet_export(
            movement("Souscription au projet Projet Alpha 🎄", "-500,00 €"),
            movement("Annulation de la souscription au projet Projet Alpha 🎄", "500,00 €"),
            movement("Remboursement mensualité nº12 liée au projet Projet Beta ", "41,25 €"),
            movement("CSG/CRDS", "-1,72 €"),
            movement("Prélèvement IR", "-1,28 €"),
            movement("Crédit du compte", "1 000,00 €", method="Carte de crédit"),
            movement("Intérêts du solde rémunéré", "0,12 €"),
            movement("Rémunération code cadeau - Projet Gamma", "5,00 €"),
            movement("Virement mystère", "1,00 €"),
            movement("Remboursement anticipé lié au projet Projet Beta", "500,00 €"),
            movement("Remboursement de la souscription au projet Projet Delta", "250,00 €"),
            movement("Retrait vers votre compte bancaire", "-100,00 €"),
        ))
        self.assertEqual([op["kind"] for op in operations], [
            "SUBSCRIPTION", "SUBSCRIPTION_CANCELLED", "REPAYMENT", "CSG_CRDS", "INCOME_TAX",
            "TOP_UP", "WALLET_INTEREST", "GIFT_CODE", "OTHER", "REPAYMENT", "SUBSCRIPTION_CANCELLED",
            "WITHDRAWAL",
        ])
        # The project name keeps every word, "projet" in it included.
        self.assertEqual((operations[9]["project"], operations[9]["instalmentNumber"]), ("Projet Beta", None))
        self.assertEqual(operations[10]["project"], "Projet Delta")
        repayment = operations[2]
        self.assertEqual((repayment["project"], repayment["instalmentNumber"]), ("Projet Beta", 12))
        self.assertEqual(operations[0]["project"], "Projet Alpha 🎄")
        self.assertEqual(operations[3]["amountEur"], Decimal("-1.72"))
        self.assertEqual(operations[5]["method"], "Carte de crédit")

    def test_a_failed_operation_is_kept_and_marked(self):
        [only] = parse_wallet_export(wallet_export(movement("Crédit du compte", "50,00 €", status="Échec")))
        self.assertEqual((only["succeeded"], only["status"]), (False, "Échec"))

    def test_an_unknown_status_is_kept_as_lpb_wrote_it(self):
        [only] = parse_wallet_export(wallet_export(movement("Retrait", "-50,00 €", status="En cours")))
        self.assertEqual((only["succeeded"], only["status"]), (False, "En cours"))

    def test_the_execution_time_is_read(self):
        [only] = parse_wallet_export(wallet_export(movement("CSG/CRDS", "-1,00 €", when="01/02/2026 23:59:58")))
        # Paris wall-clock time, with its offset: winter time in February.
        self.assertEqual(only["executedAt"].isoformat(), "2026-02-01T23:59:58+01:00")

    def test_operation_ids_are_stable_and_tell_identical_lines_apart(self):
        rows = [movement("CSG/CRDS", "-1,00 €"), movement("CSG/CRDS", "-1,00 €"), movement("CSG/CRDS", "-2,00 €")]
        first = [op["operationId"] for op in parse_wallet_export(wallet_export(*rows))]
        second = [op["operationId"] for op in parse_wallet_export(wallet_export(*rows))]
        self.assertEqual(first, second)
        self.assertEqual(len(set(first)), 3)

    def test_an_unreadable_date_or_a_missing_column_is_a_format_change(self):
        for data in (
            wallet_export(movement("CSG/CRDS", "-1,00 €", when="hier")),
            workbook({"Feuil1": [WALLET_HEADER[:3], ["CSG/CRDS", "Transfert", ""]]}),
        ):
            with self.subTest(), self.assertRaises(PortfolioFormatError):
                parse_wallet_export(data)


class PendingSubscriptionsTest(unittest.TestCase):
    def test_money_in_a_project_still_collecting_is_reported(self):
        loans = parse_portfolio_export(export([loan("Projet Alpha", "Finalisée", 1000.0, 0.0)], []), TODAY)["loans"]
        operations = parse_wallet_export(wallet_export(
            movement("Souscription au projet Projet Alpha", "-1 000,00 €", when="01/02/2025 10:00:00"),
            movement("Souscription au projet Résidence Sapin 🎄", "-200,00 €", when="04/12/2026 18:00:00"),
            movement("Souscription au projet Résidence Sapin 🎄", "-50,00 €", when="05/12/2026 09:00:00"),
            movement("Souscription au projet Projet Annulé", "-300,00 €"),
            movement("Annulation de la souscription au projet Projet Annulé", "300,00 €"),
            movement("Souscription au projet Projet Raté", "-80,00 €", status="Échec"),
        ))
        [pending] = pending_subscriptions(loans, operations)
        self.assertEqual(pending["project"], "Résidence Sapin 🎄")
        self.assertEqual(pending["amountEur"], Decimal("250.00"))
        self.assertEqual(pending["subscribedAt"].isoformat(), "2026-12-04T18:00:00+01:00")
        self.assertEqual(len(pending["operationIds"]), 2)

    def test_a_loan_named_without_the_emoji_is_the_same_project(self):
        loans = parse_portfolio_export(export([loan("Le Sapin", "Finalisée", 100.0, 0.0)], []), TODAY)["loans"]
        operations = parse_wallet_export(wallet_export(movement("Souscription au projet Le Sapin 🎄", "-100,00 €")))
        self.assertEqual(pending_subscriptions(loans, operations), [])

    def test_an_emoji_drawn_with_a_variation_selector_is_dropped_whole(self):
        # "🏗️" is U+1F3D7 then U+FE0F: the selector must go with the emoji.
        loans = parse_portfolio_export(export([loan("Résidence Sapin", "Finalisée", 100.0, 0.0)], []), TODAY)["loans"]
        operations = parse_wallet_export(wallet_export(
            movement("Souscription au projet Résidence Sapin \U0001F3D7\uFE0F", "-100,00 €"),
        ))
        self.assertEqual(pending_subscriptions(loans, operations), [])

    def test_an_accent_written_as_a_combining_mark_matches_the_letter(self):
        loans = parse_portfolio_export(export([loan("Résidence", "Finalisée", 100.0, 0.0)], []), TODAY)["loans"]
        operations = parse_wallet_export(wallet_export(movement("Souscription au projet Re\u0301sidence", "-100,00 €")))
        self.assertEqual(pending_subscriptions(loans, operations), [])


class InstalmentsTest(unittest.TestCase):
    def test_every_instalment_comes_back_with_its_split(self):
        data = export(
            [loan("Projet Alpha", "Finalisée", 1000.0, 250.0)],
            [instalment("Projet Alpha", "Payée", 1000.0, "01/03/2026"),
             instalment("Projet Alpha", "Programmée", 750.0, "01/07/2026")],
        )
        paid, scheduled = parse_portfolio_export(data, TODAY)["instalments"]
        self.assertEqual((paid["project"], paid["kind"], paid["number"]), ("Projet Alpha", "OPERATION", 1))
        self.assertEqual((paid["paid"], scheduled["paid"]), (True, False))
        self.assertEqual(scheduled["dueOn"], date(2026, 7, 1))
        self.assertEqual(scheduled["capitalOwedBeforeEur"], Decimal("750.00"))
        self.assertEqual(paid["interestEur"], Decimal("50.00"))
        self.assertFalse(paid["extended"])

    def test_paid_variants_empty_amounts_and_decimal_ranks_are_read(self):
        late = instalment("Projet Alpha", "Payée en retard", 750.0, "01/03/2026")
        late[2], late[4] = "3.0", ""
        data = export([loan("Projet Alpha", "Finalisée", 1000.0, 250.0)], [late])
        [only] = parse_portfolio_export(data, TODAY)["instalments"]
        self.assertEqual((only["paid"], only["number"], only["amountEur"]), (True, 3, None))


class XlsxReaderTest(unittest.TestCase):
    def test_skipped_empty_cells_keep_the_columns_in_place(self):
        data = workbook({"S": [["a", "", "c"]]}, skip_empty=True)
        self.assertEqual(read_sheets(data)["S"], [["a", "", "c"]])

    def test_a_document_type_declaration_is_refused(self):
        buffer = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(workbook({"S": [["a"]]}))) as source, zipfile.ZipFile(buffer, "w") as out:
            for name in source.namelist():
                content = source.read(name)
                if name == "xl/sharedStrings.xml":
                    # Past a long comment, so a check of the first bytes only would miss it.
                    content = b"<!--" + b"x" * 4096 + b'--><!DOCTYPE x [<!ENTITY a "aaaa">]>' + content
                out.writestr(name, content)
        with self.assertRaises(XlsxError):
            read_sheets(buffer.getvalue())

    def test_a_utf16_document_type_declaration_is_refused(self):
        buffer = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(workbook({"S": [["a"]]}))) as source, zipfile.ZipFile(buffer, "w") as out:
            for name in source.namelist():
                content = source.read(name)
                if name == "xl/sharedStrings.xml":
                    text = '<?xml version="1.0" encoding="UTF-16"?><!DOCTYPE x [<!ENTITY a "aaaa">]>' + content.decode()
                    content = text.encode("utf-16")
                out.writestr(name, content)
        with self.assertRaises(XlsxError):
            read_sheets(buffer.getvalue())

    def test_a_member_whose_data_no_longer_matches_its_crc_is_refused(self):
        # Rewritten uncompressed, so the shared strings' bytes can be found and changed in place:
        # the archive still opens, reading that member fails its CRC check.
        stored = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(workbook({"S": [["needle"]]}))) as source, \
                zipfile.ZipFile(stored, "w", zipfile.ZIP_STORED) as out:
            for name in source.namelist():
                out.writestr(name, source.read(name))
        data = stored.getvalue()
        at = data.index(b"needle")
        corrupted = data[:at] + b"N" + data[at + 1:]
        with zipfile.ZipFile(io.BytesIO(corrupted)) as archive:
            self.assertIn("xl/sharedStrings.xml", archive.namelist())  # the archive itself still opens
        with self.assertRaises(XlsxError):
            read_sheets(corrupted)

    def test_a_cell_far_to_the_right_is_refused(self):
        buffer = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(workbook({"S": [["a"]]}))) as source, zipfile.ZipFile(buffer, "w") as out:
            for name in source.namelist():
                content = source.read(name)
                if name == "xl/worksheets/sheet1.xml":
                    content = content.replace(b'r="A1"', b'r="ZZZ1"')
                out.writestr(name, content)
        with self.assertRaises(XlsxError):
            read_sheets(buffer.getvalue())

    def test_an_oversized_file_is_refused(self):
        with self.assertRaises(XlsxError):
            read_sheets(b"0" * (11 * 1024 * 1024))


class WalletBalanceTest(unittest.TestCase):
    def test_the_dashboard_balance_is_read(self):
        for text, expected in (
            ("Solde\n1 234,56 €", Decimal("1234.56")),
            ("Solde\n1 234,56 €", Decimal("1234.56")),
            ("Voir mon porte-monnaie. Le solde actuel est : Solde 0,00 €", Decimal("0.00")),
            ("Solde 12 €", Decimal("12.00")),
        ):
            with self.subTest(text=text):
                self.assertEqual(parse_wallet_balance(text), expected)

    def test_no_amount_is_a_format_change(self):
        with self.assertRaises(PortfolioFormatError):
            parse_wallet_balance("Solde")


if __name__ == "__main__":
    unittest.main()
