"""Read-only La Première Brique (LPB) authentication and portfolio sidecar.

LPB's app is server-rendered Rails (Devise sign-in, Hotwire Turbo) behind Cloudflare,
with no JSON API. Its sign-in form carries a reCAPTCHA v3 token, which a headless
Chromium does not get past, so everything runs in Camoufox (stealth Firefox, headful
under the shared Xvfb entrypoint). Nothing evades the reCAPTCHA beyond being a real
browser driven at human speed: a refused token is reported as CAPTCHA_BLOCKED.

- `/initiate` fills the form with the e-mail and password, ticks "Se souvenir de moi"
  and returns the browser's cookies as `sessionState`. LPB asks for no second factor.
- `/portfolio` replays the cookies, reads the wallet balance on the dashboard, then asks
  the app for its two exports: the portfolio ("Télécharger au format .xls" on
  /fr/investissements: loans and instalments) and the wallet's operations (/fr/mon-compte/
  portefeuille). LPB answers each request with 204 and later pushes a short-lived signed
  S3 URL over ActionCable (`ExportChannel`); the sidecar reads that frame, downloads the
  `.xlsx` outside the browser and hands it to `export_parser`.

Credentials, session cookies, export URLs and financial data are never logged.
"""

import asyncio
import json
from collections.abc import Callable
from datetime import date, datetime
from decimal import Decimal
from typing import Any, Literal
from urllib.parse import urlsplit
from zoneinfo import ZoneInfo

from camoufox.async_api import AsyncCamoufox
from export_parser import (
    LABEL_MAX_LENGTH,
    NAME_MAX_LENGTH,
    STATUS_MAX_LENGTH,
    PortfolioFormatError,
    parse_portfolio_export,
    parse_wallet_balance,
    parse_wallet_export,
    pending_subscriptions,
)
from fastapi import HTTPException
from picsou_sidecar import CURSOR_MAX_SECONDS, configure_logging, create_app, proxy_from_env
from picsou_sidecar.renewal import RenewalOnly, renewal_or_raise, renewed_cookies
from playwright.async_api import (
    Browser,
    BrowserContext,
    Error as PlaywrightError,
    Page,
    Request,
    Route,
    WebSocket,
)
from pydantic import BaseModel, ConfigDict, Field, ValidationError
from xlsx import MAX_FILE_BYTES

log = configure_logging("premiere-brique-auth")

APP_URL = "https://app.lapremierebrique.fr"
SIGN_IN_URL = APP_URL + "/fr/users/sign_in"
DASHBOARD_URL = APP_URL + "/?locale=fr"
INVESTMENTS_URL = APP_URL + "/fr/investissements"
WALLET_URL = APP_URL + "/fr/mon-compte/portefeuille"
EXPORT_HOST = "la-premiere-brique-production.s3.eu-west-1.amazonaws.com"
EXPORT_PATH_PREFIX = "/store/export/"
PARIS = ZoneInfo("Europe/Paris")

# The hosts the page may reach: the app, its reCAPTCHA and Cloudflare's challenge.
ALLOWED_HOSTS = ("lapremierebrique.fr", "recaptcha.net", "challenges.cloudflare.com")
ALLOWED_EXACT_HOSTS = ("www.gstatic.com",)  # reCAPTCHA's own scripts
# The app's scripts and styles come from a CloudFront distribution: passive loads only.
ASSET_HOST_SUFFIX = "cloudfront.net"
MAX_REDIRECTS = 5
BLOCKED_RESOURCE_TYPES = ("media", "font")
PASSIVE_RESOURCE_TYPES = ("script", "stylesheet")
ASSET_RESOURCE_TYPES = ("script", "stylesheet", "image")

SIGN_IN_TIMEOUT_MS = 30_000
NAVIGATION_TIMEOUT_MS = 30_000
TOKEN_TIMEOUT_MS = 15_000
EXPORT_TIMEOUT_SECONDS = 90
SUBSCRIBE_TIMEOUT_SECONDS = 15
# LPB rounds each withholding line to the cent: on a live account with ~500 of them the
# operations summed one cent short of the balance, read in the same session (2026-12-04).
WALLET_TOLERANCE_EUR = Decimal("0.05")
DOWNLOAD_TIMEOUT_MS = 30_000
RESOURCE_CLOSE_TIMEOUT_SECONDS = 5
TYPING_DELAY_MS = 90
# One headful Camoufox takes between 1 and 1.8 GiB of the 2 GiB container.
MAX_CONCURRENT_BROWSERS = 1
_browsers = 0
_browser_lock = asyncio.Lock()
_closing: set[asyncio.Task] = set()

RECAPTCHA_MARKER = "recaptcha"
# Devise's answer to a wrong e-mail or password, as LPB words it (2026-12-03).
INVALID_CREDENTIALS_MARKER = "mot de passe incorrect"
CHALLENGE_TITLES = ("just a moment", "un instant")


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    email: str = Field(min_length=3, max_length=254)
    password: str = Field(min_length=1, max_length=200)


class SessionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)


class InitiateResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: None
    mfaRequired: bool
    mfaType: None
    sessionState: str


class LoanPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    loanId: str = Field(min_length=1, max_length=64)
    kind: Literal["OPERATION", "RENTAL"]
    name: str = Field(min_length=1, max_length=NAME_MAX_LENGTH)
    status: str = Field(min_length=1, max_length=STATUS_MAX_LENGTH)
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

    project: str = Field(min_length=1, max_length=NAME_MAX_LENGTH)
    kind: Literal["OPERATION", "RENTAL"]
    number: int | None = Field(default=None, ge=0)
    status: str = Field(min_length=1, max_length=STATUS_MAX_LENGTH)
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

    operationId: str = Field(min_length=1, max_length=64)
    kind: Literal[
        "SUBSCRIPTION", "SUBSCRIPTION_CANCELLED", "REPAYMENT", "CSG_CRDS", "INCOME_TAX",
        "TOP_UP", "WALLET_INTEREST", "GIFT_CODE", "WITHDRAWAL", "OTHER",
    ]
    label: str = Field(min_length=1, max_length=LABEL_MAX_LENGTH)
    project: str | None = Field(default=None, max_length=NAME_MAX_LENGTH)
    instalmentNumber: int | None = Field(default=None, ge=0)
    method: str | None = Field(default=None, max_length=STATUS_MAX_LENGTH)
    amountEur: Decimal
    status: str = Field(min_length=1, max_length=STATUS_MAX_LENGTH)
    succeeded: bool
    executedAt: datetime


class PendingSubscriptionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    project: str = Field(min_length=1, max_length=NAME_MAX_LENGTH)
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
    # None when the wallet export could not be read: the loans and the balance still are.
    walletOperations: list[WalletOperationPayload] | None
    walletOperationsTotalEur: Decimal | None
    walletReconciled: bool | None
    # Subscriptions to projects still collecting, which the portfolio export does not list yet
    # (read from the wallet operations, so None with them).
    pendingSubscriptions: list[PendingSubscriptionPayload] | None
    snapshotComplete: bool
    sessionState: str


async def _acquire_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        if _browsers >= MAX_CONCURRENT_BROWSERS:
            log.warning("LPB browser capacity reached (%d)", _browsers)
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

    The teardown runs in its own task that a cancelled caller (a client that hung up)
    cannot stop half-way: a Firefox still alive must keep its slot (as bricks-auth).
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
                log.warning("LPB browser resource cleanup failed")
                if resource is camoufox:
                    log.warning("LPB browser may still be running: the next one could exceed the memory limit")
    finally:
        if camoufox is not None:
            await _release_browser_slot()


app = create_app(request_log=(log, "LPB"), validation_detail="INVALID_DATA")


def _https_host(url: str) -> str | None:
    """The lowercase host of an https URL on the default port without credentials, else None."""
    try:
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.port not in (None, 443) or parsed.username or parsed.password:
            return None
        return (parsed.hostname or "").lower() or None
    except ValueError:
        return None


def _is_allowed_url(url: str) -> bool:
    """An https URL on LPB, its reCAPTCHA or Cloudflare's challenge host."""
    host = _https_host(url)
    return host is not None and (
        host in ALLOWED_EXACT_HOSTS
        or any(host == allowed or host.endswith("." + allowed) for allowed in ALLOWED_HOSTS)
    )


def _url_key(url: str) -> tuple[str, str, str] | None:
    """An https URL as host, path and query, so the frame's spelling and the browser's compare equal
    (host case, an explicit default port). None for anything else."""
    host = _https_host(url)
    if host is None:
        return None
    try:
        parsed = urlsplit(url)
    except ValueError:
        return None
    return host, parsed.path, parsed.query


def _is_asset_url(url: str) -> bool:
    host = _https_host(url)
    return host is not None and host.endswith("." + ASSET_HOST_SUFFIX)


def _redirect_hops(request: Request) -> list[Request]:
    hops = []
    hop: Request | None = request
    while hop is not None and len(hops) <= MAX_REDIRECTS:
        hops.append(hop)
        hop = hop.redirected_from
    return hops


def _hop_allowed(hop: Request) -> bool:
    if _is_allowed_url(hop.url):
        return True
    try:
        return (
            _is_asset_url(hop.url)
            and hop.resource_type in ASSET_RESOURCE_TYPES
            and str(hop.method).upper() == "GET"
            and not hop.is_navigation_request()
        )
    except Exception:
        return False


def _refused(request: Request) -> bool:
    hops = _redirect_hops(request)
    return len(hops) > MAX_REDIRECTS or not all(_hop_allowed(hop) for hop in hops)


def _could_carry_secrets(request: Request) -> bool:
    """A navigation, a write verb, a body or a beacon's query could carry the e-mail or a cookie.

    A script or stylesheet load with a query (`gtm.js?id=...`) is a configuration fetch,
    not a beacon. Unknown means yes: an unreadable request is judged by the strictest rule.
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
        not _hop_allowed(hop) and _could_carry_secrets(hop) for hop in hops
    )


def _host(url: str) -> str:
    """The host name alone, for a log line: never the URL, its query or any page content."""
    try:
        return (urlsplit(url).hostname or "unparsable")[:100]
    except (ValueError, TypeError, AttributeError):
        return "unparsable"


class _Guard:
    """Refuse every request that leaves the allowed hosts; media and fonts are dropped.

    The same guard as bricks-auth: Playwright's Firefox routing may not hand every
    redirect hop to the route handler, so each finished or failed request is checked
    again. One off-list hop that could carry secrets closes the whole context, which
    fails the call in flight; a passive third-party load that slipped past is logged.

    One exception: the signed export URL LPB just pushed over the page's socket ([`expect`]).
    LPB's own script follows it to download the file, as a navigation Firefox does not route,
    while the sidecar downloads it outside the page. A plain GET of that exact URL takes the
    browser nowhere the sidecar is not going itself; closing on it failed the export at random.
    """

    def __init__(self, context: BrowserContext) -> None:
        self.context = context
        self.aborted: set[Request] = set()
        self.closing: asyncio.Task | None = None
        self.expected: set[tuple[str, str, str]] = set()

    def expect(self, url: str) -> None:
        """An export URL LPB pushed: the page following it is not an escape."""
        key = _url_key(url)
        if key is not None:
            self.expected.add(key)

    def _is_expected(self, request: Request) -> bool:
        """Every off-list hop is a plain GET of a pushed export URL, within the redirect cap."""
        try:
            hops = _redirect_hops(request)
            return len(hops) <= MAX_REDIRECTS and all(
                _hop_allowed(hop)
                or (_url_key(hop.url) in self.expected and str(hop.method).upper() == "GET"
                    and hop.post_data is None)
                for hop in hops
            )
        except Exception:
            return False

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
            hop = next((h for h in _redirect_hops(request) if not _hop_allowed(h)), request)
            host = _host(hop.url)
            if self._is_expected(request):
                log.info("LPB page followed the export link: %s", host)
                return
            if not _escaped(request):
                log.info("LPB page third-party sub-resource went out: %s", host)
                return
        except Exception:
            host = "unparsable"  # an unreadable request is judged by the strictest rule
        log.warning("LPB browser left the allowed hosts (%s): closing it", host)
        self.closing = asyncio.ensure_future(self._close())

    async def _close(self) -> None:
        try:
            await self.context.close()
        except Exception:
            pass  # already closed: the call in flight fails either way


async def _guard_requests(context: BrowserContext) -> None:
    guard = _Guard(context)
    # Kept on the context so an export can register the URL LPB pushes ([`_download_export`]).
    context.lpb_guard = guard  # type: ignore[attr-defined]
    await context.route("**/*", guard.route)
    context.on("requestfinished", guard.observe)
    context.on("requestfailed", guard.observe)


async def _open(
    storage_state: dict[str, Any] | None = None,
) -> tuple[AsyncCamoufox, Browser, BrowserContext, Page]:
    """A guarded browser with an empty page, or raises having released it."""
    # The proxy goes to the browser at launch: the export download (`context.request`) runs in the
    # driver, outside the page, and would not follow HTTPS_PROXY otherwise. Built before the slot
    # is taken, so a malformed proxy setting fails without holding it.
    camoufox = AsyncCamoufox(
        headless=False, humanize=CURSOR_MAX_SECONDS, os="linux", locale="fr-FR", block_webrtc=True,
        proxy=proxy_from_env(),
    )
    await _acquire_browser_slot()
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        browser = await camoufox.__aenter__()
        # Cookies only, as bricks-auth: LPB keeps its session in cookies.
        context = await browser.new_context(
            timezone_id="Europe/Paris",
            storage_state={"cookies": storage_state["cookies"]} if storage_state else None,
            service_workers="block",
            # The sidecar downloads the export itself; the copy the page's script starts is cancelled.
            accept_downloads=False,
        )
        await _guard_requests(context)
        page = await context.new_page()
    except BaseException:
        await _close_resources(context, browser, camoufox)
        raise
    return camoufox, browser, context, page


def _on_sign_in(url: str) -> bool:
    return urlsplit(url).path.rstrip("/").endswith("/users/sign_in")


async def _goto(page: Page, url: str) -> None:
    response = await page.goto(url, wait_until="domcontentloaded", timeout=NAVIGATION_TIMEOUT_MS)
    if response is not None and response.status in (403, 503) and (
        response.headers.get("cf-mitigated") == "challenge"
    ):
        raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED")
    if response is not None and response.status == 429:
        raise HTTPException(status_code=429, detail="RATE_LIMITED")
    if response is not None and response.status >= 500:
        log.warning("LPB page failed (status=%s)", response.status)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")


async def _flash_messages(page: Page) -> str:
    texts = await page.locator(".alert, .flash, [role=alert], .notice, .invalid-feedback").all_inner_texts()
    return " ".join(" ".join(text.split()) for text in texts)


async def _sign_in(page: Page, email: str, password: str) -> None:
    """Fill and send the sign-in form like a person would; raises on any refusal."""
    await _goto(page, SIGN_IN_URL)
    email_field = page.locator('input[name="user[email]"]')
    password_field = page.locator('input[name="user[password]"]')
    try:
        # Cloudflare may show its challenge first; the form appears once it clears.
        await email_field.wait_for(state="visible", timeout=NAVIGATION_TIMEOUT_MS)
    except PlaywrightError as exc:
        title = (await page.title()).casefold()
        if any(marker in title for marker in CHALLENGE_TITLES):
            raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED") from exc
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
    if not await password_field.count():
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    await page.wait_for_timeout(2_500)
    await email_field.click()
    await page.keyboard.type(email, delay=TYPING_DELAY_MS)
    await password_field.click()
    await page.keyboard.type(password, delay=TYPING_DELAY_MS)
    remember = page.locator('input[type="checkbox"][name="user[remember_me]"]')
    if await remember.count():
        # Hidden on narrow screens (`d-none d-lg-block`): set it without a click then.
        await remember.first.evaluate("box => { box.checked = true; }")
    try:
        # The page posts a reCAPTCHA v3 token with the form; it fetches it on load.
        await page.wait_for_function(
            "() => (document.getElementById('g-recaptcha-response-data-login') || {}).value",
            timeout=TOKEN_TIMEOUT_MS,
        )
    except PlaywrightError as exc:
        raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED") from exc
    await password_field.press("Enter")
    try:
        await page.wait_for_url(lambda url: not _on_sign_in(url), timeout=SIGN_IN_TIMEOUT_MS)
    except PlaywrightError:
        pass
    if _on_sign_in(page.url):
        raise sign_in_refusal(await _flash_messages(page))


def sign_in_refusal(messages: str) -> HTTPException:
    """What the messages left on the sign-in page mean; an unknown one is not a wrong password."""
    text = messages.casefold()
    if RECAPTCHA_MARKER in text:
        return HTTPException(status_code=403, detail="CAPTCHA_BLOCKED")
    if INVALID_CREDENTIALS_MARKER in text:
        return HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
    log.warning("LPB sign-in refused with an unknown message")
    return HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


async def _refreshed_session(context: BrowserContext, previous: str) -> str:
    """Keep the last confirmed state if the browser closed after the export."""
    try:
        return await _session_state(context)
    except PlaywrightError:
        log.warning("LPB session refresh failed: keeping the previous session")
        return previous


async def _session_state(context: BrowserContext) -> str:
    # The cookies alone, read directly: `storage_state()` also collects localStorage through
    # a throwaway page that asks for `bypassServiceWorker`, which Camoufox's Firefox refuses
    # once the app has stored anything (seen on a live sign-in, 2026-12-03).
    return json.dumps({"cookies": await context.cookies()}, separators=(",", ":"))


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
        log.warning("LPB %s: browser failed", step)
        return HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    log.error("LPB %s: unexpected failure (error_type=%s)", step, type(exc).__name__)
    return HTTPException(status_code=500, detail="INTERNAL_ERROR")


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    """Sign in with the e-mail and password; LPB asks for no second factor."""
    camoufox: AsyncCamoufox | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        camoufox, browser, context, page = await _open()
        await _sign_in(page, req.email, req.password)
        return {"processId": None, "mfaRequired": False, "mfaType": None,
                "sessionState": await _session_state(context)}
    except HTTPException:
        raise
    except Exception as exc:
        raise _browser_failure(exc, "authentication") from exc
    finally:
        await _close_resources(context, browser, camoufox)


def export_url_from_frame(payload: str | bytes) -> str | None:
    """The signed export URL in an ActionCable `ExportChannel` frame, else None."""
    try:
        frame = json.loads(payload)
        identifier = json.loads(frame.get("identifier") or "{}")
        message = frame.get("message")
    except (TypeError, ValueError, AttributeError):
        return None
    if not isinstance(identifier, dict) or identifier.get("channel") != "ExportChannel":
        return None
    url = message.get("export_url") if isinstance(message, dict) else None
    return url if isinstance(url, str) and _is_export_url(url) else None


def _is_export_url(url: str) -> bool:
    try:
        parsed = urlsplit(url)
    except ValueError:
        return False
    return (
        _https_host(url) == EXPORT_HOST
        and parsed.path.startswith(EXPORT_PATH_PREFIX)
        and parsed.path.endswith(".xlsx")
    )


def subscribed_to_exports(payload: str | bytes) -> bool:
    """True for ActionCable's confirmation that the page listens on `ExportChannel`."""
    try:
        frame = json.loads(payload)
        identifier = json.loads(frame.get("identifier") or "{}")
    except (TypeError, ValueError, AttributeError):
        return False
    return (
        frame.get("type") == "confirm_subscription"
        and isinstance(identifier, dict)
        and identifier.get("channel") == "ExportChannel"
    )


class _ExportWatch:
    """Collects the export URL LPB pushes over the page's ActionCable socket."""

    def __init__(self, on_url: Callable[[str], None] | None = None) -> None:
        loop = asyncio.get_running_loop()
        self.subscribed: asyncio.Future[None] = loop.create_future()
        self.url: asyncio.Future[str] = loop.create_future()
        # Told the URL in the frame's own callback: before the page's script can follow it.
        self.on_url = on_url

    def attach(self, socket: WebSocket) -> None:
        socket.on("framereceived", self.frame)

    def frame(self, payload: str | bytes) -> None:
        if subscribed_to_exports(payload) and not self.subscribed.done():
            self.subscribed.set_result(None)
        url = export_url_from_frame(payload)
        if url:
            # Every URL LPB pushes, not only the one downloaded: the page may follow any of them.
            if self.on_url is not None:
                self.on_url(url)
            if not self.url.done():
                self.url.set_result(url)

    def closed(self, *_: Any) -> None:
        # The guard closed the browser, or it died: nothing will push the URL any more.
        if not self.url.done():
            self.url.set_exception(HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE"))


async def _download_export(
    page: Page, context: BrowserContext, url: str, trigger: str, *, submit: bool = False,
) -> bytes:
    """Open `url`, ask for its export, and download the file LPB pushes.

    `trigger` is the export link, clicked; with `submit`, the export form, submitted.
    """
    guard: _Guard | None = getattr(context, "lpb_guard", None)
    watch = _ExportWatch(guard.expect if guard is not None else None)
    page.on("websocket", watch.attach)
    page.on("close", watch.closed)
    try:
        await _goto(page, url)
        if _on_sign_in(page.url):
            raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
        button = page.locator(trigger)
        if not await button.count():
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        # LPB broadcasts the URL once, to the channel's current listeners: ask only once the
        # page listens. If no confirmation comes, ask anyway (the page may subscribe on the click).
        try:
            await asyncio.wait_for(asyncio.shield(watch.subscribed), timeout=SUBSCRIBE_TIMEOUT_SECONDS)
        except asyncio.TimeoutError:
            log.info("LPB export channel not confirmed before the click")
        if submit:
            # A real form (the wallet's): submitting it fires the submit event Turbo handles.
            await button.first.evaluate("form => form.requestSubmit()")
        else:
            # The investments link sits in a `max-md:visually-hidden` block, which Camoufox's
            # window may fall into: Playwright then refuses a mouse click. rails-ujs listens for
            # the click event on the document, so dispatching it sends the same POST.
            await button.first.dispatch_event("click")
        try:
            export_url = await asyncio.wait_for(watch.url, timeout=EXPORT_TIMEOUT_SECONDS)
        except asyncio.TimeoutError as exc:
            log.warning("LPB export never arrived")
            raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    finally:
        page.remove_listener("websocket", watch.attach)
        page.remove_listener("close", watch.closed)
    # Outside the page (the guard keeps S3 off its hosts) and without redirects: the signed
    # URL needs no cookie, and LPB's cookies are not scoped to S3 anyway.
    response = await context.request.get(export_url, max_redirects=0, timeout=DOWNLOAD_TIMEOUT_MS)
    if response.status != 200:
        log.warning("LPB export download failed (status=%s)", response.status)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    length = response.headers.get("content-length")
    if length and length.isdigit() and int(length) > MAX_FILE_BYTES:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return await response.body()


async def _wallet_balance(page: Page) -> Decimal:
    await _goto(page, DASHBOARD_URL)
    if _on_sign_in(page.url):
        raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
    link = page.locator('a[href$="/mon-compte/portefeuille"]').filter(has_text="Solde")
    if not await link.count():
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return parse_wallet_balance(await link.first.inner_text())


async def _wallet_operations(page: Page, context: BrowserContext) -> list[dict[str, Any]] | None:
    """Every wallet operation, or None when the wallet export fails: the loans are read already.

    An expired session still fails the whole read, since nothing after it can work.
    """
    try:
        data = await _download_export(page, context, WALLET_URL, 'form[action$="/portefeuille/exports"]', submit=True)
        return parse_wallet_export(data)
    except HTTPException as exc:
        if exc.detail == "SESSION_EXPIRED":
            raise
        log.warning("LPB wallet export unavailable (detail=%s)", exc.detail)
    except PortfolioFormatError as exc:
        log.warning("LPB wallet export rejected (code=%s)", exc.code)
    except PlaywrightError:
        log.warning("LPB wallet export: browser failed")
    return None


def _today() -> date:
    """The day in Paris, LPB's own calendar for due instalments."""
    return datetime.now(PARIS).date()


def _first_party(cookie: dict) -> bool:
    domain = cookie["domain"].lstrip(".")
    return domain == "lapremierebrique.fr" or domain.endswith(".lapremierebrique.fr")


@app.post("/portfolio", response_model=PortfolioPayload | RenewalOnly)
async def portfolio(req: SessionRequest) -> dict | RenewalOnly:
    """Every loan and the wallet, read in one browser session, with the refreshed session."""
    storage_state = _decode_session(req.sessionState)
    replacement = None
    camoufox: AsyncCamoufox | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        camoufox, browser, context, page = await _open(storage_state)
        wallet = await _wallet_balance(page)
        # A readable wallet confirms the session before either export can fail.
        renewed = await renewed_cookies(context, storage_state["cookies"], in_scope=_first_party)
        if renewed:
            replacement = json.dumps({"cookies": renewed}, separators=(",", ":"))
        portfolio_file = await _download_export(page, context, INVESTMENTS_URL, "#export-button")
        snapshot = parse_portfolio_export(portfolio_file, _today())
        if not snapshot.pop("scheduleMatches"):
            raise PortfolioFormatError("PORTFOLIO_INCOMPLETE")
        operations = await _wallet_operations(page, context)
        operations_total = (
            sum((op["amountEur"] for op in operations if op["succeeded"]), Decimal("0.00"))
            if operations is not None else None
        )
        snapshot.update(
            walletEur=wallet,
            walletOperations=operations,
            walletOperationsTotalEur=operations_total,
            # Reported, not refused: the balance is LPB's own figure; the backend decides what an
            # unreconciled wallet means (a movement landing between the reads, a missing line).
            pendingSubscriptions=(
                pending_subscriptions(snapshot["loans"], operations) if operations is not None else None
            ),
            walletReconciled=(
                abs(operations_total - wallet) <= WALLET_TOLERANCE_EUR if operations_total is not None else None
            ),
            # Complete only when both exports were read.
            snapshotComplete=operations is not None,
            sessionState=await _refreshed_session(context, replacement or req.sessionState),
        )
        return PortfolioPayload.model_validate(snapshot).model_dump()
    except PortfolioFormatError as exc:
        log.warning("LPB export rejected (code=%s)", exc.code)
        return renewal_or_raise(replacement, HTTPException(status_code=502, detail=exc.code))
    except ValidationError:
        return renewal_or_raise(replacement, HTTPException(status_code=502, detail="INVALID_DATA"))
    except HTTPException as exc:
        return renewal_or_raise(replacement, exc)
    except Exception as exc:
        return renewal_or_raise(replacement, _browser_failure(exc, "portfolio read"))
    finally:
        await _close_resources(context, browser, camoufox)
