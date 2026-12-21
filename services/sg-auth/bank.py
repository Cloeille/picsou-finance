"""The browser side of a sign-in: one Chromium per attempt, parked while the phone answers."""

import asyncio
import hashlib
import json
import logging
import time
import uuid

from fastapi import HTTPException
from picsou_sidecar import PendingStore
from playwright.async_api import async_playwright

import accounts_parser as ap
import snapshot
import virtual_pad as vp
from client import BASE, BankError, LoginRefused, SessionExpired, SgSession, ValidationFailed

log = logging.getLogger("sg-auth")

PENDING_SECONDS = 600
APPROVAL_SECONDS = 120
POLL_SECONDS = 3
# A snapshot read in the browser that signed in is handed to the /accounts call that follows.
CACHE_SECONDS = 120
MAX_BROWSERS = 3
ACQUIRE_TIMEOUT = 15.0
COOKIE_DOMAIN = "sg.fr"
REFUSALS = {
    "echec_authent": (401, "INVALID_CREDENTIALS"),
    "format": (400, "INVALID_REQUEST"),
    "acces_bloq": (429, "RATE_LIMITED"),
    "acces_susp": (409, "ACTION_REQUIRED"),
    "pas_acces_bad": (409, "ACTION_REQUIRED"),
    "mdptmp_expire": (409, "ACTION_REQUIRED"),
    "err_is": (502, "UPSTREAM_UNAVAILABLE"),
    "err_tech": (502, "UPSTREAM_UNAVAILABLE"),
}


def failure(error: Exception, step: str, *, signed_in: bool) -> HTTPException:
    """The declared detail for an error. Only fixed words are logged: never page content."""
    if isinstance(error, HTTPException):
        return error
    if isinstance(error, LoginRefused):
        status, detail = REFUSALS.get(str(error), (409, "ACTION_REQUIRED"))
        reason = str(error) if str(error) in REFUSALS else "other"
    elif isinstance(error, ValidationFailed):
        known = {"app_validation_unavailable": (409, "MFA_TYPE_UNSUPPORTED")}
        status, detail = known.get(str(error), (409, "APP_VALIDATION_CANCELLED"))
        reason = "validation"
    elif isinstance(error, vp.KeypadError):
        status, detail, reason = 409, "KEYPAD_CHANGED", str(error)
    elif isinstance(error, ap.FormatChanged):
        status, detail, reason = 502, "PORTFOLIO_INCOMPLETE", str(error)
    elif isinstance(error, SessionExpired):
        status, detail = (410, "SESSION_EXPIRED") if signed_in else (502, "UPSTREAM_UNAVAILABLE")
        reason = str(error)
    elif isinstance(error, BankError):
        status, detail, reason = 502, "UPSTREAM_UNAVAILABLE", str(error)
    else:
        status, detail, reason = 502, "UPSTREAM_UNAVAILABLE", type(error).__name__
    log.warning("SG %s stopped detail=%s reason=%s", step, detail, reason)
    return HTTPException(status_code=status, detail=detail)


async def launch(cookies: list | None = None) -> dict:
    playwright = await async_playwright().start()
    try:
        browser = await playwright.chromium.launch(headless=True)
        context = await browser.new_context(locale="fr-FR", viewport={"width": 1280, "height": 900})
        if cookies:
            await context.add_cookies(cookies)
        page = await context.new_page()
    except BaseException:
        await playwright.stop()
        raise
    return {"playwright": playwright, "browser": browser, "context": context,
            "session": SgSession(page), "created_at": time.time()}


async def close(state: dict) -> None:
    for step in (state["browser"].close, state["playwright"].stop):
        try:
            await step()
        except Exception as error:
            log.warning("SG browser close failed error_type=%s", type(error).__name__)


def _is_sg_domain(domain: str) -> bool:
    cleaned = str(domain).lstrip(".").lower()
    return cleaned == COOKIE_DOMAIN or cleaned.endswith(f".{COOKIE_DOMAIN}")


async def encode_session(context) -> str:
    cookies = [c for c in await context.cookies() if _is_sg_domain(c["domain"])]
    return json.dumps({"v": 1, "cookies": cookies}, separators=(",", ":"))


def decode_session(text: str) -> list:
    try:
        document = json.loads(text)
        cookies = document["cookies"]
        if document["v"] != 1 or not cookies or not all(
                _is_sg_domain(c["domain"]) for c in cookies):
            raise ValueError
    except (ValueError, KeyError, TypeError):
        raise HTTPException(status_code=400, detail="INVALID_SESSION_STATE") from None
    return cookies


class Bank:
    def __init__(self, launcher=launch, disposer=close, reader=snapshot.read):
        self._launch, self._close, self._read = launcher, disposer, reader
        self._slots = asyncio.Semaphore(MAX_BROWSERS)
        self.pending = PendingStore(dispose=self._dispose, log=log, ttl_seconds=PENDING_SECONDS,
                                    max_size=MAX_BROWSERS)
        self._cache: dict[str, tuple[float, dict]] = {}

    async def _acquire_launch(self, cookies: list | None = None) -> dict:
        try:
            await asyncio.wait_for(self._slots.acquire(), timeout=ACQUIRE_TIMEOUT)
        except TimeoutError:
            raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE") from None
        try:
            state = await (self._launch(cookies) if cookies is not None else self._launch())
        except BaseException:
            self._slots.release()
            raise
        state["_permit"] = True
        return state

    async def _dispose(self, state: dict) -> None:
        try:
            await self._close(state)
        finally:
            if state.pop("_permit", False):
                self._slots.release()

    async def initiate(self, identifier: str, code: str) -> dict:
        """Submits the code once, then parks the browser until /complete."""
        await self.pending.expire()
        if len(self.pending) >= MAX_BROWSERS:
            raise HTTPException(status_code=503, detail="UPSTREAM_UNAVAILABLE")
        state = await self._acquire_launch()
        parked = False
        try:
            state["waiting"] = await state["session"].sign_in(identifier, code)
            process_id = uuid.uuid4().hex
            await self.pending.put_or_raise(process_id, state)
            parked = True
        except Exception as error:
            raise failure(error, "initiate", signed_in=False) from None
        finally:
            if not parked:
                await self._dispose(state)
        return {"processId": process_id, "mfaRequired": state["waiting"]}

    async def complete(self, process_id: str) -> str:
        state = await self.pending.take(process_id)
        if state is None:
            raise HTTPException(status_code=410, detail="AUTH_ATTEMPT_EXPIRED")
        try:
            session = state["session"]
            if state["waiting"]:
                deadline = time.monotonic() + APPROVAL_SECONDS
                while not await session.validated():
                    if time.monotonic() >= deadline:
                        raise HTTPException(status_code=408, detail="APP_VALIDATION_TIMEOUT")
                    await asyncio.sleep(POLL_SECONDS)
            await session.open_space()
            encoded = await encode_session(state["context"])
            try:
                self._remember(encoded, await self._read(session))
            except Exception as error:
                # the sign-in succeeded: the sync that follows reads again and reports why
                failure(error, "first read", signed_in=True)
            return encoded
        except Exception as error:
            raise failure(error, "complete", signed_in=False) from None
        finally:
            await self._dispose(state)

    def _remember(self, encoded: str, result: dict) -> None:
        now = time.monotonic()
        self._cache = {k: v for k, v in self._cache.items() if now - v[0] < CACHE_SECONDS}
        self._cache[hashlib.sha256(encoded.encode()).hexdigest()] = (now, result)

    async def accounts(self, session_state: str) -> dict:
        cookies = decode_session(session_state)
        cached = self._cache.pop(hashlib.sha256(session_state.encode()).hexdigest(), None)
        if cached and time.monotonic() - cached[0] < CACHE_SECONDS:
            return {**cached[1], "sessionState": session_state}
        await self.pending.expire()
        state = await self._acquire_launch(cookies)
        try:
            session = state["session"]
            await session.open_space()
            result = await self._read(session)
            return {**result, "sessionState": await encode_session(state["context"])}
        except Exception as error:
            raise failure(error, "accounts", signed_in=True) from None
        finally:
            await self._dispose(state)
