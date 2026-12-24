"""Automatic relogin: types the stored AMEX login and password into the attempt's Firefox.

Same Firefox, same persistent profile, same VNC display as a manual login. The
typing goes through RFB key and pointer events, so Firefox sees trusted input;
field positions come from the accessibility tree (a11y.py), read like a screen
reader would. No automation protocol is attached to the browser.

The credentials live only in `run`'s locals and are dropped right after the
typing. Nothing in this module logs them, a field's value or a page's text.
"""

import asyncio
import logging
import os
import time
from typing import Any, Awaitable, Callable
from urllib.parse import urlsplit

import rfb

log = logging.getLogger("amex-auth")

USER_FIELD_ID = "eliloUserID"
PASSWORD_FIELD_ID = "eliloPassword"
# The profile asks for French pages (firefox_profile.py), an English one can still show up.
CONTINUE_BUTTONS = frozenset({"Continue", "Continuer"})
LOGIN_URL = "https://www.americanexpress.com/fr-fr/account/login/"
# Test seam: a local page standing in for AMEX. Only a file: URL is accepted, so a stray
# variable can never send a member's typed credentials to another site.
LOGIN_URL_ENV = "AMEX_LOGIN_URL"
AMEX_DOMAIN = "americanexpress.com"
CODE_CHANNEL_PREFIX = "channel_"
CODE_AUTOCOMPLETE = "one-time-code"
CODE_URL_MARKER = "two-step-verification"

FORM_WAIT_SECONDS = 40.0
OUTCOME_WAIT_SECONDS = 60.0
SCAN_POLL_SECONDS = 1.0
MODAL_SETTLE_SECONDS = 1.5
# A "Continue" button still there after that many clicks belongs to the page: it hides no form.
MODAL_CLICKS = 3
FOCUS_SETTLE_SECONDS = 0.4
# A rejection alert must be seen on two scans in a row: one transient node never wipes the credentials.
REJECTION_CONFIRMATIONS = 2

SESSION_EXPIRED, INVALID_CREDENTIALS, UPSTREAM_UNAVAILABLE, INTERNAL_ERROR = (
    "SESSION_EXPIRED", "INVALID_CREDENTIALS", "UPSTREAM_UNAVAILABLE", "INTERNAL_ERROR",
)

_clock = time.monotonic

Scan = Callable[[Any], Awaitable[dict[str, Any]]]
Connect = Callable[[str], Awaitable[Any]]
End = Callable[[str, str], Awaitable[None]]


def _elements(snapshot: dict[str, Any]) -> list[dict[str, Any]]:
    return [e for e in snapshot.get("elements", []) if isinstance(e, dict)]


def find_form(snapshot: dict[str, Any]) -> tuple[dict[str, Any] | None, dict[str, Any] | None]:
    user = password = None
    for element in _elements(snapshot):
        if element.get("w", 0) <= 0:
            continue
        if element.get("id") == USER_FIELD_ID:
            user = element
        elif element.get("id") == PASSWORD_FIELD_ID:
            password = element
    return user, password


def find_continue(snapshot: dict[str, Any]) -> dict[str, Any] | None:
    for element in _elements(snapshot):
        if element.get("role") == "push button" and element.get("name") in CONTINUE_BUTTONS and element.get("w", 0) > 0:
            return element
    return None


def login_url() -> str:
    override = os.environ.get(LOGIN_URL_ENV)
    if not override:
        return LOGIN_URL
    # urlsplit drops tabs and newlines before parsing, while Firefox gets the raw value: refuse them.
    if any(ord(c) < 0x20 or ord(c) == 0x7F for c in override):
        return LOGIN_URL
    try:
        parts = urlsplit(override)
    except ValueError:
        return LOGIN_URL
    local_file = parts.scheme == "file" and parts.netloc in ("", "localhost") and parts.path.startswith("/")
    return override if local_file else LOGIN_URL


def is_amex_page(snapshot: dict[str, Any]) -> bool:
    """The page is AMEX's own over https, or the file: fixture `login_url()` points at.

    Fields carrying AMEX's ids on any other page never get the credentials.
    """
    url = snapshot.get("url") or ""
    if url.startswith("file:"):
        return url == login_url()
    try:
        parts = urlsplit(url)
    except ValueError:
        return False
    host = (parts.hostname or "").lower()
    return parts.scheme == "https" and (host == AMEX_DOMAIN or host.endswith("." + AMEX_DOMAIN))


def is_code_page(snapshot: dict[str, Any]) -> bool:
    if CODE_URL_MARKER in (snapshot.get("url") or ""):
        return True
    for element in _elements(snapshot):
        if element.get("autocomplete") == CODE_AUTOCOMPLETE:
            return True
        if element.get("role") == "radio button" and str(element.get("id", "")).startswith(CODE_CHANNEL_PREFIX):
            return True
    return False


def alert_signatures(snapshot: dict[str, Any]) -> set[tuple[str, int]]:
    """The visible alerts as (name, text length): enough to tell a new one from a banner that was there before."""
    return {
        (str(e.get("name", "")), int(e.get("text_len", 0)))
        for e in _elements(snapshot)
        if e.get("role") == "alert" and int(e.get("text_len", 0)) > 0
    }


def is_rejection(snapshot: dict[str, Any], baseline: set[tuple[str, int]]) -> bool:
    """A new alert while the login form is still there."""
    user, password = find_form(snapshot)
    return user is not None and password is not None and bool(alert_signatures(snapshot) - baseline)


async def _wait_for_form(
    scan: Scan, display: Any, click: Callable[[dict[str, Any]], Awaitable[None]], alive: Callable[[], bool],
) -> tuple[dict[str, Any], dict[str, Any], dict[str, Any]] | None:
    """The user field, the password field and the page's snapshot, or None when time runs out."""
    deadline = _clock() + FORM_WAIT_SECONDS
    covered = 0
    while alive() and _clock() < deadline:
        snapshot = await scan(display)
        user, password = find_form(snapshot)
        form = user is not None and password is not None
        # Before the form: the page keeps it in the accessibility tree under the modal, which would
        # take the clicks and the keys meant for the fields.
        modal = find_continue(snapshot)
        if modal is not None and not (form and covered >= MODAL_CLICKS):
            # Only the clicks made with the form behind count: windows met earlier say nothing of this one.
            covered += form
            await click(modal)
            await asyncio.sleep(MODAL_SETTLE_SECONDS)
            continue
        if form:
            if is_amex_page(snapshot):
                return user, password, snapshot
            # Never the URL itself: only that the form showed up somewhere else.
            log.info("AMEX relogin found the login form off the AMEX site, not typing")
        await asyncio.sleep(SCAN_POLL_SECONDS)
    return None


async def run(
    display: Any, alive: Callable[[], bool], end: End, scan: Scan, connect: Connect, credentials: list[str],
) -> None:
    """Fills the form, then watches the outcome. A DONE needs no work here: the attempt's own watcher ends it.

    `credentials` is [login, password]; the list is emptied as soon as they are unpacked.
    """
    login, password = credentials
    credentials.clear()
    submitted = False
    try:
        client = await connect(display.socket_path)
        try:
            async def click(element: dict[str, Any]) -> None:
                await client.click(element["x"], element["y"])

            found = await _wait_for_form(scan, display, click, alive)
            if found is None:
                if alive():
                    await end("FAILED", UPSTREAM_UNAVAILABLE)
                return
            user, field, snapshot = found
            baseline = alert_signatures(snapshot)
            await click(user)
            await asyncio.sleep(FOCUS_SETTLE_SECONDS)
            await client.select_all()
            await client.type_text(login)
            await click(field)
            await asyncio.sleep(FOCUS_SETTLE_SECONDS)
            await client.select_all()
            await client.type_text(password)
            # From the Enter key on, AMEX may have counted a login attempt.
            submitted = True
            await client.key_tap(rfb.KEY_ENTER)
        finally:
            # Dropped before any waiting: nothing below needs them.
            del login, password
            await client.close()
        log.info("AMEX relogin typed the stored credentials")
        await _watch_outcome(display, alive, end, scan, baseline)
    except asyncio.CancelledError:
        raise
    except (OSError, EOFError, asyncio.TimeoutError, rfb.RfbError) as exc:
        log.warning("AMEX relogin could not drive the browser error_type=%s", type(exc).__name__)
        if alive():
            await end("FAILED", _failure(submitted, UPSTREAM_UNAVAILABLE))
    except Exception as exc:
        log.error("AMEX relogin failed error_type=%s", type(exc).__name__)
        if alive():
            await end("FAILED", _failure(submitted, INTERNAL_ERROR))


def _failure(submitted: bool, code: str) -> str:
    """Before the login was submitted a failure may pass, and the backend retries on a later run.

    After it, an outcome nobody recognised ends SESSION_EXPIRED: the backend then waits for a
    manual login instead of submitting a possibly wrong password again (AMEX locks the account).
    """
    return SESSION_EXPIRED if submitted else code


async def _watch_outcome(
    display: Any, alive: Callable[[], bool], end: End, scan: Scan, baseline: set[tuple[str, int]],
) -> None:
    deadline = _clock() + OUTCOME_WAIT_SECONDS
    rejected = 0
    while alive():
        if _clock() >= deadline:
            # Submitted, yet neither the dashboard, a code page nor a rejection: see _failure.
            await end("FAILED", SESSION_EXPIRED)
            return
        await asyncio.sleep(SCAN_POLL_SECONDS)
        if not alive():
            return
        snapshot = await scan(display)
        if not alive():
            return
        if is_code_page(snapshot):
            await end("FAILED", SESSION_EXPIRED)
            return
        rejected = rejected + 1 if is_rejection(snapshot, baseline) else 0
        if rejected >= REJECTION_CONFIRMATIONS:
            await end("FAILED", INVALID_CREDENTIALS)
            return
