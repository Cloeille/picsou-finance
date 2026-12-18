"""Pure parsers for the customer-space synthesis and post-login interstitials (shapes from #794).

`synthesis/contract/data?code_grande_famille=X` answers an object keyed by every family, the requested
one filled and the others `[]` or `null`, or an empty body. `solde` is a JSON number, read as a Decimal.

`externalId` is a SHA-256 digest of `numero_compte`: an account number does not change between logins,
while the stability of `id_element_contrat` was never verified (an unstable id would close and recreate every
account on each login). The digest is unsalted: the number is not stored in clear, but it is no secret against a
guess.
"""

import hashlib
import json
import logging
import re
from decimal import Decimal
from typing import Any

# Families whose products may become accounts; both must be readable. The other families are read only to
# list their products as unsupported, so an unreadable one never fails the sync nor blocks closing.
IMPORTED_FAMILIES = ("COMPTES", "EPARGNE")
LISTED_FAMILIES = ("CREDITS", "PLACEMENTS", "ASSURANCES")
# The order the synthesis is read in, as the live run read it.
SYNTHESIS_FAMILIES = IMPORTED_FAMILIES + LISTED_FAMILIES
# (family, product code) seen live (#794), kinds named as the BNP sidecar names them. Everything else, parts
# sociales (00913) included, is listed as unsupported until a later pull request maps it.
PRODUCT_KINDS = {
    ("COMPTES", "00001"): "CURRENT_ACCOUNT",
    ("EPARGNE", "00371"): "LIVRET_A",
}
FIRST_VISIT = "PREMIERE-CONNEXION"

log = logging.getLogger("credit-agricole-auth")


class FormatError(Exception):
    """The bank answered a shape this sidecar does not know; `field` is a key name, never a value."""

    def __init__(self, field: str) -> None:
        super().__init__(field)
        self.field = field


def family_items(family: str, content: bytes) -> list[dict]:
    """The requested family's items: an empty body or a `null` family is no item."""
    if not content.strip():
        return []
    try:
        data = json.loads(content, parse_float=Decimal)
    except ValueError:
        raise FormatError("synthesis_json") from None
    if not isinstance(data, dict) or family not in data:
        raise FormatError("synthesis_family")
    items = data[family]
    if items is None:
        return []
    if not isinstance(items, list) or not all(isinstance(item, dict) for item in items):
        raise FormatError("synthesis_items")
    return items


def family_listed(family: str, content: bytes) -> bool:
    """Whether the bank listed the family (even as `[]`); an empty body or `null` says nothing."""
    try:
        data = json.loads(content, parse_float=Decimal) if content.strip() else None
    except ValueError:
        return False
    return isinstance(data, dict) and isinstance(data.get(family), list)


def complete_families(listed: set[str], unsupported: list[dict]) -> list[str]:
    """The imported families whose every account was read: the backend closes only those families' missing
    accounts. A family must answer a list (`[]` included); a family with a mapped product listed as
    unsupported (unreadable this time), or with an item whose product code is unreadable, is incomplete."""
    hidden = {u["family"] for u in unsupported
              if u["codeProduit"] is None or (u["family"], u["codeProduit"]) in PRODUCT_KINDS}
    return [family for family in IMPORTED_FAMILIES if family in listed and family not in hidden]


def action_required(sequence: Any) -> str | None:
    """A step only the member can finish on the website. Never acknowledged here."""
    if not isinstance(sequence, dict):
        return None
    pending = sequence.get("interstitials") or []
    if isinstance(pending, list) and FIRST_VISIT in pending:
        return "FIRST_VISIT_PENDING"
    if pending or sequence.get("isKYCRequired") is True or sequence.get("isMpeRequired") is True:
        return "ACTION_REQUIRED"
    return None


def _amount(value: Any) -> str | None:
    if isinstance(value, bool) or not isinstance(value, (int, Decimal)):
        return None
    return format(Decimal(value), "f")


def _text(value: Any, limit: int) -> str:
    return value.strip()[:limit] if isinstance(value, str) else ""


def rows(families: dict[str, list[dict]]) -> tuple[list[dict], list[dict]]:
    """(accounts, unsupported) from each family's items.

    An item of a mapped product that cannot be read (no balance, as with `motif_non_valorisation`, no or a
    repeated account number, no currency) is listed as unsupported rather than failing the other accounts.
    """
    out: list[dict] = []
    unsupported: list[dict] = []
    seen: set[str] = set()
    for family, items in families.items():
        for item in items:
            code = item.get("code_produit")
            code = code if isinstance(code, str) and re.fullmatch(r"[0-9A-Za-z]{1,10}", code) else None
            kind = PRODUCT_KINDS.get((family, code or ""))
            row = _row(item, kind, family, seen) if kind else None
            if row is None:
                unsupported.append({"family": family, "codeProduit": code})
            else:
                out.append(row)
    return out, unsupported


def _row(item: dict, kind: str, family: str, seen: set[str]) -> dict | None:
    number = item.get("numero_compte")
    number = str(number).strip() if isinstance(number, (str, int)) and not isinstance(number, bool) else ""
    external_id = account_key(number) if number else ""
    currency = item.get("code_devise")
    balance = _amount(item.get("solde"))
    problem = ("numero_compte" if not external_id else "numero_compte_duplicate" if external_id in seen
               else "code_devise" if not isinstance(currency, str) or not re.fullmatch(r"[A-Z]{3}", currency)
               else "solde" if balance is None else None)
    if problem:
        log.warning("Crédit Agricole %s item unreadable (%s), listed as unsupported", family, problem)
        return None
    seen.add(external_id)
    return {
        "externalId": external_id,
        "kind": kind,
        "name": _text(item.get("libelle_produit_commercial"), 200) or _text(item.get("libelle"), 200)
        or "Crédit Agricole",
        "balance": balance,
        "currency": currency,
    }


def account_key(number: str) -> str:
    """Stable, opaque account id: the same account number always gives the same key."""
    return "n" + hashlib.sha256(f"credit-agricole:{number}".encode()).hexdigest()[:32]
