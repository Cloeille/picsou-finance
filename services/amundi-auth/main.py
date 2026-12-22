"""Read-only Amundi Épargne Salariale authentication and positions sidecar.

Playwright drives the two-screen login -- account number, then password behind
a self-solving FriendlyCaptcha -- and the mandatory second factor, either a push
validation in the "Mon Épargne" app or an SMS code, then reads the espace
épargnant's own read-only positions endpoint.
Credentials, OTP values, the bearer token and raw financial responses are
never logged.
"""

import asyncio
import json
import re
import time
import uuid
from decimal import Decimal
from typing import Any
from typing import Literal
from urllib.parse import urlsplit

from fastapi import HTTPException
from picsou_sidecar import PendingStore, configure_logging, create_app, otp_field_detail, proxy_from_env, upstream_unavailable
from pydantic import BaseModel, ConfigDict, Field, ValidationError
from playwright.async_api import (
    Browser,
    BrowserContext,
    Error as PlaywrightError,
    Page,
    Playwright,
    async_playwright,
)
from positions_parser import PositionsFormatError, parse_plans

log = configure_logging("amundi-auth")

DEFAULT_PORTAL = "epargnant.amundi-ee.com"
# The portals that serve this same application. Which one holds an account is only known once its
# credentials are accepted: the site then names the right portal (see `_next_step`). Credentials
# and the bearer only ever go to a host of this list.
PORTALS = frozenset({
    DEFAULT_PORTAL,
    "epargnant.amundi-tc.com",
    "epargnant.amundi-ca-assurances.com",
})
# Angular SPA with hash routing; "/" redirects here anyway, but going straight
# to the route avoids a redirect race on a cold load.
LOGIN_ROUTE = "/#/connexion"
# The dialog the application opens when the login answer names another portal ("Vous ne pouvez pas
# vous connecter sur ce site"). An element name of the application, not a text that can be reworded.
WRONG_PORTAL_DIALOG = "app-multisite-dialog"
_PORTAL_ADDRESS = re.compile(r"https://([a-z0-9.-]{1,100})")
# dispositifsMulti is the espace-épargnant (EE) endpoint. `positionsFonds`,
# which woob uses, is the employee-shareholding portal and 404s here.
POSITIONS_PATH = "/api/individu/dispositifsMulti?flagUrlFicheFonds=true&codeLangueIso2=fr"
AUTHENTICATED_API_PREFIX = "/api/individu/"
TOKEN_HEADER = "x-noee-authorization"

PENDING_TTL_SECONDS = 600
RESOURCE_CLOSE_TIMEOUT_SECONDS = 5
# The espace épargnant is a slow SPA: give the dashboard time to fire its first
# authenticated call, which is where the bearer is harvested from.
TOKEN_CAPTURE_TIMEOUT_SECONDS = 30
MFA_PROMPT_TIMEOUT_SECONDS = 20
LOGIN_FORM_TIMEOUT_SECONDS = 25
CONSENT_TIMEOUT_SECONDS = 8
PASSWORD_STEP_TIMEOUT_SECONDS = 20
OTP_INPUT_TIMEOUT_SECONDS = 10
# FriendlyCaptcha is proof-of-work and starts on its own; it settles in about a
# second on this hardware. The generous ceiling is for a loaded host.
CAPTCHA_SOLUTION_TIMEOUT_SECONDS = 45
SUBMIT_ENABLED_TIMEOUT_SECONDS = 15
# An unsolved widget still carries a short placeholder, so presence is not
# enough -- only a real proof-of-work token is this long.
MIN_CAPTCHA_SOLUTION_LENGTH = 100
# An app push has to be approved by a human on their phone. Amundi's own web
# client polls for about three minutes; stay under the Java adapter's timeout.
APP_VALIDATION_TIMEOUT_SECONDS = 120
SMS_VALIDATION_TIMEOUT_SECONDS = 45
POSITIONS_TIMEOUT_SECONDS = 30

# Every /initiate starts a Playwright driver and a Chromium process, and a
# pending second factor keeps its browser alive for PENDING_TTL_SECONDS. The
# backend throttles per IP, which does not bound this service in aggregate, so
# a handful of parallel callers could otherwise exhaust host memory.
MAX_CONCURRENT_BROWSERS = 4
_browsers = 0
_browser_lock = asyncio.Lock()


async def _acquire_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        if _browsers >= MAX_CONCURRENT_BROWSERS:
            log.warning("Amundi browser capacity reached (%d)", _browsers)
            raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
        _browsers += 1


async def _release_browser_slot() -> None:
    global _browsers
    async with _browser_lock:
        _browsers = max(0, _browsers - 1)


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    login: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=100)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=100)
    # Absent for an app push: there is nothing to type, the user approves on
    # their phone and the page moves on by itself.
    code: str | None = Field(default=None, pattern=r"^\d{6}$")


class PositionsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    isin: str | None = Field(default=None, max_length=12)
    fundCode: str | None = Field(default=None, max_length=20)
    label: str = Field(min_length=1, max_length=200)
    quantity: Decimal
    unitValue: Decimal | None = None
    valueEur: Decimal
    pnlEur: Decimal | None = None


class PlanPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    name: str = Field(min_length=1, max_length=200)
    planKind: str | None = Field(default=None, max_length=30)
    employer: str | None = Field(default=None, max_length=200)
    balanceEur: Decimal
    positions: list[PositionPayload]
    snapshotComplete: Literal[True]


class InitiateResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str | None
    mfaRequired: bool
    mfaType: str | None
    sessionState: str | None


class SessionResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str


class TokenCollector:
    """Harvests the `X-noee-authorization` bearer off the SPA's own traffic.

    The espace épargnant keeps the bearer in memory, so a Playwright storage
    state alone does not re-authenticate. Watching the requests the page makes
    is the one capture point that does not depend on Amundi's internal storage
    keys, which is what makes this survive their front-end refactors.
    """

    def __init__(self) -> None:
        self.token: str | None = None
        # The portal that served the authenticated call: the one positions are read from.
        self.portal = DEFAULT_PORTAL

    def attach(self, context: BrowserContext) -> None:
        context.on("request", self._on_request)

    def _on_request(self, request: Any) -> None:
        if self.token is not None:
            return
        try:
            if AUTHENTICATED_API_PREFIX not in request.url:
                return
            value = request.headers.get(TOKEN_HEADER)
            host = urlsplit(request.url).hostname
        except Exception:  # noqa: BLE001 - a dead request must never break login
            return
        if value and value.strip():
            self.token = value.strip()
            if host in PORTALS:
                self.portal = host

    async def wait(self, timeout_seconds: int) -> str | None:
        for _ in range(timeout_seconds * 4):
            if self.token is not None:
                return self.token
            await asyncio.sleep(0.25)
        return self.token


async def _close_resources(
    context: BrowserContext | None,
    browser: Browser | None,
    playwright: Playwright | None,
) -> None:
    """Also frees the browser slot.

    Keyed on `browser`, not `playwright`: `_new_browser` guarantees it either
    returns with a slot held and a live browser, or raises having released. A
    refused slot therefore leaves `playwright` set but nothing to give back.
    Every open path closes through here exactly once -- directly, or via
    `_dispose_pending_state` once the second factor resolves or expires.
    """
    if browser is not None:
        await _release_browser_slot()
    for resource, close_method in (
        (context, "close"),
        (browser, "close"),
        (playwright, "stop"),
    ):
        if resource is None:
            continue
        try:
            await asyncio.wait_for(
                getattr(resource, close_method)(),
                timeout=RESOURCE_CLOSE_TIMEOUT_SECONDS,
            )
        except Exception:
            log.warning("Amundi browser resource cleanup failed", exc_info=True)


async def _dispose_pending_state(state: dict[str, Any]) -> None:
    await _close_resources(
        state.get("context"),
        state.get("browser"),
        state.get("playwright"),
    )


_pending = PendingStore(dispose=_dispose_pending_state, log=log, ttl_seconds=PENDING_TTL_SECONDS)
app = create_app(
    request_log=(log, "Amundi"),
    background=_pending,
    validation_detail=otp_field_detail(),
)


async def _first_visible(page: Page, selectors: list[str]):
    for selector in selectors:
        locator = page.locator(selector).first
        try:
            if await locator.is_visible(timeout=800):
                return locator
        except Exception:
            continue
    return None


CONSENT_SELECTORS = [
    '#popin_tc_privacy_button_2',
    'button:has-text("Tout accepter")',
    '#popin_tc_privacy_button_3',
    'button:has-text("Continuer sans accepter")',
]
CONSENT_OVERLAY = '#privacy-overlay'


async def _wait_for_visible(page: Page, selectors: list[str], timeout_seconds: int):
    """`_first_visible` only glances; this waits for a slow Angular boot."""
    for _ in range(timeout_seconds * 4):
        found = await _first_visible(page, selectors)
        if found is not None:
            return found
        await asyncio.sleep(0.25)
    return None


async def _dismiss_consent(page: Page) -> None:
    """The TrustCommander overlay swallows every click until the banner is answered.

    It renders after the form does, so this has to wait for it rather than
    glance once -- otherwise the overlay is still up when the first field is
    clicked, and Playwright spends its whole timeout retrying a click that can
    never land.
    """
    consent = await _wait_for_visible(page, CONSENT_SELECTORS, CONSENT_TIMEOUT_SECONDS)
    if consent is None:
        return
    await consent.click()
    for _ in range(CONSENT_TIMEOUT_SECONDS * 4):
        try:
            if not await page.locator(CONSENT_OVERLAY).first.is_visible():
                return
        except PlaywrightError:
            return
        await asyncio.sleep(0.25)


async def _captcha_solution_length(page: Page) -> int:
    try:
        return await page.evaluate(
            "() => (document.querySelector('input[name=captcha]')?.value || '').length"
        )
    except PlaywrightError:
        return 0


async def _wait_for_captcha_solution(page: Page, timeout_seconds: int) -> bool:
    """FriendlyCaptcha computes its token in the page; just wait for it to land."""
    for _ in range(timeout_seconds * 4):
        if await _captcha_solution_length(page) >= MIN_CAPTCHA_SOLUTION_LENGTH:
            return True
        await asyncio.sleep(0.25)
    return False


async def _wait_until_enabled(page: Page, selectors: list[str], timeout_seconds: int):
    """The sign-in button stays disabled until Angular sees a valid form."""
    for _ in range(timeout_seconds * 4):
        button = await _first_visible(page, selectors)
        if button is not None and await button.is_enabled():
            return button
        await asyncio.sleep(0.25)
    return None


async def _type_into(page: Page, selectors: list[str], value: str) -> bool:
    """Type key by key rather than setting `value`.

    These inputs are masked and only register per-keystroke: a bulk fill lands
    as a single character, which leaves the form invalid and the submit button
    disabled with nothing on screen to explain why.
    """
    field = await _first_visible(page, selectors)
    if field is None:
        return False
    await field.click()
    await field.press_sequentially(value, delay=45)
    await field.blur()
    return True


async def _otp_inputs(page: Page):
    locator = page.locator(
        'input[autocomplete="one-time-code"], '
        '.code-input input, input[name*="otp" i], input[maxlength="1"]'
    )
    try:
        if await locator.first.is_visible(timeout=800):
            return locator
    except Exception:
        return None
    return None


async def _app_validation_visible(page: Page) -> bool:
    """The application waits for the push in a dialog of its own, `push2fa`. The texts are for a renamed
    one, and only count inside a dialog: a notice on the login page can mention the mobile app too, and
    taking it for the prompt leaves the user waiting for a push that was never sent (#1277)."""
    prompt = await _first_visible(page, [
        '#push2fa',
        'mat-dialog-container >> text=/notification/i',
        'mat-dialog-container >> text=/Mon Épargne/i',
        'mat-dialog-container >> text=/application mobile/i',
        'mat-dialog-container >> text=/valider.*application/i',
    ])
    return prompt is not None


def _encode_session(storage_state: dict[str, Any], token: str, portal: str) -> str:
    return json.dumps(
        {"storageState": storage_state, "token": token, "portal": portal},
        separators=(",", ":"),
    )


def _decode_session(raw: str) -> tuple[dict[str, Any], str, str]:
    try:
        decoded = json.loads(raw)
    except (TypeError, json.JSONDecodeError) as exc:
        raise HTTPException(status_code=400, detail="INVALID_DATA") from exc
    if not isinstance(decoded, dict):
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    storage_state = decoded.get("storageState")
    token = decoded.get("token")
    # A session stored before the portal was recorded could only come from the default one.
    portal = decoded.get("portal", DEFAULT_PORTAL)
    if not isinstance(storage_state, dict) or not isinstance(token, str) or not token:
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    if not isinstance(portal, str) or portal not in PORTALS:
        raise HTTPException(status_code=400, detail="INVALID_DATA")
    return storage_state, token, portal


async def _capture_session(
    context: BrowserContext,
    collector: TokenCollector,
    timeout_seconds: int,
) -> str:
    token = await collector.wait(timeout_seconds)
    if token is None:
        return ""
    storage_state = await context.storage_state()
    return _encode_session(storage_state, token, collector.portal)


# Amundi's anti-robot check is FriendlyCaptcha, a proof-of-work widget that
# solves itself without user interaction -- it does not fingerprint the browser.
# These two settings are cheap insurance against Amundi's other bot heuristics,
# and match the configuration the login flow was verified under.
LAUNCH_ARGS = ["--disable-blink-features=AutomationControlled"]
USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"
)


async def _new_browser(
    pw: Playwright,
    storage_state: dict[str, Any] | None = None,
) -> tuple[Browser, BrowserContext, TokenCollector]:
    await _acquire_browser_slot()
    try:
        browser = await pw.chromium.launch(headless=True, args=LAUNCH_ARGS, proxy=proxy_from_env())
    except BaseException:
        await _release_browser_slot()
        raise
    context = await browser.new_context(
        locale="fr-FR",
        timezone_id="Europe/Paris",
        user_agent=USER_AGENT,
        storage_state=storage_state,
    )
    # Images are left alone -- the login flow was verified with them loading,
    # and the saving is not worth re-validating for. Fonts and media are dead
    # weight either way.
    await context.route(
        "**/*",
        lambda route: route.abort()
        if route.request.resource_type in ("media", "font")
        else route.continue_(),
    )
    collector = TokenCollector()
    collector.attach(context)
    return browser, context, collector


async def _sign_in(page: Page, portal: str, login: str, password: str) -> None:
    """Submit the credentials on one portal, up to the click on "Connexion"."""
    await page.goto(f"https://{portal}{LOGIN_ROUTE}", wait_until="domcontentloaded", timeout=30_000)

    # Angular paints the form a beat after domcontentloaded, and the consent
    # overlay lands after that; both have to settle before anything is typed.
    if await _wait_for_visible(page, ['#identifiant'], LOGIN_FORM_TIMEOUT_SECONDS) is None:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    await _dismiss_consent(page)

    # Sign-in is two screens: the account number, then the password. Selector
    # lists are ordered most-specific first and deliberately redundant -- the
    # espace épargnant ships front-end changes without notice, and a missing
    # field must surface as UPSTREAM_FORMAT_CHANGED rather than as a
    # wrong-credentials accusation. The `name` attributes carry a per-load
    # UUID suffix, so only the ids are usable.
    typed = await _type_into(page, ['#identifiant', 'input[inputmode="numeric"]'], login)
    next_button = await _first_visible(page, [
        'button[type="submit"]:has-text("Suivant")', 'button:has-text("Suivant")',
    ])
    if not typed or not next_button:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    await next_button.click()

    password_field = None
    for _ in range(PASSWORD_STEP_TIMEOUT_SECONDS * 4):
        password_field = await _first_visible(page, ['#password', 'input[type="password"]'])
        if password_field is not None:
            break
        await asyncio.sleep(0.25)
    if password_field is None:
        # Amundi rejects an unknown account number on this step, before a
        # password is ever asked for.
        raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")

    if not await _type_into(page, ['#password', 'input[type="password"]'], password):
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

    if not await _wait_for_captcha_solution(page, CAPTCHA_SOLUTION_TIMEOUT_SECONDS):
        raise HTTPException(status_code=403, detail="CAPTCHA_BLOCKED")

    submit = await _wait_until_enabled(page, [
        'button[type="submit"]:has-text("Connexion")', 'button:has-text("Connexion")',
    ], SUBMIT_ENABLED_TIMEOUT_SECONDS)
    if submit is None:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    await submit.click()


async def _next_step(page: Page, collector: TokenCollector) -> tuple[str | None, str | None]:
    """What the site answers to the credentials: (second factor, None), or (None, the portal it names
    instead of this one), or (None, None) when it asks for nothing."""
    dialog = None
    for _ in range(MFA_PROMPT_TIMEOUT_SECONDS * 4):
        if collector.token is not None:
            return None, None
        dialog = await _first_visible(page, [WRONG_PORTAL_DIALOG])
        if dialog is not None:
            # Its text is filled in a beat after it opens. Nothing behind it is a second factor.
            named = _PORTAL_ADDRESS.search((await dialog.inner_text()).lower())
            if named is not None:
                return None, named.group(1)
        elif await _otp_inputs(page) is not None:
            return "SMS", None
        elif await _app_validation_visible(page):
            return "APP_PUSH", None
        await asyncio.sleep(0.25)
    if dialog is not None:
        raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
    return None, None


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: InitiateRequest) -> dict:
    await _pending.expire()
    process_id = str(uuid.uuid4())
    pw: Playwright | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        pw = await async_playwright().start()
        browser, context, collector = await _new_browser(pw)
        page = await context.new_page()
        await _sign_in(page, DEFAULT_PORTAL, req.login, req.password)
        mfa_type, named_portal = await _next_step(page, collector)
        if named_portal is not None:
            # The credentials were accepted, on a portal that does not hold this account (#1277). Signing in
            # on the one the site names is what its own "Poursuivre" button leads to, not another guess at a
            # password. Once only, and never to a host outside the list.
            if named_portal not in PORTALS or named_portal == DEFAULT_PORTAL:
                log.warning("Amundi named a portal this connector does not know (host=%s)", named_portal)
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            log.info("Amundi account held by another portal (host=%s)", named_portal)
            await _sign_in(page, named_portal, req.login, req.password)
            mfa_type, named_again = await _next_step(page, collector)
            if named_again is not None:
                log.warning("Amundi portals name each other (host=%s)", named_again)
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

        if mfa_type is not None:
            await _pending.put_or_raise(process_id, {
                "playwright": pw, "browser": browser, "context": context,
                "page": page, "collector": collector, "mfaType": mfa_type,
                "created_at": time.time(),
            })
            return {
                "processId": process_id,
                "mfaRequired": True,
                "mfaType": mfa_type,
                "sessionState": None,
            }

        # No second factor asked for: either this device is already trusted, or
        # the credentials were rejected and we are still sitting on the form.
        session_state = await _capture_session(context, collector, TOKEN_CAPTURE_TIMEOUT_SECONDS)
        await _close_resources(context, browser, pw)
        context = browser = pw = None
        if not session_state:
            raise HTTPException(status_code=401, detail="INVALID_CREDENTIALS")
        return {
            "processId": None,
            "mfaRequired": False,
            "mfaType": None,
            "sessionState": session_state,
        }
    except HTTPException:
        await _close_resources(context, browser, pw)
        raise
    except PlaywrightError as exc:
        await _close_resources(context, browser, pw)
        log.warning("Amundi authentication initiation failed", exc_info=True)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        await _close_resources(context, browser, pw)
        log.exception("Unexpected Amundi authentication initiation failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc


@app.post("/complete", response_model=SessionResponse)
async def complete(req: CompleteRequest) -> dict:
    state = await _pending.take(req.processId)
    if not state:
        raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")

    page: Page = state["page"]
    collector: TokenCollector = state["collector"]
    mfa_type: str = state["mfaType"]
    try:
        if mfa_type == "SMS":
            if req.code is None:
                raise HTTPException(status_code=400, detail="INVALID_OTP")
            # `is_visible`'s timeout is ignored in this Playwright version, so a
            # single glance can miss inputs that render a beat late.
            inputs = None
            for _ in range(OTP_INPUT_TIMEOUT_SECONDS * 4):
                inputs = await _otp_inputs(page)
                if inputs is not None:
                    break
                await asyncio.sleep(0.25)
            if inputs is None:
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
            count = await inputs.count()
            if count >= len(req.code):
                for index, digit in enumerate(req.code):
                    await inputs.nth(index).fill(digit)
            elif count == 1:
                await inputs.first.fill(req.code)
            else:
                raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")

            submit = await _first_visible(page, [
                'button[type="submit"]', 'button:has-text("Valider")',
                'button:has-text("Continuer")', 'button:has-text("Confirmer")',
            ])
            if submit:
                await submit.click()
            timeout = SMS_VALIDATION_TIMEOUT_SECONDS
        else:
            # Nothing to submit: the page polls Amundi's push endpoint on its
            # own while the user approves in the Mon Épargne app.
            timeout = APP_VALIDATION_TIMEOUT_SECONDS

        session_state = await _capture_session(state["context"], collector, timeout)
        if not session_state:
            if mfa_type == "SMS":
                raise HTTPException(status_code=401, detail="INVALID_OTP")
            raise HTTPException(status_code=408, detail="APP_VALIDATION_TIMEOUT")
        return {"sessionState": session_state}
    except HTTPException:
        raise
    except PlaywrightError as exc:
        log.warning("Amundi authentication completion failed", exc_info=True)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.exception("Unexpected Amundi authentication completion failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await _dispose_pending_state(state)


@app.post("/positions", response_model=list[PlanPayload])
async def positions(req: PositionsRequest) -> list[PlanPayload]:
    storage_state, token, portal = _decode_session(req.sessionState)

    pw: Playwright | None = None
    browser: Browser | None = None
    context: BrowserContext | None = None
    try:
        pw = await async_playwright().start()
        browser, context, _ = await _new_browser(pw, storage_state=storage_state)
        response = await context.request.get(
            f"https://{portal}{POSITIONS_PATH}",
            headers={
                "X-noee-authorization": token,
                "Accept": "application/json",
            },
            timeout=POSITIONS_TIMEOUT_SECONDS * 1000,
        )
        if response.status in (401, 403):
            raise HTTPException(status_code=401, detail="SESSION_EXPIRED")
        if not response.ok:
            log.warning("Amundi positions request failed (status=%d)", response.status)
            if response.status == 429 or response.status >= 500:
                raise upstream_unavailable(response.status, has_retry_after="retry-after" in response.headers)
            # A 404/400 means the endpoint moved or the query contract changed --
            # exactly how `positionsFonds` failed before it was corrected. Calling
            # that "incomplete plans" points the operator at the wrong cause.
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")
        try:
            payload = await response.json()
        except Exception as exc:  # noqa: BLE001 - an HTML error page lands here
            raise HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED") from exc
        return [PlanPayload.model_validate(plan) for plan in parse_plans(payload)]
    except PositionsFormatError as exc:
        log.warning("Amundi positions payload rejected (code=%s)", exc.code)
        raise HTTPException(status_code=502, detail=exc.code) from exc
    except ValidationError as exc:
        raise HTTPException(status_code=502, detail="INVALID_DATA") from exc
    except HTTPException:
        raise
    except PlaywrightError as exc:
        log.warning("Amundi positions browser failed", exc_info=True)
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE") from exc
    except Exception as exc:
        log.exception("Unexpected Amundi positions failure")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from exc
    finally:
        await _close_resources(context, browser, pw)
