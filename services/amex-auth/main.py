"""Read-only American Express France sidecar: remote-browser login and accounts.

Login (`/remote/*`, remote.py): the card member drives a real Firefox, with no
automation protocol attached, through a VNC view the backend relays. Akamai Bot
Manager refuses the login POST of a scripted browser (Camoufox, Playwright,
#604); a plain Firefox a person types into passes, 2FA included. Once the
profile's session store shows the dashboard, its cookies are read and handed
back as `sessionState`.

Accounts (`/accounts`): those cookies go to httpx, which calls AMEX's internal
servicing APIs directly. Credentials, one-time codes, cookies and raw financial
responses are never logged.
"""

import json
import re
from collections.abc import Callable
from decimal import Decimal, InvalidOperation
from typing import Any, Literal

import httpx
from fastapi import HTTPException
from picsou_sidecar import configure_logging, create_app, upstream_unavailable
from picsou_sidecar.remote_browser import hardening
from picsou_sidecar.renewal import RenewalOnly, renewal_or_raise
from pydantic import BaseModel, ConfigDict, Field, ValidationError

import remote
from session import (
    ACCOUNT_TOKEN_HEADER,
    MEMBER_PATH,
    account_token_from_member_payload as _account_token_from_member_payload,
    new_client as _new_client,
    serialize_cookies as _serialize_cookies,
)

log = configure_logging("amex-auth")

BALANCES_PATH = (
    "/api/servicing/v1/financials/balances"
    "?extended_details=deferred,non_deferred,pay_in_full,pay_over_time,early_pay"
)
TRANSACTIONS_PATH = "/api/servicing/v1/financials/transactions"
TRANSACTION_PAGE_SIZE = 100


# ─── Contract ───────────────────────────────────────────────────────────────


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)
    history: bool = False


class DirectDebitPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    iban: str | None = None
    status: str | None = None
    nextDebitDate: str | None = None


class TransactionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    date: str
    description: str = Field(min_length=1, max_length=255)
    amount: Decimal
    status: str | None = None
    category: str | None = None


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    name: str = Field(min_length=1, max_length=200)
    type: Literal["CREDIT_CARD"] = "CREDIT_CARD"
    balanceEur: Decimal
    statementBalance: Decimal | None = None
    amountDue: Decimal | None = None
    dueDate: str | None = None
    rewardPoints: int | None = None
    minimumPayment: Decimal | None = None
    directDebit: DirectDebitPayload | None = None
    transactions: list[TransactionPayload] = Field(default_factory=list)
    # False when the pending feed failed: the backend must then keep its stored pending rows.
    pendingComplete: bool = False
    snapshotComplete: Literal[True]


hardening.make_undumpable()
app = create_app(
    request_log=(log, "AMEX"),
    background=remote.attempts,
    validation_detail="INVALID_DATA",
)
app.include_router(remote.router)


def _safe_error_type(exc: BaseException) -> str:
    return type(exc).__name__



# ─── Accounts ───────────────────────────────────────────────────────────────


def _restore_cookies(raw: str) -> tuple[list[dict[str, Any]], str | None, dict[str, Any]]:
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
        if not isinstance(cookie, dict) or not isinstance(cookie.get("name"), str):
            raise HTTPException(status_code=400, detail="INVALID_DATA")
    # accountToken is absent from sessionState produced before this field
    # existed -- old, already-stored sessions must keep working.
    account_token = decoded.get("accountToken")
    if account_token is not None and not isinstance(account_token, str):
        account_token = None
    enrichment = decoded.get("enrichment")
    return cookies, account_token, enrichment if isinstance(enrichment, dict) else {}


def _decimal(value: Any, field: str) -> Decimal:
    try:
        return Decimal(str(value))
    except (InvalidOperation, TypeError) as exc:
        raise AmexFormatError(f"{field} was not a parseable number") from exc


class AmexFormatError(Exception):
    """The provider handed back JSON that no longer matches the shapes below."""


def _mask_digits(s: str) -> str:
    return re.sub(r"\d", "#", s or "")


def _masked_error_diagnostics(response: httpx.Response) -> str:
    """Best-effort, masked summary of an error body's shape -- key names and
    a digit-masked, truncated error message, never the full body."""
    try:
        body = response.json()
    except ValueError:
        return "body=<non-json>"
    if not isinstance(body, dict):
        return f"body_type={type(body).__name__}"
    keys = sorted(body.keys())[:10]
    message = None
    for field in ("message", "error", "errorCode", "code", "detail"):
        if isinstance(body.get(field), str):
            message = body[field]
            break
    summary = f"keys={keys}"
    if message:
        summary += f" message={_mask_digits(message)[:120]}"
    return summary


async def _get_json(client: httpx.AsyncClient, path: str) -> Any:
    response = await client.get(path)
    if response.status_code in (401, 403):
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    if response.status_code != 200:
        log.warning(
            "AMEX request failed (path=%s; status=%s; %s)",
            path.split("?")[0],
            response.status_code,
            _masked_error_diagnostics(response),
        )
        if response.status_code == 429 or response.status_code >= 500:
            raise upstream_unavailable(response.status_code, has_retry_after="retry-after" in response.headers, status_code=503)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    try:
        return response.json()
    except ValueError as exc:
        raise AmexFormatError("response body was not JSON") from exc


def _shape_summary(payload: Any) -> str:
    """Safe, value-free description of an unexpected payload's shape: root
    type, list length if a list, and (for the first dict found) sorted key
    names with value TYPES only -- nested dicts one level deep, key names
    only. Never includes any value, so it's safe to log at WARNING."""
    root_type = type(payload).__name__
    parts = [f"root_type={root_type}"]
    first: Any = payload
    if isinstance(payload, list):
        parts.append(f"list_len={len(payload)}")
        first = payload[0] if payload else None
    if isinstance(first, dict):
        key_types = []
        for key in sorted(first.keys()):
            value = first[key]
            if isinstance(value, dict):
                key_types.append(f"{key}:dict[{','.join(sorted(value.keys()))}]")
            else:
                key_types.append(f"{key}:{type(value).__name__}")
        parts.append("keys=" + ",".join(key_types))
    return " ".join(parts)


def _numeric_flag(value: Any) -> str | None:
    """Value-free flag for a numeric-looking value: 'num:nz' (non-zero) or
    'num:zero'. Returns None for anything that isn't int/float/bool or a
    string that parses as a number -- so a plain label/date/id is left out
    rather than misreported as zero."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return "num:nz" if value != 0 else "num:zero"
    if isinstance(value, str):
        try:
            return "num:nz" if float(value) != 0 else "num:zero"
        except ValueError:
            return None
    return None


def _entry_diagnostic_summary(entry: dict[str, Any]) -> str:
    """Safe, value-free description of a balance entry: for each key, either
    a numeric non-zero/zero flag, a bool value (never a secret), or the
    value's TYPE only. Dict values are recursed one level (key names/flags
    only, same rule) -- covers `extended_details` etc. Never includes an
    actual amount, date, id or string value."""
    parts = []
    for key in sorted(entry.keys()):
        value = entry[key]
        if isinstance(value, dict):
            nested = []
            for nested_key in sorted(value.keys()):
                nested_value = value[nested_key]
                flag = _numeric_flag(nested_value)
                if flag is not None:
                    nested.append(f"{nested_key}:{flag}")
                elif isinstance(nested_value, bool):
                    nested.append(f"{nested_key}:bool:{nested_value}")
                else:
                    nested.append(f"{nested_key}:{type(nested_value).__name__}")
            parts.append(f"{key}:dict[{','.join(nested)}]")
            continue
        flag = _numeric_flag(value)
        if flag is not None:
            parts.append(f"{key}:{flag}")
        elif isinstance(value, bool):
            parts.append(f"{key}:bool:{value}")
        else:
            parts.append(f"{key}:{type(value).__name__}")
    return ",".join(parts)


def _unwrap_amount(value: Any) -> Any:
    """AMEX sometimes nests an amount as {'amount'|'value'|'total': x}
    instead of a bare number -- unwrap one level if so."""
    if isinstance(value, dict):
        for key in ("amount", "value", "total"):
            if key in value:
                return value[key]
        return None
    return value


def _first(entry: dict[str, Any], *keys: str) -> Any:
    for key in keys:
        if entry.get(key) is not None:
            return entry[key]
    return None


def _parse_balance(payload: Any, account_token: str | None = None) -> dict[str, Any]:
    if isinstance(payload, list):
        accounts = payload
    elif isinstance(payload, dict):
        accounts = payload.get("accounts") or payload.get("financialAccountSummaries") or payload.get("balances")
        if not isinstance(accounts, list):
            raise AmexFormatError(f"balances payload had unexpected shape ({_shape_summary(payload)})")
    else:
        raise AmexFormatError(f"balances payload had unexpected shape ({_shape_summary(payload)})")
    if not accounts:
        raise AmexFormatError("balances payload carried no accounts")

    entry = None
    if account_token:
        for candidate in accounts:
            if not isinstance(candidate, dict):
                continue
            candidate_token = _first(candidate, "accountToken", "account_token")
            if candidate_token is not None and str(candidate_token) == str(account_token):
                entry = candidate
                break
    if entry is None:
        entry = accounts[0]
    if not isinstance(entry, dict):
        raise AmexFormatError(f"balances account entry was not an object ({_shape_summary(payload)})")

    statement_balance = _unwrap_amount(
        _first(entry, "statementBalance", "statement_balance_amount", "statement_balance")
    )

    if entry.get("statement_balance_amount") is not None or entry.get("total_debits_balance_amount") is not None:
        statement_amt = statement_balance if statement_balance is not None else 0
        debits_amt = _unwrap_amount(entry.get("total_debits_balance_amount"))
        debits_amt = debits_amt if debits_amt is not None else 0
        credits_amt = _unwrap_amount(entry.get("total_payments_credits_amount"))
        credits_amt = credits_amt if credits_amt is not None else 0
        remaining_amt = _unwrap_amount(entry.get("remaining_statement_balance_amount"))
        if remaining_amt is not None:
            # remaining_statement_balance_amount is the statement balance
            # AFTER payments/credits are netted in. The credits it already
            # absorbed are statement - remaining; only the rest of
            # total_payments_credits_amount is still unapplied. When credits
            # are fully reflected in remaining this equals the legacy
            # statement + debits - credits. It differs only when the statement
            # was reduced by something not counted in
            # total_payments_credits_amount (e.g. a direct debit, issue #196),
            # which the legacy formula would subtract twice. Credits beyond
            # the statement (overpayment/refund) still reduce the debt.
            current_balance_key = (
                "remaining_statement_balance_amount+total_debits_balance_amount"
                "-unapplied_credits"
            )
            remaining_dec = _decimal(remaining_amt, "remaining_statement_balance_amount")
            if statement_balance is None:
                # Without a statement balance nothing can be proven applied:
                # keep the whole amount owed instead of cancelling it.
                applied = Decimal(0)
            else:
                applied = _decimal(statement_amt, "statement_balance_amount") - remaining_dec
            unapplied = max(
                Decimal(0),
                _decimal(credits_amt, "total_payments_credits_amount") - applied,
            )
            current_balance = (
                remaining_dec
                + _decimal(debits_amt, "total_debits_balance_amount")
                - unapplied
            )
        else:
            # Legacy fallback for entries without remaining_statement_balance_amount.
            current_balance_key = (
                "statement_balance_amount+total_debits_balance_amount-total_payments_credits_amount"
            )
            current_balance = (
                _decimal(statement_amt, "statement_balance_amount")
                + _decimal(debits_amt, "total_debits_balance_amount")
                - _decimal(credits_amt, "total_payments_credits_amount")
            )
    else:
        current_balance_keys = (
            "totalBalance", "total_balance_amount", "total_balance",
            "currentBalance", "current_balance", "balance",
        )
        current_balance_key = next((k for k in current_balance_keys if entry.get(k) is not None), None)
        current_balance = _unwrap_amount(_first(entry, *current_balance_keys))
        if current_balance is None:
            raise AmexFormatError(f"balances entry carried no balance ({_shape_summary(payload)})")

    log.info(
        "AMEX balance entry diagnostic (current_balance_key=%s; %s)",
        current_balance_key,
        _entry_diagnostic_summary(entry),
    )

    minimum_payment = _unwrap_amount(
        _first(entry, "minimumPaymentDue", "minimum_payment_due", "minimum_payment_due_amount")
    )
    rewards_balance = _unwrap_amount(_first(entry, "rewardsBalance", "rewards_balance"))
    entry_token = _first(entry, "accountToken", "account_token")

    return {
        "externalId": str(entry_token or _first(entry, "accountId", "account_id") or "amex_card"),
        "name": _first(entry, "productDescription", "accountName", "product_description", "product_name")
        or "American Express",
        # AMEX reports what is owed as a positive figure; Picsou's convention
        # for a liability is negative.
        "balanceEur": -_decimal(current_balance, "balance"),
        "statementBalance": (
            _decimal(statement_balance, "statementBalance") if statement_balance is not None else None
        ),
        "amountDue": (
            _decimal(_unwrap_amount(entry.get("remaining_statement_balance_amount")), "amountDue")
            if entry.get("remaining_statement_balance_amount") is not None else None
        ),
        "dueDate": _first(entry, "payment_due_date", "due_date", "paymentDueDate"),
        "minimumPayment": (
            _decimal(minimum_payment, "minimumPayment") if minimum_payment is not None else None
        ),
        "rewardPoints": int(rewards_balance) if rewards_balance is not None else None,
        "accountToken": entry_token,
    }


def _normalize_category(value: Any) -> str | None:
    if isinstance(value, str):
        return value
    if isinstance(value, dict):
        for key in ("category_name", "categoryName", "name", "subcategory_name", "subcategoryName", "category"):
            candidate = value.get(key)
            if isinstance(candidate, str) and candidate:
                return candidate
    return None


def _parse_transactions(
    payload: Any, log_label: str = "posted", status_default: str | None = None
) -> list[dict[str, Any]]:
    root_type = type(payload).__name__
    if isinstance(payload, dict):
        raw = payload.get("transactions") or []
        root_keys = sorted(payload.keys())
    elif isinstance(payload, list):
        raw = payload
        root_keys = None
    else:
        raise AmexFormatError("transactions payload had an unexpected root type")
    if not isinstance(raw, list):
        raise AmexFormatError("transactions payload's transaction list was not an array")

    transactions: list[dict[str, Any]] = []
    skipped_missing_date = 0
    skipped_missing_description = 0
    skipped_missing_amount = 0
    for index, entry in enumerate(raw):
        if not isinstance(entry, dict):
            raise AmexFormatError(f"transaction entry {index} was not an object")
        extended_details = entry.get("extendedDetails") or entry.get("extended_details")
        extended_details = extended_details if isinstance(extended_details, dict) else {}
        merchant = extended_details.get("merchant")
        merchant_name = merchant.get("name") if isinstance(merchant, dict) else None
        category = _normalize_category(extended_details.get("category"))
        if category is None:
            category = _normalize_category(entry.get("category"))

        date = _first(entry, "chargeDate", "charge_date", "date", "transactionDate")
        description = _first(entry, "description") or merchant_name
        amount = _unwrap_amount(_first(entry, "amount", "billingAmount", "billing_amount"))
        if not date:
            skipped_missing_date += 1
            continue
        if not description:
            skipped_missing_description += 1
            continue
        if amount is None:
            skipped_missing_amount += 1
            continue
        transactions.append(
            {
                "date": str(date)[:10],
                "description": str(description),
                "amount": -_decimal(amount, "transaction amount"),
                # The feed the row came from decides its status: the backend deletes only
                # rows it stored as pending, so AMEX's own field must not relabel them.
                "status": status_default or entry.get("status"),
                "category": category,
                "identifier": entry.get("identifier"),
            }
        )

    first_shape = _shape_summary(raw) if raw else "root_type=NoneType"
    first_category_shape = "none"
    if raw and isinstance(raw[0], dict):
        first_details = raw[0].get("extendedDetails") or raw[0].get("extended_details")
        first_category = first_details.get("category") if isinstance(first_details, dict) else None
        if isinstance(first_category, dict):
            first_category_shape = "dict[" + ",".join(
                f"{key}:{type(value).__name__}" for key, value in sorted(first_category.items())
            ) + "]"
    log.info(
        "AMEX transactions diagnostic (label=%s; root_type=%s; root_keys=%s; raw_len=%s; "
        "parsed_count=%s; first_entry=[%s]; first_category=%s; skipped_missing_date=%s; "
        "skipped_missing_description=%s; skipped_missing_amount=%s)",
        log_label,
        root_type,
        root_keys,
        len(raw),
        len(transactions),
        first_shape,
        first_category_shape,
        skipped_missing_date,
        skipped_missing_description,
        skipped_missing_amount,
    )
    return transactions


def _merge_transactions(
    posted: list[dict[str, Any]], pending: list[dict[str, Any]]
) -> list[dict[str, Any]]:
    """Concatenates posted and pending transactions, deduping by
    `identifier` when the same transaction appears in both (posted wins,
    since it reflects the settled state). The `identifier` key used only
    for dedup is stripped before returning -- TransactionPayload doesn't
    carry it."""
    seen_identifiers = {t["identifier"] for t in posted if t.get("identifier") is not None}
    merged = list(posted) + [
        t for t in pending if t.get("identifier") is None or t["identifier"] not in seen_identifiers
    ]
    return [{k: v for k, v in t.items() if k != "identifier"} for t in merged]


def _parse_dashboard_enrichment(payload: Any) -> tuple[str | None, int | None]:
    due_date = None
    points = None
    date_keys = {"payment_due_date", "due_date", "paymentduedate", "duedate", "direct_debit_date", "directdebitdate", "nextdebitdate"}
    point_keys = {"points_balance", "reward_points", "rewards_points", "loyalty_balance"}
    date_pattern = re.compile(r"^\d{4}-\d{2}-\d{2}")
    def walk(value: Any) -> None:
        nonlocal due_date, points
        if isinstance(value, dict):
            for key, child in value.items():
                normalized = key.lower().replace("-", "_")
                if due_date is None and (normalized in date_keys or normalized.replace("_", "") in date_keys):
                    if isinstance(child, str) and date_pattern.match(child):
                        due_date = child[:10]
                if points is None and normalized in point_keys and isinstance(child, (int, float)):
                    points = int(child)
                walk(child)
        elif isinstance(value, list):
            for child in value:
                walk(child)
    walk(payload)
    return due_date, points


def _parse_loyalty_earned(payload: Any) -> int | None:
    if not isinstance(payload, dict) or not isinstance(payload.get("totals"), list):
        return None
    for item in payload["totals"]:
        if not isinstance(item, dict) or item.get("type") != "EARNED":
            continue
        total = item.get("total")
        value = total.get("value") if isinstance(total, dict) else None
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            return None
        return int(value)
    return None


def _parse_scheduled_due_date(payload: Any, account_token: str | None = None) -> str | None:
    if not isinstance(payload, list):
        return None
    entries = [entry for entry in payload if isinstance(entry, dict)]
    entry = next((item for item in entries if account_token and str(item.get("account_token")) == str(account_token)), None)
    if entry is None and len(entries) == 1 and len(payload) == 1:
        entry = entries[0]
    if entry is None:
        return None
    for group, key in (("direct_debit_details", "direct_debit_date"), ("payment_due_details", "payment_due_date")):
        details = entry.get(group)
        value = details.get(key) if isinstance(details, dict) else None
        if isinstance(value, str) and re.match(r"^\d{4}-\d{2}-\d{2}", value):
            return value[:10]
    return None


async def _collect_accounts(client: httpx.AsyncClient, account_token: str | None = None, enrichment: dict[str, Any] | None = None, history: bool = False,
                            on_balance: Callable[[], None] | None = None) -> list[AccountPayload]:
    balance_json = await _get_json(client, BALANCES_PATH)
    account = _parse_balance(balance_json, account_token)
    if on_balance:
        on_balance()
    enrichment = enrichment or {}
    account["dueDate"] = account.get("dueDate") or enrichment.get("dueDate")
    account["rewardPoints"] = account.get("rewardPoints") if account.get("rewardPoints") is not None else enrichment.get("rewardPoints")

    try:
        payments = await _get_json(client, "/api/servicing/v1/financials/payments?status=scheduled")
        scheduled_due = _parse_scheduled_due_date(payments, account_token)
        if scheduled_due:
            account["dueDate"] = scheduled_due
    except HTTPException as exc:
        if exc.detail == "SESSION_EXPIRED":
            raise
        log.info("AMEX scheduled-payments fetch failed (status=%s)", exc.status_code)
    except AmexFormatError:
        log.info("AMEX scheduled-payments response rejected")
    except httpx.HTTPError as exc:
        log.info("AMEX scheduled-payments fetch failed (error=%s)", type(exc).__name__)

    async def fetch_transactions(status: str) -> list[dict[str, Any]]:
        # Older AMEX clients may honor only limit; newer ones also honor beforeDate.
        limit = 1000 if history else TRANSACTION_PAGE_SIZE
        params = f"limit={limit}&status={status}&extended_details=merchant,category"
        if history:
            params += "&beforeDate=1900-01-01"
        payload = await _get_json(client, f"{TRANSACTIONS_PATH}?{params}")
        return _parse_transactions(payload, log_label=status, status_default=status)

    posted_transactions = await fetch_transactions("posted")
    pending_transactions: list[dict[str, Any]] = []
    pending_complete = False
    try:
        pending_transactions = await fetch_transactions("pending")
        pending_complete = True
    except HTTPException as exc:
        log.info("AMEX pending-transactions fetch failed (status=%s)", exc.status_code)
    except AmexFormatError:
        log.info("AMEX pending-transactions response rejected")
    except httpx.HTTPError as exc:
        log.info("AMEX pending-transactions fetch failed (error=%s)", type(exc).__name__)

    transactions = _merge_transactions(posted_transactions, pending_transactions)

    account.pop("accountToken", None)
    account["dueDate"] = account.get("dueDate") or None

    account["transactions"] = transactions
    account["pendingComplete"] = pending_complete
    account["snapshotComplete"] = True
    return [AccountPayload.model_validate(account)]


class RenewedAccounts(BaseModel):
    accounts: list[AccountPayload]
    sessionState: str


@app.post("/accounts", response_model=list[AccountPayload] | RenewedAccounts | RenewalOnly)
async def accounts(req: AccountsRequest) -> list[AccountPayload] | RenewedAccounts | RenewalOnly:
    cookies, account_token, enrichment = _restore_cookies(req.sessionState)
    client = _new_client(cookies, account_token)
    confirmed = None

    def on_balance() -> None:
        nonlocal confirmed
        # The balance confirms the session. A later optional payment or
        # transaction request may set an anonymous cookie even on failure.
        current = {(c.name, c.domain.lstrip("."), c.path): c.value for c in client.cookies.jar
                   if c.value and c.value.strip() and not c.is_expired()}
        state = json.loads(req.sessionState)
        for cookie in state["cookies"]:
            domain = (cookie.get("domain") or "").lstrip(".")
            if domain != "americanexpress.com" and not domain.endswith(".americanexpress.com"):
                continue
            key = (cookie["name"], domain, cookie.get("path") or "/")
            if key not in current:
                return
            cookie["value"] = current[key]
        if state["cookies"] != cookies:
            replacement = json.dumps(state, separators=(",", ":"))
            if len(replacement) <= 2_000_000:
                confirmed = replacement

    try:
        if not account_token:
            # Older sessionState predating token capture in /complete, or a
            # capture that failed at login time -- ask AMEX's member API for
            # it before the (account_token-gated) balances/transactions
            # calls below.
            member_json = await _get_json(client, MEMBER_PATH)
            account_token = _account_token_from_member_payload(member_json)
            log.info("AMEX account token discovered via member API token_found=%s", bool(account_token))
            if account_token:
                client.headers[ACCOUNT_TOKEN_HEADER] = account_token
        data = await _collect_accounts(client, account_token, enrichment, req.history, on_balance)
        if confirmed:
            return RenewedAccounts(accounts=data, sessionState=confirmed)
        return data
    except AmexFormatError:
        return renewal_or_raise(confirmed, HTTPException(502, "UPSTREAM_FORMAT_CHANGED"))
    except ValidationError:
        return renewal_or_raise(confirmed, HTTPException(502, "INVALID_DATA"))
    except HTTPException as exc:
        return renewal_or_raise(confirmed, exc)
    except httpx.HTTPError as exc:
        log.warning("AMEX accounts fetch failed error_type=%s", _safe_error_type(exc))
        return renewal_or_raise(confirmed, upstream_unavailable(exc, status_code=503))
    except Exception as exc:
        log.error("Unexpected AMEX accounts failure error_type=%s", _safe_error_type(exc))
        return renewal_or_raise(confirmed, HTTPException(500, "INTERNAL_ERROR"))
    finally:
        await client.aclose()
