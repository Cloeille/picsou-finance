"""Bricks.co portfolio payloads to the snapshot the backend writes.

Pure functions, no browser: `main` fetches, this file checks and converts. Bricks
sends every amount as integer cents. Verified against a live account (2026-12-02):
`home-metrics.portfolioCurrentValue` equals the properties list's `total.value` and
the sum of `investedCurrentValue` over the ongoing contracts, to the cent, and a
refunded contract is worth 0. The wallet is separate from that total.
"""

from decimal import Decimal
from typing import Any

NAME_MAX_LENGTH = 200
PROPERTY_ID_MAX_LENGTH = 100


class PortfolioFormatError(Exception):
    """A payload this parser cannot trust; `code` is the sidecar error detail."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _cents(value: Any) -> int:
    # bool is an int in Python, and a JSON `true` is no amount.
    if not isinstance(value, int) or isinstance(value, bool) or value < 0:
        raise PortfolioFormatError("INVALID_DATA")
    return value


def _eur(cents: int) -> Decimal:
    return Decimal(cents).scaleb(-2)


def _text(value: Any) -> str:
    if not isinstance(value, str) or not value.strip():
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    return value.strip()


def _name(value: Any) -> str:
    # One long project name must not fail every contract's sync: the payload caps it.
    return _text(value)[:NAME_MAX_LENGTH]


def _property_id(value: Any) -> str:
    """An id `main` puts in a URL path: a bare `.` or `..` survives encoding as a dot segment."""
    property_id = _text(value)
    if property_id in (".", "..") or len(property_id) > PROPERTY_ID_MAX_LENGTH:
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    return property_id


def contracts(properties: Any) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """The ongoing and refunded entries of `/investor/portfolio/properties`, each id once."""
    if not isinstance(properties, dict):
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    ongoing, refunded = properties.get("ongoing"), properties.get("refunded")
    if not isinstance(ongoing, list) or not isinstance(refunded, list):
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    seen: set[str] = set()
    for entry in ongoing + refunded:
        if not isinstance(entry, dict):
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        property_id = _property_id(entry.get("propertyId"))
        if property_id in seen:
            # One account per contract: the same id twice would write it from two reads.
            raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
        seen.add(property_id)
    return ongoing, refunded


def parse_snapshot(
    properties: Any,
    details: dict[str, Any],
    metrics: Any,
    balances: Any,
) -> dict[str, Any]:
    """One snapshot, or PORTFOLIO_INCOMPLETE when the contracts miss Bricks' own total.

    `details` maps each ongoing contract's `propertyId` to its
    `/investor/portfolio/properties/{id}` body.
    """
    ongoing, refunded = contracts(properties)
    if not isinstance(metrics, dict) or not isinstance(balances, dict):
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    declared = _cents(metrics.get("portfolioCurrentValue"))
    total = properties.get("total")
    if not isinstance(total, dict):
        raise PortfolioFormatError("UPSTREAM_FORMAT_CHANGED")
    listed = _cents(total.get("value"))

    lines = []
    computed = 0
    for entry in ongoing:
        property_id = entry["propertyId"].strip()
        detail = details.get(property_id)
        if not isinstance(detail, dict):
            raise PortfolioFormatError("PORTFOLIO_INCOMPLETE")
        value = _cents(detail.get("investedCurrentValue"))
        computed += value
        lines.append({
            "propertyId": property_id,
            "name": _name(entry.get("propertyName")),
            "refunded": False,
            "valueEur": _eur(value),
        })
    for entry in refunded:
        lines.append({
            "propertyId": entry["propertyId"].strip(),
            "name": _name(entry.get("propertyName")),
            "refunded": True,
            "valueEur": Decimal("0.00"),
        })

    if computed != declared or listed != declared:
        raise PortfolioFormatError("PORTFOLIO_INCOMPLETE")
    return {
        "currency": "EUR",
        "contracts": lines,
        "contractsTotalEur": _eur(declared),
        "walletEur": _eur(_cents(balances.get("totalBalance"))),
        "snapshotComplete": True,
    }
