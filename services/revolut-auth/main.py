"""
Revolut Auth Sidecar
--------------------
Owns a logged-in Revolut web session (app.revolut.com, "personal" surface --
Phase 1 of docs/features/revolut-sidecar.md) and exposes a minimal HTTP API
consumed by the Spring backend.

Why Camoufox (stealth Firefox) and not plain Playwright Chromium:
  Revolut's anti-bot fingerprints and blocks a vanilla Playwright Chromium
  (captcha loops, "Mauvais code d'accès"), but accepts a real Firefox engine
  (the user's own Firefox-based browser logs in fine). Camoufox spoofs the
  fingerprint at the C++ level (0% bot-detection) and drives Playwright.

Session model -- a PERSISTENT Camoufox profile per member (user_data_dir under
REVOLUT_PROFILES_DIR), reused across enrolment and every sync. Reusing the same
profile keeps the browser fingerprint AND cookies stable, which is what keeps the
session alive: replaying from fresh per-sync instances (random fingerprint each
time) gets the session invalidated by Revolut. The profile IS the stored session;
Java only tracks metadata (active / expiresAt). See docs §3.5.

Auth model (recon, docs §3): retail API = httpOnly session cookie (in the profile)
+ header x-device-id (= the revo_device_id cookie) + x-browser-application:
WEB_CLIENT + x-client-version. Access token ~4 min, refreshed via PUT
/api/retail/token.

Endpoints:
  POST /enrolment  {phoneNumber, passcode, memberId} -> automated login (Camoufox
                   fills phone+passcode; the user approves the push on their phone),
                   session captured into the member's persistent profile.
  POST /accounts   {memberId} -> headless sync from the member's profile: refresh
                   token, harvest wallets/pockets/money-boxes/IBANs/transactions.
"""

import asyncio
import math
import os
import re
import shutil
import time
from collections import Counter
from contextlib import asynccontextmanager
from datetime import datetime, timezone
from typing import Any, Callable, Dict, List, Optional, Tuple

from camoufox.async_api import AsyncCamoufox
from fastapi import HTTPException
from fastapi.responses import JSONResponse
from picsou_sidecar import configure_logging, create_app, safe
from playwright.async_api import TimeoutError as PlaywrightTimeout
from pydantic import BaseModel

import captcha

log = configure_logging("revolut-auth")
app = create_app()


APP_URL = "https://app.revolut.com/"
HOME_URL = "https://app.revolut.com/home"

PROFILES_ROOT = os.environ.get("REVOLUT_PROFILES_DIR", "/data/revolut-profiles")

ENROLMENT_APPROVE_WAIT_S = 300
POLL_MS = 3000
LOGIN_SCREEN_WAIT_S = 30
LOGIN_SCREEN_POLL_MS = 300
# Sized for the smallest page seen live (three rows, one of them read again): about 1,000 rows for
# one pocket in the window.
MAX_TRANSACTION_PAGES = 500
TRANSACTION_WINDOW_DAYS = 90
CAMOUFOX_LAUNCH_TIMEOUT_S = float(os.environ.get("CAMOUFOX_LAUNCH_TIMEOUT_S", "60"))

NOISE_POCKET_TYPES = {"MERCHANT", "REVX_FIAT"}
FIAT_FALLBACK = {"EUR", "USD", "GBP", "CHF", "JPY", "CAD", "AUD", "SEK", "NOK", "DKK",
                 "PLN", "CZK", "HUF", "RON", "BGN", "TRY", "ZAR", "SGD", "HKD", "NZD",
                 "MXN", "ILS", "AED", "THB"}


class BrowserLaunchError(RuntimeError):
    """Raised when Camoufox cannot open a member profile within the bounded launch window."""


def _profile_key(member_id: str) -> str:
    """Canonical per-member key, used for BOTH the profile dir and the sync lock so the
    lock always guards the exact profile it protects. Raw ids that sanitize to the same
    dir (e.g. "1" and "1!") MUST collapse to one key, or two syncs would take different
    locks yet share one Firefox profile -- the collision the lock exists to prevent."""
    return re.sub(r"[^A-Za-z0-9_-]", "", str(member_id)) or "default"


def _profile_dir(member_id: str) -> str:
    path = os.path.join(PROFILES_ROOT, _profile_key(member_id))
    os.makedirs(path, exist_ok=True)
    return path


def _has_profile(member_id: str) -> bool:
    path = os.path.join(PROFILES_ROOT, _profile_key(member_id))
    return os.path.isdir(path) and bool(os.listdir(path))


# Firefox writes these into a profile to guard against two instances opening it at
# once. A browser that exits uncleanly (killed mid-login, container restart, OOM)
# leaves them behind, and Firefox then refuses to open the profile forever after with
# "Firefox is already running, but is not responding". `lock` is a symlink to
# <ip>:+<pid>; `.parentlock` is an fcntl-locked file.
_FIREFOX_LOCK_FILES = ("lock", ".parentlock")


def _clear_stale_locks(member_id: str) -> None:
    """Remove leftover Firefox profile-lock files before launching Camoufox.

    Only ever called while holding the member's async lock (see `_member_lock`), so no
    live in-process browser can own these files -- any present are stale from a browser
    that died, and are safe to delete. This is what lets the next /sync recover instead
    of the profile staying wedged until someone clears the volume by hand."""
    profile = _profile_dir(member_id)
    for name in _FIREFOX_LOCK_FILES:
        try:
            os.remove(os.path.join(profile, name))  # removes the `lock` symlink itself, not its target
        except FileNotFoundError:
            pass
        except OSError as exc:  # noqa: BLE001
            log.warning("could not clear stale lock %s/%s: %s", profile, name, exc)


def _camoufox(member_id: str, headless: bool):
    """A persistent Camoufox context bound to the member's profile dir. os=linux
    plus explicit fr-FR / Europe/Paris locale and timezone (matching amex-auth,
    without an IP-location database) keep the fingerprint consistent with the host;
    humanize adds human-like cursor motion. Camoufox manages UA/navigator/canvas/
    WebGL itself. Stale profile locks are cleared first so a previously-killed
    browser doesn't wedge this launch."""
    _clear_stale_locks(member_id)
    return AsyncCamoufox(headless=headless, humanize=True, os="linux",
                         locale="fr-FR", timezone_id="Europe/Paris",
                         firefox_user_prefs={"layout.css.getBoxQuads.enabled": True},
                         persistent_context=True, user_data_dir=_profile_dir(member_id))


def _quarantine_profile(member_id: str) -> Optional[str]:
    """Move a suspect Firefox profile aside and leave a fresh directory in its place."""
    key = _profile_key(member_id)
    profile = os.path.join(PROFILES_ROOT, key)
    if not os.path.isdir(profile) or not os.listdir(profile):
        return None

    quarantine_root = os.path.join(PROFILES_ROOT, ".quarantine")
    os.makedirs(quarantine_root, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    target = os.path.join(quarantine_root, f"{key}-{stamp}")
    suffix = 1
    while os.path.exists(target):
        suffix += 1
        target = os.path.join(quarantine_root, f"{key}-{stamp}-{suffix}")

    shutil.move(profile, target)
    os.makedirs(profile, exist_ok=True)
    log.warning("member %s: quarantined Revolut browser profile at %s", member_id, target)
    return target


@asynccontextmanager
async def _open_camoufox(member_id: str, headless: bool, recover_profile: bool = False):
    """Open Camoufox with a bounded launch time and one profile-recovery retry.

    Playwright's default persistent-context launch timeout is long enough to outlive the
    backend's old sync budget. Bounding it here keeps /sync in control of its own error
    shape, and quarantining a wedged profile gives the member one clean retry before we
    surface a flat sidecar failure to Java.
    """
    attempts = 2 if recover_profile and _has_profile(member_id) else 1
    last_error: Optional[BaseException] = None

    for attempt in range(attempts):
        manager = _camoufox(member_id, headless=headless)
        ctx = None
        try:
            async with asyncio.timeout(CAMOUFOX_LAUNCH_TIMEOUT_S):
                ctx = await manager.__aenter__()
        except asyncio.TimeoutError as exc:
            last_error = exc
            log.warning("member %s: Camoufox launch timed out after %.0fs (headless=%s)",
                        member_id, CAMOUFOX_LAUNCH_TIMEOUT_S, headless)
        except BrowserLaunchError as exc:
            last_error = exc
        except Exception as exc:  # noqa: BLE001
            last_error = exc
            log.warning("member %s: Camoufox launch failed (headless=%s): %s",
                        safe(member_id), headless, safe(exc))
        else:
            try:
                yield ctx
            except BaseException as exc:  # noqa: BLE001
                suppress = await manager.__aexit__(type(exc), exc, exc.__traceback__)
                if not suppress:
                    raise
            else:
                await manager.__aexit__(None, None, None)
            return

        if ctx is not None:
            await manager.__aexit__(None, None, None)
        if recover_profile and attempt == 0 and _has_profile(member_id):
            _quarantine_profile(member_id)
            continue
        break

    raise BrowserLaunchError(str(last_error) if last_error else "Camoufox launch failed")


# ─── Auth / device id ─────────────────────────────────────────────────────────

async def _device_id(ctx) -> str:
    try:
        for c in await ctx.cookies():
            if c.get("name") == "revo_device_id":
                return c.get("value") or ""
    except Exception as exc:
        # A browser failure tells us nothing about the presence of a device cookie.
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    return ""


def _pick(d: Optional[Dict[str, Any]], *keys: str, default: Any = None) -> Any:
    if not isinstance(d, dict):
        return default
    for k in keys:
        if k in d and d[k] is not None:
            return d[k]
    return default


def _minor_to_major(value: Any) -> float:
    """Revolut balances are integer MINOR units (cents): 12345 == 123.45."""
    try:
        return float(value) / 100.0
    except (TypeError, ValueError):
        return 0.0


# ponytail: crypto scale taken from a community client (tducret/revolut-python), not from a
# captured payload; per-currency precision from /api/retail/currencies if Revolut ever differs.
# Every fiat leg is read as cents, which is wrong for 0-decimal (JPY) and 3-decimal (KWD, BHD)
# currencies. Harmless while the importer keeps only EUR legs; fix it before booking any other.
_CRYPTO_MINOR_UNITS = 100_000_000
_CURRENCY_RE = re.compile(r"^[A-Z0-9]{1,10}$")
_FIAT_CODE_RE = re.compile(r"^[A-Z]{3}$")


def _transaction_currency(raw: Any) -> Optional[str]:
    """A leg's own currency. Absent means the pocket's; anything else malformed fails closed."""
    if raw is None:
        return None
    if not isinstance(raw, str) or not _CURRENCY_RE.match(raw.strip().upper()):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    return raw.strip().upper()


def _transaction_major(amount: float, currency: Optional[str], fiat: set) -> float:
    """Fiat legs are cents; a crypto leg (e.g. the source of "Exchanged to EUR") is 1e-8 units."""
    if currency is None or currency in fiat:
        return amount / 100.0
    return amount / _CRYPTO_MINOR_UNITS


def session_expired() -> JSONResponse:
    """Flat 401 the backend parses (not FastAPI's HTTPException, which wraps `detail`)."""
    return JSONResponse(status_code=401, content={"error": "SESSION_EXPIRED"})


def browser_launch_failed() -> JSONResponse:
    """Flat 503 the backend parses when the browser runtime/profile cannot launch."""
    return JSONResponse(status_code=503, content={"error": "BROWSER_LAUNCH_FAILED"})


def login_screen_timeout() -> JSONResponse:
    """Flat 504 when neither the phone nor the passcode screen showed up after the SSO redirect.
    No dedicated Java mapping: the backend logs the body and shows its generic sync failure."""
    return JSONResponse(status_code=504, content={"error": "LOGIN_SCREEN_TIMEOUT"})


def human_verification_required() -> JSONResponse:
    """Flat 403 when a visible hCaptcha challenge blocks automated login."""
    return JSONResponse(status_code=403, content={"error": "HUMAN_VERIFICATION_REQUIRED"})


def upstream_format_changed() -> JSONResponse:
    """Flat 424 when the login flow ends in a state the sidecar does not recognise. Not 502: the
    harvest already uses it for UPSTREAM_UNAVAILABLE/INVALID_DATA, which Java treats as generic."""
    return JSONResponse(status_code=424, content={"error": "UPSTREAM_FORMAT_CHANGED"})


# ─── In-page authenticated fetch (below the app's JS, per docs §3.4) ────────────

_JS_FETCH = """
async ({ path, method, deviceId, params }) => {
    try {
        const url = new URL(path, window.location.origin);
        if (params) for (const [k, v] of Object.entries(params)) {
            if (v !== undefined && v !== null) url.searchParams.set(k, v);
        }
        const r = await fetch(url.toString(), {
            method, credentials: 'include',
            headers: { 'x-device-id': deviceId || '', 'x-browser-application': 'WEB_CLIENT',
                       'x-client-version': '100.0' },
        });
        let data = null; try { data = await r.json(); } catch (e) { data = null; }
        return { status: r.status, data };
    } catch (e) { return { status: 0, data: null, error: String(e) }; }
}
"""


async def api_call(page, path, device_id, method="GET", params=None) -> Dict[str, Any]:
    for attempt in range(3):
        try:
            return await page.evaluate(_JS_FETCH, {"path": path, "method": method,
                                                    "deviceId": device_id, "params": params or {}})
        except Exception as e:  # noqa: BLE001
            msg = str(e).lower()
            # A failed page evaluation can hide a successful token refresh.
            if method == "GET" and attempt < 2 and ("context was destroyed" in msg or "execution context" in msg
                                or "navigation" in msg):
                await page.wait_for_timeout(1500)
                continue
            log.warning("api_call failed for %s %s error_type=%s", method, path, type(e).__name__)
            return {"status": 0, "data": None}
    return {"status": 0, "data": None}


async def refresh_access_token(page, device_id) -> int:
    return (await api_call(page, "/api/retail/token", device_id, method="PUT")).get("status", 0)


async def _settle(page) -> None:
    """Let the SPA finish its SSO re-check / routing before we fire in-page fetches."""
    try:
        await page.goto(HOME_URL, wait_until="domcontentloaded", timeout=30000)
        await page.wait_for_load_state("networkidle", timeout=15000)
    except Exception:  # noqa: BLE001
        await page.wait_for_timeout(3000)
    await page.wait_for_timeout(1500)


# ─── Harvest ────────────────────────────────────────────────────────────────

async def _fetch_wallets(page, device_id) -> List[Tuple[Optional[str], List[Dict[str, Any]]]]:
    """/api/retail/wallets is a dict keyed by account type -- {"PERSONAL": [wallet,...],
    "PERSONAL_JOINT": [...], ...} -- each wallet has a `pockets` list. Prefer it (covers
    joint accounts); fall back to the singular /user/current/wallet."""
    out: List[Tuple[Optional[str], List[Dict[str, Any]]]] = []
    resp = await api_call(page, "/api/retail/wallets", device_id)
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        for group in resp["data"].values():
            if isinstance(group, list):
                for w in group:
                    out.append((_pick(w, "id", "walletId"),
                                (w.get("pockets") or []) + (w.get("sharedPockets") or [])))
    if not out:
        resp = await api_call(page, "/api/retail/user/current/wallet", device_id)
        if resp.get("status") == 200 and isinstance(resp.get("data"), dict) and resp["data"].get("pockets"):
            out.append((_pick(resp["data"], "id", "walletId"), resp["data"].get("pockets") or []))
    if not out:
        log.warning("no wallet found")
    return out


async def _fetch_money_boxes(page, device_id) -> List[Dict[str, Any]]:
    seen, boxes = set(), []
    for params in ({"accountType": "PERSONAL"}, {"accountType": "PERSONAL_JOINT"}, None):
        resp = await api_call(page, "/api/retail/user/current/money-boxes", device_id, params=params)
        if resp.get("status") != 200 or not resp.get("data"):
            continue
        data = resp["data"]
        for mb in (data if isinstance(data, list) else data.get("moneyBoxes", [])) or []:
            mb_id = _pick(mb, "id")
            if mb_id and mb_id not in seen:
                seen.add(mb_id)
                boxes.append(mb)
    return boxes


async def _fetch_fiat_currencies(page, device_id) -> set:
    resp = await api_call(page, "/api/retail/currencies", device_id, params={"type": "fiat"})
    codes: set = set()
    if resp.get("status") == 200 and resp.get("data"):
        data = resp["data"]
        items = data if isinstance(data, list) else (list(data.values()) if isinstance(data, dict) else [])
        for it in items:
            c = it if isinstance(it, str) else _pick(it, "code", "currency", "isoCode", "id") \
                if isinstance(it, dict) else None
            if isinstance(c, str) and _FIAT_CODE_RE.match(c.strip().upper()):
                codes.add(c.strip().upper())
    # A set without EUR is not a fiat list we can trust: it would read EUR legs as crypto.
    return codes if "EUR" in codes else set(FIAT_FALLBACK)


async def _fetch_iban(page, device_id, wallet_id, currency) -> Optional[str]:
    resp = await api_call(page, "/api/retail/bank-accounts/account-details", device_id, params={
        "currency": currency, "pocketType": "CURRENT", "locale": "fr-FR", "walletId": wallet_id})
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        return _pick(resp["data"], "iban", "IBAN")
    return None


def _timestamp_ms(value: Any) -> Optional[float]:
    """A millisecond timestamp, or None when the value is not a positive finite number."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except (OverflowError, ValueError):
        return None
    return number if math.isfinite(number) and number > 0 else None


async def _transactions_page(page, device_id, pocket_id, to: int) -> List[Any]:
    """One page of `transactions/last`: the rows created strictly before `to`, newest created first."""
    resp = await api_call(page, "/api/retail/user/current/transactions/last", device_id,
                          params={"internalPocketId": pocket_id, "to": to})
    if not isinstance(resp, dict) or resp.get("status") != 200:
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    data = resp.get("data")
    if isinstance(data, list):
        return data
    if isinstance(data, dict) and isinstance(data.get("transactions"), list):
        return data["transactions"]
    raise HTTPException(status_code=502, detail="INVALID_DATA")


async def _fetch_transactions(page, device_id, pocket_id,
                              fiat: Optional[set] = None) -> List[Dict[str, Any]]:
    """The pocket's transactions created in the last TRANSACTION_WINDOW_DAYS days.

    `transactions/last` pages on `createdDate`: `to` is an exclusive bound on it and the newest created
    row comes first (seen live). So the cursor and the window both follow `createdDate`. A payment
    settles after it was created, sometimes days after: moving the cursor with the booking date made the
    next page overlap the last one and stalled the read. The booking date of a row is still its
    `completedDate`, else `startedDate`. A row without `createdDate` pages on its booking timestamp.

    Each next page asks again for the instant the last one ended on (`to` = oldest + 1): rows created in
    the same millisecond, such as the two legs of an exchange, are not lost when a page cuts between
    them. Rows read twice are dropped by `seen`. A one-row page cannot hold two rows of one instant,
    so there the bound stays exclusive."""
    fiat = fiat or FIAT_FALLBACK
    now_ms = int(datetime.now(timezone.utc).timestamp() * 1000)
    cutoff = now_ms - TRANSACTION_WINDOW_DAYS * 24 * 3600 * 1000
    out, seen, to, largest_page, paged_on_booking_date = [], set(), now_ms, 0, False
    for page_number in range(MAX_TRANSACTION_PAGES):
        batch = await _transactions_page(page, device_id, pocket_id, to)
        if not batch:
            break
        largest_page = max(largest_page, len(batch))
        new_count, oldest = 0, math.inf
        for t in batch:
            if not isinstance(t, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            tid = _pick(t, "id")
            if not isinstance(tid, str) or not tid.strip():
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            ts = _timestamp_ms(_pick(t, "completedDate", "startedDate"))
            if ts is None:
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            try:
                date = datetime.fromtimestamp(ts / 1000, tz=timezone.utc).strftime("%Y-%m-%d")
            except (OverflowError, OSError, ValueError):
                raise HTTPException(status_code=502, detail="INVALID_DATA") from None
            if t.get("createdDate") is None:
                created, paged_on_booking_date = ts, True
            else:
                created = _timestamp_ms(t["createdDate"])
                if created is None:
                    raise HTTPException(status_code=502, detail="INVALID_DATA")
            oldest = min(oldest, created)
            merchant = t.get("merchant")
            if merchant is None:
                merchant = {}
            if not isinstance(merchant, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            raw_amount = _pick(t, "amount", default=0)
            if isinstance(raw_amount, bool) or not isinstance(raw_amount, (int, float)):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            try:
                amount = float(raw_amount)
            except (OverflowError, ValueError):
                raise HTTPException(status_code=502, detail="INVALID_DATA") from None
            if not math.isfinite(amount):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            # Both legs of an exchange can sit in one pocket's feed under one id. Keyed by id
            # alone, whichever came first won, and the EUR leg was lost when it came second.
            currency = _transaction_currency(t.get("currency"))
            if (tid, currency) in seen:
                continue
            seen.add((tid, currency))
            new_count += 1
            if created < cutoff:
                continue
            out.append({
                "externalId": tid,
                "date": date,
                "description": _pick(t, "description") or _pick(merchant, "name") or "",
                "amount": _transaction_major(amount, currency, fiat),
                "currency": currency,
                "counterparty": _pick(merchant, "name"),
                "_sourceType": _pick(t, "type"),
            })
        if oldest <= cutoff:
            break
        if new_count == 0:
            # Only rows read before: the page held nothing but the instant asked for again. Nothing
            # strictly older means the history is over. Otherwise that instant may hold more rows than
            # a page, or the cursor is stuck: what is missing cannot be told, so fail closed.
            if not await _transactions_page(page, device_id, pocket_id, int(oldest)):
                break
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if oldest >= to:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if page_number == MAX_TRANSACTION_PAGES - 1:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        to = int(oldest) + (1 if largest_page > 1 else 0)
    if paged_on_booking_date:
        log.warning("Revolut transactions without createdDate: paged on the booking date")
    return out


def _classify_internal_transfers(accounts: List[Dict[str, Any]]) -> None:
    """Classify only transfer legs with a deterministic, cross-pocket mirror."""
    # Keep full legs only for transfers. A card payment with the same id invalidates
    # a mirror even when it appears before either transfer.
    by_transaction_id: Dict[str, List[tuple]] = {}
    other_ids = set()
    for account in accounts:
        account_id = account.get("externalId")
        currency = account.get("currency")
        for transaction in account.get("transactions", []):
            transaction_id = transaction.get("externalId")
            source_type = transaction.pop("_sourceType", None)
            if not transaction_id:
                continue
            if source_type != "TRANSFER":
                other_ids.add(transaction_id)
                continue
            by_transaction_id.setdefault(transaction_id, []).append(
                (account_id, currency, transaction)
            )

    for transaction_id, entries in by_transaction_id.items():
        if len(entries) != 2 or transaction_id in other_ids:
            continue
        (account_a, currency_a, transaction_a), (account_b, currency_b, transaction_b) = entries
        amount_a = transaction_a.get("amount")
        amount_b = transaction_b.get("amount")
        if (account_a != account_b and currency_a == currency_b
                and transaction_a.get("date") == transaction_b.get("date")
                and isinstance(amount_a, (int, float)) and amount_a != 0
                and isinstance(amount_b, (int, float)) and amount_a == -amount_b):
            transaction_a["kind"] = "TRANSFER"
            transaction_b["kind"] = "TRANSFER"


def _with_wallet_parents(accounts: List[Dict[str, Any]], wallet_currencies: Dict[str, str],
                          ibans: Dict[str, Optional[str]]) -> List[Dict[str, Any]]:
    """Revolut never hands out an account object for the wallet itself -- only its pockets
    and money-boxes -- so without this step every pocket/vault surfaces as its own
    top-level account instead of nesting under one wallet. Synthesizes that missing
    parent (one per entry in `wallet_currencies`) and re-parents same-currency children
    under it. Pure / no I/O so it's unit-testable without a live `page`; harvest_accounts
    does the awaiting (each wallet's dominant currency + IBAN) before calling this.

    A child only nests if its currency matches the wallet's dominant currency (Python does
    no FX conversion): a different-currency pocket/vault is re-parented to top-level
    instead of being silently folded in and losing its balance. A parentExternalId that
    doesn't match any known wallet at all (money-boxes report theirs via a looser
    accountId/walletId/podId fallback -- see harvest_accounts) is equally untrusted and
    demoted to top-level, with a warning.

    The parent's balance is set to the sum of its same-currency children's balances --
    REQUIRED because the backend/dashboard excludes children from net-worth and counts
    only the parent (see Account.java)."""
    existing_ids = {a["externalId"] for a in accounts}
    sums: Dict[str, float] = {wallet_id: 0.0 for wallet_id in wallet_currencies}
    out: List[Dict[str, Any]] = []
    for acc in accounts:
        wallet_id = acc.get("parentExternalId")
        if wallet_id is not None:
            acc = dict(acc)
            if wallet_id not in wallet_currencies:
                log.warning("account %s has unresolvable parent %s -- keeping it top-level",
                            acc["externalId"], wallet_id)
                acc["parentExternalId"] = None
            elif acc["currency"] != wallet_currencies[wallet_id]:
                acc["parentExternalId"] = None
            else:
                sums[wallet_id] += acc["balance"]
        out.append(acc)
    for wallet_id, ccy in wallet_currencies.items():
        if wallet_id in existing_ids:
            # Revolut sometimes hands a pocket the same id as its own wallet (the pocket
            # loop below already refuses to self-parent it); don't emit a second account
            # under that externalId on top of it.
            log.warning("wallet %s already has an account with that externalId -- "
                        "skipping its synthetic parent", wallet_id)
            continue
        out.append({
            "externalId": wallet_id, "name": "Revolut", "type": "CHECKING",
            "iban": ibans.get(wallet_id), "balance": sums[wallet_id], "currency": ccy,
            "parentExternalId": None, "transactions": [],
        })
    return out


async def harvest_accounts(page, device_id, on_progress: Optional[Callable[[int], None]] = None) -> Dict[str, Any]:
    accounts: List[Dict[str, Any]] = []
    transaction_pocket_ids: Dict[str, str] = {}

    # Money-boxes (vaults) first -- record their pocket ids so those pockets are not
    # also surfaced as current accounts (a vault would otherwise appear twice).
    mb_pocket_ids: set = set()
    for mb in await _fetch_money_boxes(page, device_id):
        mb_id = _pick(mb, "id")
        if not mb_id:
            continue
        mb_pocket = _pick(mb, "pocket", default={})
        if isinstance(mb_pocket, dict) and _pick(mb_pocket, "id"):
            mb_pocket_id = _pick(mb_pocket, "id")
            mb_pocket_ids.add(mb_pocket_id)
            transaction_pocket_ids[mb_id] = mb_pocket_id
        bal = _pick(mb, "balance", default={})  # nested {"amount": cents, "currency": "EUR"}
        balance = _minor_to_major(_pick(bal, "amount", default=0)) if isinstance(bal, dict) else _minor_to_major(bal)
        currency = _pick(bal, "currency") if isinstance(bal, dict) else None
        accounts.append({
            "externalId": mb_id, "name": _pick(mb, "name", default="Vault"), "type": "SAVINGS",
            "iban": None, "balance": balance,
            "currency": currency or _pick(mb, "currency", "currencyCode", default="EUR"),
            "parentExternalId": _pick(mb, "accountId", "walletId", "podId"), "transactions": [],
        })
    if on_progress:
        on_progress(len(accounts))

    fiat = await _fetch_fiat_currencies(page, device_id)

    # Current-account pockets: keep only real fiat CURRENT pockets; drop closed ones,
    # money-box pockets (dedup), MERCHANT/REVX_FIAT sleeves, and non-fiat (crypto) pockets.
    # `current_ccy` records each wallet's CURRENT-typed pocket currency -- its "home"
    # currency, and the one its IBAN is issued in (see _with_wallet_parents).
    wallets = await _fetch_wallets(page, device_id)
    current_ccys: Dict[str, set] = {}
    for wallet_id, pockets in wallets:
        for pocket in pockets:
            pid = _pick(pocket, "id")
            ptype = _pick(pocket, "type", default="")
            currency = _pick(pocket, "currency", "currencyCode", default="EUR")
            if (not pid or pocket.get("closed") or pid in mb_pocket_ids
                    or ptype in NOISE_POCKET_TYPES or currency not in fiat):
                continue
            explicit_name = _pick(pocket, "name")
            if explicit_name and str(explicit_name).upper() != "CURRENT":
                pocket_name = explicit_name
            elif str(ptype).upper() == "CURRENT":
                pocket_name = f"Revolut {currency}"
            else:
                pocket_name = ptype or "Revolut"
            accounts.append({
                "externalId": pid, "name": pocket_name,
                "type": "CHECKING", "iban": None,
                "balance": _minor_to_major(_pick(pocket, "balance", "amount", default=0)),
                "currency": currency,
                "parentExternalId": wallet_id if wallet_id and wallet_id != pid else None,
                "transactions": [],
            })
            transaction_pocket_ids[pid] = pid
            if wallet_id and ptype == "CURRENT":
                current_ccys.setdefault(wallet_id, set()).add(currency)
    if on_progress:
        on_progress(len(accounts))

    # Each wallet's dominant currency: prefer the CURRENT pocket currency with the most
    # sibling accounts (pockets + vaults), breaking ties by highest balance then EUR, so an
    # empty trailing USD pocket never hijacks a primary EUR wallet.
    wallet_ids = {wallet_id for wallet_id, _ in wallets if wallet_id}
    wallet_currencies: Dict[str, str] = {}
    for wallet_id in wallet_ids:
        siblings = [a for a in accounts if a["parentExternalId"] == wallet_id]
        counts = Counter(a["currency"] for a in siblings)
        totals: Dict[str, float] = {}
        for a in siblings:
            totals[a["currency"]] = totals.get(a["currency"], 0.0) + a["balance"]
        candidates = current_ccys.get(wallet_id) or set(counts.keys())
        if candidates:
            wallet_currencies[wallet_id] = max(
                candidates,
                key=lambda c: (counts.get(c, 0), totals.get(c, 0.0), c == "EUR", c),
            )
        else:
            wallet_currencies[wallet_id] = "EUR"
    ibans: Dict[str, Optional[str]] = {}
    for wallet_id, ccy in wallet_currencies.items():
        ibans[wallet_id] = await _fetch_iban(page, device_id, wallet_id, ccy)

    accounts = _with_wallet_parents(accounts, wallet_currencies, ibans)

    for acc in accounts:
        pocket_id = transaction_pocket_ids.get(acc["externalId"])
        if pocket_id:
            acc["transactions"] = await _fetch_transactions(page, device_id, pocket_id, fiat)
            if on_progress:
                on_progress(len(accounts))

    _classify_internal_transfers(accounts)
    return {"accounts": accounts}


# ─── Automated login (enrolment) ───────────────────────────────────────────────

async def _logged_in(page) -> bool:
    try:
        return await page.evaluate(
            """async () => {
                const c = document.cookie.split(';').map(s=>s.trim())
                          .find(s=>s.startsWith('revo_device_id='));
                const dev = c ? c.split('=').slice(1).join('=') : '';
                const r = await fetch('/api/retail/token/info', {credentials:'include',
                  headers:{'x-device-id':dev,'x-browser-application':'WEB_CLIENT','x-client-version':'100.0'}});
                return r.status === 200;
            }""")
    except Exception:  # noqa: BLE001
        return False


_PHONE_INPUT = "input[name='phoneNumber'], input[inputmode='tel'], input[type='tel']"
# Single-field fallbacks when the passcode is not rendered as 6 separate boxes.
_PASSCODE_FIELD_INPUTS = ("input[type='password']", "input[inputmode='numeric']")


async def _click_continue(page) -> None:
    for name in ("Continuer", "Continue"):
        btn = page.get_by_role("button", name=name)
        if await btn.count():
            for _ in range(25):
                try:
                    if await btn.first.is_enabled():
                        await btn.first.click()
                        return
                except Exception:  # noqa: BLE001
                    pass
                await page.wait_for_timeout(300)
    await page.keyboard.press("Enter")


async def _passcode_inputs_present(page) -> bool:
    if await page.get_by_role("textbox").count() >= 6:
        return True
    for sel in _PASSCODE_FIELD_INPUTS:
        if await page.locator(sel).count():
            return True
    return False


async def _wait_for_login_screen(page, *, phone: bool = True) -> Optional[str]:
    """Wait (bounded) for the first login screen Revolut's SSO renders: "passcode", "phone", or
    "captcha" when an hCaptcha challenge stands in the way.

    app.revolut.com redirects to sso.revolut.com/signin, and the SPA only then decides which
    screen to show -- a known device lands on /passcode after a delay. A screen counts only once
    its inputs are rendered: the SPA switches the route (`/passcode`) before the passcode boxes
    exist, so the URL is never trusted and polling simply continues until the inputs show up.
    Returns None if nothing appeared in time.
    `phone=False` waits for the passcode screen only (the step after submitting the phone):
    the phone field stays on screen under a captcha, so the captcha is what ends that wait.
    A visible captcha takes precedence over both input screens because it blocks interaction.
    """
    for _ in range(LOGIN_SCREEN_WAIT_S * 1000 // LOGIN_SCREEN_POLL_MS):
        if await captcha.visible(page):
            return "captcha"
        if await _passcode_inputs_present(page):
            return "passcode"
        if phone and await page.locator(_PHONE_INPUT).count():
            return "phone"
        await page.wait_for_timeout(LOGIN_SCREEN_POLL_MS)
    return None


async def _fill_phone(page, phone: str) -> None:
    num = phone.strip().replace(" ", "")
    for pfx in ("+33", "0033"):
        if num.startswith(pfx):
            num = num[len(pfx):]
    if num.startswith("0"):
        num = num[1:]
    tel = page.locator(_PHONE_INPUT).first
    await tel.click()
    await tel.fill("")
    await tel.type(num, delay=70)
    await _click_continue(page)


async def _fill_passcode(page, passcode: str) -> bool:
    """Type the passcode; False when no passcode input is on the page (nothing was submitted)."""
    boxes = page.get_by_role("textbox")
    if await boxes.count() >= 6:
        await boxes.first.click()
        await page.keyboard.type(passcode, delay=120)  # 6-digit passcode auto-submits; no click
        return True
    for sel in _PASSCODE_FIELD_INPUTS:
        loc = page.locator(sel)
        if await loc.count():
            await loc.first.fill(passcode)
            await page.keyboard.press("Enter")
            return True
    return False


# ─── Per-member serialization ───────────────────────────────────────────────
# A persistent Camoufox profile can be opened by only ONE Firefox process at a time.
# Concurrent /sync calls for the same member (a double-click, or the daily scheduler
# overlapping a manual sync) would otherwise launch two browsers on the same profile
# and the second dies with "Firefox is already running". The sidecar runs as a single
# uvicorn worker (one event loop), so an in-process asyncio.Lock per member suffices.
_member_locks: Dict[str, asyncio.Lock] = {}

# Live sync progress, keyed identically to _member_locks (_profile_key(member_id)). Read by
# GET /progress/{member_id} so the backend can poll phase/countdown/accounts-found while the
# blocking POST /sync call is in flight -- same single-uvicorn-worker/single-event-loop safety
# rationale as _member_locks (plain dict, no lock needed). Overwritten (not deleted) each time a
# sync starts, and never cleared on completion: the backend polls it, so a lingering last phase
# is harmless and any stale state is replaced the moment a new sync starts.
_progress: Dict[str, dict] = {}


def _set_progress(member_id: str, phase: str, **extra: Any) -> None:
    _progress[_profile_key(member_id)] = {"phase": phase, "updatedAt": time.time(), **extra}


def _member_lock(member_id: str) -> asyncio.Lock:
    key = _profile_key(member_id)  # SAME key as the profile dir -- guard the resource, not the raw id
    lock = _member_locks.get(key)
    if lock is None:
        lock = asyncio.Lock()  # safe to create lazily: no await between get and set
        _member_locks[key] = lock
    return lock


def sync_in_progress() -> JSONResponse:
    """Flat 409 the backend parses (mirrors session_expired()'s flat 401)."""
    return JSONResponse(status_code=409, content={"error": "SYNC_IN_PROGRESS"})


# ─── Endpoints ────────────────────────────────────────────────────────────────

class SyncRequest(BaseModel):
    phoneNumber: str
    passcode: str
    memberId: str
    allowLogin: bool = True


async def _harvest_from_profile(member_id: str) -> Optional[Dict[str, Any]]:
    """Sync from an existing profile session WITHOUT logging in (headless). Returns the
    accounts if the session is still alive, or None if it's dead/absent -- in which case
    the caller performs a fresh login. This is what makes repeated syncs within a session's
    lifetime need no mobile approval, and lets a future keep-alive make daily sync free."""
    if not _has_profile(member_id):
        return None
    log.info("member %s: launching headless browser (session reuse attempt)", member_id)
    # A headless launch failure must leave the saved profile available for the next run.
    async with _open_camoufox(member_id, headless=True) as ctx:
        page = await ctx.new_page()
        await _settle(page)
        device_id = await _device_id(ctx)
        if not device_id:
            return None
        status = await refresh_access_token(page, device_id)
        if status == 401:
            return None
        if not 200 <= status < 300:
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        status = (await api_call(page, "/api/retail/token/info", device_id)).get("status", 0)
        if status == 401:
            return None
        if not 200 <= status < 300:
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        _set_progress(member_id, "HARVESTING")
        return await harvest_accounts(
            page, device_id, on_progress=lambda n: _set_progress(member_id, "HARVESTING", accountsFound=n))


@app.post("/sync")
async def sync(req: SyncRequest):
    """On-demand sync. First tries to reuse a still-live profile session (no login, no
    mobile approval). If the session is dead/absent, does an automated login (Camoufox
    fills phone+passcode; the user approves the push on their phone), then harvests.
    Credentials are used for this call only; the sidecar never stores them (the backend decides
    whether to remember them, encrypted).

    Serialized per member: a sync already in flight for this member holds the profile,
    so a second concurrent call fast-fails with 409 rather than colliding on the profile
    lock (which is what surfaced as a 500)."""
    lock = _member_lock(req.memberId)
    # locked() + `async with` is atomic here: single event loop, no await in between.
    if lock.locked():
        log.info("sync already in progress for member %s -- rejecting", req.memberId)
        return sync_in_progress()

    async with lock:
        _set_progress(req.memberId, "CHECKING_SESSION")
        log.info("member %s: checking for a reusable session", req.memberId)
        t0 = time.monotonic()
        try:
            reused = await _harvest_from_profile(req.memberId)
        except HTTPException:
            # A typed harvest failure is not an expired session or a reason to log in again.
            raise
        except BrowserLaunchError:
            return browser_launch_failed()
        except Exception as exc:
            log.warning("Revolut profile read failed error_type=%s", type(exc).__name__)
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
        if reused is not None:
            log.info("synced %d accounts (reused session) for member %s in %.1fs",
                     len(reused["accounts"]), req.memberId, time.monotonic() - t0)
            return reused
        if not req.allowLogin:
            log.info("member %s: no reusable session (%.1fs), fresh login disabled",
                     req.memberId, time.monotonic() - t0)
            return session_expired()
        log.info("member %s: no reusable session (%.1fs), starting fresh login",
                  req.memberId, time.monotonic() - t0)

        _set_progress(req.memberId, "LOGGING_IN")
        t0 = time.monotonic()
        try:
            async with _open_camoufox(req.memberId, headless=False, recover_profile=True) as ctx:
                page = await ctx.new_page()
                try:
                    await page.goto(APP_URL, wait_until="domcontentloaded", timeout=45000)
                    screen = await _wait_for_login_screen(page)
                    if screen is None:
                        log.warning("member %s: no login screen after %ss (url=%s)",
                                    safe(req.memberId), LOGIN_SCREEN_WAIT_S, safe(page.url.split("?")[0]))
                        return login_screen_timeout()
                    if screen == "phone":
                        await _fill_phone(page, req.phoneNumber)
                        screen = await _wait_for_login_screen(page, phone=False)
                    submitted = screen == "passcode" and await _fill_passcode(page, req.passcode)
                    if await captcha.visible(page):
                        screen = "captcha"
                except PlaywrightTimeout as exc:
                    log.warning("member %s: login step timed out (url=%s): %s", safe(req.memberId),
                                safe(page.url.split("?")[0]), safe(exc))
                    return upstream_format_changed()
                if screen == "captcha":
                    log.warning("member %s: Revolut served an hCaptcha challenge during login",
                                safe(req.memberId))
                    return human_verification_required()
                if not submitted:
                    log.warning("member %s: login did not reach a submitted passcode (screen=%s, url=%s)",
                                safe(req.memberId), screen, safe(page.url.split("?")[0]))
                    return upstream_format_changed()

                log.info("member %s: login form submitted in %.1fs, waiting up to %ss for mobile approval",
                          req.memberId, time.monotonic() - t0, ENROLMENT_APPROVE_WAIT_S)
                t0 = time.monotonic()
                approved = False
                for i in range(ENROLMENT_APPROVE_WAIT_S * 1000 // POLL_MS):
                    if await captcha.visible(page):
                        _set_progress(req.memberId, "LOGGING_IN")
                        log.warning("member %s: Revolut served an hCaptcha challenge while "
                                    "waiting for approval", safe(req.memberId))
                        return human_verification_required()
                    _set_progress(req.memberId, "AWAITING_APPROVAL",
                                  elapsedSeconds=i * POLL_MS // 1000,
                                  remainingSeconds=ENROLMENT_APPROVE_WAIT_S - i * POLL_MS // 1000)
                    if await _logged_in(page):
                        approved = True
                        break
                    await page.wait_for_timeout(POLL_MS)
                if not approved:
                    log.warning("member %s: mobile approval timed out after %.1fs",
                                 req.memberId, time.monotonic() - t0)
                    return JSONResponse(status_code=408, content={"error": "APPROVAL_TIMEOUT"})
                log.info("member %s: mobile approval received after %.1fs",
                          req.memberId, time.monotonic() - t0)

                device_id = await _device_id(ctx)
                await _settle(page)
                _set_progress(req.memberId, "HARVESTING")
                t0 = time.monotonic()
                result = await harvest_accounts(
                    page, device_id,
                    on_progress=lambda n: _set_progress(req.memberId, "HARVESTING", accountsFound=n))
                log.info("synced %d accounts (fresh login) for member %s in %.1fs",
                         len(result["accounts"]), req.memberId, time.monotonic() - t0)
                return result
        except BrowserLaunchError as exc:
            log.warning("member %s: fresh-login browser launch failed: %s", safe(req.memberId), safe(exc))
            return browser_launch_failed()


@app.get("/progress/{member_id}")
async def progress(member_id: str):
    return _progress.get(_profile_key(member_id), {"phase": None})


@app.delete("/session/{member_id}")
async def forget_profile(member_id: str):
    """Only explicit Forget can remove a profile that no longer opens."""
    # Never normalise an untrusted path component into another member's key.
    if not re.fullmatch(r"[1-9][0-9]*", member_id):
        raise HTTPException(400, "INVALID_DATA")
    async with _member_lock(member_id):
        _progress.pop(member_id, None)
        profile = os.path.join(PROFILES_ROOT, member_id)
        try:
            await asyncio.to_thread(shutil.rmtree, profile)
        except FileNotFoundError:
            return {"cleared": False}
        except OSError:
            raise HTTPException(503, "UPSTREAM_UNAVAILABLE") from None
        return {"cleared": True}
