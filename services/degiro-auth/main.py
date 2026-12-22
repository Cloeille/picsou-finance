"""
DEGIRO Auth & Sync Sidecar
--------------------------
Handles DEGIRO authentication (username/password + TOTP) and portfolio
valuation/positions fetching, via DEGIRO's unofficial, reverse-engineered
trading API (no official public API exists — see
docs/features/degiro-sync.md and the design ADR referenced there).

The endpoint shapes below started out reconstructed from public reference
implementations (Chavithra/degiro-connector, bramton/degiro) and have since been
confirmed end-to-end against a live account: /login/secure/login and its /totp
variant, /pa/secure/client, /trading/secure/v5/update (portfolio + cashFunds, in
the name/value-pair shape portfolio_parser handles) and
/product_search/secure/v5/products/info. Two live-only quirks that the reference
implementations do not mention are handled explicitly: the "FLATEX_EUR" cash
pseudo-position mixed in among real security ids, and the literal string "NULL"
standing in for a missing product-info field. Remaining gaps are tracked in
docs/features/degiro-sync.md "Known limitations".

Auth flow:
  POST /initiate  {username, password}
    → no TOTP:  {processId, totpRequired: false, sessionBlob: "..."}
    → TOTP:     {processId, totpRequired: true}
    → in app:   {processId, totpRequired: false, approvalRequired: true}

  POST /complete  {processId, code}  (code: only when totpRequired; without it, waits
                                      for the approval in the DEGIRO app)
    → {sessionBlob: "..."}

  POST /portfolio  {sessionBlob: "..."}
    → {cashEur: 0.0, positions: [{isin, symbol, name, quantity, buyingPrice, currentPrice}]}

Session state is stored in memory only during the auth flow (keyed by processId).
After auth completes, the backend encrypts the {sessionId, intAccount} blob.
It carries neither an expiry time nor a refresh token. A scheduled read uses
the same /portfolio route as a manual import. A refused session surfaces as
HTTP 401 without a retry. Picsou never stores the account's TOTP secret. See
docs/decisions/2026-08-05-degiro-session-only-no-stored-totp.md.
"""

import asyncio
import json
import re
import time
import uuid
from typing import Optional

import httpx
from fastapi import HTTPException
from picsou_sidecar import PendingStore, configure_logging, create_app, safe
from pydantic import BaseModel

from portfolio_parser import (
    build_positions,
    build_product_info_map,
    parse_cash_balances,
    parse_cash_eur,
    parse_raw_positions,
)

log = configure_logging("degiro-auth")


async def _forget(_: dict) -> None:
    """A pending DEGIRO login pins no resource, only the credentials dict."""


# processId → {username, password, created_at}, plus {in_app_token, cookies} for a login to
# approve in the DEGIRO app. Credentials are held only long enough to finish the login —
# never logged, never persisted.
# 5 minutes: DEGIRO TOTP codes are valid 30s, a generous margin for user entry.
_pending = PendingStore(dispose=_forget, log=log, ttl_seconds=300)
app = create_app(background=_pending)


DEGIRO_BASE = "https://trader.degiro.nl"

# The JSESSIONID cookie value is opaque, so the pattern only keeps characters that stay
# inside a URL path segment: no / ? # % ; @ \, whitespace or controls.
SESSION_ID_PATTERN = r"[A-Za-z0-9._~!*+=,:-]{1,256}"


_USER_AGENT = (
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36"
)


_REDACTED_KEYS = {
    "sessionid", "password", "onetimepassword", "token", "accesstoken", "refreshtoken", "inapptoken",
    "email", "emailaddress", "username", "firstcontact", "address", "phonenumber",
    "mobilephonenumber", "cellphonenumber", "bankaccount", "iban",
}


def _redact(value):
    """Strips credentials and PII out of a DEGIRO response before it is logged.

    These bodies are logged to make the unofficial API's real shapes debuggable, but a
    login response carries a live `sessionId` (a usable bearer of the whole session)
    and the client/profile response carries the account holder's name, email, address
    and bank details. Keys are matched case-insensitively and the walk is recursive,
    since DEGIRO nests everything under `data`.
    """
    if isinstance(value, dict):
        return {
            k: "***" if k.lower() in _REDACTED_KEYS else _redact(v)
            for k, v in value.items()
        }
    if isinstance(value, list):
        return [_redact(v) for v in value]
    return value


def _safe_body(payload) -> str:
    return json.dumps(_redact(payload))[:500]


def _client() -> httpx.AsyncClient:
    return httpx.AsyncClient(
        base_url=DEGIRO_BASE,
        timeout=httpx.Timeout(30.0),
        headers={"User-Agent": _USER_AGENT, "Content-Type": "application/json"},
    )


def _session_id_from_cookies(client: httpx.AsyncClient) -> Optional[str]:
    for name, value in client.cookies.items():
        if name.upper() == "JSESSIONID":
            return value
    return None


_TOTP_NEEDED_STATUS_VALUES = {6}
_TOTP_NEEDED_STATUS_TEXT_VALUES = {"totpNeeded", "totpRequired"}

# An account without an authenticator is approved in the DEGIRO app (#1042): the login answers
# HTTP 202 with an `inAppToken`, and the login page then asks for the session with it every 5 s
# until the member answers. Statuses and pace are the ones of that page.
_APPROVAL_NEEDED_STATUS = 12
_APPROVAL_NEEDED_TEXT = "inAppTOTPNeeded"
_APPROVAL_REFUSED_TEXTS = {"inAppTOTPDeclined", "inAppTOTPInvalid"}
APPROVAL_POLL_SECONDS = 5.0
APPROVAL_TIMEOUT_SECONDS = 120


def _login_body(username: str, password: str) -> dict:
    return {"username": username, "password": password, "isPassCodeReset": False, "isRedirectToMobile": False}


async def _login(client: httpx.AsyncClient, username: str, password: str, totp: Optional[str]) -> dict:
    """
    POST /login/secure/login (or /login/secure/login/totp when a code is supplied).
    Returns {"needsTotp": True}, {"inAppToken": "..."} for a login to approve in the
    DEGIRO app, or {"sessionId": "..."} on success.

    Confirmed live, including the TOTP variant, but deliberately defensive: real
    logins returned shapes this function did not originally anticipate (an HTTP 200 +
    session cookie with no usable account behind it, and a plain HTTP 202 on the
    initial POST), so the branches below stay explicit rather than assuming one
    canonical success shape. Every response is logged — status, whether a cookie came
    back, and the body via `_safe_body`, which redacts the session id and any PII, and
    never includes the submitted credentials.
    """
    path = "/login/secure/login/totp" if totp else "/login/secure/login"
    body = _login_body(username, password)
    if totp:
        body["oneTimePassword"] = totp

    resp = await client.post(path, json=body)
    session_id = _session_id_from_cookies(client)

    try:
        payload = resp.json()
    except ValueError:
        payload = {}

    log.info(
        "DEGIRO login response: HTTP %s, session_cookie=%s, body=%s",
        resp.status_code, bool(session_id), _safe_body(payload),
    )

    needs_totp = (
        not totp
        and (payload.get("status") in _TOTP_NEEDED_STATUS_VALUES
             or payload.get("statusText") in _TOTP_NEEDED_STATUS_TEXT_VALUES)
    )
    if needs_totp:
        return {"needsTotp": True}

    if (payload.get("status") == _APPROVAL_NEEDED_STATUS
            or payload.get("statusText") == _APPROVAL_NEEDED_TEXT) and payload.get("inAppToken"):
        return {"inAppToken": payload["inAppToken"]}

    if session_id:
        # A cookie without a usable account behind it (see _fetch_int_account) is a
        # separate, already-logged failure mode — not re-guessed here.
        return {"sessionId": session_id}

    if resp.status_code in (400, 401):
        raise HTTPException(status_code=401, detail="Invalid DEGIRO credentials or TOTP code")

    raise HTTPException(
        status_code=502,
        detail=f"Unexpected response from DEGIRO login (HTTP {resp.status_code}) — see degiro-auth logs for the response body",
    )


async def _approved_session(client: httpx.AsyncClient, body: dict) -> Optional[str]:
    """One poll of an approval: the session id once the member approved, None while they have not."""
    try:
        resp = await client.post("/login/secure/login/in-app", json=body)
        payload = resp.json()
    except (httpx.HTTPError, ValueError) as ex:
        log.warning("DEGIRO approval poll failed (%s)", type(ex).__name__)
        return None
    if not isinstance(payload, dict):
        return None
    log.info("DEGIRO approval response: HTTP %s, status=%s", resp.status_code, safe(str(payload.get("statusText"))[:40]))
    if payload.get("statusText") in _APPROVAL_REFUSED_TEXTS:
        raise HTTPException(status_code=401, detail="The login was not approved in the DEGIRO app")
    # A cookie can come before the login is complete (see _fetch_int_account): only a 200 counts.
    # Any other answer means "not yet", as on DEGIRO's own page.
    if resp.status_code != 200:
        return None
    return _session_id_from_cookies(client) or payload.get("sessionId")


async def _wait_for_approval(client: httpx.AsyncClient, state: dict) -> str:
    body = {**_login_body(state["username"], state["password"]), "inAppToken": state["in_app_token"]}
    try:
        async with asyncio.timeout(APPROVAL_TIMEOUT_SECONDS):
            while True:
                await asyncio.sleep(APPROVAL_POLL_SECONDS)
                session_id = await _approved_session(client, body)
                if session_id:
                    return session_id
    except TimeoutError as ex:
        raise HTTPException(status_code=401, detail="The login was not approved in the DEGIRO app in time") from ex


async def _fetch_int_account(client: httpx.AsyncClient, session_id: str) -> int:
    resp = await client.get("/pa/secure/client", params={"sessionId": session_id})
    try:
        payload = resp.json()
    except ValueError:
        payload = {}
    log.info("DEGIRO /pa/secure/client response: HTTP %s, body=%s", resp.status_code, _safe_body(payload))

    if resp.status_code != 200:
        raise HTTPException(status_code=502, detail="Could not resolve DEGIRO account after login")
    int_account = payload.get("data", {}).get("intAccount")
    if int_account is None:
        # Seen live: a session cookie can come back before 2FA is actually satisfied —
        # this is likely that state, not a different account-resolution bug. The logged
        # body above is what tells us for sure.
        raise HTTPException(status_code=502, detail="DEGIRO login succeeded but no account was returned")
    try:
        return int(int_account)
    except (TypeError, ValueError) as ex:
        raise HTTPException(status_code=502, detail="DEGIRO returned an invalid account number") from ex


async def _fetch_portfolio(client: httpx.AsyncClient, session_id: str, int_account: int) -> dict:
    resp = await client.get(
        f"/trading/secure/v5/update/{int_account};jsessionid={session_id}",
        params={"portfolio": 0, "totalPortfolio": 0, "cashFunds": 0},
    )
    if resp.status_code == 401:
        raise HTTPException(status_code=401, detail="DEGIRO session expired")
    if resp.status_code != 200:
        raise HTTPException(status_code=502, detail="Could not fetch DEGIRO portfolio")

    data = resp.json()
    cash_rows = data.get("cashFunds", {}).get("value", [])
    cash_eur = parse_cash_eur(cash_rows)
    cash_balances = parse_cash_balances(cash_rows)
    raw_positions = parse_raw_positions(data.get("portfolio", {}).get("value", []))
    product_ids = [p["productId"] for p in raw_positions if p["productId"] is not None]

    products = await _fetch_product_info(client, session_id, int_account, product_ids) if product_ids else {}
    positions = build_positions(raw_positions, products)
    # Without the product currency a USD or GBp price would be counted as euros: refuse the
    # portfolio (a failed product lookup or a product without currency) rather than guess.
    if any(p["quantity"] and p["currency"] is None for p in positions):
        raise HTTPException(status_code=502, detail="Could not identify the currency of a DEGIRO position")

    return {"cashEur": cash_eur, "cashBalances": cash_balances, "positions": positions}


async def _fetch_product_info(client: httpx.AsyncClient, session_id: str, int_account: int, product_ids: list) -> dict:
    """
    POST /product_search/secure/v5/products/info — resolves productId → ISIN/name.

    Confirmed live. On any failure, positions still come through (see caller) with
    the raw productId standing in for symbol/name rather than failing the whole
    sync — an incomplete label is recoverable, a missing position isn't.
    """
    try:
        resp = await client.post(
            "/product_search/secure/v5/products/info",
            params={"intAccount": int_account, "sessionId": session_id},
            json=product_ids,
        )
        if resp.status_code != 200:
            return {}
        data = resp.json().get("data", {})
        # No truncation here (unlike the login/account logs above): this is DEGIRO's
        # own market/product data, not a credential, and the previous 1000-char cap
        # cut the dump off before reaching later product ids in the batch.
        log.info("DEGIRO product info response for %s: %s", product_ids, json.dumps(data))
        products = build_product_info_map(data)
        return products
    except Exception as ex:
        log.warning("DEGIRO product info lookup failed, falling back to raw productId labels: %s", ex)
        return {}


# ─── Request/response models ───────────────────────────────────────────────

class InitiateRequest(BaseModel):
    username: str
    password: str


class CompleteRequest(BaseModel):
    processId: str
    # Absent for a login to approve in the DEGIRO app.
    code: Optional[str] = None


class PortfolioRequest(BaseModel):
    sessionBlob: str


# ─── Routes ─────────────────────────────────────────────────────────────────

@app.post("/initiate")
async def initiate(req: InitiateRequest):
    await _pending.expire()
    log.info("DEGIRO auth initiate for user %s***", safe(req.username[:2]))

    client = _client()
    try:
        result = await _login(client, req.username, req.password, totp=None)
    except BaseException:
        # Not just HTTPException: _login can also raise httpx.ConnectError/ReadTimeout,
        # and the client would then never be closed — every sidecar outage leaking a
        # connection pool.
        await client.aclose()
        raise

    process_id = str(uuid.uuid4())

    if result.get("needsTotp"):
        await client.aclose()
        await _pending.put_or_raise(process_id, {"username": req.username, "password": req.password, "created_at": time.time()})
        return {"processId": process_id, "totpRequired": True}

    if result.get("inAppToken"):
        # The page polls from the browser that signed in: the wait keeps its cookies.
        cookies = client.cookies
        await client.aclose()
        await _pending.put_or_raise(process_id, {
            "username": req.username, "password": req.password, "created_at": time.time(),
            "in_app_token": result["inAppToken"], "cookies": cookies,
        })
        return {"processId": process_id, "totpRequired": False, "approvalRequired": True}

    try:
        int_account = await _fetch_int_account(client, result["sessionId"])
    finally:
        await client.aclose()

    blob = json.dumps({"sessionId": result["sessionId"], "intAccount": int_account})
    return {"processId": process_id, "totpRequired": False, "sessionBlob": blob}


@app.post("/complete")
async def complete(req: CompleteRequest):
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=404, detail="processId not found or expired — please re-authenticate")

    client = _client()
    try:
        if "in_app_token" in state:
            log.info("DEGIRO waits for an approval in the app for processId %s", safe(req.processId))
            client.cookies = state["cookies"]
            session_id = await _wait_for_approval(client, state)
        else:
            log.info("DEGIRO TOTP complete for processId %s", safe(req.processId))
            result = {}
            if req.code:
                result = await _login(client, state["username"], state["password"], totp=req.code)
            session_id = result.get("sessionId")
            if not session_id:
                raise HTTPException(status_code=401, detail="TOTP code was rejected")
        int_account = await _fetch_int_account(client, session_id)
    finally:
        await client.aclose()

    blob = json.dumps({"sessionId": session_id, "intAccount": int_account})
    return {"sessionBlob": blob}


@app.post("/portfolio")
async def portfolio(req: PortfolioRequest):
    try:
        parsed = json.loads(req.sessionBlob)
        session_id = parsed["sessionId"]
        int_account = int(parsed["intAccount"])
    # TypeError too: json.loads happily returns a scalar or a list for a blob like "5"
    # or "[1]", and subscripting that raises TypeError, which would escape as a 500
    # instead of the 400 this is meant to be. ValueError covers a non-numeric
    # intAccount (and is JSONDecodeError's base class).
    except (ValueError, KeyError, TypeError) as ex:
        raise HTTPException(status_code=400, detail="Invalid sessionBlob format") from ex
    # Both values end up in the portfolio URL path; nothing that can leave the segment.
    if not isinstance(session_id, str):
        raise HTTPException(status_code=400, detail="Invalid sessionBlob format")
    if not re.fullmatch(SESSION_ID_PATTERN, session_id):
        raise HTTPException(status_code=400, detail="Invalid sessionBlob format")

    client = _client()
    client.cookies.set("JSESSIONID", session_id, domain="trader.degiro.nl")
    try:
        return await _fetch_portfolio(client, session_id, int_account)
    finally:
        await client.aclose()
