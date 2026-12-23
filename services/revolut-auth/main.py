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
import os
import re
import shutil
import time
from contextlib import asynccontextmanager
from datetime import datetime, timezone
from typing import Any, Dict, Optional

from camoufox.async_api import AsyncCamoufox
from fastapi import HTTPException
from fastapi.responses import JSONResponse
from picsou_sidecar import CURSOR_MAX_SECONDS, configure_logging, create_app, safe
from playwright.async_api import TimeoutError as PlaywrightTimeout
from pydantic import BaseModel

import captcha
from harvest import api_call, harvest_accounts, refresh_access_token

log = configure_logging("revolut-auth")
app = create_app()


APP_URL = "https://app.revolut.com/"
HOME_URL = "https://app.revolut.com/home"

PROFILES_ROOT = os.environ.get("REVOLUT_PROFILES_DIR", "/data/revolut-profiles")

ENROLMENT_APPROVE_WAIT_S = 300
POLL_MS = 3000
LOGIN_SCREEN_WAIT_S = 30
LOGIN_SCREEN_POLL_MS = 300
CAMOUFOX_LAUNCH_TIMEOUT_S = float(os.environ.get("CAMOUFOX_LAUNCH_TIMEOUT_S", "60"))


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
    return AsyncCamoufox(headless=headless, humanize=CURSOR_MAX_SECONDS, os="linux",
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


async def _settle(page) -> None:
    """Let the SPA finish its SSO re-check / routing before we fire in-page fetches."""
    try:
        await page.goto(HOME_URL, wait_until="domcontentloaded", timeout=30000)
        await page.wait_for_load_state("networkidle", timeout=15000)
    except Exception:  # noqa: BLE001
        await page.wait_for_timeout(3000)
    await page.wait_for_timeout(1500)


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
