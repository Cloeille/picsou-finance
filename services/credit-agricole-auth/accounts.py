"""Pure parsers for the customer-space synthesis and post-login interstitials (shapes from #794).

`synthesis/contract/data?code_grande_famille=X` answers an object keyed by every family, the requested
one filled and the others `[]` or `null`, or an empty body. `solde` is a JSON number, read as a Decimal.

`externalId` is a SHA-256 digest of `numero_compte`: an account number does not change between logins,
while the stability of `id_element_contrat` was never verified (an unstable id would close and recreate every
account on each login). The digest is unsalted: the number is not stored in clear, but it is no secret against a
guess. Rows keep `numero_compte`, `id_element_contrat` and `id_parcours` in memory for the detail-dav hop
(transactions), never in a response or a log.
"""

import hashlib
import json
import logging
import re
from decimal import Context, Decimal
from typing import Any

# Families whose products may become accounts. COMPTES and EPARGNE must be readable; PLACEMENTS is read
# tolerantly (an unreadable answer only makes its family incomplete). The other families are read only to list
# their products as unsupported, so an unreadable one never fails the sync nor blocks closing.
REQUIRED_FAMILIES = ("COMPTES", "EPARGNE")
IMPORTED_FAMILIES = (*REQUIRED_FAMILIES, "PLACEMENTS")
LISTED_FAMILIES = ("CREDITS", "ASSURANCES")
# (family, product code) seen live (#794), kinds named as the BNP sidecar names them. Parts sociales (00913,
# posted in #794) are named as the BPCE sidecars name them; their family was never posted with the code: the
# PLACEMENTS pair is inferred from a live run that listed them there (#1415), EPARGNE is kept from the first
# fixture. Everything else is unsupported.
PRODUCT_KINDS = {
    ("COMPTES", "00001"): "CURRENT_ACCOUNT",
    ("EPARGNE", "00371"): "LIVRET_A",
    ("EPARGNE", "00913"): "COOPERATIVE_SHARES",
    ("PLACEMENTS", "00913"): "COOPERATIVE_SHARES",
    ("EPARGNE", "00009"): "CEL",
    ("PLACEMENTS", "00011"): "PEL",
    ("PLACEMENTS", "00026"): "COMPTE_TITRES",
    ("PLACEMENTS", "00934"): "PEA",
}
PEA = ("PLACEMENTS", "00934")
# The PEA's cash account: its balance is not in the PEA's and adds to it, never an account of its own.
PEA_CASH = ("PLACEMENTS", "00052")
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


LISTED = "listed"  # the family answered a list, `[]` included
EMPTY = "empty"  # an empty body or a `null` family
UNREADABLE = "unreadable"  # another status or shape, or no answer


def complete_families(answers: dict[str, str], unsupported: list[dict]) -> list[str]:
    """The imported families whose every account was read: the backend closes only those families' missing
    accounts. Each must answer a list (`[]` included): an empty body or `null` says nothing. Live, a family with
    no product answers an empty body, so PLACEMENTS is never complete for a member without placements; when a
    member's last placement ends, it stays at its last balance until the member removes it. A family with a mapped
    product listed as unsupported (unreadable this time), or with an item whose product code is unreadable, is
    incomplete."""
    hidden = {u["family"] for u in unsupported
              if u["codeProduit"] is None or (u["family"], u["codeProduit"]) in PRODUCT_KINDS}
    complete = []
    for family in IMPORTED_FAMILIES:
        if answers.get(family, UNREADABLE) == LISTED and family not in hidden:
            complete.append(family)
    return complete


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
    repeated account number, no currency) is listed as unsupported rather than failing the other accounts. The PEA's
    cash account goes into the PEA: see `_pair_pea_cash`.
    """
    out: list[dict] = []
    unsupported: list[dict] = []
    seen: set[str] = set()
    peas = 0
    cash: list[dict] = []
    for family, items in families.items():
        for item in items:
            code = item.get("code_produit")
            code = code if isinstance(code, str) and re.fullmatch(r"[0-9A-Za-z]{1,10}", code) else None
            if (family, code) == PEA_CASH:
                cash.append(item)
                continue
            peas += (family, code) == PEA
            kind = PRODUCT_KINDS.get((family, code or ""))
            row = _row(item, kind, family, seen) if kind else None
            if row is None:
                unsupported.append({"family": family, "codeProduit": code})
            else:
                out.append(row)
    if peas or cash:
        unknown = any(u["family"] == PEA[0] and (u["family"], u["codeProduit"]) not in PRODUCT_KINDS
                      for u in unsupported)
        _pair_pea_cash(out, unsupported, peas, cash, unknown)
    return out, unsupported


def _pair_pea_cash(rows: list[dict], unsupported: list[dict], peas: int, cash: list[dict], unknown: bool) -> None:
    """Adds the cash account to its PEA (`balance` the sum, `cashBalance` the cash), or lists both as unsupported.

    Paired only when the synthesis lists one PEA, one cash account and no unknown placement (which could be
    another PEA, or a cash account under another code): with several of either, nothing tells which cash belongs
    to which. A PEA whose cash cannot be added is not imported at its securities value alone, which would show a
    false dip: it is listed unsupported, so it keeps its last balance and its family is incomplete. With no cash
    account listed, a PEA is imported as it is, unless an unknown placement is listed beside it (it could be its
    cash account under another code). A cash account with no PEA listed is only listed.
    """
    pea = [row for row in rows if row["kind"] == "PEA"]
    amount = _amount(cash[0].get("solde")) if cash else None
    if not cash:
        problem = "unknown_placement" if unknown and pea else None
    else:
        problem = ("no_pea" if peas == 0
                   else "count" if peas != 1 or len(pea) != 1 or len(cash) != 1
                   else "unknown_placement" if unknown
                   else "code_devise" if cash[0].get("code_devise") != pea[0]["currency"]
                   else "solde" if amount is None
                   else "negative" if Decimal(amount) < 0 else None)
    if problem:
        log.warning("Crédit Agricole PEA or its cash not imported (%s; %d PEA, %d cash accounts), listed as "
                    "unsupported", problem, peas, len(cash))
        for row in pea:
            rows.remove(row)
            unsupported.append({"family": PEA[0], "codeProduit": PEA[1]})
        unsupported.extend({"family": PEA_CASH[0], "codeProduit": PEA_CASH[1]} for _ in cash)
        return
    if not cash:
        return
    row = pea[0]
    row["balance"] = format(Context(prec=64).add(Decimal(row["balance"]), Decimal(amount)), "f")
    row["cashBalance"] = amount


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
        # The family it was read in: parts sociales may sit in two, and closing is per family.
        "family": family,
        "name": _text(item.get("libelle_produit_commercial"), 200) or _text(item.get("libelle"), 200)
        or "Crédit Agricole",
        "balance": balance,
        "currency": currency,
        # In memory only, for the detail-dav hop; `public` leaves them out.
        "numero_compte": item.get("numero_compte"),
        "id_element_contrat": item.get("id_element_contrat"),
        "id_parcours": _text(item.get("id_parcours"), 100) or None,
    }


def account_key(number: str) -> str:
    """Stable, opaque account id: the same account number always gives the same key."""
    return "n" + hashlib.sha256(f"credit-agricole:{number}".encode()).hexdigest()[:32]


PUBLIC_KEYS = ("externalId", "kind", "family", "name", "balance", "currency", "cashBalance")


def public(row: dict) -> dict:
    """What the backend reads; dav.attach adds `transactions` and `transactionWarning` to current accounts."""
    return {key: row[key] for key in PUBLIC_KEYS if key in row}
