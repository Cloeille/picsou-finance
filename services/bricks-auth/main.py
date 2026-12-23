"""Read-only Bricks.co authentication and portfolio sidecar.

Cloudflare answers a managed challenge to any non-browser client of
api.bricks.co, so everything runs inside Camoufox (stealth Firefox, headful
under the shared Xvfb entrypoint) sitting on app.bricks.co. The login does not
drive the form: it calls the same better-auth endpoints the app calls
(`sign-in/email`, `two-factor/send-otp`, `two-factor/verify-otp`) as
same-origin-with-credentials `fetch`es from the page, which keeps it off the
app's markup. Bricks always asks for a one-time code, so `/initiate` parks the
browser until `/complete` brings the code.

A session is the browser's cookies (the better-auth session cookie and
Cloudflare's clearance); it lived 30 days on the account this was verified
against. `/portfolio` hands back the refreshed state so the backend keeps the
latest cookie.

Credentials, codes, session cookies and raw financial responses are never logged.
"""

import asyncio
import json
import time
import uuid
from typing import Any
from urllib.parse import quote, urlsplit
from decimal import Decimal

from camoufox.async_api import AsyncCamoufox
from fastapi import HTTPException
from picsou_sidecar import PendingStore, configure_logging, create_app, otp_field_detail
from playwright.async_api import (
    Browser,
    BrowserContext,
    Error as PlaywrightError,
    Page,
    Request,
    Route,
)
from pydantic import BaseModel, ConfigDict, Field, ValidationError
from portfolio_parser import (
    NAME_MAX_LENGTH,
    PROPERTY_ID_MAX_LENGTH,
    PortfolioFormatError,
    contracts,
    parse_snapshot,
)

log = configure_logging("bricks-auth")

APP_URL = "https://app.bricks.co/"
API_URL = "https://api.bricks.co"
SIGN_IN_PATH = "/api/auth/sign-in/email"
SEND_OTP_PATH = "/api/auth/two-factor/send-otp"
VERIFY_OTP_PATH = "/api/auth/two-factor/verify-otp"
SESSION_PATH = "/api/auth/get-session"
PROPERTIES_PATH = "/investor/portfolio/properties"
PROPERTY_PATH = "/investor/portfolio/properties/{id}"
METRICS_PATH = "/investor/portfolio/wealth/home-metrics"
BALANCES_PATH = "/customers/balances"

CHALLENGE_TITLES = ("just a moment", "un instant")
# The hosts the page may reach: the app, its API, and Cloudflare's challenge.
ALLOWED_HOSTS = ("bricks.co", "challenges.cloudflare.com")
MAX_REDIRECTS = 5
BLOCKED_RESOURCE_TYPES = ("media", "font")
PASSIVE_RESOURCE_TYPES = ("script", "stylesheet")

CHALLENGE_TIMEOUT_SECONDS = 30
NAVIGATION_TIMEOUT_MS = 30_000
REQUEST_TIMEOUT_SECONDS = 20
REQUEST_EVALUATE_GRACE_SECONDS = 5
PENDING_TTL_SECONDS = 300
RESOURCE_CLOSE_TIMEOUT_SECONDS = 5
# The backend connector waits 150 s for `/portfolio`. Opening the page can take 60 s
# (navigation and challenge) and closing it 15 s: the reads, one per contract, get 60.
PORTFOLIO_READ_BUDGET_SECONDS = 60
# One headful Camoufox read a portfolio at about 980 MiB of anonymous memory (measured
# 2026-12-02), others reached 1.8 GiB (#1254): a second browser would get the 2 GiB
# container OOM-killed.
MAX_CONCURRENT_BROWSERS = 1
_browsers = 0
_browser_lock = asyncio.Lock()
_closing: set[asyncio.Task] = set()


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    # repr=False on each field: pydantic v2 has no model-wide switch.
    email: str = Field(min_length=3, max_length=254, repr=False)
    password: str = Field(min_length=1, max_length=200, repr=False)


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


class ContractPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    propertyId: str = Field(min_length=1, max_length=PROPERTY_ID_MAX_LENGTH)
    name: str = Field(min_length=1, max_length=NAME_MAX_LENGTH)
    refunded: bool
    valueEur: Decimal = Field(ge=0)


class PortfolioPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    currency: str
    contracts: list[ContractPayload]
    contractsTotalEur: Decimal = Field(ge=0)
    walletEur: Decimal = Field(ge=0)
    snapshotComplete: bool
    sessionState: str


async def _acquire_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        if _browsers >= MAX_CONCURRENT_BROWSERS:
            log.warning("Bricks browser capacity reached (%d)", _browsers)
            raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
        _browsers += 1


async def _release_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        _browsers = max(0, _browsers - 1)


async def _close_resources(
    context: BrowserContext | None,
    browser: Browser | None,
    camoufox: AsyncCamoufox | None,
) -> None:
    """Also frees the browser slot, which `camoufox` being set means is held, once closed.

    The teardown runs in its own task that a cancelled caller (a client that hung
    up, a sweep) cannot stop half-way: a Firefox still alive must keep its slot.
    """
    task = asyncio.ensure_future(_teardown(context, browser, camoufox))
    _closing.add(task)
    task.add_done_callback(_closing.discard)
    await asyncio.shield(task)


async def _teardown(
    context: BrowserContext | None,
    browser: Browser | None,
    camoufox: AsyncCamoufox | None,
) -> None:
    try:
        for resource, close in (
            (context, lambda: context.close()),
            (browser, lambda: browser.close()),
            (camoufox, lambda: camoufox.__aexit__(None, None, None)),
        ):
            if resource is None:
                continue
            try:
                await asyncio.wait_for(close(), timeout=RESOURCE_CLOSE_TIMEOUT_SECONDS)
            except Exception:
                log.warning("Bricks browser resource cleanup failed")
                if resource is camoufox:
                    # shortcut: the slot is freed anyway, since holding it would refuse every
                    # later sync until a restart; kill the process here if this is ever logged.
                    log.warning("Bricks browser may still be running: the next one could exceed the memory limit")
    finally:
        if camoufox is not None:
            await _release_browser_slot()


async def _dispose_pending_state(state: dict[str, Any]) -> None:
    await _close_resources(state.get("context"), state.get("browser"), state.get("camoufox"))


_pending = PendingStore(dispose=_dispose_pending_state, log=log, ttl_seconds=PENDING_TTL_SECONDS)
app = create_app(
    request_log=(log, "Bricks"),
    background=_pending,
    validation_detail=otp_field_detail(),
)


def _is_allowed_url(url: str) -> bool:
    """An https URL on Bricks or Cloudflare's challenge host, on the default port."""
    try:
        parsed = urlsplit(url)
        host = (parsed.hostname or "").lower()
        return (
            parsed.scheme == "https"
            and parsed.port in (None, 443)
            # `https://@app.bricks.co/` has an empty user name, which is still userinfo.
            and parsed.username is None
            and parsed.password is None
            and any(host == allowed or host.endswith("." + allowed) for allowed in ALLOWED_HOSTS)
        )
    except (ValueError, TypeError, AttributeError):
        return False  # an unreadable URL is not allowed


def _host(url: str) -> str:
    """The host name alone, for a log line: never the URL, its query or any page content."""
    try:
        return (urlsplit(url).hostname or "unparsable")[:100]
    except (ValueError, TypeError, AttributeError):
        return "unparsable"


async def _open(
    storage_state: dict[str, Any] | None = None,
) -> tuple[AsyncCamoufox, Browser, BrowserContext, Page]:
    """A browser on app.bricks.co past Cloudflare's challenge, or raises having released it."""
    await _acquire_browser_slot()
    camoufox: AsyncCamoufox | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        # Headful under the container's Xvfb (entrypoint.sh), like the other Camoufox
        # sidecars; Camoufox sets a consistent Firefox user agent and fingerprint itself.
        camoufox = AsyncCamoufox(headless=False, os="linux", locale="fr-FR", block_webrtc=True)
        browser = await camoufox.__aenter__()
        # Cookies only: restoring `origins` (localStorage) makes Playwright intercept a
        # throwaway page with bypassServiceWorker, which Camoufox's Firefox refuses while
        # service workers are blocked. Bricks keeps its session in cookies.
        context = await browser.new_context(
            timezone_id="Europe/Paris",
            storage_state={"cookies": storage_state["cookies"]} if storage_state else None,
            service_workers="block",
        )
        await _guard_requests(context)
        page = await context.new_page()
        await page.goto(APP_URL, wait_until="domcontentloaded", timeout=NAVIGATION_TIMEOUT_MS)
        if not await _past_challenge(page):
            raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED")
    except BaseException:
        if camoufox is None:
            await asyncio.shield(_release_browser_slot())  # no browser to close: only the slot is held
        await _close_resources(context, browser, camoufox)
        raise
    return camoufox, browser, context, page


def _redirect_hops(request: Request) -> list[Request]:
    hops = []
    hop: Request | None = request
    while hop is not None and len(hops) <= MAX_REDIRECTS:
        hops.append(hop)
        hop = hop.redirected_from
    return hops


def _refused(request: Request) -> bool:
    hops = _redirect_hops(request)
    return len(hops) > MAX_REDIRECTS or not all(_is_allowed_url(hop.url) for hop in hops)


def _could_carry_secrets(request: Request) -> bool:
    """A navigation, a write verb, a body or a beacon's query could carry the e-mail, the code or a cookie.

    A script or stylesheet load with a query (`gtm.js?id=...`) is a configuration
    fetch, not a beacon; any other resource with a query (pixel, fetch, beacon) is not.
    Unknown means yes: an unreadable request is judged by the strictest rule.
    """
    try:
        return (
            bool(request.is_navigation_request())
            or str(request.method).upper() not in ("GET", "HEAD", "OPTIONS")
            or request.post_data is not None
            or (bool(urlsplit(request.url).query) and request.resource_type not in PASSIVE_RESOURCE_TYPES)
        )
    except Exception:
        return True


def _escaped(request: Request) -> bool:
    """True when a hop that could carry secrets went out off the allowed hosts."""
    hops = _redirect_hops(request)
    return len(hops) > MAX_REDIRECTS or any(
        not _is_allowed_url(hop.url) and _could_carry_secrets(hop) for hop in hops
    )


class _Guard:
    """Refuse every request that leaves the allowed hosts; media and fonts are dropped.

    Playwright's Firefox routing may not hand every redirect hop to the route
    handler, so each finished or failed request's redirect chain is checked again:
    one off-list hop that could carry secrets (a navigation, a write verb or a
    body) closes the whole context, which fails the call in flight. A passive
    third-party GET that slipped past the route (Bricks' page loads analytics
    scripts) is only logged, as services/bnp-auth/bank.py does.
    """

    def __init__(self, context: BrowserContext) -> None:
        self.context = context
        self.aborted: set[Request] = set()
        self.closing: asyncio.Task | None = None

    async def route(self, route: Route) -> None:
        request = route.request
        try:
            if _refused(request) or request.resource_type in BLOCKED_RESOURCE_TYPES:
                self.aborted.add(request)
                await route.abort("blockedbyclient")
            else:
                await route.continue_()
        except PlaywrightError:
            pass  # the page closed under the request

    def observe(self, request: Request) -> None:
        if request in self.aborted:
            self.aborted.discard(request)  # refused before it left the browser
            return
        if self.closing is not None:
            return
        try:
            if not _refused(request):
                return
            hop = next((h for h in _redirect_hops(request) if not _is_allowed_url(h.url)), request)
            host = _host(hop.url)
            if not _escaped(request):
                log.info("Bricks page third-party sub-resource went out: %s", host)
                return
        except Exception:
            host = "unparsable"  # an unreadable request is judged by the strictest rule
        log.warning("Bricks browser left the allowed hosts (%s): closing it", host)
        self.closing = asyncio.ensure_future(self._close())

    async def _close(self) -> None:
        try:
            await self.context.close()
        except Exception:
            pass  # already closed: the call in flight fails either way


async def _close_websocket(ws: Any) -> None:
    # A coroutine, not a scheduled task: Playwright awaits it before opening the mock,
    # so the page never sees a spurious `open` before the close.
    await ws.close()


async def _guard_requests(context: BrowserContext) -> None:
    guard = _Guard(context)
    await context.route("**/*", guard.route)
    await context.route_web_socket("**/*", _close_websocket)
    context.on("requestfinished", guard.observe)
    context.on("requestfailed", guard.observe)


async def _past_challenge(page: Page) -> bool:
    for _ in range(CHALLENGE_TIMEOUT_SECONDS * 2):
        try:
            title = (await page.title()).lower()
        except PlaywrightError:
            if page.is_closed():
                raise  # a browser failure, not a challenge
            # The challenge reloads the page once solved: the title is unreadable mid-navigation.
            title = CHALLENGE_TITLES[0]
        if not any(marker in title for marker in CHALLENGE_TITLES):
            return True
        await asyncio.sleep(0.5)
    return False


async def _call(
    page: Page, method: str, path: str, body: dict[str, Any] | None = None, *, require_json: bool = False,
) -> tuple[int, Any]:
    """One API call made by the page itself: same TLS session and cookies as the app.

    Returns the status and the JSON body (None when there is none). A request
    Cloudflare challenges answers CAPTCHA_BLOCKED; a stalled one UPSTREAM_UNAVAILABLE.
    """
    url = API_URL + path
    challenged = False

    def watch(response: Any) -> None:
        # Cloudflare's challenge carries no CORS header, so the page only sees a
        # failed fetch; Playwright still sees the 403 and its `cf-mitigated`.
        nonlocal challenged
        if response.url == url and response.headers.get("cf-mitigated") == "challenge":
            challenged = True

    page.on("response", watch)
    try:
        result = await asyncio.wait_for(
            page.evaluate(
                """async ([url, method, body, timeoutMs]) => {
                    const controller = new AbortController();
                    const timer = setTimeout(() => controller.abort(), timeoutMs);
                    try {
                        // A direct API call never needs a redirect: refuse one rather than follow it off Bricks.
                        const init = {method, credentials: 'include', redirect: 'error', signal: controller.signal,
                                      headers: {Accept: 'application/json'}};
                        if (body !== null) {
                            init.headers['Content-Type'] = 'application/json';
                            init.body = JSON.stringify(body);
                        }
                        const response = await fetch(url, init);
                        let json = null, parsed = false;
                        try { json = await response.json(); parsed = true; } catch (e) {
                            if (controller.signal.aborted) throw e;  // a stalled body is a timeout
                            json = null;
                        }
                        return {status: response.status, body: json, parsed,
                                challenged: response.headers.get('cf-mitigated') === 'challenge'};
                    } catch (e) {
                        if (controller.signal.aborted) return {timedOut: true};
                        throw e;
                    } finally {
                        clearTimeout(timer);
                    }
                }""",
                [url, method, body, REQUEST_TIMEOUT_SECONDS * 1000],
            ),
            timeout=REQUEST_TIMEOUT_SECONDS + REQUEST_EVALUATE_GRACE_SECONDS,
        )
    except asyncio.TimeoutError as exc:
        if challenged:
            raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED") from None
        log.warning("Bricks request timed out")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except PlaywrightError:
        if challenged:
            raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED") from None
        raise
    finally:
        page.remove_listener("response", watch)
    if challenged or result.get("challenged"):
        raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED")
    if result.get("timedOut"):
        log.warning("Bricks request timed out")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    status = result.get("status")
    if status == 429:
        raise HTTPException(status_code=429, detail="RATE_LIMITED")
    if not isinstance(status, int) or status >= 500:
        log.warning("Bricks request failed (status=%s)", status)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    if require_json and 200 <= status < 300 and not result.get("parsed"):
        # A JSON `null` and a body that is not JSON both read as None: only the first means something.
        log.warning("Bricks answered a non-JSON body (status=%s)", status)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return status, result.get("body")


async def _get(page: Page, path: str) -> Any:
    """A read with a live session: 401 is the session gone, any other non-2xx a moved endpoint."""
    status, body = await _call(page, "GET", path)
    if status == 401:
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    if not 200 <= status < 300 or body is None:
        log.warning("Bricks read failed (status=%s)", status)
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return body


async def _signed_in(page: Page) -> bool:
    """False only when Bricks answers that there is no session: any other answer is not an expiry."""
    status, body = await _call(page, "GET", SESSION_PATH, require_json=True)
    if status == 200 and isinstance(body, dict) and isinstance(body.get("session"), dict):
        return True
    # better-auth answers 200 `null` without a session; 401 is a rejected cookie.
    if status == 401 or (status == 200 and (body is None or (isinstance(body, dict) and "session" in body and body["session"] is None))):
        return False
    log.warning("Bricks session check failed (status=%s)", status)
    raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


async def _session_state(context: BrowserContext) -> str:
    # The cookies only: `_open` restores nothing else.
    state = await context.storage_state()
    return json.dumps({"cookies": state["cookies"]}, separators=(",", ":"))


def _decode_session(raw: str) -> dict[str, Any]:
    try:
        state = json.loads(raw)
    except (TypeError, json.JSONDecodeError) as exc:
        raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE") from exc
    if not isinstance(state, dict) or not isinstance(state.get("cookies"), list):
        raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE")
    return state


def _browser_failure(exc: Exception, step: str) -> HTTPException:
    if isinstance(exc, PlaywrightError):
        log.warning("Bricks %s: browser failed", step)
        return HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    log.error("Bricks %s: unexpected failure (error_type=%s)", step, type(exc).__name__)
    return HTTPException(status_code=500, detail="INTERNAL_ERROR")


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    """Sign in with the e-mail and password, then ask Bricks to send the code."""
    await _pending.expire()
    camoufox: AsyncCamoufox | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        camoufox, browser, context, page = await _open()
        status, body = await _call(page, "POST", SIGN_IN_PATH, {"email": req.email, "password": req.password})
        if status in (400, 401):
            # better-auth answers a wrong e-mail or password with 401.
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
        if status != 200 or not isinstance(body, dict):
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

        if not body.get("twoFactorRedirect"):
            if not await _signed_in(page):
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            return {"processId": None, "mfaRequired": False, "mfaType": None,
                    "sessionState": await _session_state(context)}

        methods = body.get("twoFactorMethods")
        if not isinstance(methods, list) or "otp" not in methods:
            # An authenticator-app code (TOTP) is not driven here.
            raise HTTPException(status_code=400, detail="MFA_TYPE_UNSUPPORTED")
        status, sent = await _call(page, "POST", SEND_OTP_PATH, {})
        if status != 200 or not (isinstance(sent, dict) and sent.get("status") is True):
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

        process_id = str(uuid.uuid4())
        await _pending.put_or_raise(process_id, {
            "camoufox": camoufox, "browser": browser, "context": context, "page": page,
            "created_at": time.time(),
        })
        camoufox = browser = context = None  # the pending store owns them now
        return {"processId": process_id, "mfaRequired": True, "mfaType": "OTP", "sessionState": None}
    except HTTPException:
        raise
    except Exception as exc:
        raise _browser_failure(exc, "authentication") from exc
    finally:
        await _close_resources(context, browser, camoufox)


@app.post("/complete", response_model=SessionResponse)
async def complete(req: CompleteRequest) -> dict:
    """Send the code; a wrong one leaves the attempt open for another try."""
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
    owned = True
    try:
        page: Page = state["page"]
        status, _ = await _call(page, "POST", VERIFY_OTP_PATH, {"code": req.code})
        if status in (400, 401):
            # better-auth keeps the code valid for a few more tries. `repark`
            # disposes the state itself if it cannot park it.
            owned = False
            await _pending.repark(req.processId, state)
            raise HTTPException(status_code=401, detail="INVALID_OTP")
        if status == 403:
            # Too many wrong codes: this attempt is spent, a new login sends a new code.
            raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
        if status != 200 or not await _signed_in(page):
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        return {"sessionState": await _session_state(state["context"])}
    except HTTPException:
        raise
    except Exception as exc:
        raise _browser_failure(exc, "code verification") from exc
    finally:
        if owned:
            await _dispose_pending_state(state)


async def _read_portfolio(page: Page) -> dict[str, Any]:
    if not await _signed_in(page):
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    properties = await _get(page, PROPERTIES_PATH)
    ongoing, _ = contracts(properties)
    details = {}
    for entry in ongoing:
        property_id = entry["propertyId"].strip()
        details[property_id] = await _get(page, PROPERTY_PATH.format(id=quote(property_id, safe="")))
    metrics = await _get(page, METRICS_PATH)
    balances = await _get(page, BALANCES_PATH)
    return parse_snapshot(properties, details, metrics, balances)


@app.post("/portfolio", response_model=PortfolioPayload)
async def portfolio(req: SessionRequest) -> dict:
    """Every contract and the wallet, read in one browser session, with the refreshed session."""
    storage_state = _decode_session(req.sessionState)
    await _pending.expire()
    camoufox: AsyncCamoufox | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        camoufox, browser, context, page = await _open(storage_state)
        snapshot = await asyncio.wait_for(_read_portfolio(page), timeout=PORTFOLIO_READ_BUDGET_SECONDS)
        snapshot["sessionState"] = await _session_state(context)
        return PortfolioPayload.model_validate(snapshot).model_dump()
    except PortfolioFormatError as exc:
        log.warning("Bricks payload rejected (code=%s)", exc.code)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except ValidationError as exc:
        raise HTTPException(status_code=502, detail="INVALID_DATA") from exc
    except asyncio.TimeoutError as exc:
        log.warning("Bricks portfolio read ran out of time")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except HTTPException:
        raise
    except Exception as exc:
        raise _browser_failure(exc, "portfolio read") from exc
    finally:
        await _close_resources(context, browser, camoufox)
