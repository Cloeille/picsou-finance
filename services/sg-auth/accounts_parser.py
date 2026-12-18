"""Turns Société Générale's JSON account list into accounts.

Anything that does not look as expected raises: a partial read must never replace a good one.
"""

from dataclasses import dataclass
from decimal import Decimal, InvalidOperation

# The bank's own product codes imported in this slice. Anything else (including LEP,
# securities accounts and life insurance until their dedicated slices) is listed as unsupported.
PRODUCTS = {
    "COMPTE_COURANT": "CHECKING",
    "LIVRETA": "LIVRET_A",
    "LDD": "LDDS",
}
# Accounts the member reaches as someone else's legal representative: imported, and flagged.
REPRESENTATION = "REPRESENTATION"


class FormatChanged(Exception):
    """The bank answered something this parser does not understand."""


@dataclass(frozen=True)
class Account:
    number: str
    label: str
    product: str
    kind: str | None
    balance: Decimal
    currency: str
    represented: bool
    technical_id: str
    prestation_id: str
    iban: str | None = None


def answer(document) -> dict:
    """The data of a successful answer."""
    try:
        status = str(document["commun"]["statut"]).lower()
        data = document["donnees"] if status == "ok" else None
    except (KeyError, TypeError):
        raise FormatChanged("unrecognised answer") from None
    if not isinstance(data, dict):
        raise FormatChanged("the bank did not answer with data")
    return data


def number(value) -> Decimal:
    """A JSON number, or the bank's French text form ("1 234,56")."""
    if isinstance(value, bool) or value is None:
        raise FormatChanged("missing number")
    text = str(value)
    if isinstance(value, str):
        text = "".join(c for c in text if not c.isspace() and c not in "€%")
        text = text.replace(",", ".")
    try:
        parsed = Decimal(text)
    except InvalidOperation:
        raise FormatChanged("unreadable number") from None
    if not parsed.is_finite():
        raise FormatChanged("unreadable number")
    return parsed


def _optional_iban(item: dict) -> str | None:
    raw = item.get("iban")
    if not isinstance(raw, str):
        return None
    cleaned = "".join(raw.split()).upper()
    return cleaned or None


def parse_accounts(document) -> list[Account]:
    data = answer(document)
    accounts: dict[str, Account] = {}
    try:
        for group in data["syntheseParGroupeProduit"]:
            for item in group["prestations"]:
                if item["ferme"]:
                    continue
                product = str(item["produit"])
                kind = None if item["assuranceVie"] else PRODUCTS.get(product)
                account = Account(
                    number="".join(str(item["numeroCompteFormate"]).split()),
                    label=str(item["labelToDisplay"]).strip(),
                    product=product,
                    kind=kind,
                    balance=number(item["soldes"]["soldeActuel"]),
                    currency=str(item["soldes"]["devise"]),
                    represented=item["groupeRoleDTO"] == REPRESENTATION,
                    technical_id=str(item["idTechnique"]),
                    prestation_id=str(item["id"]),
                    iban=_optional_iban(item),
                )
                if not account.number or not account.technical_id:
                    raise FormatChanged("account without identifier")
                if account.number in accounts and accounts[account.number] != account:
                    raise FormatChanged("two different accounts share a number")
                accounts[account.number] = account
    except (KeyError, TypeError):
        raise FormatChanged("unrecognised account list") from None
    if not accounts:
        raise FormatChanged("empty account list")
    return list(accounts.values())
