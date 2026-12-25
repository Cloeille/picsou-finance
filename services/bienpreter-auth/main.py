"""Read-only BienPrêter authentication and portfolio sidecar.

BienPrêter (www.bienpreter.com) is a Symfony site with a classic HTML login form,
an e-mail second factor and an API Platform API (``/api/v2``). There is no
JavaScript challenge on the login pages, so plain ``httpx`` is enough -- no
browser is needed.

Auth flow:
  POST /initiate {email, password}
    → e-mail second factor: {processId, mfaRequired: true, mfaType: "EMAIL"}
    → no second factor (unlikely): {processId: null, mfaRequired: false, sessionState}
  POST /complete {processId, code}
    → {sessionState}
  POST /portfolio {sessionState}
    → a La Première Brique-shaped snapshot ({currency, loans, loansTotalEur,
      instalments, walletEur, walletOperations, walletReconciled,
      snapshotComplete, sessionState, pendingSubscriptions}) so the Rust
      connector can reuse the Première Brique import code.

Only the session cookies are returned to the backend; credentials, codes,
cookies and raw financial responses are never logged.

API details verified on the site (see state note, structure only):
  - GET /connexion -> form with hidden `_csrf_token`, `user_login[_token]`,
    fields `user_login[email]`, `user_login[password]`.
  - POST /connexion (form-urlencoded, follow redirects) -> /2fa or /u/...
  - GET /2fa -> hidden `two_factor_code[_token]`, field `two_factor_code[authCode]`.
  - API v2: /api/v2/user/me (`walletAmount`), /api/v2/dashboard,
    /api/v2/contracts/me (envelope `items{results,total,limit,page}`),
    /api/v2/contract-dues/me and /api/v2/operations (`results,total,...`).
    `Accept: application/ld+json`. Cookie `api-v2-token` alone authenticates
    the API; a 401 JSON means the session expired.

Known upstream quirks handled here:
  - `contract.capitalRemaining` repeats the account-wide capital on every
    contract, so capital repaid / remaining is computed from `contract-dues`.
  - `/api/v2/operations` has no stable id: `operationId` is a deterministic hash
    of the operation's visible fields.
  - The sum of the API operations does not always match `walletAmount`:
    `walletReconciled` reports the exact (cent) comparison and the backend
    decides whether to trust the operations; nothing is invented.
"""

import hashlib
import json
import re
import time
import unicodedata
import uuid
from collections import defaultdict
from datetime import date, datetime, timezone
from decimal import Decimal, InvalidOperation
from html.parser import HTMLParser
from typing import Any, Literal
from zoneinfo import ZoneInfo

import httpx
from fastapi import HTTPException
from picsou_sidecar import (
    PendingStore,
    configure_logging,
    create_app,
    otp_field_detail,
    safe,
    upstream_unavailable,
)
from pydantic import BaseModel, ConfigDict, Field, SecretStr, ValidationError

# httpx logs every request URL at INFO; quiet it like the other browserless sidecars.
log = configure_logging("bienpreter-auth", quiet=("httpx", "httpcore"))

BASE_URL = "https://www.bienpreter.com"
LOGIN_PATH = "/connexion"
MFA_PATH = "/2fa"
API_PREFIX = "/api/v2"
USER_ME_PATH = "/api/v2/user/me"
DASHBOARD_PATH = "/api/v2/dashboard"
CONTRACTS_PATH = "/api/v2/contracts/me"
CONTRACT_DUES_PATH = "/api/v2/contract-dues/me"
OPERATIONS_PATH = "/api/v2/operations"

USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36"
)
REQUEST_TIMEOUT_SECONDS = 30.0
PENDING_TTL_SECONDS = 600
PENDING_SWEEP_SECONDS = 30
MAX_PENDING = 16

PAGE_LIMIT = 100
MAX_PAGES = 1000
NAME_MAX = 200
STATUS_MAX = 60
LABEL_MAX = 200
ID_MAX = 64
OPERATION_ID_MAX = 64

CENT = Decimal("0.01")
ZERO = Decimal("0.00")
PARIS = ZoneInfo("Europe/Paris")

# The Rust history rebuild tolerates the same 5-cent walk-back opening gap.
WALLET_TOLERANCE = Decimal("0.05")

API_HEADERS = {"Accept": "application/ld+json"}
# The site mints the API v2 cookie from the web session through this XHR
# endpoint (see its frontend api.js): PHPSESSID alone is not enough.
API_TOKEN_PATH = "/api-token-from-session"

# LPB wallet operation kinds accepted by the Première Brique Rust connector.
WalletKind = Literal[
    "SUBSCRIPTION",
    "SUBSCRIPTION_CANCELLED",
    "REPAYMENT",
    "CSG_CRDS",
    "INCOME_TAX",
    "TOP_UP",
    "WALLET_INTEREST",
    "GIFT_CODE",
    "WITHDRAWAL",
    "OTHER",
]

# ─── contract ────────────────────────────────────────────────────────────────


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    email: str = Field(min_length=3, max_length=254, repr=False)
    password: SecretStr = Field(min_length=1, max_length=200, repr=False)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=100)
    code: str = Field(pattern=r"^[0-9]{4,10}$", repr=False)


class SessionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000, repr=False)


class InitiateResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str | None
    mfaRequired: bool
    mfaType: str | None
    sessionState: str | None


class SessionResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str


class LoanPayload(BaseModel):
    """Both the lines' `Loan` (sync.rs) and the detail `SidecarLoan` (loans.rs)."""

    model_config = ConfigDict(extra="forbid")

    loanId: str = Field(min_length=1, max_length=ID_MAX)
    kind: Literal["OPERATION", "RENTAL"]
    name: str = Field(min_length=1, max_length=NAME_MAX)
    status: str = Field(min_length=1, max_length=STATUS_MAX)
    collectedOn: date | None
    maturityOn: date | None
    ratePercent: Decimal | None
    investedEur: Decimal = Field(ge=0)
    capitalRepaidEur: Decimal = Field(ge=0)
    valueEur: Decimal = Field(ge=0)
    repaid: bool
    late: bool


class InstalmentPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    project: str = Field(min_length=1, max_length=NAME_MAX)
    kind: Literal["OPERATION", "RENTAL"]
    number: int | None = Field(default=None, ge=0)
    status: str = Field(min_length=1, max_length=STATUS_MAX)
    paid: bool
    dueOn: date | None
    paidOn: date | None
    amountEur: Decimal | None
    capitalOwedBeforeEur: Decimal | None
    interestEur: Decimal | None
    capitalEur: Decimal | None
    bonusEur: Decimal | None
    penaltyEur: Decimal | None
    extended: bool


class WalletOperationPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    operationId: str = Field(min_length=1, max_length=OPERATION_ID_MAX)
    kind: WalletKind
    label: str = Field(min_length=1, max_length=LABEL_MAX)
    project: str | None = Field(default=None, max_length=NAME_MAX)
    instalmentNumber: int | None = Field(default=None, ge=0)
    method: str | None = Field(default=None, max_length=STATUS_MAX)
    amountEur: Decimal
    status: str = Field(min_length=1, max_length=STATUS_MAX)
    succeeded: bool
    executedAt: datetime


class PendingSubscriptionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    project: str = Field(min_length=1, max_length=NAME_MAX)
    amountEur: Decimal = Field(gt=0)
    subscribedAt: datetime
    operationIds: list[str]


class PortfolioPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    currency: Literal["EUR"]
    loans: list[LoanPayload]
    loansTotalEur: Decimal = Field(ge=0)
    instalments: list[InstalmentPayload]
    walletEur: Decimal = Field(ge=0)
    walletOperations: list[WalletOperationPayload]
    walletOperationsTotalEur: Decimal
    walletReconciled: bool
    pendingSubscriptions: list[PendingSubscriptionPayload] | None = None
    snapshotComplete: bool
    sessionState: str


# ─── errors / HTML parsing ───────────────────────────────────────────────────


class PortfolioFormatError(Exception):
    """An upstream payload this sidecar cannot trust; `code` is the detail."""

    def __init__(self, code: str = "UPSTREAM_FORMAT_CHANGED") -> None:
        super().__init__(code)
        self.code = code


class _InputParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.names: set[str] = set()
        self.values: dict[str, str] = {}

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag != "input":
            return
        attributes = dict(attrs)
        name = attributes.get("name")
        if not name:
            return
        self.names.add(name)
        self.values[name] = attributes.get("value") or ""


def _parse_inputs(text: str) -> _InputParser:
    parser = _InputParser()
    parser.feed(text)
    parser.close()
    return parser


def _login_form_present(text: str) -> bool:
    names = _parse_inputs(text).names
    return "user_login[email]" in names and "user_login[password]" in names


def _two_factor_form_present(text: str) -> bool:
    return "two_factor_code[authCode]" in _parse_inputs(text).names


# ─── pending second factors ──────────────────────────────────────────────────


async def _check_request_origin(request: httpx.Request) -> None:
    """Keep every request (redirects included) on the fixed BienPrêter origin.

    Never log a rejected URL: it may carry credentials, an OTP or a cookie.
    """
    url = request.url
    if (
        url.scheme != "https"
        or url.host != "www.bienpreter.com"
        or url.port not in (None, 443)
        or url.username
        or url.password
    ):
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")


def _new_client() -> httpx.AsyncClient:
    return httpx.AsyncClient(
        base_url=BASE_URL,
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS),
        follow_redirects=True,
        max_redirects=5,
        event_hooks={"request": [_check_request_origin]},
        headers={
            "User-Agent": USER_AGENT,
            "Accept-Language": "fr-FR,fr;q=0.9",
        },
    )


async def _dispose_pending_state(state: dict[str, Any]) -> None:
    client: httpx.AsyncClient | None = state.get("client")
    if client is not None:
        try:
            await client.aclose()
        except Exception:  # pragma: no cover -- teardown must not raise
            log.debug("BienPrêter pending client close failed", exc_info=True)


_pending = PendingStore(
    dispose=_dispose_pending_state,
    log=log,
    ttl_seconds=PENDING_TTL_SECONDS,
    sweep_seconds=PENDING_SWEEP_SECONDS,
    max_size=MAX_PENDING,
)

# A malformed body must read as a 400: `otp_field_detail` answers INVALID_OTP
# when the offending field is the second-factor code, INVALID_DATA otherwise.
app = create_app(
    title="picsou-bienpreter-auth",
    request_log=(log, "BienPrêter"),
    background=_pending,
    validation_detail=otp_field_detail(),
)


# ─── session state ───────────────────────────────────────────────────────────


def _cookie_list(client: httpx.AsyncClient) -> list[dict[str, str]]:
    """The first-party cookies of a session, in a stable JSON-able shape."""
    cookies: list[dict[str, str]] = []
    for cookie in client.cookies.jar:
        domain = cookie.domain or "www.bienpreter.com"
        host = domain.lstrip(".").lower()
        if host != "bienpreter.com" and not host.endswith(".bienpreter.com"):
            continue
        cookies.append({
            "name": cookie.name,
            "value": cookie.value or "",
            "domain": domain,
            "path": cookie.path or "/",
        })
    return cookies


def _cookie_names(client: httpx.AsyncClient) -> list[str]:
    """Cookie metadata only (never values), for diagnosing session handoff."""
    return sorted(
        f"{c['name']}@{c['domain']}{c['path']}" for c in _cookie_list(client)
    )


def _encode_cookies(cookies: list[dict[str, str]]) -> str:
    return json.dumps({"cookies": cookies}, separators=(",", ":"), ensure_ascii=False)


def serialize_cookies(client: httpx.AsyncClient) -> str:
    cookies = _cookie_list(client)
    if not cookies:
        log.warning("BienPrêter session has no first-party cookie")
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return _encode_cookies(cookies)


def _decode_session(raw: str) -> list[dict[str, str]]:
    """Validate a sessionState and return its cookies; 400 when unusable."""
    try:
        payload = json.loads(raw)
    except (TypeError, json.JSONDecodeError) as exc:
        raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE") from exc
    if not isinstance(payload, dict) or not isinstance(payload.get("cookies"), list) or not payload["cookies"]:
        raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE")
    cookies: list[dict[str, str]] = []
    for item in payload["cookies"]:
        if not isinstance(item, dict):
            raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE")
        name = item.get("name")
        value = item.get("value")
        domain = item.get("domain", "www.bienpreter.com")
        path = item.get("path", "/")
        if (
            not isinstance(name, str)
            or not name
            or not isinstance(value, str)
            or not isinstance(domain, str)
            or not isinstance(path, str)
        ):
            raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE")
        cookies.append({
            "name": name,
            "value": value,
            "domain": domain or "www.bienpreter.com",
            "path": path or "/",
        })
    return cookies


def _restore_cookies(client: httpx.AsyncClient, cookies: list[dict[str, str]]) -> None:
    for cookie in cookies:
        client.cookies.set(
            cookie["name"], cookie["value"], domain=cookie["domain"], path=cookie["path"]
        )


# ─── HTTP helpers ────────────────────────────────────────────────────────────


def _path(response: httpx.Response) -> str:
    return response.url.path.rstrip("/") or "/"


def _authenticated_path(path: str) -> bool:
    return path == "/u" or path.startswith("/u/")


def _raise_for_upstream_status(response: httpx.Response) -> None:
    if response.status_code == 429:
        raise HTTPException(status_code=429, detail="RATE_LIMITED")
    if response.status_code >= 500:
        raise upstream_unavailable(
            response.status_code, has_retry_after="retry-after" in response.headers
        )


def _api_json(response: httpx.Response) -> Any:
    try:
        body = response.json()
    except ValueError as exc:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
    if not isinstance(body, (dict, list)):
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return body


def _has_api_token(client: httpx.AsyncClient) -> bool:
    return any(c["name"] == "api-v2-token" for c in _cookie_list(client))


async def _mint_api_token(client: httpx.AsyncClient) -> None:
    """Exchange the web session for the API v2 cookie (`api-v2-token`)."""
    response = await client.get(API_TOKEN_PATH)
    _raise_for_upstream_status(response)
    if response.status_code in (401, 403):
        log.warning("BienPrêter API token refused (status=%s)", response.status_code)
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    if response.status_code not in (200, 204):
        log.warning("BienPrêter API token request failed (status=%s)", response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    if not _has_api_token(client):
        log.warning("BienPrêter API token response carried no api-v2-token cookie")
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


async def _api_get(
    client: httpx.AsyncClient, path: str, params: dict[str, Any] | None = None
) -> Any:
    response = await client.get(path, params=params, headers=API_HEADERS)
    if response.status_code == 401:
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    _raise_for_upstream_status(response)
    if response.status_code != 200:
        log.warning("BienPrêter API read failed (path=%s; status=%s)", safe(path, 120), response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return _api_json(response)


def _page_parts(body: Any, *, nested: bool) -> tuple[list[Any], int]:
    if not isinstance(body, dict):
        raise PortfolioFormatError()
    container = body.get("items") if nested else body
    if not isinstance(container, dict):
        raise PortfolioFormatError()
    results = container.get("results")
    total = _int_value(container.get("total"))
    if not isinstance(results, list) or total < 0:
        raise PortfolioFormatError()
    return results, total


async def _fetch_all(client: httpx.AsyncClient, path: str, *, nested: bool) -> list[Any]:
    results: list[Any] = []
    total: int | None = None
    page = 1
    while True:
        body = await _api_get(client, path, {"limit": PAGE_LIMIT, "page": page})
        try:
            page_results, page_total = _page_parts(body, nested=nested)
        except PortfolioFormatError as exc:
            log.warning("BienPrêter pagination envelope changed (path=%s)", safe(path, 120))
            raise HTTPException(status_code=502, detail=exc.code) from exc
        if total is None:
            total = page_total
        elif page_total != total:
            log.warning("BienPrêter pagination total changed mid-read (path=%s)", safe(path, 120))
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        results.extend(page_results)
        if len(results) >= total:
            break
        if not page_results:
            log.warning("BienPrêter pagination ended early (path=%s)", safe(path, 120))
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        page += 1
        if page > MAX_PAGES:
            log.warning("BienPrêter pagination exceeded its page bound (path=%s)", safe(path, 120))
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    if len(results) != total:
        log.warning("BienPrêter pagination count mismatch (path=%s)", safe(path, 120))
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return results


# ─── value parsing ───────────────────────────────────────────────────────────


def _fold(value: str) -> str:
    decomposed = unicodedata.normalize("NFD", value)
    without_marks = "".join(c for c in decomposed if unicodedata.category(c) != "Mn")
    return " ".join(without_marks.casefold().split())


def project_key(name: str) -> str:
    """A project key matching the Rust connector's `project_key` (NFC, alnum, spaces)."""
    composed = unicodedata.normalize("NFC", name)
    kept = "".join(c for c in composed if c.isalnum() or c.isspace())
    return " ".join(kept.casefold().split())


def _int_value(value: Any) -> int:
    if isinstance(value, bool):
        raise PortfolioFormatError()
    if isinstance(value, int):
        return value
    if isinstance(value, float) and value.is_integer():
        return int(value)
    if isinstance(value, str) and re.fullmatch(r"-?[0-9]+", value.strip()):
        return int(value.strip())
    raise PortfolioFormatError()


def _identifier(value: Any) -> str:
    if isinstance(value, bool) or value is None:
        raise PortfolioFormatError()
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float) and value.is_integer():
        return str(int(value))
    if isinstance(value, str) and value.strip():
        return value.strip()
    raise PortfolioFormatError()


def _required_text(value: Any, *, max_length: int) -> str:
    if not isinstance(value, str) or not value.strip():
        raise PortfolioFormatError()
    return value.strip()[:max_length]


def _decimal(
    value: Any,
    *,
    places: int | None = None,
    minimum: Decimal | None = None,
) -> Decimal:
    if isinstance(value, bool) or not isinstance(value, (int, float, str)):
        raise PortfolioFormatError()
    try:
        number = Decimal(str(value))
    except (InvalidOperation, ValueError):
        raise PortfolioFormatError() from None
    if not number.is_finite():
        raise PortfolioFormatError()
    if places is not None:
        try:
            number = number.quantize(Decimal(1).scaleb(-places))
        except InvalidOperation:
            raise PortfolioFormatError() from None
    if minimum is not None and number < minimum:
        raise PortfolioFormatError("INVALID_DATA")
    return number


def _money(value: Any, *, required: bool = True) -> Decimal | None:
    if value is None:
        if required:
            raise PortfolioFormatError()
        return None
    return _decimal(value, places=2)


def _optional_money(value: Any) -> Decimal | None:
    return _money(value, required=False)


def _date_value(value: Any, *, required: bool = False) -> date | None:
    if value is None:
        if required:
            raise PortfolioFormatError()
        return None
    if not isinstance(value, str) or not value.strip():
        if required:
            raise PortfolioFormatError()
        return None
    text = value.strip()
    prefix = re.match(r"^(\d{4}-\d{2}-\d{2})", text)
    try:
        if prefix:
            return date.fromisoformat(prefix.group(1))
        return datetime.fromisoformat(text.replace("Z", "+00:00")).date()
    except ValueError:
        raise PortfolioFormatError() from None


def _datetime_value(value: Any) -> datetime:
    if not isinstance(value, str) or not value.strip():
        raise PortfolioFormatError()
    try:
        parsed = datetime.fromisoformat(value.strip().replace("Z", "+00:00"))
    except ValueError:
        raise PortfolioFormatError() from None
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=PARIS)
    return parsed


# ─── portfolio parsing / LPB-compatible mapping ──────────────────────────────


def _parse_contracts(raw: list[Any]) -> list[dict[str, Any]]:
    contracts: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for item in raw:
        if not isinstance(item, dict):
            raise PortfolioFormatError()
        contract_id = _identifier(item.get("id"))
        if contract_id in seen_ids:
            raise PortfolioFormatError()
        seen_ids.add(contract_id)
        amount = _money(item.get("amount"))
        assert amount is not None
        if amount < ZERO:
            raise PortfolioFormatError("INVALID_DATA")
        project = item.get("project")
        if not isinstance(project, dict):
            raise PortfolioFormatError()
        name = _required_text(project.get("title"), max_length=NAME_MAX)
        status_value = _int_value(item.get("statusValue"))
        status_label = _required_text(item.get("statusLabel"), max_length=STATUS_MAX)
        reference = item.get("reference")
        if reference is not None and not isinstance(reference, str):
            raise PortfolioFormatError()
        rate_raw = item.get("effectiveRefundRate")
        if rate_raw is None:
            rate_raw = item.get("refundRate")
        rate = (
            _decimal(rate_raw, places=4, minimum=Decimal("0"))
            if rate_raw is not None
            else None
        )
        created_at = item.get("createdAt")
        collected_on = _date_value(created_at) if created_at is not None else None
        contracts.append({
            "id": contract_id,
            "reference": (reference or "").strip(),
            "name": name,
            "amount": amount,
            "statusValue": status_value,
            "statusLabel": status_label,
            "ratePercent": rate,
            "collectedOn": collected_on,
        })
    return contracts


def _assign_loan_ids(contracts: list[dict[str, Any]]) -> None:
    """One stable loanId per contract: its reference (or contract-<id>), made unique."""
    seen: set[str] = set()
    for index, contract in enumerate(contracts):
        base = contract["reference"] or f"contract-{contract['id']}"
        candidate = base if len(base) <= ID_MAX else hashlib.sha256(base.encode()).hexdigest()[:24]
        if candidate in seen:
            candidate = hashlib.sha256(
                f"{base}|{contract['id']}|{index}".encode()
            ).hexdigest()[:24]
        while candidate in seen:
            candidate = hashlib.sha256(f"{candidate}|{index}".encode()).hexdigest()[:24]
        seen.add(candidate)
        contract["loanId"] = candidate


def _parse_dues(raw: list[Any]) -> list[dict[str, Any]]:
    dues: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for item in raw:
        if not isinstance(item, dict):
            raise PortfolioFormatError()
        due_id = _identifier(item.get("id"))
        if due_id in seen_ids:
            raise PortfolioFormatError()
        seen_ids.add(due_id)
        contract_id = _identifier(item.get("contractId"))
        capital = _money(item.get("capitalAmount"))
        interest = _money(item.get("interestAmount"))
        assert capital is not None and interest is not None
        status = _int_value(item.get("status"))
        status_label = _required_text(item.get("statusLabel"), max_length=STATUS_MAX)
        due_on = _date_value(item.get("date"))
        time_raw = item.get("time")
        time_value = _int_value(time_raw) if isinstance(time_raw, (int, float)) and not isinstance(time_raw, bool) else 0
        paid = status == 2 or _fold(status_label) in ("versee", "verse")
        dues.append({
            "id": due_id,
            "contractId": contract_id,
            "dueOn": due_on,
            "capital": capital,
            "interest": interest,
            "status": status,
            "statusLabel": status_label,
            "paid": paid,
            "time": time_value,
        })
    return dues


def _due_sort_key(due: dict[str, Any]) -> tuple:
    due_on = due["dueOn"]
    id_number = int(due["id"]) if due["id"].isdigit() else 0
    if due_on is None:
        return (1, date.max, due["time"], id_number, due["id"])
    return (0, due_on, due["time"], id_number, due["id"])


def _parse_operations(raw: list[Any]) -> list[dict[str, Any]]:
    operations: list[dict[str, Any]] = []
    for item in raw:
        if not isinstance(item, dict):
            raise PortfolioFormatError()
        operation_type = _required_text(item.get("type"), max_length=LABEL_MAX)
        amount = _money(item.get("amount"))
        assert amount is not None
        executed_at = _datetime_value(item.get("date"))
        project_raw = item.get("project")
        title_raw = item.get("title")
        subtitle_raw = item.get("subtitle")
        for value in (project_raw, title_raw, subtitle_raw):
            if value is not None and not isinstance(value, str):
                raise PortfolioFormatError()
        operations.append({
            "type": operation_type,
            "amount": amount,
            "executedAt": executed_at,
            "project": (project_raw or "").strip(),
            "title": (title_raw or "").strip(),
            "subtitle": (subtitle_raw or "").strip(),
        })
    return operations


def map_wallet_kind(operation_type: str, title: str = "", subtitle: str = "") -> str:
    """Map BienPrêter's localized operation type to an LPB wallet kind.

    The API has no stable code, only a French label, so the mapping is textual.
    Documented choices:
      - Dépôt de fonds -> TOP_UP
      - Intention de prêt acceptée -> SUBSCRIPTION
      - Collecte annulée / Intention de prêt remboursée -> SUBSCRIPTION_CANCELLED
      - Remboursement mensuel / anticipé -> REPAYMENT
      - Prélèvements fiscaux -> CSG_CRDS by default; INCOME_TAX when the
        title/subtitle names the impôt sur le revenu ("IR", "impôt")
      - Bonus -> WALLET_INTEREST (LPB's income kind; there is no BONUS kind)
      - Retrait -> WITHDRAWAL
      - BP Flex / Frais / anything unknown -> OTHER
    """
    text = _fold(operation_type)
    detail = _fold(f"{title} {subtitle}")

    if (
        "collecte annulee" in text
        or "annulation" in text
        or "souscription annulee" in text
        or "intention de pret remboursee" in text
        or "remboursement de la souscription" in text
    ):
        return "SUBSCRIPTION_CANCELLED"
    if "depot" in text and ("fonds" in text or "compte" in text):
        return "TOP_UP"
    if "intention de pret" in text or "souscription" in text:
        return "SUBSCRIPTION"
    if "remboursement" in text:
        return "REPAYMENT"
    if "prelevement" in text or "prelevements" in text or "fiscal" in text:
        if "csg" in detail or "crds" in detail or "csg" in text or "crds" in text:
            return "CSG_CRDS"
        if (
            re.search(r"\bir\b", detail)
            or "impot" in detail
            or "revenu" in detail
            or re.search(r"\bir\b", text)
        ):
            return "INCOME_TAX"
        # "Prélèvements fiscaux" without a detail: CSG/CRDS is the default
        # withholding kind; both are TAX for the Rust connector.
        return "CSG_CRDS"
    if "csg" in text or "crds" in text:
        return "CSG_CRDS"
    if "impot" in text or "impots" in text:
        return "INCOME_TAX"
    if "bonus" in text or "interet" in text:
        return "WALLET_INTEREST"
    if "retrait" in text:
        return "WITHDRAWAL"
    if "frais" in text or "taxe" in text:
        return "OTHER"
    if "bp flex" in text or "bp-flex" in text or "bpflex" in text:
        return "OTHER"
    return "OTHER"


def _match_instalment(
    project: str,
    operation_date: date,
    amount: Decimal,
    instalments: list[dict[str, Any]],
) -> int | None:
    """The monthly instalment rank matching a repayment's project, amount and nearby date.

    Only an unambiguous exact-amount match on the same day (or within five days,
    the usual payment jitter) is returned; anything else stays None rather than
    guessing a rank the Rust splitter would trust.
    """
    key = project_key(project)
    candidates = [
        inst
        for inst in instalments
        if project_key(inst["project"]) == key
        and inst.get("amountEur") is not None
        and inst["amountEur"] == amount
        and inst.get("dueOn") is not None
    ]
    if not candidates:
        return None
    same_day = [inst for inst in candidates if inst["dueOn"] == operation_date]
    if len(same_day) == 1:
        return same_day[0]["number"]
    if same_day:
        return None
    ranked = sorted(
        ((abs((inst["dueOn"] - operation_date).days), inst["number"]) for inst in candidates)
    )
    if not ranked or ranked[0][0] > 5:
        return None
    if len(ranked) > 1 and ranked[1][0] == ranked[0][0]:
        return None
    return ranked[0][1]


def _build_instalments_and_loans(
    contracts: list[dict[str, Any]], dues: list[dict[str, Any]]
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    by_contract: dict[str, list[dict[str, Any]]] = defaultdict(list)
    known_ids = {contract["id"] for contract in contracts}
    orphans = 0
    for due in dues:
        if due["contractId"] not in known_ids:
            orphans += 1
            continue
        by_contract[due["contractId"]].append(due)
    if orphans:
        log.warning("BienPrêter ignored %d due(s) without a matching contract", orphans)

    loans: list[dict[str, Any]] = []
    instalments: list[dict[str, Any]] = []
    for contract in contracts:
        invested = contract["amount"]
        repaid = contract["statusValue"] == 8
        contract_dues = sorted(by_contract.get(contract["id"], []), key=_due_sort_key)

        consumed = ZERO
        for number, due in enumerate(contract_dues, start=1):
            owed_before = (invested - consumed).quantize(CENT)
            if owed_before < ZERO:
                owed_before = ZERO
            capital = due["capital"]
            interest = due["interest"]
            total = (capital + interest).quantize(CENT)
            due_on = due["dueOn"]
            instalments.append({
                "project": contract["name"],
                "kind": "OPERATION",
                "number": number,
                "status": due["statusLabel"],
                "paid": due["paid"],
                "dueOn": due_on,
                "paidOn": due_on if due["paid"] else None,
                "amountEur": total,
                "capitalOwedBeforeEur": owed_before,
                "interestEur": interest,
                "capitalEur": capital,
                "bonusEur": None,
                "penaltyEur": None,
                "extended": False,
            })
            consumed += capital

        if contract_dues:
            unpaid_capital = sum(
                (due["capital"] for due in contract_dues if not due["paid"]), ZERO
            )
            repaid_capital = (invested - unpaid_capital).quantize(CENT)
            if repaid_capital < ZERO:
                repaid_capital = ZERO
            if repaid_capital > invested:
                repaid_capital = invested
        else:
            repaid_capital = invested if repaid else ZERO
        if repaid:
            repaid_capital = invested
        value = ZERO if repaid else (invested - repaid_capital)
        if value < ZERO:
            value = ZERO

        due_dates = [due["dueOn"] for due in contract_dues if due["dueOn"] is not None]
        maturity_on = max(due_dates) if due_dates else None

        loans.append({
            "loanId": contract["loanId"],
            "kind": "OPERATION",
            "name": contract["name"],
            "status": contract["statusLabel"],
            "collectedOn": contract["collectedOn"],
            "maturityOn": maturity_on,
            "ratePercent": contract["ratePercent"],
            "investedEur": invested,
            "capitalRepaidEur": repaid_capital,
            "valueEur": value,
            "repaid": repaid,
            "late": False,
        })
    return loans, instalments


def _wallet_operations(
    operations: list[dict[str, Any]],
    loans: list[dict[str, Any]],
    instalments: list[dict[str, Any]],
) -> list[dict[str, Any]]:
    project_names: dict[str, str] = {}
    for loan in loans:
        key = project_key(loan["name"])
        if key:
            project_names.setdefault(key, loan["name"])

    seen: dict[str, int] = {}
    mapped: list[dict[str, Any]] = []
    for operation in operations:
        operation_type = operation["type"]
        title = operation["title"]
        subtitle = operation["subtitle"]
        raw_project = operation["project"]
        project = None
        if raw_project:
            key = project_key(raw_project)
            project = project_names.get(key, raw_project)[:NAME_MAX]
        kind = map_wallet_kind(operation_type, title, subtitle)
        instalment_number = None
        if kind == "REPAYMENT" and _fold(operation_type).startswith("remboursement mensuel") and project:
            instalment_number = _match_instalment(
                project, operation["executedAt"].date(), operation["amount"], instalments
            )
        label_parts: list[str] = []
        for part in (operation_type, title, subtitle):
            if part and part not in label_parts:
                label_parts.append(part)
        label = " · ".join(label_parts)[:LABEL_MAX] or operation_type[:LABEL_MAX]

        executed_utc = operation["executedAt"].astimezone(timezone.utc)
        key = "|".join([
            operation_type,
            str(operation["amount"]),
            executed_utc.isoformat(),
            raw_project,
            title,
            subtitle,
        ])
        seen[key] = seen.get(key, 0) + 1
        operation_id = hashlib.sha256(f"{key}|{seen[key]}".encode()).hexdigest()[:24]
        mapped.append({
            "operationId": operation_id,
            "kind": kind,
            "label": label,
            "project": project,
            "instalmentNumber": instalment_number,
            "method": None,
            "amountEur": operation["amount"],
            "status": "Réussi",
            "succeeded": True,
            "executedAt": operation["executedAt"],
        })
    return mapped


def build_snapshot(
    contracts_raw: list[Any],
    dues_raw: list[Any],
    operations_raw: list[Any],
    wallet_eur: Decimal,
) -> dict[str, Any]:
    """Map the raw API v2 data to the La Première Brique-shaped snapshot."""
    contracts = _parse_contracts(contracts_raw)
    _assign_loan_ids(contracts)
    dues = _parse_dues(dues_raw)
    operations = _parse_operations(operations_raw)

    loans, instalments = _build_instalments_and_loans(contracts, dues)
    wallet_operations = _wallet_operations(operations, loans, instalments)

    loans_total = sum((loan["valueEur"] for loan in loans), ZERO)
    wallet_eur = wallet_eur.quantize(CENT)
    if wallet_eur < ZERO:
        raise PortfolioFormatError("INVALID_DATA")

    def gap_bucket(ops: list[dict[str, Any]]) -> tuple[str, str]:
        total = sum((op["amountEur"] for op in ops), ZERO)
        gap = abs(total - wallet_eur)
        magnitude = (
            "0" if gap == 0 else "<=0.05" if gap <= WALLET_TOLERANCE else
            "<=1" if gap <= 1 else "<=10" if gap <= 10 else
            "<=100" if gap <= 100 else "<=1000" if gap <= 1000 else
            "<=10000" if gap <= 10000 else ">10000"
        )
        side = "equal" if total == wallet_eur else ("above" if total > wallet_eur else "below")
        return magnitude, side

    tax_kinds = {"CSG_CRDS", "INCOME_TAX"}
    cash_kinds = {"TOP_UP", "SUBSCRIPTION", "SUBSCRIPTION_CANCELLED", "REPAYMENT"}
    candidate_filters: dict[str, Any] = {
        "all": lambda op: True,
        "without_csg_crds": lambda op: op["kind"] != "CSG_CRDS",
        "without_income_tax": lambda op: op["kind"] != "INCOME_TAX",
        "without_taxes": lambda op: op["kind"] not in tax_kinds,
        "without_cancelled": lambda op: op["kind"] != "SUBSCRIPTION_CANCELLED",
        "without_taxes_and_cancelled": lambda op: op["kind"] not in tax_kinds and op["kind"] != "SUBSCRIPTION_CANCELLED",
        "without_wallet_interest": lambda op: op["kind"] != "WALLET_INTEREST",
        "without_taxes_and_interest": lambda op: op["kind"] not in tax_kinds and op["kind"] != "WALLET_INTEREST",
        "cash_only": lambda op: op["kind"] in cash_kinds,
    }
    buckets = {
        name: "/".join(gap_bucket([op for op in wallet_operations if keep(op)]))
        for name, keep in candidate_filters.items()
    }
    chosen = next(
        (name for name, bucket in buckets.items() if bucket in ("0/equal", "<=0.05/equal", "0/below", "<=0.05/below", "0/above", "<=0.05/above")),
        "all",
    )
    if chosen != "all":
        wallet_operations = [op for op in wallet_operations if candidate_filters[chosen](op)]
    operations_total = sum((op["amountEur"] for op in wallet_operations), ZERO)
    gap = abs(operations_total - wallet_eur)
    reconciled = gap <= WALLET_TOLERANCE
    sign_counts: dict[str, dict[str, int]] = {}
    for op in wallet_operations:
        tally = sign_counts.setdefault(op["kind"], {"pos": 0, "neg": 0, "zero": 0})
        tally["pos" if op["amountEur"] > 0 else "neg" if op["amountEur"] < 0 else "zero"] += 1
    duplicate_keys = len(wallet_operations) - len({
        (op["kind"], str(op["amountEur"]), op["executedAt"], op["project"], op["label"])
        for op in wallet_operations
    })
    dates = sorted(op["executedAt"].date().isoformat()[:7] for op in wallet_operations)
    log.info(
        "BienPrêter wallet reconciliation: operations=%d reconciled=%s gap=%s chosen=%s buckets=%s signs=%s duplicates=%d first=%s last=%s",
        len(wallet_operations), reconciled, "/".join(gap_bucket(wallet_operations)),
        chosen, buckets, sign_counts, duplicate_keys,
        dates[0] if dates else None, dates[-1] if dates else None,
    )
    return {
        "currency": "EUR",
        "loans": loans,
        "loansTotalEur": loans_total,
        "instalments": instalments,
        "walletEur": wallet_eur,
        "walletOperations": wallet_operations,
        "walletOperationsTotalEur": operations_total,
        # A rounding gap within 5 cents is tolerated, as the Rust history
        # rebuild tolerates the same walk-back opening gap.
        "walletReconciled": reconciled,
        "pendingSubscriptions": None,
        "snapshotComplete": True,
    }


# ─── routes ──────────────────────────────────────────────────────────────────


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    """Sign in with the e-mail and password; parse the e-mail second-factor page."""
    await _pending.expire()
    client = _new_client()
    keep_client = False
    try:
        login_page = await client.get(LOGIN_PATH)
        _raise_for_upstream_status(login_page)
        if login_page.status_code != 200:
            log.warning("BienPrêter login page refused (status=%s)", login_page.status_code)
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        login_inputs = _parse_inputs(login_page.text)
        email_token = login_inputs.values.get("user_login[_token]")
        csrf_token = login_inputs.values.get("_csrf_token")
        if (
            not email_token
            or not csrf_token
            or "user_login[email]" not in login_inputs.names
            or "user_login[password]" not in login_inputs.names
        ):
            log.warning("BienPrêter login form changed")
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

        response = await client.post(
            LOGIN_PATH,
            data={
                "_csrf_token": csrf_token,
                "user_login[_token]": email_token,
                "user_login[email]": req.email,
                "user_login[password]": req.password.get_secret_value(),
            },
        )
        _raise_for_upstream_status(response)
        if response.status_code in (401, 403):
            log.warning("BienPrêter login rejected (status=%s)", response.status_code)
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")

        path = _path(response)
        if path.startswith(MFA_PATH):
            if response.status_code != 200:
                log.warning("BienPrêter two-factor page failed (status=%s)", response.status_code)
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            mfa_inputs = _parse_inputs(response.text)
            mfa_token = mfa_inputs.values.get("two_factor_code[_token]")
            if not mfa_token or "two_factor_code[authCode]" not in mfa_inputs.names:
                log.warning("BienPrêter two-factor form changed")
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            process_id = str(uuid.uuid4())
            state = {
                "client": client,
                "token": mfa_token,
                "created_at": time.time(),
            }
            await _pending.put_or_raise(process_id, state, "TOO_MANY_PENDING")
            keep_client = True
            return {
                "processId": process_id,
                "mfaRequired": True,
                "mfaType": "EMAIL",
                "sessionState": None,
            }

        if _authenticated_path(path) and response.status_code == 200:
            return {
                "processId": None,
                "mfaRequired": False,
                "mfaType": None,
                "sessionState": serialize_cookies(client),
            }

        if path in (LOGIN_PATH, "/login") or _login_form_present(response.text):
            log.warning("BienPrêter login refused (status=%s)", response.status_code)
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")

        log.warning("BienPrêter login ended on an unexpected page (status=%s)", response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BienPrêter authentication initiation failed")
        raise upstream_unavailable(exc) from exc
    except Exception as exc:
        log.error("Unexpected BienPrêter authentication initiation failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        if not keep_client:
            await client.aclose()


@app.post("/complete", response_model=SessionResponse)
async def complete(req: CompleteRequest) -> dict:
    """Send the e-mail code; a wrong one leaves the attempt open for another try."""
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
    client: httpx.AsyncClient = state["client"]
    retryable = False
    try:
        response = await client.post(
            MFA_PATH,
            data={
                "two_factor_code[authCode]": req.code,
                "two_factor_code[_token]": state["token"],
            },
        )
        _raise_for_upstream_status(response)
        path = _path(response)
        if _authenticated_path(path) and response.status_code == 200:
            if not _has_api_token(client):
                await _mint_api_token(client)
            log.info("BienPrêter completed login cookies: %s", _cookie_names(client))
            return {"sessionState": serialize_cookies(client)}

        if path.startswith(MFA_PATH) or _two_factor_form_present(response.text):
            # Wrong code: Symfony redisplays the form, possibly with a new CSRF
            # token. Keep the attempt open for another try (pattern Bricks/Sofidy).
            mfa_inputs = _parse_inputs(response.text)
            refreshed = mfa_inputs.values.get("two_factor_code[_token]")
            if refreshed:
                state["token"] = refreshed
            retryable = True
            raise HTTPException(status_code=401, detail="INVALID_OTP")

        if path in (LOGIN_PATH, "/login"):
            log.warning("BienPrêter two-factor attempt was invalidated")
            raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")

        log.warning("BienPrêter two-factor verification ended on an unexpected page (status=%s)", response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BienPrêter authentication completion failed")
        raise upstream_unavailable(exc) from exc
    except Exception as exc:
        log.error("Unexpected BienPrêter authentication completion failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        if retryable:
            await _pending.repark(req.processId, state, "TOO_MANY_PENDING")
        else:
            await _dispose_pending_state(state)


@app.post("/portfolio", response_model=PortfolioPayload)
async def portfolio(req: SessionRequest) -> dict:
    """Read the whole API v2 portfolio with the stored session cookies."""
    cookies = _decode_session(req.sessionState)
    await _pending.expire()
    client = _new_client()
    try:
        _restore_cookies(client, cookies)
        if not _has_api_token(client):
            await _mint_api_token(client)
        log.info("BienPrêter portfolio restored cookies: %s", _cookie_names(client))

        user = await _api_get(client, USER_ME_PATH)
        if not isinstance(user, dict) or "walletAmount" not in user:
            log.warning("BienPrêter user/me payload changed")
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        try:
            wallet_eur = _money(user.get("walletAmount"))
        except PortfolioFormatError as exc:
            raise HTTPException(status_code=502, detail=exc.code) from exc
        assert wallet_eur is not None
        if wallet_eur < ZERO:
            raise HTTPException(status_code=502, detail="INVALID_DATA")

        dashboard = await _api_get(client, DASHBOARD_PATH)
        if not isinstance(dashboard, dict):
            log.warning("BienPrêter dashboard payload changed")
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

        contracts_raw = await _fetch_all(client, CONTRACTS_PATH, nested=True)
        dues_raw = await _fetch_all(client, CONTRACT_DUES_PATH, nested=False)
        operations_raw = await _fetch_all(client, OPERATIONS_PATH, nested=False)

        try:
            snapshot = build_snapshot(
                contracts_raw, dues_raw, operations_raw, wallet_eur
            )
        except PortfolioFormatError as exc:
            log.warning("BienPrêter payload rejected (code=%s)", exc.code)
            raise HTTPException(status_code=502, detail=exc.code) from exc

        try:
            snapshot["sessionState"] = serialize_cookies(client)
        except HTTPException:
            log.warning("BienPrêter session refresh failed: keeping the previous session")
            snapshot["sessionState"] = req.sessionState

        try:
            return PortfolioPayload.model_validate(snapshot).model_dump()
        except ValidationError:
            log.warning("BienPrêter payload failed validation")
            raise HTTPException(status_code=502, detail="INVALID_DATA") from None
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BienPrêter portfolio read failed")
        raise upstream_unavailable(exc) from exc
    except Exception as exc:
        log.error("Unexpected BienPrêter portfolio failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await client.aclose()
