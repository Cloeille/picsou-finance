"""Read-only BoursoBank authentication and accounts sidecar.

BoursoBank has no public API. This service speaks its web front end over plain
HTTPS -- no browser is needed, because there is no JavaScript challenge to
execute: the one anti-bot token (`__brs_mit`) is handed out by the server and
echoed back. The endpoint shapes and the login choreography are taken from the
reference implementation (https://github.com/azerpas/bourso-api) rather than
guessed.

Auth flow:
  POST /initiate {customerId, password}
    → no second factor: {processId: null, mfaRequired: false, sessionState}
    → app push:        {processId, mfaRequired: true, mfaType: "APP_PUSH"}
  POST /complete {processId}
    → holds open while the user approves in the BoursoBank app → {sessionState}
  POST /accounts {sessionState}
    → [{externalId, name, type, balanceEur, cashBalance, positions[], valuationLineCount, snapshotComplete}]

Only the session cookies are returned to Java, which encrypts them before
storage. Credentials are held in memory for the length of one request and are
never logged; neither are cookies or raw financial responses.

SMS and e-mail second factors are deliberately not implemented: only the app
push is proven upstream, and a half-working OTP path that silently burns login
attempts is worse than a clear MFA_TYPE_UNSUPPORTED.
"""

import asyncio
import html as html_module
import json
import re
import time
import uuid
from collections.abc import Awaitable
from datetime import date, timedelta
from decimal import Decimal
from typing import Any, Literal
from urllib.parse import urlencode, urljoin, urlsplit, urlunsplit

import httpx
from fastapi import HTTPException
from picsou_sidecar import PendingStore, configure_logging, create_app, otp_field_detail, upstream_unavailable
from pydantic import BaseModel, ConfigDict, Field, ValidationError, field_validator

from accounts_parser import (
    FORMAT_CHANGED,
    AccountKind,
    AccountsFormatError,
    choose_personal_identity,
    guard_symbol_collisions,
    parse_iban_page,
    parse_dashboard,
    parse_life_insurance,
    parse_per,
    parse_operations,
    parse_trading_summary,
)
from virtual_pad import VirtualPadError, encode_password, extract_challenge, parse_virtual_pad

# httpx logs every request URL at INFO, and the identity-switch URL embeds a
# per-session token.
log = configure_logging("bourso-auth", quiet=("httpx",))

BASE_URL = "https://clients.boursobank.com"
LOGIN_PATH = "/connexion/"
# Where BoursoBank sends an expired session (`?expire=1`).
LOGOUT_PATH = "/se-deconnecter"
VIRTUAL_PAD_PATH = "/connexion/clavier-virtuel?_hinclude=1"
PASSWORD_PATH = "/connexion/saisie-mot-de-passe"
SECURISATION_PATH = "/securisation"
# BoursoBank periodically parks a successful login on an anti-fraud education
# page ("/infos-profil/pedagogie-fraude/...") until the account holder ticks the
# acknowledgment on the real website. The login POST already returned 302, so
# the credentials are valid -- this must never read as INVALID_CREDENTIALS.
FRAUD_EDUCATION_PATH = "/infos-profil/pedagogie-fraude"
VALIDATION_PATH = "/securisation/validation"
ACCOUNTS_PATH = "/dashboard/liste-comptes?rumroute=dashboard.new_accounts&_hinclude=1"
# An access holding several identities (personal and sole-trader) answers the
# dashboard with a 302 here until one identity is chosen for the session.
IDENTITY_SELECTOR_PATH = "/connexion/lister-identites"
# BoursoBank can also park the dashboard behind a notice under /infos-profil/
# (a card renewal offer, for instance), served again on every login. When the
# notice can be postponed, its "Voir plus tard" link points under this path.
PROFILE_NOTICE_PATH = "/infos-profil/"
DISMISS_NOTICE_PATH = "/ignorer-bloquante/"

PENDING_TTL_SECONDS = 600
# A push has to be approved by a human on their phone. Stay under the Java
# adapter's 150 s validation timeout so the sidecar is always the one to give up.
APP_VALIDATION_TIMEOUT_SECONDS = 120
APP_VALIDATION_POLL_SECONDS = 2.0
REQUEST_TIMEOUT_SECONDS = 30.0
MAX_MOVEMENT_PAGES = 20
# The optional history reads (IBAN and movements of every current account and
# livret) may only use what is left of this budget, counted from the start of
# the accounts read. It leaves 30 s of margin under the backend's 90 s /accounts
# timeout, which drops the whole answer. Balances and holdings are read first,
# so they are never what gets cut: a slow history page must never cost a
# balance already read.
ACCOUNTS_HISTORY_DEADLINE_SECONDS = 60.0
# Every pending second factor pins an httpx client and its cookie jar. Cheap
# next to a browser, but the backend's per-IP throttle does not bound this
# service in aggregate.
MAX_PENDING = 16

USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"
)

_BRS_MIT_RE = re.compile(r"__brs_mit=(?P<value>[^;\"'\s]+)")
_FORM_TOKEN_RE = re.compile(
    r'name="form\[_token\]"[^>]*?value="(?P<token>[^"]*)"'
    r'|value="(?P<token_first>[^"]*)"[^>]*?name="form\[_token\]"'
)
_API_URL_RE = re.compile(r'"API_URL"\s*:\s*"(?P<url>[^"]+)"')
_USER_HASH_RE = re.compile(r'"USER_HASH"\s*:\s*"(?P<hash>[^"]+)"')
_STRONG_AUTH_RE = re.compile(r'data-strong-authentication-payload="(?P<payload>[^"]*)"')
_LOGGED_IN_MARKER = 'href="/se-deconnecter"'
_BAD_CREDENTIALS_MARKERS = (
    "Identifiant ou mot de passe invalide",
    "Erreur d&#039;authentification",
    "Erreur d'authentification",
)


# ─── Contract ───────────────────────────────────────────────────────────────


def _normalize_proxy(value: str | None) -> str | None:
    """Trim an optional proxy URL; empty is direct, and only a plain http(s) proxy is accepted."""
    if value is None:
        return None
    value = value.strip()
    if not value:
        return None
    try:
        parsed = urlsplit(value)
        _ = parsed.port  # A malformed port raises here rather than inside httpx.
    except ValueError as error:
        raise ValueError("proxy must be a valid http:// or https:// URL") from error
    if parsed.scheme.lower() not in ("http", "https") or not parsed.hostname:
        raise ValueError("proxy must be a valid http:// or https:// URL")
    if parsed.path not in ("", "/") or parsed.query or parsed.fragment:
        raise ValueError("proxy must not carry a path, query or fragment")
    return value


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    customerId: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=100)
    # Admin-configured egress proxy: the bank refuses strong authentication from a hosting or
    # VPN address, so the backend may route this one connector through a residential proxy.
    proxy: str | None = Field(default=None, max_length=512)

    @field_validator("proxy")
    @classmethod
    def _validate_proxy(cls, value: str | None) -> str | None:
        return _normalize_proxy(value)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=100)
    # Present for contract symmetry with the other connectors and always null:
    # an app push has nothing to type. A code that is sent anyway is refused
    # rather than ignored, so a future SMS path cannot ship half-wired.
    code: None = None


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)
    proxy: str | None = Field(default=None, max_length=512)

    @field_validator("proxy")
    @classmethod
    def _validate_proxy(cls, value: str | None) -> str | None:
        return _normalize_proxy(value)


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    isin: str | None = Field(default=None, max_length=12)
    symbol: str = Field(min_length=1, max_length=100)
    label: str = Field(min_length=1, max_length=200)
    quantity: Decimal
    buyingPriceEur: Decimal | None = None
    currentPrice: Decimal | None = None
    quoteCurrency: str | None = Field(default=None, pattern=r"^[A-Z]{3}$")
    currentValueEur: Decimal
    pnlEur: Decimal | None = None


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    name: str = Field(min_length=1, max_length=200)
    type: AccountKind
    balanceEur: Decimal
    cashBalance: Decimal | None = None
    positions: list[PositionPayload]
    # Assurance vie and PER only: the supports-table rows the valuation was reconciled
    # against, euro-fund and pending-payment rows included, which the backend needs to
    # redo the check (it refuses either type without it).
    valuationLineCount: int | None = Field(default=None, ge=0)
    iban: str | None = None
    transactions: list[dict[str, Any]] = Field(default_factory=list)
    transactionWarning: Literal["TRANSACTIONS_UNAVAILABLE", "TRANSACTIONS_INCOMPLETE"] | None = None
    # A type-level assertion that a partial read can never be serialised.
    snapshotComplete: Literal[True]


class SkippedAccount(BaseModel):
    """An account the dashboard lists that this sync neither imports nor refreshes.

    A kind and a fixed code, never an amount or a label; only an unreadable account
    carries its id, so the backend can name the account it keeps stale.
    """

    model_config = ConfigDict(extra="forbid")

    kind: Literal["PER_UNREADABLE", "ACCOUNT_UNREADABLE", "THIRD_PARTY"]
    reason: str = Field(pattern=r"^[A-Z_]{1,32}$")
    externalId: str | None = Field(default=None, min_length=1, max_length=100)


class AccountsResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    accounts: list[AccountPayload]
    skipped: list[SkippedAccount]


class InitiateResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str | None
    mfaRequired: bool
    mfaType: str | None
    sessionState: str | None


class SessionResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str


# ─── Pending second factors ─────────────────────────────────────────────────


async def _dispose_pending_state(state: dict[str, Any]) -> None:
    client: httpx.AsyncClient | None = state.get("client")
    if client is None:
        return
    try:
        await client.aclose()
    except Exception:
        log.warning("BoursoBank client cleanup failed", exc_info=True)


_pending = PendingStore(
    dispose=_dispose_pending_state, log=log, ttl_seconds=PENDING_TTL_SECONDS, max_size=MAX_PENDING
)
app = create_app(
    request_log=(log, "BoursoBank"),
    background=_pending,
    validation_detail=otp_field_detail("MFA_TYPE_UNSUPPORTED"),
)


# ─── HTTP plumbing ──────────────────────────────────────────────────────────


def _new_client(proxy: str | None = None) -> httpx.AsyncClient:
    # httpx reads HTTPS_PROXY from the environment on its own; an explicit proxy only when the
    # backend sent one, so a missing setting keeps the deployment-level behaviour.
    extra = {"proxy": proxy} if proxy else {}
    return httpx.AsyncClient(
        base_url=BASE_URL,
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS),
        # The login POST is only recognised as successful by its 302, and the
        # export/validation steps rely on seeing redirects rather than chasing them.
        follow_redirects=False,
        headers={
            "User-Agent": USER_AGENT,
            "Accept-Language": "fr-FR,fr;q=0.9",
        },
        **extra,
    )


def serialize_cookies(client: httpx.AsyncClient) -> str:
    """Persist the cookie jar with each cookie's own domain and path.

    The trading board lives on `api.boursobank.com` while the login is on
    `clients.boursobank.com`; the session cookies are set on the shared parent
    domain. Re-setting them all on one host would silently stop authenticating
    the trading calls.
    """
    cookies = [
        {
            "name": cookie.name,
            "value": cookie.value or "",
            "domain": cookie.domain or "",
            "path": cookie.path or "/",
        }
        for cookie in client.cookies.jar
    ]
    return json.dumps({"cookies": cookies}, separators=(",", ":"))


def restore_cookies(client: httpx.AsyncClient, raw: str) -> None:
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
        client.cookies.set(
            cookie["name"],
            str(cookie.get("value", "")),
            domain=str(cookie.get("domain") or ""),
            path=str(cookie.get("path") or "/"),
        )


def _first_group(match: re.Match | None, *names: str) -> str | None:
    if match is None:
        return None
    for name in names:
        value = match.group(name)
        if value:
            return value.strip()
    return None


def extract_form_token(page: str) -> str:
    token = _first_group(_FORM_TOKEN_RE.search(page), "token", "token_first")
    if not token:
        raise AccountsFormatError("UPSTREAM_FORMAT_CHANGED", "Login page carried no form token")
    return token


def extract_brs_config(page: str) -> tuple[str, str]:
    """Read `API_URL` and `USER_HASH` out of the inline `window.BRS_CONFIG`.

    Only the two fields that matter are pulled out; parsing the whole object
    would make an unrelated new field able to break the connector. The JSON
    escapes its slashes, hence the unescape.
    """
    api_url = _first_group(_API_URL_RE.search(page), "url")
    user_hash = _first_group(_USER_HASH_RE.search(page), "hash")
    if not api_url or not user_hash:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Home page carried no API_URL/USER_HASH"
        )
    return api_url.replace("\\/", "/").rstrip("/"), user_hash


async def _bootstrap(client: httpx.AsyncClient) -> str:
    """Clear the `__brs_mit` cookie gate and return the real login page.

    BoursoBank first serves a page that sets `__brs_mit` from JavaScript and
    reloads. There is nothing to execute -- the value is right there in the body
    -- so it is read, set as a cookie, and the page re-requested.
    """
    response = await client.get(LOGIN_PATH)
    body = response.text
    if _LOGGED_IN_MARKER in body:
        return body

    token = _first_group(_BRS_MIT_RE.search(body), "value")
    if token is None and "__brs_mit" in client.cookies:
        token = client.cookies["__brs_mit"]
    if token is None:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Login page did not hand out a __brs_mit token"
        )

    client.cookies.set("__brs_mit", token, domain=".boursobank.com", path="/")
    client.cookies.set("brsDomainMigration", "migrated", domain=".boursobank.com", path="/")
    return (await client.get(LOGIN_PATH)).text


async def _login(client: httpx.AsyncClient, customer_id: str, password: str) -> None:
    login_page = await _bootstrap(client)
    form_token = extract_form_token(login_page)

    pad_page = (await client.get(VIRTUAL_PAD_PATH)).text
    keys = parse_virtual_pad(pad_page)
    challenge = extract_challenge(pad_page)

    fields = {
        "form[clientNumber]": customer_id,
        "form[password]": encode_password(password, keys),
        "form[matrixRandomChallenge]": challenge,
        "form[_token]": form_token,
        "form[fakePassword]": "•" * len(password),
        "form[passwordAck]": '{"ry":[],"pt":[],"js":true}',
        "form[platformAuthenticatorAvailable]": "1",
        "form[ajx]": "1",
    }
    # BoursoBank's login form is submitted as multipart, not urlencoded.
    response = await client.post(
        PASSWORD_PATH,
        files={name: (None, value) for name, value in fields.items()},
    )
    if response.status_code != 302:
        body = response.text
        if any(marker in body for marker in _BAD_CREDENTIALS_MARKERS):
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
        log.warning("BoursoBank login returned HTTP %s instead of a redirect", response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


async def _home(client: httpx.AsyncClient) -> str:
    response = await client.get("/", follow_redirects=True)
    # An outage page lacks the signed-in marker too. It must not trigger a new login.
    if response.status_code in (408, 429) or response.status_code >= 500:
        raise upstream_unavailable(response.status_code, has_retry_after="retry-after" in response.headers)
    return response.text


def is_fraud_education_page(home: str) -> bool:
    """True when BoursoBank parked the login on its fraud-education notice.

    Pure so the initiate() branch ordering stays unit-testable without driving
    the login flow: a fraud landing is neither the dashboard marker nor the
    securisation path, and must not fall through to INVALID_CREDENTIALS.
    """
    return FRAUD_EDUCATION_PATH in home


def _strong_auth_params(page: str) -> tuple[str, str]:
    """Pull `resourceId` and `formState` out of the securisation payload."""
    raw = _first_group(_STRONG_AUTH_RE.search(page), "payload")
    if not raw:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Securisation page carried no authentication payload"
        )
    try:
        payload = json.loads(html_module.unescape(raw))
        params = payload["challenges"][0]["parameters"]["formScreen"]["actions"]["check"]["api"][
            "params"
        ]
        resource_id = params["resourceId"]
        form_state = params["formState"]
    except (json.JSONDecodeError, KeyError, IndexError, TypeError) as exc:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Authentication challenge payload has an unknown shape"
        ) from exc
    if not isinstance(resource_id, str) or not isinstance(form_state, str):
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Authentication challenge is missing resourceId/formState"
        )
    return resource_id, form_state


async def _start_app_push(client: httpx.AsyncClient) -> dict[str, Any]:
    """Ask BoursoBank to push a validation to the customer's phone."""
    await client.get(SECURISATION_PATH, follow_redirects=True)
    page = (await client.get(VALIDATION_PATH, follow_redirects=True)).text

    if "brs-otp-webtoapp" not in page:
        other = re.search(r"brs-otp-(?P<kind>sms|email)", page)
        if other:
            log.info("BoursoBank asked for an unsupported second factor: %s", other.group("kind"))
            raise HTTPException(status_code=501, detail="MFA_TYPE_UNSUPPORTED")
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Securisation page offered no known second factor"
        )

    api_url, user_hash = extract_brs_config(page)
    resource_id, form_state = _strong_auth_params(page)
    validation_token = extract_form_token(page)

    response = await client.post(
        f"{api_url}/fr-FR/_user_/_{user_hash}_/session/challenge/startwebtoapp/{resource_id}",
        content=json.dumps({"formState": form_state}),
        headers={"Content-Type": "application/json; charset=utf-8"},
    )
    if response.status_code != 200 or not _json_success(response):
        log.warning("BoursoBank refused to send the app push (HTTP %s)", response.status_code)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")

    return {
        "apiUrl": api_url,
        "userHash": user_hash,
        "resourceId": resource_id,
        "formState": form_state,
        "validationToken": validation_token,
    }


def _json_success(response: httpx.Response) -> bool:
    try:
        payload = response.json()
    except ValueError:
        return False
    return isinstance(payload, dict) and payload.get("success") is True


async def _await_app_push(client: httpx.AsyncClient, state: dict[str, Any]) -> bool:
    """Poll the challenge endpoint the way BoursoBank's own page does."""
    deadline = time.monotonic() + APP_VALIDATION_TIMEOUT_SECONDS
    check_url = (
        f"{state['apiUrl']}/_user_/_{state['userHash']}_"
        f"/session/challenge/checkwebtoapp/{state['resourceId']}"
    )
    while time.monotonic() < deadline:
        response = await client.post(
            check_url,
            content=json.dumps({"formState": state["formState"]}),
            headers={"Content-Type": "application/json; charset=utf-8"},
        )
        if response.status_code == 200 and _json_success(response):
            return True
        await asyncio.sleep(APP_VALIDATION_POLL_SECONDS)
    return False


async def _confirm_validation(client: httpx.AsyncClient, validation_token: str) -> None:
    """Submit the securisation form once the push has been approved."""
    await client.post(
        VALIDATION_PATH,
        data={"form[_token]": validation_token},
        headers={
            "Origin": BASE_URL,
            "Referer": f"{BASE_URL}{VALIDATION_PATH}",
        },
    )


# ─── Accounts ───────────────────────────────────────────────────────────────


def _ends_session(response: httpx.Response) -> bool:
    """A refusal, or a redirect to the sign-in or logout page: the session expired, the page is not at fault."""
    if response.status_code in (401, 403):
        return True
    if not response.is_redirect:
        return False
    location = response.headers.get("location", "")
    return LOGIN_PATH in location or response.url.join(location).path.rstrip("/") == LOGOUT_PATH


async def _fetch_trading_account(
    client: httpx.AsyncClient, api_url: str, user_hash: str, account_id: str
) -> dict[str, Any]:
    response = await client.get(
        f"{api_url}/_user_/_{user_hash}_/trading/accounts/summary/{account_id}",
        params={
            "_host": "tradingboard.boursobank.com",
            "position": "ACCOUNTING",
            "responseFormat": "true",
        },
        headers={"Accept": "application/json"},
    )
    if _ends_session(response):
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    if response.status_code != 200:
        log.warning(
            "BoursoBank trading summary failed for account %s… (HTTP %s)",
            account_id[:8],
            response.status_code,
        )
        if response.status_code == 429 or response.status_code >= 500:
            raise upstream_unavailable(response.status_code, has_retry_after="retry-after" in response.headers)
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", f"Trading summary answered HTTP {response.status_code}"
        )
    try:
        payload = response.json()
    except ValueError as exc:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", "Trading summary was not JSON"
        ) from exc
    return parse_trading_summary(payload, account_id)


async def _positions_page(client: httpx.AsyncClient, account_href: str, kind: str) -> httpx.Response:
    """Fetch an account's server-rendered positions page (`<card link>/positions`).

    An expired session and an outage end the sync; any other status is the
    caller's to judge, and is logged here without the account.
    """
    account_url = _same_origin_url(account_href, BASE_URL)
    positions_url = _same_origin_url(urljoin(account_url.rstrip("/") + "/", "positions"), account_url)
    response = await client.get(positions_url, follow_redirects=False)
    if _ends_session(response):
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    if response.status_code != 200:
        log.warning("BoursoBank %s page failed (HTTP %s)", kind, response.status_code)
        if response.status_code == 429 or response.status_code >= 500:
            raise upstream_unavailable(response.status_code, has_retry_after="retry-after" in response.headers)
    return response


async def _fetch_life_insurance(client: httpx.AsyncClient, account_href: str) -> dict[str, Any]:
    """Read an assurance-vie contract's supports from its positions page.

    Unlike a PEA, a contract has no trading-board summary; its positions page
    is server-rendered and carries the valuation and every support.
    """
    response = await _positions_page(client, account_href, "assurance-vie")
    if response.status_code != 200:
        raise AccountsFormatError(
            "UPSTREAM_FORMAT_CHANGED", f"Assurance-vie page answered HTTP {response.status_code}"
        )
    return parse_life_insurance(response.text)


async def _fetch_per(client: httpx.AsyncClient, account_href: str) -> dict[str, Any]:
    """Read a PER from its positions page: it has no trading-board summary either (#351)."""
    response = await _positions_page(client, account_href, "PER")
    if response.status_code != 200:
        raise AccountsFormatError("UPSTREAM_FORMAT_CHANGED", f"PER page answered HTTP {response.status_code}")
    return parse_per(response.text)


async def _read_portfolio(
    fetch: Awaitable[dict[str, Any]], kind: str, account_id: str
) -> tuple[dict[str, Any] | None, str | None]:
    """An investment account's own page, or (None, reason) when that page cannot be read.

    Each of these accounts is read and reconciled from a page of its own, so an
    unusable one -- unexpected status, shape or reconciliation -- skips this one
    account rather than failing every other (#1174); the backend keeps its last
    synced values. An expired session or an outage still ends the sync: those are
    not about this page.
    """
    try:
        portfolio = await fetch
        guard_symbol_collisions(portfolio["positions"])
    except AccountsFormatError as exc:
        # The message carries the failing check, never an amount.
        log.warning("BoursoBank: %s %s… unreadable, skipped (%s: %s)", kind, account_id[:8], exc.code, exc)
        return None, exc.code
    except ArithmeticError:
        # An amount out of Decimal's range (e.g. "1E30" in a merge): unreadable too.
        log.warning("BoursoBank: %s %s… unreadable, skipped (amount out of range)", kind, account_id[:8])
        return None, "INVALID_DATA"
    return portfolio, None


def redirects_to_identity_selector(response: httpx.Response) -> bool:
    if not response.is_redirect:
        return False
    target = httpx.URL(BASE_URL).join(response.headers.get("location", ""))
    return target.host == httpx.URL(BASE_URL).host and target.path.rstrip("/") == IDENTITY_SELECTOR_PATH


def redirects_to_profile_notice(response: httpx.Response) -> bool:
    if not response.is_redirect:
        return False
    target = httpx.URL(BASE_URL).join(response.headers.get("location", ""))
    return target.host == httpx.URL(BASE_URL).host and target.path.startswith(PROFILE_NOTICE_PATH)


def notice_dismiss_link(page: str) -> str | None:
    """The notice's "Voir plus tard" link, or None when it cannot be postponed."""
    for value in re.findall(r"""href\s*=\s*["']([^"']+)["']""", page, re.IGNORECASE):
        link = html_module.unescape(value)
        if urlsplit(urljoin(BASE_URL, link)).path.startswith(DISMISS_NOTICE_PATH):
            return link
    return None


async def _get_dashboard(client: httpx.AsyncClient) -> httpx.Response:
    return await client.get(ACCOUNTS_PATH, headers={"X-Requested-With": "XMLHttpRequest"})


async def _dismiss_profile_notice(client: httpx.AsyncClient, response: httpx.Response) -> httpx.Response:
    """Postpone the notice served in place of the dashboard, then read it again.

    Only the bank's own "later" link is followed, once: a notice without one (the
    fraud-prevention notice is a legal acknowledgment) or one that comes back
    straight away is reported, never clicked through.
    """
    page = await client.get(
        str(httpx.URL(BASE_URL).join(response.headers["location"])), follow_redirects=True
    )
    # The dashboard points at /infos-profil/, which redirects to the notice itself.
    notice = page.url.path.removeprefix(PROFILE_NOTICE_PATH).split("/")[0] or "unknown"
    link = notice_dismiss_link(page.text)
    if link is None:
        raise AccountsFormatError(
            FORMAT_CHANGED,
            f"BoursoBank served the '{notice}' notice in place of the dashboard and it cannot be"
            " postponed: open the BoursoBank website once to answer it",
        )
    await client.get(_same_origin_url(link, str(page.url)), follow_redirects=True)
    log.info("BoursoBank: postponed the '%s' notice served in place of the dashboard", notice)
    response = await _get_dashboard(client)
    if redirects_to_profile_notice(response):
        raise AccountsFormatError(
            FORMAT_CHANGED, f"BoursoBank served the '{notice}' notice again after postponing it"
        )
    return response


async def _dashboard(client: httpx.AsyncClient) -> tuple[str, bool]:
    """Return the dashboard HTML and whether an identity switch was needed.

    At most one switch per call: the switch link chains through
    `/feature-redirect` back to the dashboard, so a selector served again after
    it means the flow is not the one this was written against.
    """
    response = await _get_dashboard(client)
    if redirects_to_profile_notice(response):
        response = await _dismiss_profile_notice(client, response)
    if not redirects_to_identity_selector(response):
        return response.text, False

    selector = (await client.get(IDENTITY_SELECTOR_PATH, follow_redirects=True)).text
    await client.get(choose_personal_identity(selector), follow_redirects=True)
    response = await _get_dashboard(client)
    if redirects_to_identity_selector(response):
        raise AccountsFormatError(
            FORMAT_CHANGED, "Identity selector was served again after switching identity"
        )
    log.info("BoursoBank: switched to the personal identity before reading the dashboard")
    return response.text, True


def _same_origin_url(value: str, base: str) -> str:
    resolved = urljoin(base, value)
    target, origin = urlsplit(resolved), urlsplit(BASE_URL)
    if target.scheme != "https" or target.netloc != origin.netloc:
        raise ValueError("BoursoBank link left the expected origin")
    return resolved


async def _fetch_operations(
    client: httpx.AsyncClient, account_href: str, *, today: date | None = None
) -> tuple[list[dict[str, Any]], bool]:
    """Fetch at most 20 pages of booked current-account or livret movements."""
    today = today or date.today()
    from_date = today - timedelta(days=90)
    account_url = _same_origin_url(account_href, BASE_URL)
    if urlsplit(account_url).path.rstrip("/").endswith("/mouvements"):
        raise ValueError("Expected an account card URL")
    movement_url = _same_origin_url(urljoin(account_url.rstrip("/") + "/", "mouvements"), account_url)
    query = {
        "movementSearch[fromDate]": from_date.strftime("%d/%m/%Y"),
        "movementSearch[toDate]": today.strftime("%d/%m/%Y"),
        "movementSearch[advanced]": "1",
    }
    movement_url = urlunsplit((*urlsplit(movement_url)[:3], urlencode(query), ""))
    collected: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    seen_tokens: set[str] = set()
    for page_number in range(MAX_MOVEMENT_PAGES):
        response = await client.get(movement_url, follow_redirects=False)
        response.raise_for_status()
        page_transactions, next_token = parse_operations(response.text, from_date, today)
        for transaction in page_transactions:
            if transaction["externalId"] not in seen_ids:
                collected.append(transaction)
                seen_ids.add(transaction["externalId"])
        if not next_token:
            return collected, False
        if next_token in seen_tokens:
            return collected, True
        seen_tokens.add(next_token)
        parts = urlsplit(movement_url)
        # Preserve the upstream continuation-token protocol without ever
        # following a page URL supplied by HTML.
        movement_url = urlunsplit((
            parts.scheme, parts.netloc, parts.path,
            urlencode({"rumroute": "accounts.bank.movements", "continuationToken": next_token}), "",
        ))
        _same_origin_url(movement_url, BASE_URL)
    return collected, True


_ACCOUNT_CARD_ID_RE = re.compile(r"/compte/(?:[^/]+/)*(?P<id>[a-f0-9]{32})/?$")


async def _fetch_iban(client: httpx.AsyncClient, account_href: str) -> str | None:
    account_url = _same_origin_url(account_href, BASE_URL)
    match = _ACCOUNT_CARD_ID_RE.search(urlsplit(account_url).path)
    if not match:
        raise ValueError("Expected an account card URL")
    # The RIB page answers on the untyped /compte/<id>/rib only: the card's
    # /compte/cav/<id>/rib form, which /mouvements accepts, answers 404 (#772).
    rib_url = _same_origin_url(f"/compte/{match.group('id')}/rib", account_url)
    response = await client.get(rib_url, follow_redirects=False)
    response.raise_for_status()
    return parse_iban_page(response.text)


async def _read_history(
    client: httpx.AsyncClient, entry: dict[str, Any], href: str, *, today: date | None = None
) -> None:
    try:
        entry["iban"] = await _fetch_iban(client, href)
    except (httpx.HTTPError, ValueError):
        # IBAN is optional matching metadata, not a balance dependency.
        pass
    if entry["iban"] is None:
        # Fixed code only: the URL and the page carry the account id and the IBAN.
        log.warning("BoursoBank IBAN: IBAN_UNAVAILABLE")
    try:
        entry["transactions"], truncated = await _fetch_operations(client, href, today=today)
        if truncated:
            entry["transactionWarning"] = "TRANSACTIONS_INCOMPLETE"
            log.warning("BoursoBank transaction history: TRANSACTIONS_INCOMPLETE")
    except (httpx.HTTPError, ValueError, AccountsFormatError):
        # Balances remain useful, but never present a failed history read
        # as a complete transaction import or expose upstream content.
        entry["transactionWarning"] = "TRANSACTIONS_UNAVAILABLE"
        log.warning("BoursoBank transaction history: TRANSACTIONS_UNAVAILABLE")


async def _collect_accounts(
    client: httpx.AsyncClient,
    *,
    today: date | None = None,
    skipped: list[SkippedAccount] | None = None,
) -> list[AccountPayload]:
    """The accounts to sync; what the dashboard lists but this sync leaves out goes to `skipped`."""
    if skipped is None:
        skipped = []
    loop = asyncio.get_running_loop()
    deadline = loop.time() + ACCOUNTS_HISTORY_DEADLINE_SECONDS
    home = await _home(client)
    if _LOGGED_IN_MARKER not in home:
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")

    dashboard, switched = await _dashboard(client)
    if switched:
        # BRS_CONFIG is re-read from the switched session: nothing says its
        # USER_HASH is shared across identities, and the trading calls use it.
        home = await _home(client)
    api_url, user_hash = extract_brs_config(home)

    accounts, third_party = parse_dashboard(dashboard)
    if third_party:
        log.info(
            "BoursoBank: skipped %d aggregated third-party account(s) -- out of scope", third_party
        )
    skipped.extend(SkippedAccount(kind="THIRD_PARTY", reason="OUT_OF_SCOPE") for _ in range(third_party))

    payloads: list[dict[str, Any]] = []
    history_pending: list[tuple[dict[str, Any], str]] = []
    unreadable = 0
    for account in accounts:
        entry: dict[str, Any] = {
            "externalId": f"bourso_{account['id']}",
            "name": account["name"],
            "type": account["type"],
            "balanceEur": account["balanceEur"],
            "cashBalance": None,
            "positions": [],
            "iban": None,
            "transactions": [],
            "transactionWarning": None,
            "snapshotComplete": True,
        }
        if account["type"] == "ASSURANCE_VIE":
            fetch = _fetch_life_insurance(client, account["href"])
        elif account["type"] == "PER":
            fetch = _fetch_per(client, account["href"])
        elif account["section"] == "trading":
            fetch = _fetch_trading_account(client, api_url, user_hash, account["id"])
        else:
            fetch = None
        if fetch is not None:
            portfolio, reason = await _read_portfolio(fetch, account["type"], account["id"])
            if portfolio is None:
                unreadable += 1
                kind = "PER_UNREADABLE" if account["type"] == "PER" else "ACCOUNT_UNREADABLE"
                skipped.append(SkippedAccount(kind=kind, reason=reason, externalId=entry["externalId"]))
                continue
            # The account's own page is authoritative over the dashboard tile: it is
            # the figure its positions were reconciled against.
            entry["balanceEur"] = portfolio["totalEur"]
            entry["cashBalance"] = portfolio["cashEur"]
            entry["positions"] = portfolio["positions"]
            entry["valuationLineCount"] = portfolio.get("valuationLineCount")
        else:
            # Current accounts and every livret have a /mouvements history and a
            # RIB page; keying this on the section rather than a
            # list of types keeps a new passbook kind from silently losing them.
            history_pending.append((entry, account["href"]))
        payloads.append(entry)
    if unreadable:
        log.warning(
            "BoursoBank: skipped %d unreadable account(s); they keep their last synced values", unreadable
        )

    # Second pass, once every balance and holding is in hand: history is the
    # optional part, so it alone runs against the deadline set when the accounts
    # read began, however long the first pass took. Sequential on purpose, the
    # requests share one session and BoursoBank sees one browser.
    unread = 0
    deadline_reached = False
    for entry, href in history_pending:
        # An account past the deadline gets no upstream request at all. Latch
        # expiry instead of re-checking the clock: asyncio can fire timeout_at
        # up to one clock-resolution tick before loop.time() reaches deadline.
        if not deadline_reached and loop.time() < deadline:
            try:
                async with asyncio.timeout_at(deadline):
                    await _read_history(client, entry, href, today=today)
                continue
            except TimeoutError:
                pass
        deadline_reached = True
        entry["transactionWarning"] = "TRANSACTIONS_UNAVAILABLE"
        unread += 1
    if unread:
        log.warning(
            "BoursoBank transaction history: deadline reached, %d account(s) without history",
            unread,
        )

    unresolved = sum(
        1 for entry in payloads for position in entry["positions"] if not position["isin"]
    )
    if unresolved:
        log.info("BoursoBank: %d instrument(s) kept their symbol as ticker", unresolved)
    return [AccountPayload.model_validate(entry) for entry in payloads]


# ─── Routes ─────────────────────────────────────────────────────────────────


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    await _pending.expire()
    process_id = str(uuid.uuid4())
    # The pending client keeps this proxy for /complete: the push must leave from the same IP
    # the login did, or the bank rejects the validation.
    try:
        client = _new_client(req.proxy)
    except Exception as exc:
        log.warning("BoursoBank rejected the configured proxy")
        raise HTTPException(status_code=400, detail="INVALID_DATA") from exc
    keep_client = False
    try:
        await _login(client, req.customerId, req.password)
        home = await _home(client)

        if _LOGGED_IN_MARKER in home:
            return {
                "processId": None,
                "mfaRequired": False,
                "mfaType": None,
                "sessionState": serialize_cookies(client),
            }

        if SECURISATION_PATH not in home:
            if is_fraud_education_page(home):
                # The password was accepted (login POST 302) but BoursoBank
                # wants the account holder to acknowledge its fraud-prevention
                # notice on the real website first. Never auto-tick it: it is
                # a legal notice only the holder can accept.
                raise HTTPException(status_code=401, detail="FRAUD_ACK_REQUIRED")
            # The login POST redirected somewhere that is neither the dashboard
            # nor a second factor. BoursoBank answers a wrong password this way
            # once the form has already been accepted.
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")

        state = await _start_app_push(client)
        state["client"] = client
        state["created_at"] = time.time()
        await _pending.put_or_raise(process_id, state)
        keep_client = True
        return {
            "processId": process_id,
            "mfaRequired": True,
            "mfaType": "APP_PUSH",
            "sessionState": None,
        }
    except AccountsFormatError as exc:
        log.warning("BoursoBank login rejected (code=%s): %s", exc.code, exc)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except VirtualPadError as exc:
        log.warning("BoursoBank virtual keyboard could not be decoded: %s", exc)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BoursoBank authentication initiation failed", exc_info=True)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.exception("Unexpected BoursoBank authentication initiation failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        if not keep_client:
            await client.aclose()


@app.post("/complete", response_model=SessionResponse)
async def complete(req: CompleteRequest) -> dict:
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")

    client: httpx.AsyncClient = state["client"]
    try:
        if not await _await_app_push(client, state):
            raise HTTPException(status_code=408, detail="APP_VALIDATION_TIMEOUT")
        await _confirm_validation(client, state["validationToken"])
        if _LOGGED_IN_MARKER not in await _home(client):
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        return {"sessionState": serialize_cookies(client)}
    except AccountsFormatError as exc:
        log.warning("BoursoBank validation rejected (code=%s): %s", exc.code, exc)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BoursoBank authentication completion failed", exc_info=True)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.exception("Unexpected BoursoBank authentication completion failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await _dispose_pending_state(state)


@app.post("/accounts", response_model=AccountsResponse)
async def accounts(req: AccountsRequest) -> AccountsResponse:
    try:
        client = _new_client(req.proxy)
    except Exception as exc:
        log.warning("BoursoBank rejected the configured proxy")
        raise HTTPException(status_code=400, detail="INVALID_DATA") from exc
    try:
        # Inside the try, not before it: a malformed session raises, and a
        # client created outside would never reach the `finally` that closes it
        # -- one leaked connection pool per bad request.
        restore_cookies(client, req.sessionState)
        skipped: list[SkippedAccount] = []
        collected = await _collect_accounts(client, skipped=skipped)
        return AccountsResponse(accounts=collected, skipped=skipped)
    except AccountsFormatError as exc:
        log.warning("BoursoBank accounts payload rejected (code=%s): %s", exc.code, exc)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except ValidationError as exc:
        log.warning("BoursoBank accounts payload failed validation: %s", exc.error_count())
        raise HTTPException(status_code=502, detail="INVALID_DATA") from exc
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        log.warning("BoursoBank accounts fetch failed", exc_info=True)
        raise upstream_unavailable(exc) from exc
    except Exception as exc:
        log.exception("Unexpected BoursoBank accounts failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await client.aclose()
