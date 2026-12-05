"""La Première Brique's portfolio export to the snapshot the backend writes.

Pure functions, no browser: `main` downloads the export, this file checks and converts it.
The export ("Télécharger au format .xls" on /fr/investissements) is an `.xlsx` with three
sheets, each a note line, a header line, then one row per loan or instalment:

- "Mes prêts - Opération": one row per loan in a property operation;
- "Mes prêts - Locatif": one row per loan in a rental product;
- "Mes revenus": every instalment, paid or scheduled.

Columns are found by their header, not their position. A loan's balance is the capital
still owed: the amount invested less the capital already repaid, 0 once LPB marks it
repaid. Verified against a live account (2026-12-03): for every project, that figure
equals the "Capital restant dû avant paiement" of its next scheduled instalment, except
for late projects (a scheduled instalment already past due), whose schedule LPB no longer
keeps in step.
"""

import hashlib
import re
import unicodedata
from datetime import date, datetime
from zoneinfo import ZoneInfo
from decimal import Decimal, InvalidOperation
from typing import Any

from xlsx import XlsxError, read_sheets

NAME_MAX_LENGTH = 200
STATUS_MAX_LENGTH = 60
CENT = Decimal("0.01")

OPERATION_SHEET = "Mes prêts - Opération"
RENTAL_SHEET = "Mes prêts - Locatif"
SCHEDULE_SHEET = "Mes revenus"

COLLECTED_ON = "Date de collecte (JJ/MM/AAAA)"
PROJECT = "Nom du projet"
STATUS = "Statut"
INVESTED = "Montant investi (€)"
OPERATION_RATE = "Taux annuel total (%)"
RENTAL_RATE = "Rendement cible annuel (%)"
OPERATION_CAPITAL = "Dont capital (€)"
RENTAL_CAPITAL = "Dont capital remboursé (€)"
OPERATION_END = "Date de remboursement maximale (JJ/MM/AAAA)"
RENTAL_END = "Date de fin prévisionnelle (JJ/MM/AAAA)"
SCHEDULE_PROJECT = "Projet"
SCHEDULE_STATUS = "Statut"
SCHEDULE_CAPITAL_OWED = "Capital restant dû avant paiement (€)"
SCHEDULE_DUE = "Date d'échéance (JJ/MM/AAAA)"
SCHEDULE_TYPE = "Type de projet"
SCHEDULE_NUMBER = "Échéance"
SCHEDULE_AMOUNT = "Montant à payer (€)"
SCHEDULE_INTEREST = "Part des intérêts / coupon (€)"
SCHEDULE_CAPITAL = "Part du capital (€)"
SCHEDULE_BONUS = "Part du bonus (€)"
SCHEDULE_PENALTY = "Part de la pénalité (€)"
SCHEDULE_EXTENSION = "Prolongation ?"
SCHEDULE_PAID_ON = "Date de paiement (JJ/MM/AAAA)"
PAID_STATUS = "payée"

WALLET_NATURE = "Nature de la transaction"
WALLET_METHOD = "Moyen de paiement"
WALLET_AMOUNT = "Montant"
WALLET_STATUS = "Statut"
WALLET_EXECUTED = "Date d’exécution"
WALLET_SUCCEEDED = "réussi"
PARIS = ZoneInfo("Europe/Paris")
LABEL_MAX_LENGTH = 200
# The wallet export's natures (2026-12-04), most specific first: the kind, then the project
# and instalment number when the label names them.
WALLET_KINDS = (
    ("SUBSCRIPTION_CANCELLED", re.compile(r"^annulation de la souscription au projet (?P<project>.+)$", re.I)),
    ("SUBSCRIPTION_CANCELLED", re.compile(r"^remboursement de la souscription au projet (?P<project>.+)$", re.I)),
    ("SUBSCRIPTION", re.compile(r"^souscription au projet (?P<project>.+)$", re.I)),
    ("REPAYMENT", re.compile(r"^remboursement mensualité n\D{0,3}(?P<number>\d+) liée au projet (?P<project>.+)$", re.I)),
    ("REPAYMENT", re.compile(r"^remboursement\b.*?\b(?:au|du) projet (?P<project>.+)$", re.I)),
    ("CSG_CRDS", re.compile(r"^csg\s*/\s*crds$", re.I)),
    ("INCOME_TAX", re.compile(r"^prélèvement ir$", re.I)),
    ("TOP_UP", re.compile(r"^crédit du compte$", re.I)),
    ("WALLET_INTEREST", re.compile(r"^intérêts du solde rémunéré$", re.I)),
    ("GIFT_CODE", re.compile(r"^rémunération code cadeau\b", re.I)),
    ("WITHDRAWAL", re.compile(r"^retrait\b", re.I)),
)

REPAID_STATUSES = ("remboursée", "remboursé", "terminée", "terminé")
SCHEDULED_STATUS = "programmée"
LATE_MARKER = "retard"


class PortfolioFormatError(Exception):
    """An export this parser cannot trust; `code` is the sidecar error detail."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _amount(value: str) -> Decimal:
    """A cell amount: a number (`1234.5`) or French text (`1 234,50 €`)."""
    text = re.sub(r"[\s  €]", "", value or "")
    if "," in text:
        text = text.replace(".", "").replace(",", ".")
    try:
        amount = Decimal(text)
        if not amount.is_finite():
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        return amount.quantize(CENT)  # raises too for a value with more than 28 digits
    except InvalidOperation as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc


def _optional_amount(value: str) -> Decimal | None:
    return _amount(value) if value.strip() else None


def _date(value: str) -> date | None:
    match = re.fullmatch(r"(\d{2})/(\d{2})/(\d{4})", value.strip())
    if not match:
        if value.strip():
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        return None
    day, month, year = (int(part) for part in match.groups())
    try:
        return date(year, month, day)
    except ValueError as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc


def _table(rows: list[list[str]], required: tuple[str, ...]) -> tuple[dict[str, int], list[list[str]]]:
    """The header line (the first one carrying every required column) and the rows below it.

    A sheet with nothing in it is an empty table; one with rows but no such header has
    changed format.
    """
    if not any(any(cell for cell in row) for row in rows):
        return {}, []
    for index, row in enumerate(rows[:5]):
        columns = {name: position for position, name in enumerate(row) if name}
        if all(name in columns for name in required):
            body = [r for r in rows[index + 1:] if any(cell for cell in r)]
            return columns, body
    raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")


def _cell(row: list[str], columns: dict[str, int], name: str) -> str:
    position = columns.get(name)
    return row[position] if position is not None and position < len(row) else ""


def _loan_id(kind: str, project: str, collected_on: date | None) -> str:
    # LPB's export carries no loan id: a loan is its product, project and collection date,
    # which is the member's own subscription date (filled on every row of a live export).
    key = f"{kind}|{project.casefold()}|{collected_on.isoformat() if collected_on else ''}"
    return hashlib.sha256(key.encode()).hexdigest()[:24]


def _loans(rows: list[list[str]], kind: str) -> list[dict[str, Any]]:
    rate, capital, end = (
        (OPERATION_RATE, OPERATION_CAPITAL, OPERATION_END)
        if kind == "OPERATION"
        else (RENTAL_RATE, RENTAL_CAPITAL, RENTAL_END)
    )
    columns, body = _table(rows, (PROJECT, STATUS, INVESTED, capital))
    merged: dict[str, dict[str, Any]] = {}
    for row in body:
        project = _cell(row, columns, PROJECT)
        status = _cell(row, columns, STATUS)
        if not project or not status:
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        invested = _amount(_cell(row, columns, INVESTED))
        repaid_capital = _optional_amount(_cell(row, columns, capital)) or Decimal("0.00")
        if invested < 0 or repaid_capital < 0:
            raise PortfolioFormatError("INVALID_DATA")
        collected_on = _date(_cell(row, columns, COLLECTED_ON))
        loan_id = _loan_id(kind, project, collected_on)
        loan = merged.setdefault(loan_id, {
            "loanId": loan_id,
            "kind": kind,
            "name": project[:NAME_MAX_LENGTH],
            "status": status[:STATUS_MAX_LENGTH],
            "collectedOn": collected_on,
            "maturityOn": _date(_cell(row, columns, end)),
            "ratePercent": _optional_amount(_cell(row, columns, rate)),
            "investedEur": Decimal("0.00"),
            "capitalRepaidEur": Decimal("0.00"),
        })
        # Two subscriptions to the same project on the same day are one loan.
        loan["investedEur"] += invested
        loan["capitalRepaidEur"] += repaid_capital
    for loan in merged.values():
        status = loan["status"].casefold()
        loan["repaid"] = status in REPAID_STATUSES
        loan["late"] = LATE_MARKER in status
        owed = loan["investedEur"] - loan["capitalRepaidEur"]
        loan["valueEur"] = Decimal("0.00") if loan["repaid"] else max(owed, Decimal("0.00"))
    return list(merged.values())


def _schedule(rows: list[list[str]], today: date) -> tuple[dict[str, Decimal], set[str]]:
    """Per project, the capital owed before its next scheduled instalment, and the overdue projects.

    A project with a scheduled instalment due before `today` is late, whatever its loan's
    status says (LPB keeps "Finalisée" on a project that misses a payment).
    """
    columns, body = _table(rows, (SCHEDULE_PROJECT, SCHEDULE_STATUS, SCHEDULE_CAPITAL_OWED, SCHEDULE_DUE))
    nxt: dict[str, tuple[date, Decimal]] = {}
    overdue: set[str] = set()
    for row in body:
        if _cell(row, columns, SCHEDULE_STATUS).casefold() != SCHEDULED_STATUS:
            continue
        project = _cell(row, columns, SCHEDULE_PROJECT).casefold()
        due = _date(_cell(row, columns, SCHEDULE_DUE))
        owed = _optional_amount(_cell(row, columns, SCHEDULE_CAPITAL_OWED))
        if not project or due is None or owed is None:
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        if due < today:
            overdue.add(project)
        if project not in nxt or due < nxt[project][0]:
            nxt[project] = (due, owed)
    return {project: owed for project, (_, owed) in nxt.items()}, overdue


def parse_portfolio_export(data: bytes, today: date) -> dict[str, Any]:
    """Every loan, and whether the loans agree with the instalment schedule.

    `scheduleMatches` is False when a running loan's capital owed differs from its
    project's next scheduled instalment: LPB's two sheets disagree, so the backend
    should not trust this read. A late loan's schedule no longer describes what is owed
    (verified on a live account), so late loans are left out of the comparison.
    """
    try:
        sheets = read_sheets(data)
    except XlsxError as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc
    if OPERATION_SHEET not in sheets or SCHEDULE_SHEET not in sheets:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    loans = _loans(sheets[OPERATION_SHEET], "OPERATION") + _loans(sheets.get(RENTAL_SHEET, []), "RENTAL")

    scheduled, overdue = _schedule(sheets[SCHEDULE_SHEET], today)
    owed_by_project: dict[str, Decimal] = {}
    for loan in loans:
        if loan["kind"] == "OPERATION" and not loan["repaid"] and loan["name"].casefold() in overdue:
            loan["late"] = True
        if loan["kind"] == "OPERATION" and not loan["repaid"] and not loan["late"]:
            key = loan["name"].casefold()
            owed_by_project[key] = owed_by_project.get(key, Decimal("0.00")) + loan["valueEur"]
    # Only a loan with capital still owed and a scheduled instalment to compare with is checked:
    # one whose capital is back but that LPB has not marked repaid has nothing left to compare.
    # (A project still collecting is not in this export at all: see `pending_subscriptions`.)
    matches = all(
        scheduled[project] == owed for project, owed in owed_by_project.items() if owed > 0 and project in scheduled
    )

    return {
        "currency": "EUR",
        "loans": loans,
        "instalments": _instalments(sheets[SCHEDULE_SHEET]),
        "loansTotalEur": sum((loan["valueEur"] for loan in loans), Decimal("0.00")),
        "scheduleMatches": matches,
    }


def _instalments(rows: list[list[str]]) -> list[dict[str, Any]]:
    """Every instalment of the schedule sheet, paid or scheduled, gross of tax.

    LPB's schedule is per project: an instalment names its project and rank, not a loan, so
    two subscriptions to one project share its schedule.
    """
    columns, body = _table(rows, (SCHEDULE_PROJECT, SCHEDULE_STATUS, SCHEDULE_DUE))
    instalments = []
    for row in body:
        project = _cell(row, columns, SCHEDULE_PROJECT)
        status = _cell(row, columns, SCHEDULE_STATUS)
        number = _instalment_number(_cell(row, columns, SCHEDULE_NUMBER))
        if not project or not status:
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        instalments.append({
            "project": project[:NAME_MAX_LENGTH],
            "kind": "RENTAL" if _cell(row, columns, SCHEDULE_TYPE).casefold().startswith("locatif") else "OPERATION",
            "number": number,
            "status": status[:STATUS_MAX_LENGTH],
            # "Payée", and any paid variant ("Payée en retard").
            "paid": status.casefold().startswith(PAID_STATUS),
            "dueOn": _date(_cell(row, columns, SCHEDULE_DUE)),
            "paidOn": _date(_cell(row, columns, SCHEDULE_PAID_ON)),
            "amountEur": _optional_amount(_cell(row, columns, SCHEDULE_AMOUNT)),
            "capitalOwedBeforeEur": _optional_amount(_cell(row, columns, SCHEDULE_CAPITAL_OWED)),
            "interestEur": _optional_amount(_cell(row, columns, SCHEDULE_INTEREST)),
            "capitalEur": _optional_amount(_cell(row, columns, SCHEDULE_CAPITAL)),
            "bonusEur": _optional_amount(_cell(row, columns, SCHEDULE_BONUS)),
            "penaltyEur": _optional_amount(_cell(row, columns, SCHEDULE_PENALTY)),
            "extended": _cell(row, columns, SCHEDULE_EXTENSION).casefold() == "oui",
        })
    return instalments


def _instalment_number(value: str) -> int | None:
    """The instalment's rank: an integer cell, which the reader may hand over as "3" or "3.0"."""
    if not value:
        return None
    try:
        number = Decimal(value)
    except InvalidOperation as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc
    if not number.is_finite() or number != number.to_integral_value() or number < 0:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    return int(number)


def _executed_at(value: str) -> datetime:
    """LPB's local time, made explicit: the export writes Paris wall-clock time without an offset."""
    try:
        return datetime.strptime(value.strip(), "%d/%m/%Y %H:%M:%S").replace(tzinfo=PARIS)
    except ValueError as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc


def _wallet_kind(label: str) -> tuple[str, str | None, int | None]:
    for kind, pattern in WALLET_KINDS:
        match = pattern.match(label.strip())
        if match:
            groups = match.groupdict()
            number = groups.get("number")
            return kind, (groups.get("project") or "").strip()[:NAME_MAX_LENGTH] or None, int(number) if number else None
    return "OTHER", None, None


def parse_wallet_export(data: bytes) -> list[dict[str, Any]]:
    """Every wallet operation since the account opened, signed, with its kind.

    LPB writes a repayment gross, then the CSG / CRDS and income-tax withholdings as two
    debits: the wallet only ever keeps the net. `executedAt` is LPB's local (Paris) time.
    `operationId` is stable from one export to the next: the export has no id, so it hashes
    the label, amount and time, numbered when several operations share all three.
    """
    try:
        sheets = read_sheets(data)
    except XlsxError as exc:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED") from exc
    if len(sheets) != 1:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    columns, body = _table(next(iter(sheets.values())), (WALLET_NATURE, WALLET_AMOUNT, WALLET_STATUS, WALLET_EXECUTED))
    seen: dict[str, int] = {}
    operations = []
    for row in body:
        label = _cell(row, columns, WALLET_NATURE)
        status = _cell(row, columns, WALLET_STATUS)
        if not label or not status:
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        amount = _amount(_cell(row, columns, WALLET_AMOUNT))
        executed_at = _executed_at(_cell(row, columns, WALLET_EXECUTED))
        key = f"{label}|{amount}|{executed_at.isoformat()}"
        seen[key] = seen.get(key, 0) + 1
        kind, project, number = _wallet_kind(label)
        operations.append({
            "operationId": hashlib.sha256(f"{key}|{seen[key]}".encode()).hexdigest()[:24],
            "kind": kind,
            "label": label[:LABEL_MAX_LENGTH],
            "project": project,
            "instalmentNumber": number,
            "method": _cell(row, columns, WALLET_METHOD)[:STATUS_MAX_LENGTH] or None,
            "amountEur": amount,
            # Only "Réussi" (and "Réussie") is a done operation; "Échec" and any other wording
            # LPB may add is not, and `status` keeps LPB's word for the backend to judge.
            "status": status[:STATUS_MAX_LENGTH],
            "succeeded": status.casefold().startswith(WALLET_SUCCEEDED),
            "executedAt": executed_at,
        })
    return operations


# Emoji variation selectors (U+FE0E, U+FE0F): combining marks (Mn) that only pick how the emoji
# before them is drawn, so they stay behind once the emoji itself is dropped.
EMOJI_SELECTORS = {"\ufe0e", "\ufe0f"}


def project_key(name: str) -> str:
    """A project name to match the two exports: the wallet's labels carry emoji the loans' names do not.

    Symbols, controls and emoji variation selectors go; accents stay (composed first, so an
    accent written as a combining mark matches the precomposed letter).
    """
    composed = unicodedata.normalize("NFC", name)
    kept = "".join(
        c for c in composed if unicodedata.category(c)[0] not in ("S", "C") and c not in EMOJI_SELECTORS
    )
    return " ".join(kept.casefold().split())


def pending_subscriptions(loans: list[dict[str, Any]], operations: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Money subscribed to projects the portfolio export does not list yet.

    LPB adds a loan to its portfolio export only once the project's collection closes; until
    then the subscription is a wallet debit with nothing to show for it. Per project with no
    loan, the successful subscriptions less their cancellations; a project fully cancelled
    drops out.
    """
    with_loan = {project_key(loan["name"]) for loan in loans}
    pending: dict[str, dict[str, Any]] = {}
    for op in operations:
        if not op["succeeded"] or op["kind"] not in ("SUBSCRIPTION", "SUBSCRIPTION_CANCELLED") or not op["project"]:
            continue
        key = project_key(op["project"])
        if not key or key in with_loan:
            continue
        entry = pending.setdefault(key, {
            "project": op["project"], "amountEur": Decimal("0.00"), "subscribedAt": op["executedAt"], "operationIds": [],
        })
        entry["amountEur"] -= op["amountEur"]  # a subscription is a debit, a cancellation a credit
        entry["subscribedAt"] = min(entry["subscribedAt"], op["executedAt"])
        entry["operationIds"].append(op["operationId"])
    return [entry for entry in pending.values() if entry["amountEur"] > 0]


def parse_wallet_balance(text: str) -> Decimal:
    """The wallet balance shown on the dashboard, e.g. 'Solde\\n1 234,56 €'."""
    match = re.search(r"(-?[\d\s  .]*\d(?:,\d{1,2})?)\s*€", text or "")
    if not match:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    balance = _amount(match.group(1))
    if balance < 0:
        raise PortfolioFormatError("INVALID_DATA")
    return balance
