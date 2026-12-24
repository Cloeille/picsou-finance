"""Read-only E*TRADE stock-plan sidecar: remote-browser login and holdings.

Login (`/remote/*`, remote.py): the participant signs in to the Morgan Stanley
at Work stock-plan site in a plain Firefox shown through VNC. E*TRADE refuses
the login of a browser with remote debugging attached. Once the stock-plan
overview is open, only the `SMSESSION` cookie is handed back and the Firefox
profile is deleted.

Accounts (`/accounts`): those cookies go to httpx, which asks the stock-plan
page for a fresh page token and calls its account-list and holdings JSON
endpoints. Only active ESPP and employee-stock-purchase (DRIP) lots are read;
any other holding class makes the snapshot incomplete rather than silently
understating the account. The response carries both the per-ticker positions
and each active lot with its acquisition date, quantity, USD cost and source,
so the backend can replay the purchases into the balance history. Cookies, page
tokens and raw financial responses are never logged.
"""

import hashlib
import json
import re
from datetime import date
from decimal import Decimal, InvalidOperation
from typing import Any, Literal

import httpx
from fastapi import HTTPException
from picsou_sidecar import configure_logging, create_app, upstream_unavailable
from picsou_sidecar.remote_browser import hardening
from pydantic import BaseModel, ConfigDict, Field, ValidationError

import remote
import session

log = configure_logging("etrade-auth")

TICKER = re.compile(r"^[A-Z0-9][A-Z0-9.\-]{0,29}$")
MONTHS = {
    "JAN": 1, "FEB": 2, "MAR": 3, "APR": 4, "MAY": 5, "JUN": 6,
    "JUL": 7, "AUG": 8, "SEP": 9, "OCT": 10, "NOV": 11, "DEC": 12,
}
DATE_RE = re.compile(r"^(\d{2})-([A-Za-z]{3})-(\d{4})$")


# ─── Contract ───────────────────────────────────────────────────────────────


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=session.SESSION_STATE_MAX_LENGTH)


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    symbol: str = Field(min_length=1, max_length=30)
    label: str = Field(min_length=1, max_length=200)
    quantity: Decimal
    buyingPriceUsd: Decimal | None = None
    quoteCurrency: Literal["USD"] = "USD"


class LotPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=80)
    symbol: str = Field(min_length=1, max_length=30)
    acquiredDate: date
    quantity: Decimal
    buyingPriceUsd: Decimal | None = None
    source: str | None = Field(default=None, max_length=100)


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    name: str = Field(min_length=1, max_length=200)
    type: Literal["BROKERAGE"] = "BROKERAGE"
    currency: Literal["USD"] = "USD"
    positions: list[PositionPayload]
    lots: list[LotPayload]
    snapshotComplete: Literal[True]


hardening.make_undumpable()
app = create_app(
    request_log=(log, "E*TRADE"),
    background=remote.attempts,
    validation_detail="INVALID_DATA",
)
app.include_router(remote.router)


class EtradeFormatError(Exception):
    """The upstream JSON no longer has the expected shape."""


class EtradeIncomplete(Exception):
    """The plan carries holdings this read-only connector does not model."""


# ─── Parsing ────────────────────────────────────────────────────────────────


def _restore_cookies(raw: str) -> list[dict[str, Any]]:
    try:
        decoded = json.loads(raw)
    except (TypeError, json.JSONDecodeError) as exc:
        raise HTTPException(status_code=400, detail="INVALID_DATA") from exc
    if not isinstance(decoded, dict):
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    cookies = decoded.get("cookies")
    if not isinstance(cookies, list) or not cookies:
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    for cookie in cookies:
        if (
            not isinstance(cookie, dict)
            or not isinstance(cookie.get("name"), str)
            or not isinstance(cookie.get("value"), str)
        ):
            raise HTTPException(status_code=400, detail="INVALID_DATA")
    kept = session.keep_session_cookie(cookies)
    if not kept:
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    return kept


def _decimal(value: Any, field: str) -> Decimal:
    if isinstance(value, bool):
        raise EtradeFormatError(f"{field} was not a number")
    try:
        return Decimal(str(value))
    except (InvalidOperation, TypeError, ValueError) as exc:
        raise EtradeFormatError(f"{field} was not a parseable number") from exc


def _clean_ticker(raw: Any) -> str:
    if not isinstance(raw, str):
        raise EtradeFormatError("ticker symbol was not a string")
    ticker = raw.strip().upper()
    if not TICKER.fullmatch(ticker):
        raise EtradeFormatError("ticker symbol was not valid")
    return ticker


def _plan_empty(value: Any) -> bool:
    if value is None or value is False:
        return True
    if isinstance(value, dict):
        if not value:
            return True
        if not any(key in value for key in ("count", "totalAmount", "list")):
            return False
        if value.get("count") not in (None, 0):
            return False
        if value.get("totalAmount") not in (None, 0):
            return False
        items = value.get("list")
        return items is None or (isinstance(items, list) and not items)
    if isinstance(value, list):
        return not value
    return False


SUPPORTED_CLASSES = frozenset(("espp", "gsps"))
UNSUPPORTED_CLASSES = frozenset(("rs", "ps", "options", "sars", "pse", "cash", "ospc"))
KNOWN_CLASSES = SUPPORTED_CLASSES | UNSUPPORTED_CLASSES


def _check_supported_classes(tab: dict[str, Any]) -> None:
    for key in UNSUPPORTED_CLASSES:
        if not _plan_empty(tab.get(key)):
            raise EtradeIncomplete(f"unsupported stock-plan holding class {key}")
    # Fail closed on a new holding class too, while ignoring unknown metadata fields.
    for key, value in tab.items():
        if key in KNOWN_CLASSES:
            continue
        looks_like_class = isinstance(value, list) or (
            isinstance(value, dict)
            and any(field in value for field in ("list", "count", "totalAmount"))
        )
        if looks_like_class and not _plan_empty(value):
            raise EtradeIncomplete(f"unsupported stock-plan holding class {key}")


def _lot_count(container: dict[str, Any], key: str) -> int | None:
    raw = container.get("count")
    if raw is None:
        return None
    if isinstance(raw, bool):
        raise EtradeFormatError(f"{key} count was not a number")
    try:
        value = Decimal(str(raw))
    except (InvalidOperation, TypeError, ValueError) as exc:
        raise EtradeFormatError(f"{key} count was not a number") from exc
    if value < 0 or value != value.to_integral_value():
        raise EtradeFormatError(f"{key} count was invalid")
    return int(value)


def _lot_total_nonzero(container: dict[str, Any], key: str) -> bool:
    raw = container.get("totalAmount")
    if raw is None:
        return False
    value = _decimal(raw, f"{key} totalAmount")
    if value < 0:
        raise EtradeFormatError(f"{key} totalAmount was negative")
    return value != 0


def _lots(tab: dict[str, Any], key: str) -> list[dict[str, Any]]:
    container = tab.get(key)
    if container is None:
        return []
    if not isinstance(container, dict):
        raise EtradeFormatError(f"{key} was not an object")
    count = _lot_count(container, key)
    total_nonzero = _lot_total_nonzero(container, key)
    items = container.get("list")
    if items is None:
        if count not in (None, 0) or total_nonzero:
            raise EtradeFormatError(f"{key} list was missing while the container was not empty")
        return []
    if not isinstance(items, list):
        raise EtradeFormatError(f"{key} list was not an array")
    if count is not None and count != len(items):
        raise EtradeFormatError(f"{key} list length disagreed with its count")
    if not items and total_nonzero:
        raise EtradeFormatError(f"{key} list was empty while totalAmount was not")
    lots: list[dict[str, Any]] = []
    for item in items:
        if not isinstance(item, dict):
            raise EtradeFormatError(f"{key} lot was not an object")
        lots.append(item)
    return lots


def _plan_date(raw: Any) -> date:
    if not isinstance(raw, str):
        raise EtradeFormatError("lot carried no plan date")
    match = DATE_RE.fullmatch(raw.strip())
    if not match:
        raise EtradeFormatError("lot carried an invalid plan date")
    day, month, year = match.groups()
    month_number = MONTHS.get(month.upper())
    if month_number is None:
        raise EtradeFormatError("lot carried an invalid plan date")
    try:
        return date(int(year), month_number, int(day))
    except ValueError as exc:
        raise EtradeFormatError("lot carried an invalid plan date") from exc


def _lot_source(lot: dict[str, Any]) -> str | None:
    source = lot.get("contributionSource")
    if isinstance(source, str) and source.strip():
        return source.strip()[:100]
    if lot.get("shareType") == "DRIP":
        return "DRIP"
    return None


def _lot_id(
    lot: dict[str, Any],
    ticker: str,
    acquired: date,
    source: str | None,
    price: Decimal | None,
) -> str:
    for field in ("planId", "confirmationId", "externalLotId"):
        raw = lot.get(field)
        if isinstance(raw, bool) or not isinstance(raw, (int, str)):
            continue
        value = str(raw).strip()
        if value and value not in ("0", "NA"):
            prefix = {"planId": "plan", "confirmationId": "conf", "externalLotId": "lot"}[field]
            return f"{prefix}-{value}"[:80]
    # Never the mutable quantity: a partial sale must keep the same lot id so its sale is
    # recorded instead of a second purchase. Different prices on one day stay distinct lots.
    basis = "|".join(
        [ticker, acquired.isoformat(), source or "", "" if price is None else str(price)]
    )
    return "lot-" + hashlib.sha256(basis.encode()).hexdigest()[:24]


def _parse_lots(tab: dict[str, Any]) -> list[LotPayload]:
    _check_supported_classes(tab)
    parsed: list[LotPayload] = []
    seen: set[str] = set()
    for lot in _lots(tab, "espp") + _lots(tab, "gsps"):
        history = lot.get("isHistorical", 0)
        if history not in (0, 1):
            raise EtradeFormatError("isHistorical was not 0 or 1")
        if history == 1:
            continue
        ticker = _clean_ticker(lot.get("tickerSymbol"))
        raw_quantity = lot.get("sharesObtained")
        if raw_quantity is None:
            raise EtradeFormatError("lot carried no shares")
        quantity = _decimal(raw_quantity, "sharesObtained")
        if quantity < 0:
            raise EtradeFormatError("lot carried a negative share quantity")
        if quantity == 0:
            continue
        raw_price = lot.get("price")
        price = None if raw_price is None else _decimal(raw_price, "price")
        if price is not None and price < 0:
            raise EtradeFormatError("lot carried a negative price")
        acquired = _plan_date(lot.get("planDate"))
        source = _lot_source(lot)
        external_id = _lot_id(lot, ticker, acquired, source, price)
        if external_id in seen:
            raise EtradeFormatError("duplicate lot identifier")
        seen.add(external_id)
        parsed.append(
            LotPayload(
                externalId=external_id,
                symbol=ticker,
                acquiredDate=acquired,
                quantity=quantity,
                buyingPriceUsd=price,
                source=source,
            )
        )
    return parsed


def _aggregate_positions(lots: list[LotPayload]) -> list[PositionPayload]:
    aggregated: dict[str, dict[str, Any]] = {}
    for lot in lots:
        item = aggregated.setdefault(
            lot.symbol, {"quantity": Decimal(0), "cost": Decimal(0), "priced": True}
        )
        item["quantity"] += lot.quantity
        if lot.buyingPriceUsd is None:
            item["priced"] = False
        else:
            item["cost"] += lot.quantity * lot.buyingPriceUsd
    positions: list[PositionPayload] = []
    for ticker in sorted(aggregated):
        item = aggregated[ticker]
        if item["quantity"] <= 0:
            continue
        average = item["cost"] / item["quantity"] if item["priced"] else None
        positions.append(
            PositionPayload(
                symbol=ticker,
                label=ticker,
                quantity=item["quantity"],
                buyingPriceUsd=average,
            )
        )
    return positions


def _account_name(account: dict[str, Any]) -> str:
    details = account.get("accountDetailsList")
    detail = (
        details[0]
        if isinstance(details, list) and details and isinstance(details[0], dict)
        else {}
    )
    for key in ("accountLongName", "accountShortName"):
        value = detail.get(key)
        if isinstance(value, str) and value.strip():
            return value.strip()[:200]
    return "E*TRADE Stock Plan"


async def _collect_accounts(
    client: httpx.AsyncClient,
    token: str,
    overview: dict[str, Any],
    fetch_holdings,
) -> list[AccountPayload]:
    accounts = overview.get("accountsList")
    if not isinstance(accounts, list):
        raise EtradeFormatError("account list was not an array")
    selected_employee_id = overview.get("selectedEmployeeId")
    if not isinstance(selected_employee_id, str):
        selected_employee_id = ""
    selected_index = overview.get("selectedIndex")
    if not isinstance(selected_index, int):
        selected_index = 0
    seen: set[str] = set()
    result: list[AccountPayload] = []
    for account in accounts:
        if not isinstance(account, dict):
            raise EtradeFormatError("account entry was not an object")
        raw_id = account.get("accountId")
        if isinstance(raw_id, bool) or not isinstance(raw_id, (int, str)):
            raise EtradeFormatError("account carried no identifier")
        external_id = str(raw_id).strip()
        if not external_id or len(external_id) > 100:
            raise EtradeFormatError("account identifier was invalid")
        if external_id in seen:
            raise EtradeFormatError("account list carried duplicate accounts")
        seen.add(external_id)
        tab = await fetch_holdings(
            client, token, account, selected_employee_id, selected_index
        )
        lots = _parse_lots(tab)
        result.append(
            AccountPayload(
                externalId=external_id,
                name=_account_name(account),
                positions=_aggregate_positions(lots),
                lots=lots,
                snapshotComplete=True,
            )
        )
    return result


async def _read_accounts(cookies: list[dict[str, Any]]) -> list[AccountPayload]:
    client = session.new_client(cookies)
    try:
        token = await session.fetch_stockplan_token(client)
        overview = await session.account_list(client, token)
        return await _collect_accounts(client, token, overview, session.holdings)
    finally:
        await client.aclose()


@app.post("/accounts", response_model=list[AccountPayload])
async def accounts(req: AccountsRequest) -> list[AccountPayload]:
    cookies = _restore_cookies(req.sessionState)
    try:
        return await _read_accounts(cookies)
    except session.SessionExpired as exc:
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED") from exc
    except session.FormatChanged as exc:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
    except session.UpstreamUnavailable as exc:
        raise upstream_unavailable(
            exc.status_code if exc.status_code is not None else 503,
            has_retry_after=exc.retry_after if exc.status_code is not None else False,
            status_code=503,
        ) from exc
    except EtradeIncomplete as exc:
        log.info("E*TRADE portfolio incomplete")
        raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE") from exc
    except (EtradeFormatError, ValidationError) as exc:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
    except httpx.HTTPError as exc:
        raise upstream_unavailable(exc, status_code=503) from exc
    except HTTPException:
        raise
    except Exception as exc:
        log.error(
            "Unexpected E*TRADE accounts failure error_type=%s", type(exc).__name__
        )
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
