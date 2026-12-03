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
import time
from typing import Any, Awaitable, Callable

import rfb

log = logging.getLogger("amex-auth")

USER_FIELD_ID = "eliloUserID"
PASSWORD_FIELD_ID = "eliloPassword"
CONTINUE_BUTTON = "Continue"
CODE_CHANNEL_PREFIX = "channel_"
CODE_AUTOCOMPLETE = "one-time-code"
CODE_URL_MARKER = "two-step-verification"

FORM_WAIT_SECONDS = 40.0
OUTCOME_WAIT_SECONDS = 60.0
SCAN_POLL_SECONDS = 1.0
MODAL_SETTLE_SECONDS = 1.5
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
        if element.get("role") == "push button" and element.get("name") == CONTINUE_BUTTON and element.get("w", 0) > 0:
            return element
    return None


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
    while alive() and _clock() < deadline:
        snapshot = await scan(display)
        user, password = find_form(snapshot)
        if user is not None and password is not None:
            return user, password, snapshot
        modal = find_continue(snapshot)
        if modal is not None:
            await click(modal)
            await asyncio.sleep(MODAL_SETTLE_SECONDS)
            continue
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
            await client.key_tap(rfb.KEY_ENTER)
        finally:
            # Dropped before any waiting: nothing below needs them.
            del login, password
            await client.close()
        log.info("AMEX relogin typed the stored credentials")
        await _watch_outcome(display, alive, end, scan, baseline)
    except asyncio.CancelledError:
        raise
    except (OSError, EOFError, asyncio.TimeoutError) as exc:
        log.warning("AMEX relogin could not drive the browser error_type=%s", type(exc).__name__)
        if alive():
            await end("FAILED", UPSTREAM_UNAVAILABLE)
    except Exception as exc:
        log.error("AMEX relogin failed error_type=%s", type(exc).__name__)
        if alive():
            await end("FAILED", INTERNAL_ERROR)


async def _watch_outcome(
    display: Any, alive: Callable[[], bool], end: End, scan: Scan, baseline: set[tuple[str, int]],
) -> None:
    deadline = _clock() + OUTCOME_WAIT_SECONDS
    rejected = 0
    while alive():
        if _clock() >= deadline:
            await end("FAILED", UPSTREAM_UNAVAILABLE)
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
