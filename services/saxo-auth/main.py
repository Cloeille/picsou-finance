"""Read-only Saxo (SaxoInvestor) authentication and portfolio sidecar.

Playwright drives the SaxoInvestor login (identifier and password, then the second factor Saxo
asks for: a code by SMS or from an authenticator, or an approval in the Saxo app). Once signed
in, the web platform reads its own figures from the Saxo OpenAPI; this sidecar reads the same
endpoints (client, accounts, balances, positions) with the session of that browser, so no page is
parsed. Credentials, codes, tokens, browser state and raw financial answers are never logged.
"""

import asyncio
import json
import time
import uuid
from decimal import Decimal
from typing import Any, Coroutine, Literal
from urllib.parse import parse_qs, urlencode, urlsplit

from fastapi import HTTPException
from picsou_sidecar import PendingStore, configure_logging, create_app, otp_field_detail, upstream_unavailable
from playwright.async_api import (
    Browser,
    BrowserContext,
    Error as PlaywrightError,
    Page,
    Playwright,
    async_playwright,
)
from pydantic import BaseModel, ConfigDict, Field, ValidationError

from saxo_parser import SaxoFormatError, build_account, is_active_account, is_eur_account

log = configure_logging("saxo-auth")

SITE = "https://www.saxoinvestor.fr"
LOGIN_URL = f"{SITE}/login/"
APP_URL = f"{SITE}/investor/"
# The OpenAPI bases the web platform reaches: SaxoInvestor's same-origin relay, and Saxo's own
# gateway. A session is taken only from these, and a page link is followed only under one.
OPENAPI_BASES = (f"{SITE}/oapi", "https://gateway.saxobank.com/openapi")
# The portfolio service group answers only a signed-in session.
SIGNED_IN_PREFIX = "/port/"
POSITION_FIELD_GROUPS = "PositionBase,PositionView,DisplayAndFormat"
POSITIONS_PAGE_SIZE = 500
MAX_POSITION_PAGES = 20
MAX_ACCOUNT_PAGES = 10

# Stable test hooks of the login page (data-test-id), with generic fallbacks.
USERNAME_SELECTORS = ['[data-test-id="username"]', 'input[autocomplete="username"]']
# The login form's own password field: while it shows, the second factor has not started. A
# generic `type=password` is left out on purpose, a code field may use that type too.
PASSWORD_SELECTORS = ['[data-test-id="password"]', 'input[autocomplete="current-password"]']
SUBMIT_SELECTORS = ['[data-test-id="submit-button"]', 'button[type="submit"]']
CONSENT_SELECTORS = ['[data-test-id="cookies-dialog-accept-necessary-button"]',
                     'button:has-text("Nécessaires uniquement")']
OTP_SELECTORS = [
    'input[autocomplete="one-time-code"]',
    'input[data-test-id*="otp" i]',
    'input[data-test-id*="code" i]',
    'input[name*="otp" i]',
    'input[name*="code" i]',
    'input[inputmode="numeric"]',
]
OTP_SUBMIT_SELECTORS = [
    '[data-test-id="submit-button"]',
    'button[type="submit"]',
    'button:has-text("Valider")',
    'button:has-text("Confirmer")',
    'button:has-text("Continuer")',
]
LOGIN_ERROR_SELECTORS = ['[data-test-id*="error" i]', '[role="alert"]']
# An instruction to approve in the app, not any mention of an app: the login screens also
# advertise the mobile app ("Télécharger l'appli").
APP_PROMPT_SELECTORS = [
    'text=/(approuvez|validez|confirmez|autorisez).{0,80}(application|appli\\b|app\\b)/i',
    'text=/(approve|confirm|authori[sz]e).{0,80}\\bapp\\b/i',
    'text=/notification.{0,80}(envoy|sent|appareil|device|téléphone|phone)/i',
]

PENDING_TTL_SECONDS = 600
RESOURCE_CLOSE_TIMEOUT_SECONDS = 5
SHORT_ACTION_TIMEOUT_MS = 5_000
# Reading a control that is there answers at once; one that just went must not hold the answer for
# Playwright's own 30 s.
INSPECT_TIMEOUT_MS = 1_000
DIAGNOSTICS_SECONDS = 2
LOGIN_FORM_TIMEOUT_SECONDS = 20
SIGN_IN_TIMEOUT_SECONDS = 30
# Each answer stays under the backend's timeout for it: 90 s for /initiate, 150 s for /complete.
INITIATE_BUDGET_SECONDS = 80
OTP_VALIDATION_TIMEOUT_SECONDS = 45
APP_VALIDATION_TIMEOUT_SECONDS = 120
COMPLETE_BUDGET_SECONDS = 140
# Both budgets end with the session in hand: the last seconds are kept for capturing it, and the
# answer then waits a little for the browser to close, which goes on by itself if it takes longer.
SESSION_CAPTURE_SECONDS = 5
# The end of a sign-in wait, kept for opening the platform when the login left it unopened.
REOPEN_SECONDS = 12
# How long a page off the login screens must have shown no second factor before it is left.
SETTLE_SECONDS = 2
# Under this much time left, /initiate stops before submitting the login form: Saxo
# would send a code for an attempt that could no longer be kept.
SUBMIT_MIN_SECONDS_LEFT = 25
# /accounts: under the 150 s the backend waits for a portfolio.
ACCOUNTS_BUDGET_SECONDS = 140
CLEANUP_GRACE_SECONDS = 4
# A wrong code is only worth another try while the attempt still has time for one.
RETRY_MIN_SECONDS_LEFT = 30
# A wrong code keeps the attempt (same processId, same browser) for another try, up to this many
# codes in all: past it the attempt is disposed, before Saxo locks the login on repeated errors.
MAX_CODE_ATTEMPTS = 3
DATA_REQUEST_TIMEOUT_MS = 30_000

# Every /initiate starts a Chromium process and a pending second factor keeps it for up to
# PENDING_TTL_SECONDS: bound the service in aggregate, the backend only throttles per IP.
MAX_CONCURRENT_BROWSERS = 4
_browsers = 0
_browser_lock = asyncio.Lock()

LAUNCH_ARGS = ["--disable-blink-features=AutomationControlled"]
USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)

# Set by the init script once it restored the stored sessionStorage; never stored itself.
RESTORED_MARKER = "__picsou_restored"


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    login: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=100)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=100)
    # Absent for an app approval: there is nothing to type, the page moves on by itself.
    code: str | None = Field(default=None, pattern=r"^\d{6}$")


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    isin: str | None = Field(default=None, max_length=12)
    symbol: str = Field(min_length=1, max_length=30)
    label: str = Field(min_length=1, max_length=200)
    quantity: Decimal
    buyingPriceEur: Decimal | None = None
    currentPrice: Decimal | None = None
    quoteCurrency: str | None = Field(default=None, pattern=r"^[A-Z]{3}$")
    currentValueEur: Decimal
    pnlEur: Decimal | None = None


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=90)
    name: str = Field(min_length=1, max_length=100)
    type: Literal["PEA", "COMPTE_TITRES"]
    balanceEur: Decimal
    cashBalance: Decimal
    providerPositionsValueEur: Decimal
    positions: list[PositionPayload]
    snapshotComplete: Literal[True]


class InitiateResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str | None
    mfaRequired: bool
    mfaType: Literal["OTP", "APP_PUSH"] | None
    sessionState: str | None


class SessionResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str


def openapi_base(url: str) -> str | None:
    """The OpenAPI base `url` lies under, None for any other address."""
    return next((base for base in OPENAPI_BASES if url.startswith(base + "/")), None)


def on_base(base: str, link: str) -> str | None:
    """A `__next` page link as an absolute URL under `base`, None when it leaves Saxo's OpenAPI.

    Saxo may name the page in the gateway's form while the platform reads through the relay, or
    the other way round, absolute or host-relative: a link under either known base is moved onto
    `base`, so the session only ever goes where the platform's own calls went.
    """
    if link.startswith("/") and not link.startswith("//"):
        for known in OPENAPI_BASES:
            prefix = urlsplit(known).path
            if link.startswith(prefix + "/"):
                return base + link[len(prefix):]
        return None
    for known in OPENAPI_BASES:
        if link.startswith(known + "/"):
            return base + link[len(known):]
    return None


class SessionCollector:
    """Watches the platform's own OpenAPI traffic for the signed-in session.

    The login page's own OpenAPI calls carry no Authorization header; the platform's calls once
    signed in do. A successful call that carries a bearer, or any successful portfolio call, is
    the sign-in signal. It gives the base the platform uses and the header the data calls repeat
    (the latest one, as the platform renews its token). Watching the traffic does not depend on
    Saxo's login screens or storage keys.
    """

    def __init__(self) -> None:
        self.base: str | None = None
        # Where a portfolio call succeeded: the base that serves the data. The platform also sends
        # its bearer to the relay for calls (logging) that relay serves no portfolio for.
        self.port_base: str | None = None
        self.authorization: str | None = None
        # -1 is what Playwright gives for an answer without timings, such as a cached one.
        self.authorized_at = float("-inf")
        self.bearer_targets: set[str] = set()

    @property
    def signed_in(self) -> bool:
        return self.base is not None

    def attach(self, context: BrowserContext) -> None:
        context.on("response", self._on_response)

    def _on_response(self, response: Any) -> None:
        try:
            header = response.request.headers.get("authorization")
            bearer = header if header and header.lower().startswith("bearer ") else None
            if bearer is not None and len(self.bearer_targets) < 20:
                # Host and first path segments only, for a diagnostic line: never the token.
                parts = urlsplit(response.url)
                prefix = "/".join(parts.path.split("/")[:3])
                self.bearer_targets.add(f"{parts.netloc}{prefix} {response.status}")
            base = openapi_base(response.url)
            if base is None or response.status != 200:
                return
            path = response.url[len(base):]
            sent_at = response.request.timing["startTime"]
        except Exception:  # noqa: BLE001 - a dead response must never break the login
            return
        if path.startswith(SIGNED_IN_PREFIX):
            self.port_base = base
        elif bearer is None:
            return
        if self.base is None:
            self.base = base
        # By when the call was sent: a slow answer to an older one must not bring its token back.
        if bearer is not None and sent_at >= self.authorized_at:
            self.authorization = bearer
            self.authorized_at = sent_at

    def candidate_bases(self) -> list[str]:
        """The bases to read the portfolio from, best first: where a portfolio call succeeded,
        then Saxo's gateway, then the relay."""
        ordered = [self.port_base, OPENAPI_BASES[1], OPENAPI_BASES[0]]
        return list(dict.fromkeys(base for base in ordered if base))

    async def wait_until(self, deadline: float) -> bool:
        while not self.signed_in and time.monotonic() < deadline:
            await asyncio.sleep(0.25)
        return self.signed_in


async def _acquire_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        if _browsers >= MAX_CONCURRENT_BROWSERS:
            log.warning("Saxo browser capacity reached (%d)", _browsers)
            raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
        _browsers += 1


async def _release_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        _browsers = max(0, _browsers - 1)


async def _close(resource: Any, method: str) -> None:
    if resource is None:
        return
    try:
        await asyncio.wait_for(getattr(resource, method)(), timeout=RESOURCE_CLOSE_TIMEOUT_SECONDS)
    except Exception:
        log.warning("Saxo browser resource cleanup failed")


async def _close_resources(
    context: BrowserContext | None,
    browser: Browser | None,
    playwright: Playwright | None,
) -> None:
    """Also frees the browser slot, which goes with `playwright` (`_start_driver` took it). It is
    freed only once the browser and the driver have been closed (or their close given up on), so a
    new Chromium never starts while the old one is still shutting down."""
    try:
        await _close(context, "close")
        await _close(browser, "close")
        await _close(playwright, "stop")
    finally:
        if playwright is not None:
            await _release_browser_slot()


# Keeps a reference on the closings that outlive their answer: asyncio only holds tasks weakly.
_closings: set[asyncio.Task[None]] = set()


def _detach(closing: Coroutine[Any, Any, None]) -> asyncio.Task[None]:
    task = asyncio.create_task(closing)
    _closings.add(task)
    task.add_done_callback(_closings.discard)
    return task


async def _close_by(closing: Coroutine[Any, Any, None], deadline: float) -> None:
    """Runs `closing` as a task that owns the resources and their slot until it is done, and
    waits for it until `deadline` only: a slow Chromium must not cost the member their answer."""
    await asyncio.wait({_detach(closing)}, timeout=max(0.0, deadline - time.monotonic()))


async def _launch_driver() -> Playwright:
    return await async_playwright().start()


async def _stop_unclaimed_driver(starting: asyncio.Task[Playwright]) -> None:
    try:
        await _close(await starting, "stop")
    except Exception as exc:
        log.warning("Saxo browser driver failed to start (error_type=%s)", type(exc).__name__)
    finally:
        await _release_browser_slot()


async def _start_driver(deadline: float) -> Playwright:
    """The Playwright driver and a browser slot, both freed by `_close_resources`; TimeoutError past
    `deadline`. The slot is taken first, so starts that hang are bounded like browsers are.
    Cancelling a start would leave its process without an owner: one the caller does not get, late
    or not, is stopped by a task that keeps the slot until then."""
    if time.monotonic() >= deadline:
        raise TimeoutError
    await _acquire_browser_slot()
    starting = asyncio.create_task(_launch_driver())
    claimed = False
    try:
        await asyncio.wait({starting}, timeout=max(0.0, deadline - time.monotonic()))
        if not starting.done():
            raise TimeoutError
        driver = starting.result()
        claimed = True
        return driver
    finally:
        if not claimed:
            _detach(_stop_unclaimed_driver(starting))


async def _dispose_pending_state(state: dict[str, Any]) -> None:
    await _close_resources(state.get("context"), state.get("browser"), state.get("playwright"))


_pending = PendingStore(dispose=_dispose_pending_state, log=log, ttl_seconds=PENDING_TTL_SECONDS)
app = create_app(
    request_log=(log, "Saxo"),
    background=_pending,
    validation_detail=otp_field_detail(),
)


def _restore_script(session_storage: dict[str, str]) -> str:
    """Restores the platform's sessionStorage before any of its own scripts runs, once per tab
    and on the platform's top-level document only: Playwright's storage state carries cookies
    and localStorage only. Later documents keep what the platform renewed."""
    return (
        "((origin, marker, entries) => {"
        " if (window.top !== window || location.origin !== origin) return;"
        " if (sessionStorage.getItem(marker)) return;"
        " for (const [key, value] of Object.entries(entries)) sessionStorage.setItem(key, value);"
        " sessionStorage.setItem(marker, '1');"
        f"}})({json.dumps(SITE)}, {json.dumps(RESTORED_MARKER)}, {json.dumps(session_storage)});"
    )


_READ_SESSION_STORAGE = """
(marker) => {
    const out = {};
    for (let i = 0; i < sessionStorage.length; i++) {
        const key = sessionStorage.key(i);
        if (key !== marker) out[key] = sessionStorage.getItem(key);
    }
    return out;
}
"""

# The data calls run in the platform's own page with the header its own calls carry. Cookies go
# only to the same-origin relay, and a redirect is refused so a call never leaves its URL. The
# answer is returned as text and parsed with exact decimals.
_PAGE_FETCH = """
async ([url, authorization, timeoutMs]) => {
    try {
        const headers = { accept: 'application/json' };
        if (authorization) headers.authorization = authorization;
        const response = await fetch(url, {
            headers, credentials: 'same-origin', redirect: 'error',
            signal: AbortSignal.timeout(timeoutMs),
        });
        // The gateway is cross-origin: its Retry-After stays hidden, so only the relay can tell.
        const hasRetryAfter = response.type === 'basic' ? response.headers.has('retry-after') : null;
        return { status: response.status, text: await response.text(), hasRetryAfter };
    } catch (e) {
        return { status: 0, text: '' };
    }
}
"""


async def _new_browser(
    pw: Playwright,
    storage_state: dict[str, Any] | None = None,
    session_storage: dict[str, str] | None = None,
) -> tuple[Browser, BrowserContext, SessionCollector]:
    """A browser of the driver `pw`, whose slot stays with it: the caller closes both."""
    browser = await pw.chromium.launch(headless=True, args=LAUNCH_ARGS)
    try:
        context = await browser.new_context(
            locale="fr-FR",
            timezone_id="Europe/Paris",
            user_agent=USER_AGENT,
            viewport={"width": 1366, "height": 900},
            storage_state=storage_state,
        )
        if session_storage:
            await context.add_init_script(script=_restore_script(session_storage))
        await context.route(
            "**/*",
            lambda route: route.abort()
            if route.request.resource_type in ("media", "font")
            else route.continue_(),
        )
    except BaseException:
        # The caller holds no browser yet: close what was opened here.
        await _close(browser, "close")
        raise
    collector = SessionCollector()
    collector.attach(context)
    return browser, context, collector


async def _first_visible(page: Page, selectors: list[str]):
    for selector in selectors:
        locator = page.locator(selector).first
        try:
            if await locator.count() and await locator.is_visible():
                return locator
        except PlaywrightError:
            continue
    return None


async def _wait_for_visible(page: Page, selectors: list[str], timeout_seconds: float):
    deadline = time.monotonic() + timeout_seconds
    while time.monotonic() < deadline:
        found = await _first_visible(page, selectors)
        if found is not None:
            return found
        await asyncio.sleep(0.25)
    return None


async def _dismiss_consent(page: Page) -> None:
    button = await _wait_for_visible(page, CONSENT_SELECTORS, 3)
    if button is not None:
        try:
            await button.click(timeout=SHORT_ACTION_TIMEOUT_MS)
        except PlaywrightError:
            log.info("Saxo cookie banner could not be dismissed")


async def _otp_input(page: Page):
    """A visible code field that is neither the identifier nor the password field."""
    for selector in OTP_SELECTORS:
        locator = page.locator(selector)
        try:
            for index in range(await locator.count()):
                field = locator.nth(index)
                test_id = (await field.get_attribute("data-test-id", timeout=INSPECT_TIMEOUT_MS)) or ""
                autocomplete = (await field.get_attribute("autocomplete", timeout=INSPECT_TIMEOUT_MS)) or ""
                if test_id in ("username", "password") or autocomplete in ("username", "current-password"):
                    continue
                if await field.is_visible():
                    return field
        except PlaywrightError:
            continue
    return None


async def _login_error_visible(page: Page) -> bool:
    for selector in LOGIN_ERROR_SELECTORS:
        locator = page.locator(selector)
        try:
            for index in range(await locator.count()):
                element = locator.nth(index)
                if await element.is_visible() and (await element.inner_text(timeout=INSPECT_TIMEOUT_MS)).strip():
                    return True
        except PlaywrightError:
            continue
    return False


async def _app_prompt_visible(page: Page) -> bool:
    return await _first_visible(page, APP_PROMPT_SELECTORS) is not None


def _on_login_screens(page: Page) -> bool:
    return urlsplit(page.url).path.startswith("/login")


async def _capture_diagnostics(page: Page, label: str) -> None:
    """One log line on the screen the sidecar stopped on: the step, whether it is still a login
    screen, and which of the controls it knows are visible. Booleans only: never a screenshot,
    the page's text, its query string, a phone number or an identifier. Never raises, and gives up
    after DIAGNOSTICS_SECONDS."""
    try:
        async with asyncio.timeout(DIAGNOSTICS_SECONDS):
            controls = {
                "username": await _first_visible(page, USERNAME_SELECTORS) is not None,
                "password": await _first_visible(page, PASSWORD_SELECTORS) is not None,
                "code": await _otp_input(page) is not None,
                "app_prompt": await _app_prompt_visible(page),
                "error": await _login_error_visible(page),
            }
        log.info(
            "Saxo stopped at step=%s login_screen=%s %s",
            label,
            _on_login_screens(page),
            " ".join(f"{name}={visible}" for name, visible in controls.items()),
        )
    except Exception:
        log.warning("Saxo diagnostic failed (step=%s)", label)


def _encode_session(storage_state: dict[str, Any], session_storage: dict[str, str]) -> str:
    return json.dumps({"storageState": storage_state, "sessionStorage": session_storage},
                      separators=(",", ":"))


def _decode_session(raw: str) -> tuple[dict[str, Any], dict[str, str]]:
    try:
        decoded = json.loads(raw)
    except (TypeError, json.JSONDecodeError) as exc:
        raise HTTPException(status_code=400, detail="INVALID_DATA") from exc
    if not isinstance(decoded, dict):
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    storage_state = decoded.get("storageState")
    session_storage = decoded.get("sessionStorage") or {}
    if (
        not isinstance(storage_state, dict)
        or not isinstance(session_storage, dict)
        or not all(isinstance(k, str) and isinstance(v, str) for k, v in session_storage.items())
    ):
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    return storage_state, session_storage


async def _session_state(page: Page, context: BrowserContext, deadline: float) -> str:
    """The browser state to store, once the platform has settled after its sign-in, or before
    `deadline`: settling is optional, so it leaves the last two seconds to the capture itself."""
    try:
        async with asyncio.timeout(max(0.0, deadline - time.monotonic())):
            return await _capture_session(page, context, deadline - 2)
    except TimeoutError as exc:
        log.warning("Saxo session could not be captured in time")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc


async def _capture_session(page: Page, context: BrowserContext, settle_until: float) -> str:
    settle_ms = min(5.0, settle_until - time.monotonic()) * 1000
    # Playwright reads a timeout of 0 as "no timeout".
    if settle_ms >= 1:
        try:
            await page.wait_for_load_state("networkidle", timeout=settle_ms)
        except PlaywrightError:
            pass
    session_storage: dict[str, str] = {}
    if page.url.startswith(SITE + "/"):
        try:
            session_storage = await page.evaluate(_READ_SESSION_STORAGE, RESTORED_MARKER)
        except PlaywrightError:
            session_storage = {}
    return _encode_session(await context.storage_state(), session_storage)


async def _open_platform(page: Page, deadline: float) -> None:
    """Opens the platform for a login that ended elsewhere, if `deadline` leaves it time to load."""
    remaining = deadline - time.monotonic()
    if remaining < 5 or page.url.startswith(APP_URL):
        return
    try:
        await page.goto(APP_URL, wait_until="domcontentloaded", timeout=remaining * 1000)
    except PlaywrightError:
        # The site may have been navigating on its own: what it opens can still sign in.
        log.info("Saxo platform could not be opened after the login")


async def _await_sign_in(page: Page, collector: SessionCollector, deadline: float) -> bool:
    """Whether the platform signed in before `deadline`. When the login screens ended on another
    page without the platform loading, it is opened once, near the end of the same deadline; a page still
    on the login screens (a code being checked, an approval awaited) is never navigated away."""
    if await collector.wait_until(deadline - REOPEN_SECONDS):
        return True
    waiting = (
        _on_login_screens(page)
        # A second factor may be shown outside /login: the member may be about to answer it.
        or await _otp_input(page) is not None
        or await _app_prompt_visible(page)
    )
    if not waiting:
        await _open_platform(page, deadline)
    return await collector.wait_until(deadline)


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    started = time.monotonic()
    budget_end = started + INITIATE_BUDGET_SECONDS
    await _pending.expire()
    process_id = str(uuid.uuid4())
    pw: Playwright | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    submitted = False
    try:
        form_end = budget_end - SUBMIT_MIN_SECONDS_LEFT
        pw = await _start_driver(form_end)
        async with asyncio.timeout(max(0.0, form_end - time.monotonic())):
            browser, context, collector = await _new_browser(pw)
            page = await context.new_page()
            await page.goto(LOGIN_URL, wait_until="domcontentloaded", timeout=30_000)
            username = await _wait_for_visible(page, USERNAME_SELECTORS, LOGIN_FORM_TIMEOUT_SECONDS)
            password = await _first_visible(page, PASSWORD_SELECTORS)
            if username is None or password is None:
                await _capture_diagnostics(page, "login_form")
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            await _dismiss_consent(page)
            await username.fill(req.login)
            await password.fill(req.password)
            submit = await _first_visible(page, SUBMIT_SELECTORS)
            if submit is None:
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        submitted = True
        # The looks at the page count in the budget too: a page that stops answering must not hold
        # the answer past the backend's timeout.
        async with asyncio.timeout(max(0.0, budget_end - time.monotonic())):
            await submit.click(timeout=SHORT_ACTION_TIMEOUT_MS)

            # The second factor, or the platform itself, whichever shows first. While the login form
            # is still shown nothing else is classified: a rejected password shows its error there.
            # Both paths share one absolute deadline, under the backend's timeout for /initiate: an
            # answer the backend no longer waits for must not leave a parked browser behind.
            mfa_type: str | None = None
            sign_in_end = budget_end - SESSION_CAPTURE_SECONDS
            # The page off the login screens that asks for nothing, and since when.
            idle_url: str | None = None
            idle_since = 0.0
            reopened = False
            while not collector.signed_in and time.monotonic() < sign_in_end:
                if await _first_visible(page, PASSWORD_SELECTORS) is not None:
                    if await _login_error_visible(page):
                        raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
                elif await _otp_input(page) is not None:
                    mfa_type = "OTP"
                    break
                elif await _app_prompt_visible(page):
                    mfa_type = "APP_PUSH"
                    break
                elif _on_login_screens(page):
                    idle_url = None
                elif page.url != idle_url:
                    idle_url, idle_since = page.url, time.monotonic()
                elif (
                    not reopened
                    and time.monotonic() >= max(idle_since + SETTLE_SECONDS, sign_in_end - REOPEN_SECONDS)
                ):
                    reopened = True
                    await _open_platform(page, sign_in_end)
                await asyncio.sleep(0.25)

            if mfa_type is None:
                if not await _await_sign_in(page, collector, sign_in_end):
                    await _capture_diagnostics(page, "login_outcome")
                    if _on_login_screens(page) and await _login_error_visible(page):
                        raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
                    raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
                session_state = await _session_state(page, context, budget_end)
                return {"processId": None, "mfaRequired": False, "mfaType": None, "sessionState": session_state}

        if time.monotonic() >= budget_end:
            log.warning("Saxo second factor shown after the initiation budget")
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
        # From here the pending store owns the browser: `finally` leaves it open.
        await _pending.put_or_raise(process_id, {
            "playwright": pw, "browser": browser, "context": context, "page": page,
            "collector": collector, "mfaType": mfa_type, "created_at": time.time(),
            "codeAttempts": 0,
        })
        return {"processId": process_id, "mfaRequired": True, "mfaType": mfa_type, "sessionState": None}
    except HTTPException:
        raise
    except TimeoutError as exc:
        log.warning("Saxo login took too long (submitted=%s)", submitted)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except PlaywrightError as exc:
        log.warning("Saxo authentication initiation failed (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.error("Unexpected Saxo authentication initiation failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        # Closed exactly once, unless a pending second factor took ownership of it.
        if process_id not in _pending:
            await _close_by(_close_resources(context, browser, pw), budget_end + CLEANUP_GRACE_SECONDS)


async def _submit_code(page: Page, code: str) -> None:
    field = None
    deadline = time.monotonic() + 10
    while field is None and time.monotonic() < deadline:
        field = await _otp_input(page)
        if field is None:
            await asyncio.sleep(0.25)
    if field is None:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    await field.click(timeout=SHORT_ACTION_TIMEOUT_MS)
    # A retry after a wrong code finds the field still holding the previous digits.
    await field.fill("")
    await field.press_sequentially(code, delay=60)
    submit = await _first_visible(page, OTP_SUBMIT_SELECTORS)
    try:
        # A field that submits by itself on the sixth digit leaves the button disabled or gone.
        if submit is not None and await submit.is_enabled():
            await submit.click(timeout=SHORT_ACTION_TIMEOUT_MS)
        elif submit is None:
            await field.press("Enter", timeout=SHORT_ACTION_TIMEOUT_MS)
    except PlaywrightError:
        log.info("Saxo code submit was not needed or not possible")


def _can_retry(state: dict[str, Any]) -> bool:
    """Whether another code could still be typed on this attempt: codes and time left."""
    seconds_left = state["created_at"] + PENDING_TTL_SECONDS - time.time()
    return state.get("codeAttempts", 0) < MAX_CODE_ATTEMPTS and seconds_left >= RETRY_MIN_SECONDS_LEFT


@app.post("/complete", response_model=SessionResponse)
async def complete(req: CompleteRequest) -> dict:
    started = time.monotonic()
    budget_end = started + COMPLETE_BUDGET_SECONDS
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
    page: Page = state["page"]
    collector: SessionCollector = state["collector"]
    is_code = state["mfaType"] == "OTP"
    # Set only where the code alone was wrong and the browser still shows the code screen: the
    # attempt is then parked again for another try instead of being disposed.
    keep_pending = False
    try:
        # As in /initiate, what is asked of the page counts in the budget.
        async with asyncio.timeout(max(0.0, budget_end - time.monotonic())):
            if is_code:
                if req.code is None:
                    # Nothing was typed: the code screen is untouched, the member can still send one.
                    keep_pending = _can_retry(state)
                    if not keep_pending:
                        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
                    raise HTTPException(status_code=400, detail="INVALID_OTP")
                state["codeAttempts"] = state.get("codeAttempts", 0) + 1
                await _submit_code(page, req.code)
                wait = OTP_VALIDATION_TIMEOUT_SECONDS
            else:
                # Nothing to submit: the page waits on its own for the approval in the Saxo app.
                wait = APP_VALIDATION_TIMEOUT_SECONDS
            deadline = min(time.monotonic() + wait, budget_end - SESSION_CAPTURE_SECONDS)
            if not await _await_sign_in(page, collector, deadline):
                await _capture_diagnostics(page, "second_factor")
                if is_code and (await _otp_input(page) is not None or await _login_error_visible(page)):
                    keep_pending = _can_retry(state) and await _otp_input(page) is not None
                    if not keep_pending:
                        # The attempt is disposed below: say so, rather than invite another code
                        # the next call could only answer with AUTH_ATTEMPT_EXPIRED.
                        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
                    raise HTTPException(status_code=401, detail="INVALID_OTP")
                if not is_code and await _app_prompt_visible(page):
                    raise HTTPException(status_code=408, detail="APP_VALIDATION_TIMEOUT")
                # Another screen than the one the sidecar knows: a choice or a question to answer.
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            return {"sessionState": await _session_state(page, state["context"], budget_end)}
    except HTTPException:
        raise
    except TimeoutError as exc:
        log.warning("Saxo second factor took too long to settle")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except PlaywrightError as exc:
        log.warning("Saxo authentication completion failed (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.error("Unexpected Saxo authentication completion failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        if keep_pending:
            # Same processId and created_at: the retry stays within the attempt's original TTL.
            await _pending.repark(req.processId, state)
        else:
            await _close_by(_dispose_pending_state(state), budget_end + CLEANUP_GRACE_SECONDS)


class _NotServed(HTTPException):
    """A 404 from an OpenAPI base: that base does not serve the portfolio, the next one may."""

    def __init__(self) -> None:
        super().__init__(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


def _page_items(page: dict[str, Any]) -> tuple[list[Any], str | None, int | None]:
    """One page of an OpenAPI list: its items, its `__next` link (None at the end of the feed)
    and its `__count`. Only an absent or null `__next` ends the feed; any other value that is not
    a link, like a malformed `__count`, is a format change rather than a complete feed."""
    data = page.get("Data")
    if not isinstance(data, list):
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    link = page.get("__next")
    if link is not None and (not isinstance(link, str) or not link.strip()):
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    count = page.get("__count")
    if count is not None and (isinstance(count, bool) or not isinstance(count, int) or count < 0):
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return data, link.strip() if link is not None else None, count


def _list_scope(url: str) -> tuple[str, list[str]]:
    """What an OpenAPI list reads: its collection and the account it is limited to. The rows carry
    no account Picsou checks, so a link to another one would file its lines under this one."""
    parts = urlsplit(url)
    return parts.path, parse_qs(parts.query).get("AccountKey", [])


class _Reader:
    """The OpenAPI calls of one sync, made from the signed-in platform page."""

    def __init__(self, page: Page, base: str, collector: SessionCollector) -> None:
        self.page = page
        self.base = base
        self.collector = collector

    async def get(self, path_or_url: str) -> dict[str, Any]:
        url = path_or_url if path_or_url.startswith("https://") else f"{self.base}{path_or_url}"
        if on_base(self.base, url) != url:
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        # The latest bearer the platform used: it may renew its token while the portfolio is read.
        answer = await self.page.evaluate(
            _PAGE_FETCH, [url, self.collector.authorization, DATA_REQUEST_TIMEOUT_MS]
        )
        status = answer.get("status", 0)
        if status == 401:
            raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
        if status in (0, 403, 429) or status >= 500:
            # 403 is Saxo's edge refusing the call (or a missing permission), not an ended session.
            # Only a 502, 503 or 504 known to come without Retry-After is marked brief.
            raise upstream_unavailable(status, has_retry_after=answer.get("hasRetryAfter"))
        if status == 404:
            log.warning("Saxo portfolio read refused (status=404)")
            raise _NotServed()
        if status != 200:
            # By status only: an error body may echo account details.
            log.warning("Saxo portfolio read refused (status=%d)", status)
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        try:
            body = json.loads(answer.get("text") or "", parse_float=Decimal)
        except ValueError as exc:
            # Not JSON, or an integer longer than Python agrees to parse.
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
        if not isinstance(body, dict):
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        return body

    async def list(self, path: str, max_pages: int) -> list[Any]:
        """Every item of an OpenAPI list, all pages or nothing. When a page gives `__count`, the
        items read must match it at the end, whichever page gave it, and no other page may give a
        different one: a truncated feed is never taken for a complete one."""
        items: list[Any] = []
        count: int | None = None
        url = f"{self.base}{path}"
        scope = _list_scope(url)
        for _ in range(max_pages):
            data, link, page_count = _page_items(await self.get(url))
            items.extend(data)
            if count is None:
                count = page_count
            elif page_count is not None and page_count != count:
                log.warning("Saxo list count changed between pages (%d, then %d)", count, page_count)
                raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
            if link is None:
                if count is not None and count != len(items):
                    log.warning("Saxo list shorter than its count (read=%d, count=%d)", len(items), count)
                    raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
                return items
            # Never send the session to another host, nor read another collection or account.
            next_url = on_base(self.base, link)
            if next_url is None or _list_scope(next_url) != scope:
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            url = next_url
        raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")


async def open_reader(page: Page, collector: SessionCollector) -> tuple[_Reader, dict[str, Any]]:
    """The reader on the first base that serves the client, with that answer. A base that does not
    know the portfolio (404) gives way to the next; any other refusal or answer stands."""
    for base in collector.candidate_bases():
        reader = _Reader(page, base, collector)
        try:
            client = await reader.get("/port/v1/clients/me")
        except _NotServed:
            log.info("Saxo base does not serve the portfolio (host=%s)", urlsplit(base).netloc)
            continue
        log.info("Saxo portfolio read through host=%s", urlsplit(base).netloc)
        return reader, client
    log.warning("Saxo found no base serving the portfolio (bearer calls seen: %s)",
                ", ".join(sorted(collector.bearer_targets)) or "none")
    raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


async def read_accounts(reader: _Reader, client: dict[str, Any] | None = None) -> list[dict[str, Any]]:
    if client is None:
        client = await reader.get("/port/v1/clients/me")
    client_key = client.get("ClientKey")
    if not isinstance(client_key, str) or not client_key:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    accounts = await reader.list("/port/v1/accounts/me", MAX_ACCOUNT_PAGES)
    payload = []
    skipped = 0
    for account in accounts:
        # An unreadable row, or one without a readable currency (SaxoFormatError), fails the read:
        # only an account Saxo marks inactive, or one in a known other currency, is left out.
        if not isinstance(account, dict):
            raise HTTPException(status_code=502, detail="INVALID_DATA")
        if not is_active_account(account):
            continue
        if not is_eur_account(account):
            skipped += 1
            continue
        key = account.get("AccountKey")
        if not isinstance(key, str) or not key:
            raise HTTPException(status_code=502, detail="INVALID_DATA")
        query = urlencode({"ClientKey": client_key, "AccountKey": key})
        balance = await reader.get(f"/port/v1/balances?{query}")
        positions = await reader.list(
            f"/port/v1/positions?{query}&"
            + urlencode({"FieldGroups": POSITION_FIELD_GROUPS, "$top": POSITIONS_PAGE_SIZE}),
            MAX_POSITION_PAGES,
        )
        payload.append(build_account(account, balance, positions))
    if skipped:
        log.info("Saxo accounts not in EUR left out (count=%d)", skipped)
    if not payload:
        raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
    return payload


@app.post("/accounts", response_model=list[AccountPayload])
async def accounts(req: AccountsRequest) -> list[AccountPayload]:
    started = time.monotonic()
    storage_state, session_storage = _decode_session(req.sessionState)
    pw: Playwright | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        budget_end = started + ACCOUNTS_BUDGET_SECONDS
        pw = await _start_driver(budget_end)
        async with asyncio.timeout(max(0.0, budget_end - time.monotonic())):
            browser, context, collector = await _new_browser(pw, storage_state, session_storage)
            page = await context.new_page()
            await page.goto(APP_URL, wait_until="domcontentloaded", timeout=45_000)
            if not await collector.wait_until(time.monotonic() + SIGN_IN_TIMEOUT_SECONDS):
                if _on_login_screens(page):
                    # The stored session no longer opens the platform: Saxo shows its login again.
                    raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            reader, client = await open_reader(page, collector)
            return [AccountPayload.model_validate(account) for account in await read_accounts(reader, client)]
    except SaxoFormatError as exc:
        # The message names what was missing, never a value.
        log.warning("Saxo portfolio rejected (code=%s): %s", exc.code, exc)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except ValidationError as exc:
        raise HTTPException(status_code=502, detail="INVALID_DATA") from exc
    except HTTPException:
        raise
    except TimeoutError as exc:
        log.warning("Saxo portfolio read ran out of time")
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except PlaywrightError as exc:
        log.warning("Saxo portfolio browser failed (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.error("Unexpected Saxo portfolio failure (error_type=%s)", type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await _close_by(_close_resources(context, browser, pw), started + ACCOUNTS_BUDGET_SECONDS + CLEANUP_GRACE_SECONDS)
