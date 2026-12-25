"""Read-only Groupama PEE connector. Only the portal session crosses the login boundary."""

import asyncio
import json
import re
import secrets
import time
from contextlib import AsyncExitStack, asynccontextmanager
from urllib.parse import urlsplit

from fastapi import HTTPException, Response
from picsou_sidecar import PendingStore, configure_logging, create_app, otp_field_detail, proxy_from_env
from playwright.async_api import Error as BrowserError, Page, async_playwright
from pydantic import BaseModel, ConfigDict, Field, SecretStr

from portfolio import read_plans

ORIGIN = "https://www.gestion-epargne-salariale.fr"
ROOT = "/groupama-es/espace-client/fr/"
LOGIN = ORIGIN + ROOT + "identification/authentification.html"
SAVER = ROOT + "epargnants/"
POSITIONS = ORIGIN + SAVER + "mon-epargne/situation-financiere-detaillee/index.html"
OTP = ('input[name="otp_password"]:visible, input[autocomplete="one-time-code"]:visible, '
       'input[inputmode="numeric"]:visible, input[name*="otp" i]:visible')
ERROR = '#ident-error-message:visible, [role="alert"]:visible, .ei_appl_error:visible, .blocmsg.err:visible'
log = configure_logging("groupama-es-auth")
login_slots = asyncio.BoundedSemaphore(2)
# Abandoned challenges must not block a read with an existing session.
read_slots = asyncio.BoundedSemaphore(1)


class Request(BaseModel):
    model_config = ConfigDict(extra="forbid")


class Login(Request):
    login: str = Field(min_length=1, max_length=100, repr=False)
    password: SecretStr = Field(min_length=1, max_length=100)


class Challenge(Request):
    processId: str = Field(min_length=1, max_length=100, repr=False)


class Confirmation(Challenge):
    code: str = Field(pattern=r"^[0-9]{4,8}$", repr=False)


class Read(Request):
    sessionState: SecretStr = Field(min_length=2, max_length=2_000_000)


async def dispose(state):
    try:
        await state["resources"].aclose()
    except Exception as exc:
        log.warning("Browser cleanup failed (%s)", type(exc).__name__)


pending = PendingStore(dispose=dispose, log=log, max_size=2)
app = create_app(background=pending, validation_detail=otp_field_detail())


@asynccontextmanager
async def operation():
    # Browser exceptions can contain form values, URLs or document fragments.
    try:
        async with asyncio.timeout(100):
            yield
    except HTTPException:
        raise
    except (BrowserError, TimeoutError):
        raise HTTPException(502, "UPSTREAM_UNAVAILABLE") from None
    except Exception as exc:
        log.error("Portal operation failed (%s)", type(exc).__name__)
        raise HTTPException(500, "INTERNAL_ERROR") from None


def portal_path(url):
    if not url.startswith(ORIGIN + ROOT):
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    return urlsplit(url).path


async def open_page(resources: AsyncExitStack, cookies=None):
    slots = read_slots if cookies else login_slots
    if slots.locked():
        raise HTTPException(503, "UPSTREAM_UNAVAILABLE")
    await resources.enter_async_context(slots)
    driver = await resources.enter_async_context(async_playwright())
    browser = await driver.chromium.launch(proxy=proxy_from_env())
    resources.push_async_callback(browser.close)
    context = await browser.new_context(locale="fr-FR", service_workers="block")
    if cookies:
        await context.add_cookies(cookies)
    page = await context.new_page()
    page.set_default_timeout(15_000)
    return page


def valid_cookies(cookies):
    domains = {"www.gestion-epargne-salariale.fr", "gestion-epargne-salariale.fr",
               ".gestion-epargne-salariale.fr", ".www.gestion-epargne-salariale.fr"}
    return (isinstance(cookies, list) and all(
        isinstance(c, dict) and c.get("domain") in domains and "url" not in c
        and all(isinstance(c.get(k), str) for k in ("name", "value", "path"))
        for c in cookies
    ) and any(c["name"] == "IdSes" and c["value"] for c in cookies))


async def visit(page, url):
    response = await page.goto(url, wait_until="domcontentloaded", timeout=40_000)
    if response is None or response.status == 429 or response.status >= 500:
        raise HTTPException(502, "UPSTREAM_UNAVAILABLE")
    path = portal_path(page.url)
    if url == POSITIONS and (response.status == 401 or "/identification/" in path
                             or "authentification-forte" in path or await page.locator("#bloc_ident").count()):
        raise HTTPException(401, "SESSION_EXPIRED")
    if not response.ok or path != urlsplit(url).path:
        raise HTTPException(409, "ACTION_REQUIRED")


async def sign_in(page: Page, body: Login):
    await visit(page, LOGIN)
    form = page.locator("form#bloc_ident")
    if not await form.is_visible() or not await form.evaluate(
            "(el, url) => el.method === 'post' && el.action === url", LOGIN):
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    if await form.locator(".g-recaptcha").count():
        # The portal runs its own challenge on click. Never solve or retry a challenge.
        await page.wait_for_function("() => typeof window.grecaptcha?.enterprise?.execute === 'function'")
    banner = page.locator("#cookieLB")
    if await banner.is_visible():
        reject = banner.get_by_role("button", name=re.compile("refuser", re.I))
        if not await reject.is_visible():
            raise HTTPException(409, "ACTION_REQUIRED")
        await reject.click()
        await banner.wait_for(state="hidden")
    await form.locator('input[name="_cm_user"]').fill(body.login)
    await form.locator('input[name="_cm_pwd"]').fill(body.password.get_secret_value())
    await form.locator("#login-submit a").click()


async def confirm(page: Page, code: str):
    if "authentification-forte" not in portal_path(page.url):
        raise HTTPException(410, "AUTH_ATTEMPT_EXPIRED")
    fields = page.locator(OTP)
    count = await fields.count()
    if count not in (1, len(code)):
        raise HTTPException(400, "INVALID_OTP" if count else "AUTH_ATTEMPT_EXPIRED")
    form = fields.first.locator("xpath=ancestor::form[1]")
    if not await form.count() or await form.evaluate("el => el.method") != "post":
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    portal_path(await form.evaluate("el => el.action"))
    submit = form.locator('[name="_FID_CheckOrDeliverBackup"]:visible')
    if not await submit.count():
        label = re.compile(r"^\s*(valider|confirmer|continuer)\s*$", re.I)
        submit = form.get_by_role("button", name=label).or_(form.get_by_role("link", name=label))
    if not await submit.count():
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    if not await submit.first.evaluate("""el => {
        const owner = el.closest('form')
        return (!('form' in el) || el.form === owner)
            && (!el.hasAttribute('formmethod') || el.formMethod === 'post')
            && (!el.hasAttribute('formaction') || el.formAction === owner.action)
    }"""):
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    if not await fields.evaluate_all("els => els.every(el => el.form && el.form === els[0].closest('form'))"):
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    for index in range(count):
        await fields.nth(index).fill(code if count == 1 else code[index])
    await submit.first.click()


async def outcome(page: Page, *, confirming=False):
    # Anonymous pages can already have an IdSes cookie. Require the saver's
    # area as well and check for the strong-authentication page first.
    deadline = time.monotonic() + 35
    while time.monotonic() < deadline:
        path = portal_path(page.url)
        if "authentification-forte" in path:
            if await page.locator(OTP).count():
                if not confirming:
                    return None
                if await page.locator(ERROR).count():
                    raise HTTPException(401, "INVALID_OTP")
        elif any(part in path for part in ("premiers-pas", "conditions-generales", "saisir-vos-coordonnees")):
            raise HTTPException(409, "ACTION_REQUIRED")
        elif path.startswith(SAVER):
            cookies = await page.context.cookies(POSITIONS)
            if valid_cookies(cookies):
                return json.dumps(cookies, separators=(",", ":"))
        elif "/identification/" in path:
            if confirming:
                raise HTTPException(410, "AUTH_ATTEMPT_EXPIRED")
            if await page.locator(ERROR).filter(has_text=re.compile(
                    "incorrect|invalide|mot de passe|identifiant", re.I)).count():
                raise HTTPException(401, "INVALID_CREDENTIALS")
            if await page.locator('iframe[src*="/recaptcha/"][src*="bframe"]:visible').count():
                raise HTTPException(409, "CAPTCHA_BLOCKED")
        await asyncio.sleep(0.25)
    if "authentification-forte" in portal_path(page.url):
        raise HTTPException(409, "MFA_TYPE_UNSUPPORTED" if not confirming else "ACTION_REQUIRED")
    raise HTTPException(502, "UPSTREAM_UNAVAILABLE")


@app.post("/initiate")
async def initiate(body: Login):
    async with operation(), AsyncExitStack() as resources:
        await pending.expire()
        page = await open_page(resources)
        await sign_in(page, body)
        session = await outcome(page)
        if session:
            return {"mfaRequired": False, "sessionState": session}
        process = secrets.token_urlsafe(32)
        state = {"page": page, "created_at": time.time(), "resources": resources}
        await pending.put_or_raise(process, state)
        state["resources"] = resources.pop_all()
        return {"mfaRequired": True, "mfaType": "SMS", "processId": process}


@app.post("/complete")
async def complete(body: Confirmation):
    async with operation():
        state = await pending.take(body.processId)
        if state is None:
            raise HTTPException(410, "AUTH_ATTEMPT_EXPIRED")
        try:
            await confirm(state["page"], body.code)
            return {"sessionState": await outcome(state["page"], confirming=True)}
        except HTTPException as exc:
            if exc.detail == "INVALID_OTP":
                retry, state = state, None
                await pending.repark(body.processId, retry)
            raise
        finally:
            if state is not None:
                await dispose(state)


@app.post("/cancel", status_code=204)
async def cancel(body: Challenge) -> Response:
    """Close the parked browser, or prevent a concurrent retry from parking it again."""
    await pending.close(body.processId)
    return Response(status_code=204)


@app.post("/positions")
async def positions(body: Read):
    async with operation(), AsyncExitStack() as resources:
        try:
            cookies = json.loads(body.sessionState.get_secret_value())
            if not valid_cookies(cookies):
                raise ValueError
        except (ValueError, TypeError, RecursionError):
            raise HTTPException(400, "INVALID_SESSION_STATE") from None
        page = await open_page(resources, cookies)
        await visit(page, POSITIONS)
        return await read_plans(page)
