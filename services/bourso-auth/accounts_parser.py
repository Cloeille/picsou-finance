"""Turns BoursoBank's dashboard HTML and trading JSON into the sidecar contract.

Three upstream shapes are parsed here:

* the account summary at `/dashboard/liste-comptes`, which is HTML grouped into
  `data-summary-bank` / `-savings` / `-trading` / `-loan` / `-insurance` /
  `-assurance` / `-child` / `-others` sections;
* the trading board's `accounts/summary/{id}` JSON, which carries the cash, the
  portfolio valuation, the account total and every open position;
* the identity selector at `/connexion/lister-identites`, which BoursoBank puts
  in front of the dashboard when one access holds a personal and a business
  identity.

Kept free of FastAPI and httpx, because these rules are the part that silently
breaks when BoursoBank reskins a page, and a silent break here would overwrite a
correct portfolio with a partial one. Nothing is ever coerced to zero and no row
is ever skipped to "recover": a card that looks like an account but does not
parse fails the whole sync, so the last known-good data survives.
"""

import hashlib
import re
import unicodedata
from datetime import date
from decimal import ROUND_HALF_UP, Decimal, InvalidOperation
from html import unescape as html_unescape
from typing import Any, Literal
from urllib.parse import urlsplit

FORMAT_CHANGED = "UPSTREAM_FORMAT_CHANGED"
INCOMPLETE = "PORTFOLIO_INCOMPLETE"
INVALID_DATA = "INVALID_DATA"

# BoursoBank reports the account total, its cash and every line. If they
# disagree the read is partial. Same tolerance as the Bourse Direct connector.
MONEY_ABSOLUTE_TOLERANCE = Decimal("0.05")
MONEY_RELATIVE_TOLERANCE = Decimal("0.001")
MONEY_PER_LINE_TOLERANCE = Decimal("0.01")

# A sanity ceiling, not a business rule: a dashboard with hundreds of accounts
# means the regex matched something other than account cards.
MAX_ACCOUNTS = 60

# The dashboard also lists accounts BoursoBank aggregates from other banks. They
# are labelled with their real bank and are deliberately out of scope: they
# would duplicate an Enable Banking connection with worse freshness.
OWN_BANK_LABELS = {"BOURSOBANK", "BOURSORAMA", "BOURSORAMA BANQUE"}

# `</ul>` for savings, `</div>` for the rest -- BoursoBank's own markup, mirrored
# from the reference implementation. Loans, insurance and children's accounts are
# parsed so they can be counted and skipped explicitly rather than silently missed.
SECTION_PATTERNS = {
    "banking": re.compile(r"data-summary-bank>(.*?)</div>", re.DOTALL),
    "savings": re.compile(r"data-summary-savings>(.*?)</ul>", re.DOTALL),
    "trading": re.compile(r"data-summary-trading>(.*?)</div>", re.DOTALL),
    "loans": re.compile(r"data-summary-loan>(.*?)</div>", re.DOTALL),
    "insurance": re.compile(r"data-summary-(?:insurance|assurance)>(.*?)</div>", re.DOTALL),
    # "Comptes de mes enfants": accounts the holder manages for a minor. They
    # belong to the child, not to the holder's net worth.
    "children": re.compile(r"data-summary-child>(.*?)</div>", re.DOTALL),
}
_DASHBOARD_LIST_TAG_RE = re.compile(
    r'''</ul\s*>|<ul(?:\s(?:[^<>"']|"[^"]*"|'[^']*')*)?>''', re.IGNORECASE
)
_OTHER_ACCOUNTS_ATTR_RE = re.compile(
    r'''"[^"]*"|'[^']*'|(?P<marker>\sdata-summary-others)[\s=>]''', re.IGNORECASE
)

# Most cards link to `/compte/<kind>/<id>/`; assurance-vie cards drop the
# trailing slash (`/compte/assurance-vie/<id>`), hence the optional one.
_ACCOUNT_RE = re.compile(
    r"/compte/(.*?)?/?(?P<id>[a-f0-9]{32})/?\"(.*?)"
    r"Solde\s:\s(?P<balance>[\d\s\u00a0\u2212-]+,?\d{0,2})\s€"
    r".+?c-info-box__account-label.+?>(?P<name>.+?)</span>"
    r".+?c-info-box__account-sub-label.+?>(?P<bank>.+?)</span>",
    re.DOTALL,
)

# Used only to count the account cards a section *should* have yielded, so a card
# that stopped matching the full pattern is a hard failure instead of a silent drop.
_ACCOUNT_LINK_RE = re.compile(
    r"href=\"(?P<href>[^\"]*?/compte/[^\"]*?(?P<id>[a-f0-9]{32})/?)\""
)
LIFE_INSURANCE_PATH = "/compte/assurance-vie/"
PER_PATH = "/compte/per/"

_TAG_RE = re.compile(r"<[^>]+>")


class AccountsFormatError(Exception):
    """A payload that cannot be trusted, carrying the stable code to surface."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


# ─── Value helpers ──────────────────────────────────────────────────────────


def _finite(value: Decimal) -> Decimal | None:
    return value if value.is_finite() else None


def decimal_value(value: Any) -> Decimal | None:
    """Parse money without going through float.

    Non-finite values are refused: `json.loads` accepts a bare `NaN`/`Infinity`
    and comparing against one raises `InvalidOperation`, which would escape the
    typed-error handling and surface as an opaque INTERNAL_ERROR.
    """
    if value is None or isinstance(value, bool):
        return None
    if isinstance(value, Decimal):
        return _finite(value)
    if isinstance(value, int):
        return Decimal(value)
    if isinstance(value, float):
        return _finite(Decimal(str(value)))
    if isinstance(value, str):
        return parse_amount(value)
    return None


def parse_amount(raw: str) -> Decimal | None:
    """Parse a French-formatted amount: '11 010,00', '-1 234,5', '−9 495,82'.

    U+2212 MINUS SIGN is what BoursoBank renders for negatives, not ASCII '-'.
    """
    cleaned = (
        raw.strip()
        .replace("\u00a0", "")
        .replace("\u202f", "")
        .replace(" ", "")
        .replace("\u2212", "-")
        .replace("€", "")
        .replace(",", ".")
    )
    if not cleaned or cleaned in {"-", "."}:
        return None
    try:
        return _finite(Decimal(cleaned))
    except InvalidOperation:
        return None


def text_value(value: Any, limit: int) -> str | None:
    if not isinstance(value, str):
        return None
    cleaned = " ".join(html_unescape(_TAG_RE.sub(" ", value)).split())
    if not cleaned:
        return None
    return cleaned[:limit]


def money_close(actual: Decimal, expected: Decimal) -> bool:
    difference = abs(actual - expected)
    if difference <= MONEY_ABSOLUTE_TOLERANCE:
        return True
    return difference <= abs(expected) * MONEY_RELATIVE_TOLERANCE


def lines_close(actual: Decimal, expected: Decimal, lines: int) -> bool:
    """Whether `lines` amounts, each rounded to the cent, add up to `expected`.

    Rounding each line can move the sum by at most a cent per line, and nothing
    else may: unlike `money_close`, the allowance never grows with the total, so
    a support missing from a large contract cannot hide inside a relative one.
    """
    return abs(actual - expected) <= max(MONEY_ABSOLUTE_TOLERANCE, MONEY_PER_LINE_TOLERANCE * lines)


def describe_payload(payload: Any, depth: int = 0) -> str:
    """The *shape* of an upstream response: containers and key names, no values.

    When BoursoBank moves a field, the reconciliation failure alone says only
    that something is missing, not where it went. This says where. It prints key
    names and collection sizes and never a value, so it is safe to log.
    """
    if isinstance(payload, list):
        if not payload:
            return "list[0]"
        inner = "; ".join(describe_payload(item, depth + 1) for item in payload[:3])
        suffix = ";…" if len(payload) > 3 else ""
        return f"list[{len(payload)}]({inner}{suffix})"
    if isinstance(payload, dict):
        if depth >= 2:
            return "{" + ",".join(list(payload)[:12]) + "}"
        parts = []
        for key, value in list(payload.items())[:24]:
            if isinstance(value, (list, dict)):
                parts.append(f"{key}:{describe_payload(value, depth + 1)}")
            elif value is None:
                parts.append(f"{key}:null")
            else:
                parts.append(key)
        return "{" + ",".join(parts) + "}"
    return "null" if payload is None else type(payload).__name__


def relative_difference(actual: Decimal, expected: Decimal) -> str:
    """How far apart two amounts are, as a ratio, for diagnostics.

    Reported instead of the amounts themselves: a ratio is enough to tell a
    tolerance rounding error from a field that means something other than what
    the connector assumed, and it puts no balance in the logs.
    """
    if expected == 0:
        return "n/a" if actual == 0 else "inf"
    return f"{abs(actual - expected) / abs(expected):.4f}"


def _deaccent(value: str) -> str:
    return "".join(
        char
        for char in unicodedata.normalize("NFD", value)
        if unicodedata.category(char) != "Mn"
    ).upper()


# ─── Dashboard ──────────────────────────────────────────────────────────────


# Every account kind this parser can produce, and therefore exactly what the
# sidecar contract accepts. Single-sourced here rather than restated in main.py:
# the regulated passbooks below were added while AccountPayload still allowed
# only the original five kinds, so BoursoBank returning an LDDS failed the whole
# sync. Adding a pattern without widening this alias is now a type error on
# account_type's return instead of a runtime rejection of the response.
AccountKind = Literal[
    "CHECKING",
    "SAVINGS",
    "LEP",
    "LIVRET_A",
    "LDDS",
    "LIVRET_JEUNE",
    "PEL",
    "CEL",
    "PEA",
    "COMPTE_TITRES",
    "ASSURANCE_VIE",
    "PER",
]

# The French regulated passbooks, matched on the label BoursoBank prints, in the
# order they are tested. Each pattern runs against the deaccented, uppercased label,
# so the word boundaries are what keep "Livret Leplus" from reading as an LEP and
# "Livret Avenir" from reading as a Livret A. Anything in the savings section that
# matches none of them stays the generic SAVINGS — a bank's house passbook
# (Livret Bourso+, Livret d'épargne) is not a regulated product.
_SAVINGS_PATTERNS: tuple[tuple[AccountKind, str], ...] = (
    ("LEP", r"\bLEP\b|EPARGNE POPULAIRE"),
    ("LIVRET_A", r"\bLIVRET A\b"),
    ("LDDS", r"\bLDDS?\b|DEVELOPPEMENT DURABLE"),
    ("LIVRET_JEUNE", r"\bLIVRET JEUNE\b"),
    ("PEL", r"\bPEL\b|PLAN\b.{0,3}EPARGNE LOGEMENT"),
    ("CEL", r"\bCEL\b|COMPTE\b.{0,3}EPARGNE LOGEMENT"),
)


def account_type(section: str, name: str, href: str = "") -> AccountKind:
    """Map a BoursoBank account onto a Picsou AccountType.

    PEA-PME folds into PEA: Picsou has no separate envelope for it, and the two
    share a tax regime and a reporting shape. An assurance-vie sits in the
    trading section too and is told apart by its link, its label being only
    "Contrat N° …". So is a PER: read as a securities account, it was sent to the
    trading board, which has no summary for it (#351).
    """
    label = _deaccent(name)
    if section == "trading" and LIFE_INSURANCE_PATH in href:
        return "ASSURANCE_VIE"
    if section == "trading" and PER_PATH in href:
        return "PER"
    if section == "trading":
        return "PEA" if re.search(r"\bPEA\b|\bPEA-?PME\b", label) else "COMPTE_TITRES"
    if section == "savings":
        for account_kind, pattern in _SAVINGS_PATTERNS:
            if re.search(pattern, label):
                return account_kind
        return "SAVINGS"
    return "CHECKING"


def is_own_account(bank_label: str) -> bool:
    return _deaccent(bank_label).strip() in OWN_BANK_LABELS


def _other_account_lists(html: str) -> list[str]:
    # A checking card can contain a list of attached bank cards. Read to the
    # closing tag of the marked list so the next account stays in scope.
    blocks = []
    depth = start = 0
    for tag in _DASHBOARD_LIST_TAG_RE.finditer(html):
        if tag[0].startswith("</"):
            if depth == 0:
                continue
            depth -= 1
            if depth == 0:
                blocks.append(html[start:tag.start()])
        elif depth:
            depth += 1
        elif any(attr["marker"] for attr in _OTHER_ACCOUNTS_ATTR_RE.finditer(tag[0])):
            start = tag.end()
            depth = 1
    return blocks


def parse_dashboard(html: str) -> tuple[list[dict[str, Any]], int]:
    """Parse the account summary page.

    Returns the in-scope accounts and how many aggregated third-party accounts
    were skipped -- the caller logs that count, because a connector that quietly
    drops accounts is indistinguishable from one that is broken.
    """
    sections = [(section, pattern.findall(html)) for section, pattern in SECTION_PATTERNS.items()]
    sections.append(("others", _other_account_lists(html)))
    if not any(blocks for _, blocks in sections):
        # With no account section, the page moved or we were served something else.
        raise AccountsFormatError(FORMAT_CHANGED, "Dashboard carried no account section")

    linked = {match.group("id"): match.group("href") for match in _ACCOUNT_LINK_RE.finditer(html)}
    accounts: list[dict[str, Any]] = []
    accounted_ids: set[str] = set()
    third_party = 0

    for section, blocks in sections:
        for block in blocks:
            for match in _ACCOUNT_RE.finditer(block):
                account_id = match.group("id")

                name = text_value(match.group("name"), 200)
                bank = text_value(match.group("bank"), 200)
                balance = parse_amount(match.group("balance"))
                if name is None or bank is None or balance is None:
                    raise AccountsFormatError(
                        FORMAT_CHANGED,
                        f"Account card {account_id[:8]}… is missing a required field",
                    )

                if account_id in accounted_ids:
                    continue
                accounted_ids.add(account_id)

                # Loans, insurance and children's accounts are out of scope but
                # still have to be *seen*, or the completeness check below would
                # read them as parse failures.
                if section == "children":
                    continue
                if section == "loans":
                    continue
                if section == "insurance":
                    continue
                if not is_own_account(bank):
                    third_party += 1
                    continue

                href = linked[account_id]
                account_section = section
                if section == "others":
                    if href.startswith("/compte/cav/"):
                        account_section = "banking"
                    elif href.startswith("/compte/epargne/"):
                        account_section = "savings"
                    else:
                        raise AccountsFormatError(
                            FORMAT_CHANGED,
                            "Unsupported BoursoBank account path in the other-accounts section",
                        )

                accounts.append(
                    {
                        "id": account_id,
                        "name": name,
                        "type": account_type(account_section, name, href),
                        "balanceEur": balance,
                        "section": account_section,
                        "href": href,
                    }
                )

    # Counted over the whole page rather than per section on purpose: the
    # section patterns stop at the first closing tag, so a card gaining a nested
    # list would truncate its section and silently drop everything after it.
    # Comparing against every account link on the page catches that too.
    linked_ids = set(linked)
    missing = linked_ids - accounted_ids
    if missing:
        raise AccountsFormatError(
            FORMAT_CHANGED,
            f"{len(missing)} account card(s) on the dashboard did not parse",
        )

    if not accounts:
        raise AccountsFormatError(INCOMPLETE, "Dashboard held no BoursoBank account")
    if len(accounts) > MAX_ACCOUNTS:
        raise AccountsFormatError(INCOMPLETE, "Dashboard held more accounts than supported")
    return accounts, third_party


_MOVEMENT_ROW_RE = re.compile(r"<li\b(?P<attrs>[^>]*)>(?P<body>.*?)</li>", re.DOTALL | re.IGNORECASE)
_MOVEMENT_CONTAINER_RE = re.compile(
    r"<ul\b(?=[^>]*\bclass\s*=\s*(['\"])[^'\"]*\blist__movement\b[^'\"]*\1)[^>]*>",
    re.IGNORECASE,
)
_ATTRIBUTE_RE = re.compile(r"\b(?P<name>data-id|data-custom-id|data-operations-next-pagination)\s*=\s*(['\"])(?P<value>.*?)\2", re.IGNORECASE)
_AMOUNT_RE = re.compile(r"<[^>]*class=\"[^\"]*list-operation-item__amount[^\"]*\"[^>]*>(?P<value>.*?)</", re.DOTALL | re.IGNORECASE)
_DESCRIPTION_RE = re.compile(
    r"<(?:span|div)[^>]*class=\"[^\"]*(?:list__movement--label-(?:initial|user)|list-operation-item__label-name)[^\"]*\"[^>]*>(?P<value>.*?)</(?:span|div)>",
    re.DOTALL | re.IGNORECASE,
)
_TAG_RE = re.compile(r"<[^>]+>")
_FRENCH_MONTHS = {
    "janvier": 1, "février": 2, "fevrier": 2, "mars": 3, "avril": 4,
    "mai": 5, "juin": 6, "juillet": 7, "août": 8, "aout": 8,
    "septembre": 9, "octobre": 10, "novembre": 11, "décembre": 12, "decembre": 12,
}


def _plain_text(value: str) -> str:
    return " ".join(html_unescape(_TAG_RE.sub(" ", value)).split())


def _movement_date(raw: str) -> date | None:
    text = _plain_text(raw).casefold()
    match = re.search(r"(?P<day>\d{1,2})\s+(?P<month>[a-zéû]+)\s+(?P<year>\d{4})", text)
    if not match:
        return None
    month = _FRENCH_MONTHS.get(match.group("month"))
    if not month:
        return None
    try:
        return date(int(match.group("year")), month, int(match.group("day")))
    except ValueError:
        return None


def _movement_kind(description: str) -> str:
    upper = _deaccent(description).upper()
    if re.match(r"^(?:VIR|VIREMENT)\b", upper):
        # A salary or an external payment is also a virement. The label alone
        # cannot establish an own-account movement excluded from Budget.
        return "OTHER"
    if "CARTE" in upper or upper.startswith(("CB ", "PAIEMENT ")):
        return "CARD"
    if upper.startswith(("PRLV", "PRELEVEMENT")):
        return "DIRECT_DEBIT"
    if upper.startswith(("CHQ", "CHEQUE")):
        return "CHECK"
    return "OTHER"


def parse_operations(html: str, from_date: date, to_date: date) -> tuple[list[dict[str, Any]], str | None]:
    """Parse a BoursoBank movements page, following woob's published selectors."""
    if from_date > to_date:
        raise ValueError("Invalid movements date range")
    if not _MOVEMENT_CONTAINER_RE.search(html):
        raise AccountsFormatError(FORMAT_CHANGED, "Movements page omitted the expected history container")
    transactions: list[dict[str, Any]] = []
    current_date: date | None = None
    next_token: str | None = None
    in_movements = True
    for match in _MOVEMENT_ROW_RE.finditer(html):
        attrs, body = match.group("attrs"), match.group("body")
        if "list__movement" in attrs and "range-summary" in attrs:
            in_movements = True
        if "date-line" in attrs:
            current_date = _movement_date(body)
            continue
        if not in_movements:
            continue
        attributes = {item.group("name").lower(): html_unescape(item.group("value"))
                      for item in _ATTRIBUTE_RE.finditer(attrs)}
        if "data-operations-next-pagination" in attributes:
            next_token = attributes["data-operations-next-pagination"] or None
            continue
        if "list__movement__line--deffered" in attrs or "list__movement__line--block__split" in body:
            continue
        external_id = attributes.get("data-id") or attributes.get("data-custom-id")
        if not external_id:
            if "list__movement__line" in attrs or "list-operation-item__amount" in body:
                raise ValueError("Movement row omitted its upstream identifier")
            continue
        amount_match = _AMOUNT_RE.search(body)
        description_match = _DESCRIPTION_RE.search(body)
        amount = parse_amount(_plain_text(amount_match.group("value"))) if amount_match else None
        description = _plain_text(description_match.group("value")) if description_match else ""
        if current_date is None or amount is None or not description:
            raise ValueError("Movement row omitted required fields")
        if not from_date <= current_date <= to_date:
            continue
        transactions.append({
            "externalId": external_id,
            "date": current_date.isoformat(),
            "amount": amount,
            "description": description,
            # The verified woob selectors expose raw labels, not a separate
            # counterparty field; keep it absent rather than infer one.
            "counterparty": None,
            "kind": _movement_kind(description),
        })
    return transactions, next_token


_IBAN_RE = re.compile(
    r"<div\b[^>]*>\s*<strong\b[^>]*>\s*IBAN\s*</strong>\s*"
    r"<div\b[^>]*class=\"[^\"]*\bdefinition\b[^\"]*\"[^>]*>\s*"
    r"<p\b[^>]*>(?P<iban>.*?)</p>",
    re.DOTALL | re.IGNORECASE,
)


def parse_iban_page(html: str) -> str | None:
    """Read the RIB field exposed by woob's verified IbanPage selector."""
    match = _IBAN_RE.search(html)
    if not match:
        return None
    iban = re.sub(r"\s+", "", _plain_text(match.group("iban"))).upper()
    return iban if re.fullmatch(r"[A-Z]{2}\d{2}[A-Z0-9]{11,30}", iban) else None


# ─── Identity selector ──────────────────────────────────────────────────────


IDENTITY_UNSUPPORTED = "IDENTITY_SELECTION_UNSUPPORTED"
IDENTITY_SWITCH_PATH = "/connexion/changer-identite/"

# The switch token is per-session and acts as a credential for that session's
# identity switch: it must never reach a log line or an error message.
_IDENTITY_LINK_RE = re.compile(
    r"<a\b[^>]*?href=\"(?:https://clients\.boursobank\.com)?"
    + re.escape(IDENTITY_SWITCH_PATH)
    + r"(?P<token>[^\"]*)\"[^>]*>(?P<body>.*?)</a>",
    re.DOTALL | re.IGNORECASE,
)
# Every switch link on the page, however it is written, so an identity rendered
# outside a plain `<a href>` cannot drop out of the choice unnoticed.
_ANY_IDENTITY_LINK_RE = re.compile(
    re.escape(IDENTITY_SWITCH_PATH) + r"(?P<token>[^\"'\s<>?#]+)", re.IGNORECASE
)
_IDENTITY_TOKEN_RE = re.compile(r"[A-Za-z0-9._~=-]+(?:/[A-Za-z0-9._~=-]+)*")

# Matched against the identity's deaccented, uppercased label. Only the business
# side is recognised: the one real selector reported (#153) showed a personal
# identity carrying no marker of its own beside a sole-trader one. A marker
# missing from this list fails safe: the business identity stays unmarked, so the
# choice below sees two unmarked identities and refuses. A marker matching a
# personal label does not: it can leave the business identity as the only
# unmarked one and pick it. Every marker is therefore a whole word, so a name
# such as "Liberali" or "Partisan" never reads as LIBERAL or ARTISAN.
_BUSINESS_IDENTITY_RE = re.compile(
    r"\b(?:PROS?|PROFESSIONNEL(?:LE)?S?|ENTREPRISES?|ENTREPRENEURS?|ENTREPRENEUSES?"
    r"|INDEPENDANTE?S?|EIR?L?|SOCIETES?|SAS|SASU|SARL|EURL|SCI|SIRE[NT]"
    r"|COMMERCANTE?S?|ARTISANE?S?|LIBERALE?S?|LIBERAUX|ASSOCIATIONS?)\b"
    r"|\bE\.I\."
)


def choose_personal_identity(html: str) -> str:
    """Return the switch path of the one personal identity on the selector page.

    The page shape is inferred from the #153 report, not from a captured page:
    each identity is assumed to be an `<a href="/connexion/changer-identite/…">`
    whose text is its label. The personal identity is the only one whose label
    carries no business marker, and the choice is refused rather than guessed
    when that is not exactly one identity, or when no identity reads as
    business at all: syncing a sole-trader's accounts as personal wealth is
    worse than a clear error.
    """
    labels: dict[str, list[str]] = {}
    for match in _IDENTITY_LINK_RE.finditer(html):
        token = html_unescape(match.group("token"))
        labels.setdefault(token, []).append(text_value(match.group("body"), 200) or "")

    linked = {html_unescape(match.group("token")) for match in _ANY_IDENTITY_LINK_RE.finditer(html)}
    if not labels or linked != set(labels):
        raise AccountsFormatError(FORMAT_CHANGED, "Identity selector links did not parse")
    if any(not _IDENTITY_TOKEN_RE.fullmatch(token) or ".." in token for token in labels):
        raise AccountsFormatError(FORMAT_CHANGED, "Identity selector carried a malformed link")

    business = {
        token
        for token, texts in labels.items()
        if _BUSINESS_IDENTITY_RE.search(_deaccent(" ".join(texts)))
    }
    personal = [token for token in labels if token not in business]
    if len(personal) != 1 or not business:
        raise AccountsFormatError(
            IDENTITY_UNSUPPORTED,
            f"Identity selector listed {len(labels)} identities, "
            f"{len(personal)} without a business marker",
        )
    return IDENTITY_SWITCH_PATH + personal[0]


# ─── Trading board ──────────────────────────────────────────────────────────


def _summary_money(raw: Any, field: str, *, required: bool = True) -> Decimal | None:
    """Read one `{value, decimals, currency}` node."""
    if raw is None and not required:
        return None
    if not isinstance(raw, dict):
        raise AccountsFormatError(FORMAT_CHANGED, f"Trading field {field} is not an object")
    parsed = decimal_value(raw.get("value"))
    if parsed is None and required:
        raise AccountsFormatError(FORMAT_CHANGED, f"Trading field {field} has no usable value")
    return parsed


def _summary_currency(raw: Any) -> str | None:
    if not isinstance(raw, dict):
        return None
    currency = text_value(raw.get("currency"), 3)
    return currency.upper() if currency else None


_ISIN_RE = re.compile(r"[A-Z]{2}[A-Z0-9]{9}\d")


def _position_isin(raw: Any, symbol: str) -> str | None:
    """The line's ISIN, which the trading board ships alongside its own symbol.

    A malformed one is treated as absent rather than fatal: the ISIN is only how
    a Yahoo ticker gets resolved, so refusing a whole portfolio over a label
    would contradict the rule that an unresolved instrument still syncs on the
    broker's own valuation.
    """
    isin = text_value(raw.get("isin"), 12)
    if isin is None:
        return None
    isin = isin.upper()
    return isin if _ISIN_RE.fullmatch(isin) else None


def _parse_position(raw: Any) -> dict[str, Any] | None:
    if not isinstance(raw, dict):
        raise AccountsFormatError(FORMAT_CHANGED, "Trading position is not an object")

    # An unlisted instrument (crowdfunding on a PEA-PME, #573) has no BoursoBank
    # symbol, only an ISIN. The ISIN then stands in, as for a single-fund contract.
    symbol = text_value(raw.get("symbol"), 100) or _position_isin(raw, "")
    label = text_value(raw.get("label"), 200)
    quantity = _summary_money(raw.get("quantity"), "quantity")
    if symbol is None or label is None:
        raise AccountsFormatError(FORMAT_CHANGED, "Trading position is missing symbol or label")

    # A line BoursoBank still lists after it was fully sold.
    if quantity == 0:
        return None

    value_node = raw.get("amount")
    value_eur = _summary_money(value_node, "amount")
    value_currency = _summary_currency(value_node)
    if value_currency is not None and value_currency != "EUR":
        # The connector's whole contract is that valuations are EUR. Guessing an
        # FX rate here would misreport the account; refusing keeps the last good one.
        raise AccountsFormatError(
            INVALID_DATA, f"Position {symbol} is valued in {value_currency}, not EUR"
        )

    gain_node = raw.get("gainLoss")
    gain_currency = _summary_currency(gain_node)
    if gain_currency is not None and gain_currency != "EUR":
        # Not dropped like a foreign cost basis: the backend derives the basis as
        # value − gain, first for the displayed P&L and as the fallback for the
        # invested amount, where a null gain falls the account back to its balance.
        raise AccountsFormatError(
            INVALID_DATA, f"Position {symbol} reports its gain in {gain_currency}, not EUR"
        )

    last_node = raw.get("last")
    buying_node = raw.get("buyingPrice")
    buying_currency = _summary_currency(buying_node)
    return {
        "isin": _position_isin(raw, symbol),
        "symbol": symbol,
        "label": label,
        "quantity": quantity,
        # Only when the broker says it is EUR: a native-currency cost basis
        # recorded as EUR reports a fictitious gain the size of the FX spread.
        "buyingPriceEur": (
            _summary_money(buying_node, "buyingPrice", required=False)
            if buying_currency in (None, "EUR")
            else None
        ),
        "currentPrice": _summary_money(last_node, "last", required=False),
        # The quote's own currency when it carries one, else the position's.
        "quoteCurrency": _summary_currency(last_node) or text_value(raw.get("currency"), 3),
        "currentValueEur": value_eur,
        "pnlEur": _summary_money(gain_node, "gainLoss", required=False),
    }


def _parse_single_fund(
    sections: list[dict[str, Any]], account: dict[str, Any], account_id: str
) -> dict[str, Any]:
    """Normalise a contract invested in one fund, with no cash pocket (#154).

    BoursoBank answers these with the contract's `balance` and a `fund` section
    instead of cash/valuation/total and a positions list. The balance is the only
    valuation it states, so it is both the account total and the fund's value.
    Quantity x price is deliberately not reconciled against it: the price is
    dated `priceDate`, and a lagging NAV would fail a correct contract.
    """
    # Neither reading of a mixed payload is safe: the fund could be one line among
    # the positions, or the cash a pocket beside the fund. The account fields are
    # absent from this shape, so even a null one means it changed. An empty
    # positions or funds section carries nothing to contradict the fund, and
    # BoursoBank already sends those beside populated ones.
    mixed = any(field in account for field in ("cash", "valuation", "total"))
    if mixed or any(
        section.get(key) is not None and section.get(key) != []
        for section in sections
        for key in ("positions", "funds")
    ):
        raise AccountsFormatError(
            FORMAT_CHANGED, "Trading summary mixes a fund contract and a securities account"
        )
    funds = [section["fund"] for section in sections if "fund" in section]
    if len(funds) != 1:
        raise AccountsFormatError(
            FORMAT_CHANGED, f"Fund contract carries {len(funds)} fund nodes instead of one"
        )
    fund = funds[0]
    if not isinstance(fund, dict):
        raise AccountsFormatError(FORMAT_CHANGED, "Fund contract's fund node is not an object")

    balance_node = account.get("balance")
    total = _summary_money(balance_node, "balance")
    if total < 0:
        raise AccountsFormatError(
            INVALID_DATA, f"Fund contract {account_id[:8]}… reports a negative balance"
        )
    for currency in (_summary_currency(balance_node), text_value(account.get("currency"), 3)):
        if currency is not None and currency.upper() != "EUR":
            raise AccountsFormatError(
                INVALID_DATA, f"Fund contract {account_id[:8]}… is denominated in {currency}"
            )
    # The backend derives the cost basis as value - gain, so a foreign gain
    # would corrupt it as surely as a foreign balance.
    gain_node = account.get("gainLoss")
    gain_currency = _summary_currency(gain_node)
    if gain_currency is not None and gain_currency != "EUR":
        raise AccountsFormatError(
            INVALID_DATA, f"Fund contract {account_id[:8]}… reports its gain in {gain_currency}"
        )

    # No BoursoBank symbol here: the ISIN is the fund's only identity, so unlike
    # a trading line it cannot fall back to anything when it is unusable.
    isin = _position_isin(fund, "")
    label = text_value(fund.get("label"), 200)
    quantity = decimal_value(fund.get("quantity"))
    if isin is None or label is None or quantity is None:
        raise AccountsFormatError(
            FORMAT_CHANGED, "Fund contract is missing its fund's ISIN, label or quantity"
        )
    if quantity < 0:
        raise AccountsFormatError(INVALID_DATA, "Fund contract reports a negative quantity")

    price_node = fund.get("price")
    positions = []
    if quantity != 0:
        positions.append(
            {
                "isin": isin,
                "symbol": isin,
                "label": label,
                "quantity": quantity,
                "buyingPriceEur": None,
                "currentPrice": _summary_money(price_node, "price", required=False),
                "quoteCurrency": _summary_currency(price_node) or "EUR",
                "currentValueEur": total,
                # The contract holds nothing else, so its gain is the fund's.
                "pnlEur": _summary_money(gain_node, "gainLoss", required=False),
            }
        )

    # An emptied contract reconciles at zero. Units and balance must otherwise
    # come together: the line is valued at the balance, so the backend's
    # reconciliation cannot catch either one missing.
    empty_balance = money_close(Decimal("0"), total)
    if not positions and not empty_balance:
        raise AccountsFormatError(
            INCOMPLETE, f"Fund contract {account_id[:8]}… has a balance but no units"
        )
    if positions and empty_balance:
        raise AccountsFormatError(
            INCOMPLETE, f"Fund contract {account_id[:8]}… holds units but no balance"
        )
    return {"cashEur": Decimal("0"), "totalEur": total, "positions": positions}


def parse_trading_summary(payload: Any, account_id: str) -> dict[str, Any]:
    """Normalise one trading account's summary and prove it is complete.

    Two reconciliations, both of which a partial read fails:
      total    ~= cash + portfolio valuation
      sum(line valuations) ~= portfolio valuation

    A contract invested in a single fund has neither figure and is read by
    `_parse_single_fund` instead.
    """
    items = payload if isinstance(payload, list) else [payload]
    sections = [item for item in items if isinstance(item, dict)]
    if not sections:
        raise AccountsFormatError(FORMAT_CHANGED, "Trading summary is empty")

    # The response is a list of view sections, and the account summary and the
    # position rows live in *different* ones -- reading both off the first
    # section finds a funded account with no lines. Each is therefore taken from
    # whichever section carries it, with no assumption about ordering.
    account = next(
        (section["account"] for section in sections if isinstance(section.get("account"), dict)),
        None,
    )
    if account is None:
        raise AccountsFormatError(FORMAT_CHANGED, "Trading summary has no account node")

    # PEA and CTO accounts also carry a (zero) `balance`, so the fund section is
    # what tells the two shapes apart, not the balance.
    if any("fund" in section for section in sections):
        return _parse_single_fund(sections, account, account_id)

    cash = _summary_money(account.get("cash"), "cash")
    valuation = _summary_money(account.get("valuation"), "valuation")
    total = _summary_money(account.get("total"), "total")

    currency = _summary_currency(account.get("total"))
    if currency is not None and currency != "EUR":
        raise AccountsFormatError(
            INVALID_DATA, f"Trading account {account_id[:8]}… is denominated in {currency}"
        )

    # The richest holdings list rather than the first: a section can carry an
    # empty one, and picking that would look exactly like a cash-only account.
    # Managed/profiled accounts return an empty `positions` list and put their
    # holdings under `funds` (#398).
    position_lists = [
        section[key]
        for section in sections
        for key in ("positions", "funds")
        if isinstance(section.get(key), list)
    ]
    raw_positions = max(position_lists, key=len) if position_lists else []

    positions = [parsed for parsed in (_parse_position(item) for item in raw_positions) if parsed]
    lines_total = sum((position["currentValueEur"] for position in positions), Decimal("0"))

    # A securities account can split its lines across several sections of the
    # summary. Reconcile their union only after removing repeated holdings:
    # counting a partial section twice could otherwise hide a missing holding.
    # Conflicting versions of one holding cannot safely establish completeness.
    if len(position_lists) > 1 and not money_close(lines_total, valuation):
        union_raw = [item for items in position_lists for item in items]
        unique: dict[tuple[str, str], dict[str, Any]] = {}
        symbol_has_isin: dict[str, bool] = {}
        for item in union_raw:
            parsed = _parse_position(item)
            if not parsed:
                continue
            # A missing ISIN must not give a repeated broker row a second
            # identity, even when ticker resolution would separate the rows.
            symbol = parsed["symbol"].upper()
            has_isin = parsed["isin"] is not None
            if symbol in symbol_has_isin and symbol_has_isin[symbol] != has_isin:
                raise AccountsFormatError(
                    INVALID_DATA, "Trading summary has mixed ISIN availability for one symbol"
                )
            symbol_has_isin[symbol] = has_isin
            # Match the downstream holding identity, with the same symbol
            # fallback as ISIN-less positions. Compare normalized financial
            # fields, not section-specific display metadata or number formats.
            key = ("isin", parsed["isin"]) if parsed["isin"] else ("symbol", symbol)
            if key in unique and unique[key] != parsed:
                raise AccountsFormatError(
                    INVALID_DATA, "Trading summary has conflicting duplicate positions"
                )
            unique[key] = parsed
        union = list(unique.values())
        union_total = sum((position["currentValueEur"] for position in union), Decimal("0"))
        if money_close(union_total, valuation):
            raw_positions, positions, lines_total = union_raw, union, union_total

    # Both checks are measured before either is raised: when one fails, the other
    # one's ratio is what says whether a field means something else entirely or
    # whether the read was simply truncated.
    shape = (
        f"account {account_id[:8]}…; {len(positions)} of {len(raw_positions)} line(s); "
        f"cash+valuation vs total={relative_difference(cash + valuation, total)}; "
        f"lines vs valuation={relative_difference(lines_total, valuation)}"
    )
    if not raw_positions:
        # An account worth something but reporting no line means the positions
        # moved rather than that the read was truncated -- say where they are now.
        shape += f"; payload={describe_payload(payload)}"
    if not money_close(cash + valuation, total):
        raise AccountsFormatError(
            INCOMPLETE, f"Trading account total does not reconcile ({shape})"
        )
    if not money_close(lines_total, valuation):
        raise AccountsFormatError(
            INCOMPLETE, f"Trading positions do not reconcile with the valuation ({shape})"
        )

    return {"cashEur": cash, "totalEur": total, "positions": positions}


def guard_symbol_collisions(positions: list[dict[str, Any]]) -> None:
    """Refuse two ISIN-less lines that would collapse onto the same ticker.

    A position without an ISIN keeps BoursoBank's own symbol as its ticker, and
    two of those sharing one symbol would merge into a single holding
    downstream -- silently halving the portfolio.
    """
    fallbacks: set[str] = set()
    for position in positions:
        if position.get("isin"):
            continue
        fallback = position["symbol"].upper()
        if fallback in fallbacks:
            raise AccountsFormatError(
                INVALID_DATA, f"Two positions without an ISIN share the symbol {fallback}"
            )
        fallbacks.add(fallback)


# ─── Assurance vie ─────────────────────────────────────────────────────────

_LI_VALUATION_RE = re.compile(
    r'c-databox__name">\s*Valorisation au\s*(?P<date>\d{2}/\d{2}/\d{4})\s*</div>\s*'
    r'<div class="c-databox__value[^"]*">\s*(?P<amount>[^<]+?)\s*</div>',
    re.DOTALL,
)
_LI_TABLE_RE = re.compile(r"<table\b[^>]*data-table-trading-operations[^>]*>(?P<body>.*?)</table>", re.DOTALL)
_LI_TBODY_RE = re.compile(r"<tbody\b[^>]*>(?P<rows>.*?)</tbody>", re.DOTALL)
_LI_ROW_RE = re.compile(r"<tr\b[^>]*>(?P<row>.*?)</tr>", re.DOTALL)
_LI_CELL_RE = re.compile(r"<td\b[^>]*>(?P<cell>.*?)</td>", re.DOTALL)
_LI_LABEL_RE = re.compile(r'class="c-link__label[^"]*">(?P<label>.*?)</span>', re.DOTALL)
_LI_MENTION_RE = re.compile(r'class="c-table__mention[^"]*">(?P<mention>.*?)</span>', re.DOTALL)
# A quote link is told apart from its symbol: a link whose symbol cannot be read
# (a query string, a new URL shape) must still count as a quote link, or a quoted
# fund without units would pass for the euro fund.
_LI_QUOTE_LINK_MARK = "/cours/"
_LI_HREF_RE = re.compile(r"""href=(?P<q>["'])(?P<url>.*?)(?P=q)""", re.DOTALL)
# Matched against the URL path alone: a "/cours/MSFT/" in a returnUrl or a fragment
# is another instrument's page, not this support's symbol.
_LI_SYMBOL_PATH_RE = re.compile(r"(?:/(?!cours/)[^/]*)*/cours/(?P<symbol>[^/]+)/?")
_LI_ISIN_RE = re.compile(r"^[A-Z]{2}[A-Z0-9]{9}\d$")
# The euro fund carries no unit and no ISIN; its label is what names it. "Euro"
# must be a whole word: "Fonds Europe Actions" is a unit-linked fund, not cash.
_LI_EURO_FUND_RE = re.compile(r"\bEUROS?\b", re.IGNORECASE)
# The backend refuses an unresolved ticker longer than this (BoursoSyncService.MAX_TICKER_LENGTH).
_LI_MAX_FALLBACK_SYMBOL = 30
# Room left for the label once "-" and the digest are appended.
_LI_DIGEST_LENGTH = 8
_LI_LABEL_PREFIX = _LI_MAX_FALLBACK_SYMBOL - _LI_DIGEST_LENGTH - 1


def _java_length(text: str) -> int:
    """Length in UTF-16 code units, as Java's String.length() counts it."""
    return len(text.encode("utf-16-le", "surrogatepass")) // 2


def _li_symbol(quote_symbol: str | None, isin: str | None, label: str) -> str:
    """Pick the ticker of an assurance-vie support, never longer than the backend accepts.

    Order: the Boursorama quote-link symbol, then the ISIN, then the label itself when it
    fits, and finally a shortened label followed by a digest of the full label.

    The ticker must be stable: the backend keys holdings by ticker, so one that changes
    between two syncs would drop the old holding and create a new one. That is why nothing
    depends on the position in the list (a support added or reordered would renumber the
    others); the digest depends on the label alone. It also keeps two labels that only
    share a prefix apart. Two identical labels still collide on purpose, and
    guard_symbol_collisions refuses them instead of merging two holdings into one.

    A quote-link symbol longer than the limit is dropped, as the backend would reject it.
    Lengths are counted in UTF-16 units, as the backend's `String.length()` does, so a
    label with characters outside the BMP (emoji) cannot slip past the limit. `label` must
    be the whole label, not the 200-character display cut: the digest has to tell apart
    two labels that only differ after that cut.
    """
    if quote_symbol and _java_length(quote_symbol) <= _LI_MAX_FALLBACK_SYMBOL:
        return quote_symbol
    if isin:
        return isin
    if _java_length(label) <= _LI_MAX_FALLBACK_SYMBOL:
        return label.rstrip()
    prefix = ""
    for char in label:
        if _java_length(prefix + char) > _LI_LABEL_PREFIX:
            break
        prefix += char
    digest = hashlib.sha256(label.encode("utf-8", "surrogatepass")).hexdigest()[:_LI_DIGEST_LENGTH]
    return f"{prefix.rstrip()}-{digest}"


def _li_quote_symbol(cell: str, subject: str = "Assurance-vie") -> str | None:
    """The Boursorama symbol of the cell's quote link, None when it has no quote link.

    Read from each link's path, after HTML-unescaping, never from its query or fragment.
    A quote link whose symbol cannot be read, or two links naming different symbols, is
    refused: guessing would move the ticker, and the backend keys holdings by ticker.
    """
    symbols = set()
    for href in _LI_HREF_RE.finditer(cell):
        path = urlsplit(html_unescape(href.group("url"))).path
        match = _LI_SYMBOL_PATH_RE.fullmatch(path)
        if match:
            symbols.add(match.group("symbol"))
    if len(symbols) > 1:
        raise AccountsFormatError(FORMAT_CHANGED, f"{subject} line has quote links naming different symbols")
    if not symbols and _LI_QUOTE_LINK_MARK in html_unescape(cell):
        raise AccountsFormatError(FORMAT_CHANGED, f"{subject} line has a quote link without a readable symbol")
    return symbols.pop() if symbols else None


def _li_amount(
    cell: str, field: str, *, required: bool = True, subject: str = "Assurance-vie"
) -> Decimal | None:
    """An amount cell: None when it is blank or a dash, an error when it says anything else.

    Only an absent value may be optional. Text that does not parse ("n/a", a new
    format) is refused even on an optional cell: read as None, an unreadable quantity
    would look like the euro fund's empty one.
    """
    text = text_value(cell, 100)
    if not text or text in ("-", "—"):
        if required:
            raise AccountsFormatError(FORMAT_CHANGED, f"{subject} line has no {field}")
        return None
    value = parse_amount(text.replace("€", "").replace("%", ""))
    if value is None:
        raise AccountsFormatError(FORMAT_CHANGED, f"{subject} line has an unreadable {field}")
    return value


def parse_life_insurance(html: str) -> dict[str, Any]:
    """Read an assurance-vie contract's positions page (`/compte/assurance-vie/<id>/positions`).

    Server-rendered: a "Valorisation au <date>" box with the contract total, and
    `table[data-table-trading-operations]` with one row per support -- Valeur
    (label, ISIN, link to its quote), Date de valeur, Quantité, Px. revient,
    Cours, Montant, +/- latentes, +/- %. A unit-linked line becomes a position;
    the euro fund, which has no ISIN, no quote link, no price and no units (or "0,0000"),
    becomes the cash leg, the slot Picsou keeps for it on a life-insurance account. Any
    other row shape, or a cell or quote link that does not parse, is refused rather than
    guessed, and the lines must add up to the valuation.
    """
    valuation = _LI_VALUATION_RE.search(html)
    table = _LI_TABLE_RE.search(html)
    if valuation is None or table is None:
        raise AccountsFormatError(FORMAT_CHANGED, "Assurance-vie page has no valuation or no supports table")
    total_text = text_value(valuation.group("amount"), 100)
    total = parse_amount(total_text.replace("€", "")) if total_text else None
    if total is None:
        raise AccountsFormatError(FORMAT_CHANGED, "Assurance-vie valuation is unreadable")
    body = _LI_TBODY_RE.search(table.group("body"))
    rows = [row.group("row") for row in _LI_ROW_RE.finditer(body.group("rows") if body else "")]

    positions: list[dict[str, Any]] = []
    cash = Decimal("0")
    for row in rows:
        cells = [cell.group("cell") for cell in _LI_CELL_RE.finditer(row)]
        if len(cells) < 7:
            raise AccountsFormatError(FORMAT_CHANGED, f"Assurance-vie line has {len(cells)} cells, expected 8")
        label_match = _LI_LABEL_RE.search(cells[0])
        label_source = label_match.group("label") if label_match else cells[0]
        # The ticker is derived from the whole label; only the displayed one is cut.
        full_label = text_value(label_source, len(label_source))
        mention = _LI_MENTION_RE.search(cells[0])
        isin = text_value(mention.group("mention"), 20) if mention else None
        if isin and not _LI_ISIN_RE.match(isin):
            isin = None
        symbol = _li_quote_symbol(cells[0])
        value = _li_amount(cells[5], "amount")
        quantity = _li_amount(cells[2], "quantity", required=False)
        price = _li_amount(cells[4], "price", required=False)
        if not full_label:
            raise AccountsFormatError(FORMAT_CHANGED, "Assurance-vie line has no label")
        label = full_label[:200]
        if not quantity:
            # The euro fund is shown either with no units or with "0,0000": it is
            # a balance, not units of a fund. It has no ISIN, no quote page and no
            # price; a label naming the euro is not enough on its own ("Euro Stoxx
            # 50" is a quoted fund), so a row with any of those is not cash.
            is_euro_fund = (
                isin is None and symbol is None and not price
                and _LI_EURO_FUND_RE.search(_deaccent(label))
            )
            if is_euro_fund:
                cash += value
                continue
            if quantity is None or value != 0:
                raise AccountsFormatError(FORMAT_CHANGED, "Assurance-vie line has no units and is not a euro fund")
        positions.append({
            "isin": isin,
            "symbol": _li_symbol(symbol, isin, full_label),
            "label": label,
            "quantity": quantity,
            "buyingPriceEur": _li_amount(cells[3], "buying price", required=False),
            "currentPrice": price,
            "quoteCurrency": "EUR",
            "currentValueEur": value,
            "pnlEur": _li_amount(cells[6], "gain", required=False),
        })

    lines_total = sum((position["currentValueEur"] for position in positions), cash)
    if not lines_close(lines_total, total, len(rows)):
        raise AccountsFormatError(
            INCOMPLETE,
            f"Assurance-vie lines do not reconcile with the valuation "
            f"({len(positions)} line(s); lines vs valuation={relative_difference(lines_total, total)})",
        )
    # The backend re-runs this check after the euro-fund rows have been summed into
    # one cash figure; it needs the row count to grant the same allowance.
    return {"cashEur": cash, "totalEur": total, "positions": positions, "valuationLineCount": len(rows)}


# ─── PER ───────────────────────────────────────────────────────────────────

# One box per page, read from the page's text so the markup around it may move. The
# text is whitespace-normalised first: non-breaking spaces in amounts become spaces.
_PER_SOLDE_RE = re.compile(r"\bSolde au \d{2}/\d{2}/\d{4} (?P<amount>[-−]?\d[\d ]*,\d{2}) ?€")
# A payment BoursoBank has not converted into units yet shows this instead of its units.
_PER_PENDING = "EN COURS"
_PER_CELLS = 7
_PER_HEADER_RE = re.compile(r"<th\b[^>]*>(?P<head>.*?)</th>", re.DOTALL)
# A compartment's columns, as their headers start once deaccented and uppercased.
_PER_HEADER = ("VALEUR", "QUANTIT", "PX", "COURS", "+/-", "+/-", "MONTANT")
_PER_TOTAL_RE = re.compile(r"\s*TOTAL\s*:?\s*")


def _per_pending(cell: str) -> bool:
    return _deaccent(text_value(cell, 30) or "").strip() == _PER_PENDING


def _per_compartment(table: str) -> bool:
    """Whether a `data-table-trading-operations` table has a compartment's 7 columns.

    Any other table carrying the attribute is not a compartment and is left out; a
    compartment that stops matching is caught by the Solde reconciliation instead.
    """
    heads = [_deaccent(text_value(head.group("head"), 40) or "").strip() for head in _PER_HEADER_RE.finditer(table)]
    return len(heads) == _PER_CELLS and all(head.startswith(want) for head, want in zip(heads, _PER_HEADER))


def _per_amount(cell: str, field: str, *, required: bool = False) -> Decimal | None:
    return _li_amount(cell, field, required=required, subject="PER")


# The backend's own merge rounds a weighted cost price to this scale (NUMERIC(20,8)).
_PER_PRICE_SCALE = Decimal("0.00000001")


def _per_merge(merged: dict[Any, dict[str, Any]], line: dict[str, Any]) -> None:
    """Add a support line to its holding: a fund held in several compartments is one position.

    Lines merge on their ISIN alone, as the backend's `preparePositions` does: a line
    without one cannot be proven to be the same instrument as another, so it stays a
    position of its own, and `guard_symbol_collisions` refuses it if its ticker collides.
    Units and amounts add up, the cost price is weighted by units, and the gain adds up
    when every line has one.
    """
    key = line["isin"] or object()
    held = merged.get(key)
    if held is None:
        merged[key] = line
        return
    quantity = held["quantity"] + line["quantity"]
    if held["buyingPriceEur"] is None or line["buyingPriceEur"] is None or not quantity:
        held["buyingPriceEur"] = None
    else:
        held["buyingPriceEur"] = (
            (held["buyingPriceEur"] * held["quantity"] + line["buyingPriceEur"] * line["quantity"]) / quantity
        ).quantize(_PER_PRICE_SCALE, rounding=ROUND_HALF_UP)
    if held["currentPrice"] is None:
        held["currentPrice"] = line["currentPrice"]
    if held["pnlEur"] is None or line["pnlEur"] is None:
        held["pnlEur"] = None
    else:
        held["pnlEur"] += line["pnlEur"]
    held["quantity"] = quantity
    held["currentValueEur"] += line["currentValueEur"]


def parse_per(html: str) -> dict[str, Any]:
    """Read a PER's positions page (`/compte/per/<id>/positions`).

    Server-rendered, close to an assurance vie's: a "Solde au <date>" box with the plan's
    total, then one `table[data-table-trading-operations]` per compartment (Épargne
    Volontaire Déductible, non Déductible, Retraite Obligatoire). A line has 7 cells --
    Valeur (label, ISIN, quote link), Quantité, Px. Revient, Cours, +/- Latentes, +/- %,
    Montant -- and each table ends with a two-cell "Total" row.

    Compartments are a tax detail Picsou does not model: a fund held in several of them
    becomes one position. A payment not yet converted into units ("En cours" for its
    units, cost price and percentage) and a euro fund become the cash leg. Every compartment must
    reconcile with its total and the totals with the Solde, within a cent per line; any
    other row shape or unreadable cell is refused rather than guessed.
    """
    plain = " ".join(html_unescape(_TAG_RE.sub(" ", html)).split())
    # The box may be rendered more than once (one per layout); every copy must agree.
    soldes = {parse_amount(amount) for amount in _PER_SOLDE_RE.findall(plain)}
    solde = soldes.pop() if len(soldes) == 1 else None
    if solde is None:
        raise AccountsFormatError(FORMAT_CHANGED, "PER page has no single readable Solde")
    tables = [table.group("body") for table in _LI_TABLE_RE.finditer(html) if _per_compartment(table.group("body"))]
    if not tables:
        raise AccountsFormatError(FORMAT_CHANGED, "PER page has no supports table")

    merged: dict[Any, dict[str, Any]] = {}
    cash = Decimal("0")
    line_count = 0
    pending_lines = 0
    lines_sum = Decimal("0")
    totals = Decimal("0")

    def shape() -> str:
        # What a refusal logs to explain itself (#624's intermittent Solde gap): the
        # page's shape, never an amount.
        return f"{len(tables)} compartment(s), {line_count} line(s), {pending_lines} pending"

    for number, table in enumerate(tables, start=1):
        compartment_total: Decimal | None = None
        compartment_lines = Decimal("0")
        lines = 0
        pending = 0
        for row in _LI_ROW_RE.finditer(table):
            cells = [cell.group("cell") for cell in _LI_CELL_RE.finditer(row.group("row"))]
            if not cells:
                continue  # the header row has <th> cells only
            if compartment_total is not None:
                raise AccountsFormatError(FORMAT_CHANGED, "PER table has a row after its total")
            if _PER_TOTAL_RE.fullmatch(_deaccent(text_value(cells[0], 30) or "")):
                # "Total" or "Total :" alone -- a fund named "Total ..." is not one -- with its
                # amount in the last cell, however many cells the row has.
                compartment_total = _per_amount(cells[-1], "total", required=True)
                continue
            if len(cells) != _PER_CELLS:
                raise AccountsFormatError(FORMAT_CHANGED, f"PER line has {len(cells)} cells, expected {_PER_CELLS}")
            value = _per_amount(cells[6], "amount", required=True)
            lines += 1
            compartment_lines += value
            if _per_pending(cells[1]):
                # Only the units, the cost price and the percentage await conversion;
                # the price and the gain are still read, so any other text is refused.
                for index, field in ((3, "price"), (4, "gain")):
                    _per_amount(cells[index], field)
                for index, field in ((2, "buying price"), (5, "gain percentage")):
                    if not _per_pending(cells[index]):
                        _per_amount(cells[index], field)
                pending += 1
                cash += value
                continue
            label_match = _LI_LABEL_RE.search(cells[0])
            label_source = label_match.group("label") if label_match else cells[0]
            full_label = text_value(label_source, len(label_source))
            if not full_label:
                raise AccountsFormatError(FORMAT_CHANGED, "PER line has no label")
            mention = _LI_MENTION_RE.search(cells[0])
            isin = text_value(mention.group("mention"), 20) if mention else None
            if isin and not _LI_ISIN_RE.match(isin):
                isin = None
            quantity = _per_amount(cells[1], "quantity")
            buying = _per_amount(cells[2], "buying price")
            price = _per_amount(cells[3], "price")
            gain = _per_amount(cells[4], "gain")
            _per_amount(cells[5], "gain percentage")
            symbol = _li_quote_symbol(cells[0], "PER")
            if quantity is None:
                # A euro fund, told apart as on an assurance vie: no units, ISIN, quote
                # link or price, and a label naming the euro as a whole word.
                if isin is None and symbol is None and not price and _LI_EURO_FUND_RE.search(_deaccent(full_label)):
                    cash += value
                    continue
                raise AccountsFormatError(FORMAT_CHANGED, "PER line has no units and is not a euro fund")
            if quantity < 0:
                # Refused as on a single-fund contract; it also keeps a fund merged across
                # compartments from netting to zero units while still holding value.
                raise AccountsFormatError(INVALID_DATA, "PER line reports a negative quantity")
            if not quantity:
                if value != 0:
                    raise AccountsFormatError(FORMAT_CHANGED, "PER line has a value but no units")
                continue  # a support sold out of this compartment
            _per_merge(merged, {
                "isin": isin,
                "symbol": _li_symbol(symbol, isin, full_label),
                "label": full_label[:200],
                "quantity": quantity,
                "buyingPriceEur": buying,
                "currentPrice": price,
                "quoteCurrency": "EUR",
                "currentValueEur": value,
                "pnlEur": gain,
            })
        if compartment_total is None:
            raise AccountsFormatError(FORMAT_CHANGED, "PER table has no total row")
        if not lines_close(compartment_lines, compartment_total, lines):
            raise AccountsFormatError(
                INCOMPLETE,
                f"PER compartment {number} of {len(tables)} does not reconcile with its total "
                f"({lines} line(s), {pending} pending; "
                f"lines vs total={relative_difference(compartment_lines, compartment_total)})",
            )
        totals += compartment_total
        line_count += lines
        pending_lines += pending
        lines_sum += compartment_lines

    if not lines_close(totals, solde, len(tables)):
        raise AccountsFormatError(
            INCOMPLETE,
            f"PER compartment totals do not reconcile with the Solde "
            f"({shape()}; totals vs Solde={relative_difference(totals, solde)})",
        )
    # Each check above has its own floor, so their gaps can add up past what the backend
    # allows: it checks every line against the Solde at once, and a refusal there fails
    # every account. The same check here only skips this PER.
    if not lines_close(lines_sum, solde, line_count):
        raise AccountsFormatError(
            INCOMPLETE,
            f"PER lines do not reconcile with the Solde "
            f"({shape()}; lines vs Solde={relative_difference(lines_sum, solde)})",
        )
    positions = list(merged.values())
    # Each holding must own its ticker: two left unmerged on one ticker (a line without an
    # ISIN, or two ISINs behind one quote symbol) would be refused by the backend, failing
    # every account; refused here, only this PER is skipped.
    if len({position["symbol"].upper() for position in positions}) != len(positions):
        raise AccountsFormatError(INVALID_DATA, "Two PER holdings share a ticker")
    # Like an assurance vie, the backend re-runs the reconciliation after the merge and
    # needs the number of lines that were each rounded to the cent.
    return {"cashEur": cash, "totalEur": solde, "positions": positions, "valuationLineCount": line_count}
