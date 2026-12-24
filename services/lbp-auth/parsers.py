"""La Banque Postale XHTML parsing.

The web space is server-rendered (`canalXHTML/*.ea`): there is no account JSON.
These parsers read the four pages the connector needs -- the login form, the
two synthesis pages and a statement page -- and fail with a typed
`FormatError` when the markup moved.
"""

import hashlib
import html as html_module
import re
import unicodedata
from datetime import datetime
from decimal import Decimal, InvalidOperation


class FormatError(Exception):
    """A page does not match the observed markup."""

    code = "UPSTREAM_FORMAT_CHANGED"


# The `span.pseudo-h3` product label, as `_label_key` spells it.
_PRODUCTS = {
    "livret a": "LIVRET_A",
    "livret epargne populaire": "LEP",
    "lep": "LEP",
    "ldds": "LDDS",
    "livret developpement durable": "LDDS",
    "livret developpement durable solidaire": "LDDS",
    "compte sur livret": "CSL",
    "livret jeune": "LIVRET_JEUNE",
    "pel": "PEL",
    "plan epargne logement": "PEL",
    "cel": "CEL",
    "compte epargne logement": "CEL",
    "compte bancaire": "CURRENT_ACCOUNT",
}

_TAG = re.compile(r"<[^>]+>")
_SPACES = re.compile(r"\s+")


def text(fragment: str) -> str:
    """Visible text of an HTML fragment, entities decoded, whitespace collapsed."""
    return _SPACES.sub(" ", html_module.unescape(_TAG.sub(" ", fragment))).strip()


def _label_key(label: str) -> str:
    """A product label without case, accents, punctuation or linking words.

    The bank does not spell a product the same way everywhere ("Plan Épargne Logement",
    "Plan d'Épargne Logement"). Only the spelling is loosened: the words must still be a known product's,
    so letters of any alphabet and a "+" stay in the key instead of being dropped.
    """
    plain = "".join(c for c in unicodedata.normalize("NFKD", label) if not unicodedata.combining(c))
    words = re.findall(r"(?:[^\W_]|\+)+", plain.casefold())
    return " ".join(word for word in words if word not in ("d", "de", "et"))


# The euro is the only currency this sidecar accepts. `_money` allow-lists it:
# the cell must carry an explicit `€` or whole-word `EUR` marker, and after
# those markers are stripped nothing letter-like or currency-like may remain.
# Anything else — a missing marker, an unknown token such as `KRW`/`ILS`/`XPF`
# next to a euro sign, or a foreign symbol — fails closed and never defaults
# to EUR.
_EUR_WORD = re.compile(r"\bEUR\b", re.IGNORECASE)


def _money(fragment: str, code: str = "UPSTREAM_FORMAT_CHANGED") -> tuple[Decimal, str]:
    """`(value, ISO currency)` of a French-formatted amount cell.

    The bank renders amounts like `+ 1 234,56 €` — narrow no-break spaces as
    thousand separators, comma decimals, the currency as a symbol or ISO code.
    Only EUR parses: a missing, unknown or foreign currency marker raises
    `FormatError` so it can never be silently stamped EUR.
    """
    raw = text(fragment)
    norm = (
        raw.replace("\u2212", "-")
        .replace("\u00a0", " ")
        .replace("\u202f", " ")
    )
    # A bare number never defaults to EUR: the cell must name the euro.
    if "€" not in norm and not _EUR_WORD.search(norm):
        raise FormatError(code)
    work = norm.replace("€", " ")
    work = _EUR_WORD.sub(" ", work)
    # Fail closed on anything left over that looks like a currency: any
    # remaining letter (an ISO code `_EUR_WORD` did not cover, e.g. `KRW`,
    # `ILS`, `XPF` next to a euro sign) or any remaining currency symbol
    # (Unicode `Sc`, e.g. `$`, `£`, `¥`) means the cell is not EUR-only.
    for char in work:
        if char.isalpha() or unicodedata.category(char) == "Sc":
            raise FormatError(code)
    work = work.replace(",", ".")
    work = re.sub(r"[^0-9.\-+]", "", work).replace("+", "")
    try:
        return Decimal(work), "EUR"
    except (InvalidOperation, ValueError) as exc:
        raise FormatError(code) from exc


def _decimal(fragment: str, code: str = "UPSTREAM_FORMAT_CHANGED") -> Decimal:
    """A machine-formatted decimal with no currency marker (the sr-only brut cell)."""
    raw = text(fragment)
    raw = (
        raw.replace("\u2212", "-")
        .replace("\u00a0", " ")
        .replace("\u202f", " ")
        .replace(",", ".")
    )
    raw = re.sub(r"[^0-9.\-+]", "", raw).replace("+", "")
    try:
        return Decimal(raw)
    except (InvalidOperation, ValueError) as exc:
        raise FormatError(code) from exc


# ─── login form ──────────────────────────────────────────────────────────────


def parse_login_form(source: str) -> dict:
    """`{action, hidden, keys}` for the bank's login form.

    The keypad is ten text buttons in a per-load shuffled order. The bank's own
    script writes the *DOM position* of the clicked button into `password`, so
    the UI only ever sends positions back.
    """
    action = re.search(r'<form[^>]*action="([^"]+)"', source, re.I)
    if not action:
        raise FormatError()

    hidden: dict[str, str] = {}
    for tag in re.finditer(r"<input[^>]*type=\"hidden\"[^>]*>", source, re.I):
        name = re.search(r'name="([^"]*)"', tag.group(0), re.I)
        value = re.search(r'value="([^"]*)"', tag.group(0), re.I)
        if name:
            hidden[html_module.unescape(name.group(1))] = html_module.unescape(
                value.group(1) if value else ""
            )

    keypad = re.search(r'data-tb-cvd-id="password"(.*?)(?:</div>\s*</div>|$)', source, re.S | re.I)
    if not keypad:
        raise FormatError()
    keys = [
        html_module.unescape(label.strip())
        for label in re.findall(r"<button[^>]*type=\"button\"[^>]*>([^<]+)</button>", keypad.group(1), re.I)
    ][:10]
    if len(keys) != 10 or sorted(keys) != sorted("0123456789"):
        raise FormatError()

    return {"action": html_module.unescape(action.group(1)), "hidden": hidden, "keys": keys}


# ─── mobile-approval challenge ───────────────────────────────────────────────


def parse_polling(source: str) -> tuple[str | None, str | None]:
    """`(pph, URL_AF_POLLING)` of the "trusted device" page, or `(None, None)`."""
    pph = re.search(r'var\s+PPH\s*=\s*"([^"]+)"', source)
    polling = re.search(r'var\s+URL_AF_POLLING\s*=\s*"([^"]+)"', source)
    if not polling:
        return None, None
    return (pph.group(1) if pph else None), polling.group(1)


# ─── account cards ───────────────────────────────────────────────────────────


# The only observed account-list marker on a synthesis page: every card renders
# as `<div class="account-resume2020 ...">`. A page with zero such markers
# carries no account list at all (maintenance, error or partial page).
_SYNTHESIS_CONTAINER = re.compile(r"account-resume2020", re.I)

# No explicit "no accounts" empty state was observed on the real synthesis
# pages (unlike the statement pages, which say so — see `_EMPTY_OPERATIONS`).
# This pattern is therefore provisional: it only lets a page through as empty
# when the page both keeps its account-list container AND explicitly says
# there is nothing. In practice zero-card pages fail closed until such a
# marker is ever observed on the bank's pages.
_EMPTY_SYNTHESIS = re.compile(
    r"aucun(?:e|es)?\s+compte|pas de\s+compte|no accounts?",
    re.I,
)

# Observed empty savings page for customers with no savings products. Require
# both page identity markers; a title alone is not enough to trust a cardless
# response as an empty account list.
_EMPTY_SAVINGS_TITLE = re.compile(
    r"<title\b[^>]*>\s*Vos\s+comptes\s+(?:[ée]|&eacute;)pargne\b.*?</title\s*>",
    re.I | re.S,
)
_EMPTY_SAVINGS_HEADING = re.compile(
    r"<h([1-3])\b[^>]*>\s*Mes\s+comptes\s+et\s+contrats"
    r"(?:\s|<[^>]*>)*:\s*(?:[ée]|&eacute;)pargne\b.*?</h\1\s*>",
    re.I | re.S,
)
_UNPARSED_ACCOUNT_MARKER = re.compile(
    r"\baccount-resume2020\b|\bamount-euro\b|compte\.numero=", re.I
)
_UNAVAILABLE_PAGE = re.compile(
    r"(?:service|site)\s+(?:est\s+)?(?:(?:momentan[ée]ment|temporairement)\s+)?indisponible",
    re.I,
)
_INERT_OPENER = re.compile(r"<!--|<script\b|<style\b", re.I)
_COMPLETE_DOCUMENT_END = re.compile(r"</(?:body|html)\s*>\s*\Z", re.I)


def _without_inert_markup(source: str) -> str:
    """Drop comments, scripts and styles in document order.

    Handling the earliest opener first keeps ``<!--`` inside script or style
    content from swallowing active markup that follows the element. Genuine
    unterminated comments, scripts and styles drop the rest of the document.
    """
    kept: list[str] = []
    position = 0
    while True:
        opener = _INERT_OPENER.search(source, position)
        if not opener:
            kept.append(source[position:])
            return "".join(kept)
        kept.append(source[position:opener.start()])
        token = opener.group(0).lower()
        if token == "<!--":
            end = source.find("-->", opener.end())
            if end < 0:
                return "".join(kept)
            position = end + 3
            continue
        tag = "script" if token == "<script" else "style"
        open_end = source.find(">", opener.end())
        if open_end < 0:
            return "".join(kept)
        closing = re.search(rf"</{tag}\s*>", source[open_end + 1:], re.I)
        if not closing:
            return "".join(kept)
        position = open_end + 1 + closing.end()


# A life insurance card opens the insurer's contract page, not a statement of the bank.
_INSURANCE_LINK = re.compile(
    r'href="[^"]*recupererPointEntree-identif\.ea\?[^"]*\bnsi\.identifiantContrat=[^"]*"', re.I
)
_DISPLAYED_NUMBER = re.compile(r"N°\s*([0-9A-Za-z]+)")


def _card_blocks(source: str) -> list[str]:
    """The markup of each account card of a page already stripped of its inert markup."""
    starts = [
        m.start()
        for m in re.finditer(
            r"""<div\b[^>]*?\bclass=(["'])(?=[^"']*\baccount-resume2020\b)[^"']*\1""",
            source,
            re.I,
        )
    ]
    blocks = []
    for index, start in enumerate(starts):
        end = starts[index + 1] if index + 1 < len(starts) else source.find("</li>", start)
        blocks.append(source[start:end if end >= 0 else len(source)])
    return blocks


def _own_item(block: str) -> str:
    """A block runs to the next known card: keep the card's own list item, not what follows it."""
    return re.split(r"</li\s*>", block, maxsplit=1, flags=re.I)[0]


def _insurance_contract_number(block: str) -> str | None:
    """The displayed number of a life insurance card, None for any other card."""
    card = _own_item(block)
    if re.search(r"compte\.numero=", block, re.I) or not _INSURANCE_LINK.search(card):
        return None
    number = _DISPLAYED_NUMBER.search(text(card))
    return number.group(1) if number else None


def parse_unsupported_contracts(source: str) -> list[dict]:
    """The life insurance contracts of a synthesis page: listed as not imported, never read as accounts."""
    numbers = (_insurance_contract_number(block) for block in _card_blocks(_without_inert_markup(source)))
    return [
        {"externalId": hashlib.sha1(number.encode("utf-8")).hexdigest(), "familyCode": "ASSURANCE_VIE"}
        for number in dict.fromkeys(numbers)
        if number
    ]


def parse_account_cards(source: str) -> list[dict]:
    """Accounts shown on a synthesis page, with balance and statement coordinates.

    Cardless pages are accepted only with an explicit empty-state marker and a
    recognised account-list container, or with both observed savings-page
    identity markers for the no-savings-products case. Life insurance cards are
    left to `parse_unsupported_contracts`; any other card must be a known account.
    """
    # Comments, scripts and styles are not active page markup. Escaped markup is
    # not decoded either: text must not turn into synthetic tags for this test.
    source = _without_inert_markup(source)
    accounts: list[dict] = []
    seen: set[str] = set()
    saw_linkless_card = False
    saw_insurance_card = False
    # The page without its insurance cards, to find an account card the parser does not recognise.
    remainder = source
    for block in _card_blocks(source):
        if _insurance_contract_number(block):
            saw_insurance_card = True
            remainder = remainder.replace(_own_item(block), " ", 1)
            continue
        link = re.search(r'href="([^"]*compte\.numero=[^"]*)"', block, re.I)
        if not link:
            # A recognised card block without its statement link must fail
            # closed: skipping it would read as a successful snapshot missing
            # that account and let the backend close it at zero (N1-family).
            # Flag it and fail after the loop so the explicit empty-state page
            # (container + "no accounts" message, no card content) still reads
            # as empty rather than as a broken card.
            saw_linkless_card = True
            continue
        href = html_module.unescape(link.group(1))
        number = re.search(r"compte\.numero=([0-9a-fA-F-]{36})", href)
        type_recherche = re.search(r"typeRecherche=(\d+)", href)
        if not number or not type_recherche:
            saw_linkless_card = True
            continue
        external_id = number.group(1)
        if external_id in seen:
            continue

        product = re.search(r'class="pseudo-h3"[^>]*>(.*?)</span>', block, re.S | re.I)
        label = text(product.group(1)) if product else ""
        kind = _PRODUCTS.get(_label_key(label))
        if not kind:
            # Never skip a recognized account card: a supported account with an
            # unrecognized label must not be dropped from an otherwise "successful"
            # snapshot. Fail closed so the format change is diagnosed, not silent.
            raise FormatError()

        # `compte.numero` is a per-session UUID, not a stable account id: it
        # differs between two logins. The bank's displayed account number does
        # not, so the connector keys on a hash of it and keeps the UUID only for
        # the statement URL of this session.
        number = _DISPLAYED_NUMBER.search(text(block))
        if not number:
            raise FormatError()
        stable_id = hashlib.sha1(number.group(1).encode("utf-8")).hexdigest()

        balance = re.search(r'class="amount-euro"[^>]*>(.*?)</p>', block, re.S | re.I)
        if not balance:
            raise FormatError()
        if stable_id in seen:
            continue
        seen.add(stable_id)
        # The cell prefixes the amount with a screen-reader label
        # (`<span class="lib sr-only">Solde </span>`); `_money` refuses any
        # leftover letters, so it only ever sees the amount itself.
        amount_html = re.sub(
            r'<span[^>]*\bsr-only\b[^>]*>.*?</span>',
            " ",
            balance.group(1),
            flags=re.S | re.I,
        )
        balance, currency = _money(amount_html)
        accounts.append(
            {
                "externalId": stable_id,
                "statementId": external_id,
                "kind": kind,
                "name": label or None,
                "balance": balance,
                "currency": currency,
                "typeRecherche": type_recherche.group(1),
            }
        )
    if accounts:
        if saw_linkless_card:
            raise FormatError()
        return accounts
    # Zero parsed cards: only an explicit empty state on a page that still
    # shows its account-list container reads as "no accounts". Anything else
    # (maintenance text, error page, truncated page, stripped cards, a lone
    # card whose statement link is missing) fails closed so the backend never
    # closes real accounts at zero.
    visible_text = text(source)
    if _SYNTHESIS_CONTAINER.search(source) and _EMPTY_SYNTHESIS.search(visible_text):
        return []
    if saw_linkless_card:
        raise FormatError()
    if saw_insurance_card:
        # A savings card may be missing from a page that is cut, or be there in a shape not read above.
        if (
            not _COMPLETE_DOCUMENT_END.search(source)
            or _UNPARSED_ACCOUNT_MARKER.search(remainder)
            or _UNAVAILABLE_PAGE.search(visible_text)
        ):
            raise FormatError()
        return []
    if _EMPTY_SAVINGS_TITLE.search(source) and _EMPTY_SAVINGS_HEADING.search(source):
        if (
            not _COMPLETE_DOCUMENT_END.search(source)
            or _UNPARSED_ACCOUNT_MARKER.search(source)
            or _UNAVAILABLE_PAGE.search(visible_text)
        ):
            raise FormatError()
        return []
    raise FormatError()


# ─── operations table ────────────────────────────────────────────────────────


# A statement page with no operations carries no table; only an explicit message
# makes that an empty history rather than a changed page.
_EMPTY_OPERATIONS = re.compile(
    r"aucun(?:e|es)?\s+(?:op[ée]ration|mouvement)|pas d['’]op[ée]ration|no operations?",
    re.I,
)


def parse_transactions(source: str) -> list[dict]:
    """Rows of `#mouvementsTable`, or an empty list on an explicit no-operations page."""
    table = re.search(r'<table[^>]*id="mouvementsTable".*?</table>', source, re.S | re.I)
    if not table:
        # Returning [] for any 200 would mark a changed statement page as a complete
        # empty history; fail closed unless the page explicitly says there is nothing.
        if _EMPTY_OPERATIONS.search(text(source)):
            return []
        raise FormatError()
    rows = re.findall(r'<tr class="row btn-full-lightbox".*?</tr>', table.group(0), re.S | re.I)
    transactions: list[dict] = []
    occurrences: dict[tuple[str, str, str], int] = {}
    for row in rows:
        date_part = re.search(r'class="sorted-value"[^>]*>([^<]+)<', row, re.I)
        label_part = re.search(r'class="col label col-libelle"[^>]*>(.*?)</td>', row, re.S | re.I)
        amount_part = re.search(r'class="col label col-montant-brut[^"]*"[^>]*>(.*?)</td>', row, re.S | re.I)
        visible_part = re.search(
            r'<td[^>]*class="[^"]*\bcol-montant\b(?!-)[^"]*"[^>]*>(.*?)</td>', row, re.S | re.I
        )
        if not date_part or not label_part or not amount_part or not visible_part:
            raise FormatError()
        try:
            when = datetime.strptime(date_part.group(1).strip(), "%d/%m/%Y").date()
        except ValueError as exc:
            raise FormatError() from exc
        label = text(label_part.group(1)) or "La Banque Postale operation"
        # The value comes from the machine-formatted brut cell; the currency must
        # come from the visible cell, which is the only one that carries it.
        # A missing or non-EUR currency fails closed in `_money`.
        amount = _decimal(amount_part.group(1))
        _, currency = _money(visible_part.group(1))
        # The rows carry no bank id. A deterministic hash over the visible fields
        # plus an occurrence counter among identical rows keeps re-syncs idempotent
        # when a new operation is prepended: the page index is not part of the key,
        # so every existing row keeps its id.
        key = (when.isoformat(), label, str(amount))
        occurrence = occurrences.get(key, 0)
        occurrences[key] = occurrence + 1
        external_id = hashlib.sha1(
            f"{key[0]}|{key[1]}|{key[2]}|{occurrence}".encode("utf-8")
        ).hexdigest()
        transactions.append(
            {
                "externalId": external_id,
                "date": when.isoformat(),
                "dueDate": None,
                "amount": str(amount),
                "currency": currency,
                "label": label,
                "typeCode": None,
            }
        )
    return transactions
