"""Saxo OpenAPI answers (accounts, balances, positions) to the accounts payload the backend reads.

The SaxoInvestor web platform reads its own figures from the OpenAPI, so this parser works on
the same JSON: each line comes valued by Saxo in the account's currency
(`MarketValueInBaseCurrency`). Only EUR accounts are reported, since the backend reads those
values as EUR. A share, ETF, fund or bond position without a value fails the whole snapshot
rather than silently lowering the balance; derivatives are left out by design, and a position
whose type is missing or unknown fails the snapshot too. Each account also carries Saxo's own
total of those lines (`NonMarginPositionsValue`), which the backend reconciles the lines against.

The OpenAPI gives no ISIN, so the ticker is the Saxo symbol in Yahoo form (`MC:xpar` to `MC.PA`).
"""

import re
from decimal import Decimal, InvalidOperation
from typing import Any


class SaxoFormatError(Exception):
    """A Saxo answer that cannot become a complete snapshot; `code` is the sidecar error code."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


# The asset types valued and cost-based correctly. CFDs, options, futures and FX carry a margin
# exposure rather than a market value Picsou could add to a net worth.
REPORTABLE_ASSET_TYPES = frozenset({"Stock", "Etf", "Etc", "Etn", "Fund", "MutualFund", "Bond"})
# The margin products left out on purpose. Any other type (a warrant, a certificate, a type Saxo
# adds later) fails the snapshot: Picsou cannot tell whether it belongs in the net worth.
EXCLUDED_ASSET_TYPES = frozenset({
    "CfdOnStock", "CfdOnEtf", "CfdOnEtc", "CfdOnEtn", "CfdOnFund", "CfdOnIndex", "CfdOnFutures",
    "CfdOnBond", "CfdOnRights", "CfdOnCompanyWarrant", "CfdIndexOption",
    "FxSpot", "FxForwards", "FxSwap", "FxVanillaOption", "FxBinaryOption", "FxOneTouchOption",
    "FxNoTouchOption", "FxKnockInOption", "FxKnockOutOption",
    "ContractFutures", "FuturesOption", "FuturesStrategy", "StockOption", "StockIndexOption",
})
# Saxo's exchange codes (ISO 10383 MICs) to the Yahoo suffix of the same listing.
YAHOO_SUFFIX = {
    "xnas": "", "xnys": "", "arcx": "", "bats": "", "xase": "",
    "xpar": ".PA", "xams": ".AS", "xbru": ".BR", "xlis": ".LS",
    "xetr": ".DE", "xfra": ".F", "xmil": ".MI", "xmad": ".MC", "xlon": ".L",
    "xswx": ".SW", "xvtx": ".SW", "xsto": ".ST", "xcse": ".CO", "xhel": ".HE",
    "xosl": ".OL", "xwbo": ".VI", "xdub": ".IR", "xtse": ".TO", "xasx": ".AX",
    "xhkg": ".HK", "xtks": ".T", "xses": ".SI",
}
MAX_SYMBOL_LENGTH = 30
MAX_LABEL_LENGTH = 200
MAX_ACCOUNT_NAME_LENGTH = 100
_CURRENCY = re.compile(r"[A-Za-z]{3}")
# Saxo's AccountSubType, letters only and upper-cased ("Pea", "PEA_PME", "PeaPme"), to the Picsou
# type. A PEA-PME is a PEA for Picsou, which has no type of its own for it. Any other subtype, or
# none, is a securities account: the member's own nickname (DisplayName) is never consulted.
PEA_SUBTYPES = {"PEA": "PEA", "PEAPME": "PEA"}


# Powers of ten a Saxo figure can plausibly have. JSON also allows 1e1000000, a finite Decimal
# that overflows the first division or sum it enters.
MAX_EXPONENT = 15
MIN_EXPONENT = -30


def decimal_value(raw: Any) -> Decimal | None:
    """A JSON number as an exact Decimal; booleans, text and non-finite values are not numbers,
    and one no amount or quantity could be is invalid data rather than an arithmetic failure."""
    if isinstance(raw, bool) or not isinstance(raw, (int, float, Decimal)):
        return None
    try:
        value = raw if isinstance(raw, Decimal) else Decimal(str(raw))
    except InvalidOperation:
        return None
    if not value.is_finite():
        return None
    if value.is_zero():
        return Decimal(0)
    if not MIN_EXPONENT <= value.adjusted() <= MAX_EXPONENT:
        raise SaxoFormatError("INVALID_DATA", "Saxo returned a number out of range")
    return value


def _text(node: Any, field: str) -> str | None:
    if not isinstance(node, dict):
        return None
    value = node.get(field)
    if isinstance(value, str) and value.strip():
        return value.strip()
    return None


def _group(node: dict[str, Any], name: str) -> dict[str, Any]:
    value = node.get(name)
    return value if isinstance(value, dict) else {}


def yahoo_ticker(symbol: str) -> str | None:
    """The Yahoo form of a Saxo symbol (`ROOT:mic`): Yahoo's suffix for the exchange, share-class
    dots as dashes on US listings, Hong Kong codes on four digits. An exchange missing from the
    table keeps the Saxo symbol; the line is then valued from Saxo's figure alone."""
    symbol = symbol.strip()
    if not symbol:
        return None
    root, separator, mic = symbol.rpartition(":")
    if not separator or not root:
        ticker = symbol.upper()
    else:
        suffix = YAHOO_SUFFIX.get(mic.lower())
        if suffix is None:
            ticker = symbol.upper()
        elif suffix == "":
            ticker = re.sub(r"[./]", "-", root.upper())
        elif suffix == ".HK" and root.isdigit():
            ticker = f"{root.zfill(4)}.HK"
        else:
            ticker = f"{root.upper()}{suffix}"
    return ticker if len(ticker) <= MAX_SYMBOL_LENGTH else None


def currency(node: dict[str, Any], what: str) -> str:
    """The upper-cased ISO code of `node["Currency"]`; a missing or unreadable one is invalid data,
    so a row Picsou cannot classify is never taken for a foreign one and silently left out."""
    value = node.get("Currency") if isinstance(node, dict) else None
    if not isinstance(value, str) or not _CURRENCY.fullmatch(value.strip()):
        raise SaxoFormatError("INVALID_DATA", f"Saxo returned {what} without a readable currency")
    return value.strip().upper()


def is_eur_account(account: dict[str, Any]) -> bool:
    return currency(account, "an account") == "EUR"


def is_active_account(account: dict[str, Any]) -> bool:
    return account.get("Active") is not False


def account_type(account: dict[str, Any]) -> str:
    """PEA when Saxo's AccountSubType says so, else a securities account."""
    subtype = re.sub(r"[^A-Z]", "", (_text(account, "AccountSubType") or "").upper())
    return PEA_SUBTYPES.get(subtype, "COMPTE_TITRES")


def _position(raw: Any) -> dict[str, Any] | None:
    """One open position as the payload line, None for one Picsou leaves out (closed, or a known
    margin product). A position without a readable type or id is INVALID_DATA, one of a type Picsou
    does not know or without an EUR value is PORTFOLIO_INCOMPLETE: never silently dropped."""
    if not isinstance(raw, dict):
        raise SaxoFormatError("INVALID_DATA", "Saxo returned an unreadable position")
    base, view, display = _group(raw, "PositionBase"), _group(raw, "PositionView"), _group(raw, "DisplayAndFormat")
    if (_text(base, "Status") or "").lower() == "closed":
        return None
    asset_type = _text(base, "AssetType")
    if asset_type is None:
        raise SaxoFormatError("INVALID_DATA", "Saxo returned a position without its asset type")
    if asset_type in EXCLUDED_ASSET_TYPES:
        return None
    if asset_type not in REPORTABLE_ASSET_TYPES:
        raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned a position of an unknown type")
    quantity = decimal_value(base.get("Amount"))
    if quantity is None:
        raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned a position without its quantity")
    if quantity.is_zero():
        return None
    if _text(raw, "PositionId") is None:
        # Without it, a position served twice could not be told from two lots (`_reject_repeats`).
        raise SaxoFormatError("INVALID_DATA", "Saxo returned a position without its id")
    symbol = _text(display, "Symbol")
    ticker = yahoo_ticker(symbol) if symbol else None
    if ticker is None:
        raise SaxoFormatError("INVALID_DATA", "Saxo returned a position without a usable symbol")
    in_eur = (_text(display, "Currency") or "").upper() == "EUR"
    value = decimal_value(view.get("MarketValueInBaseCurrency"))
    if value is None and in_eur:
        value = decimal_value(view.get("MarketValue"))
    if value is None and asset_type != "Bond":
        # For a cash share or fund the exposure is the market value; a bond's is its nominal.
        value = decimal_value(view.get("ExposureInBaseCurrency"))
    if value is None:
        raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned a position without its value")
    open_value = decimal_value(view.get("MarketValueOpenInBaseCurrency"))
    buying_price = open_value / quantity if open_value is not None else None
    if buying_price is None and in_eur and asset_type != "Bond":
        # A bond's open price is a percentage of its nominal, not a price per unit.
        buying_price = decimal_value(base.get("OpenPrice"))
    label = (_text(display, "Description") or ticker)[:MAX_LABEL_LENGTH]
    return {
        "isin": None,
        "symbol": ticker,
        "label": label,
        "quantity": quantity,
        "buyingPriceEur": buying_price,
        "currentPrice": value / quantity,
        "quoteCurrency": "EUR",
        "currentValueEur": value,
        "pnlEur": decimal_value(view.get("ProfitLossOnTradeInBaseCurrency")),
    }


def _reject_repeats(positions: list[Any]) -> None:
    """A position listed twice (a page served again) stands where another one is missing, and two
    lines of the same value still add up to Saxo's total: only its own id tells them apart."""
    seen: set[str] = set()
    for raw in positions:
        position_id = _text(raw, "PositionId")
        if position_id is None:
            continue
        if position_id in seen:
            raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned the same position twice")
        seen.add(position_id)


def build_account(account: dict[str, Any], balance: dict[str, Any], positions: list[Any]) -> dict[str, Any]:
    """One EUR account with its cash and positions; the balance is cash plus Saxo's line values,
    and `providerPositionsValueEur` is Saxo's own total of the same lines for the backend's check."""
    account_key = _text(account, "AccountKey")
    if account_key is None:
        raise SaxoFormatError("INVALID_DATA", "Saxo returned an account without its key")
    if not isinstance(balance, dict) or currency(balance, "a balance") != "EUR":
        raise SaxoFormatError("INVALID_DATA", "Saxo returned a balance that is not in EUR")
    cash = decimal_value(balance.get("CashBalance"))
    if cash is None:
        raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned an account without its cash balance")
    positions_total = decimal_value(balance.get("NonMarginPositionsValue"))
    if positions_total is None:
        raise SaxoFormatError("PORTFOLIO_INCOMPLETE", "Saxo returned an account without its positions total")
    _reject_repeats(positions)
    lines = [line for line in (_position(raw) for raw in positions) if line is not None]
    label = _text(account, "DisplayName") or _text(account, "AccountId") or "account"
    return {
        "externalId": account_key,
        "name": f"Saxo {label}"[:MAX_ACCOUNT_NAME_LENGTH],
        "type": account_type(account),
        "balanceEur": cash + sum((line["currentValueEur"] for line in lines), Decimal(0)),
        "cashBalance": cash,
        "providerPositionsValueEur": positions_total,
        "positions": lines,
        "snapshotComplete": True,
    }
