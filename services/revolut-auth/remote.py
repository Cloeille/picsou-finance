"""Revolut's side of the remote-browser login (`/remote/*`): the member drives a Firefox through VNC.

The attempts, the display, the profile readers and the routes are shared
(picsou_sidecar.remote_browser). What is Revolut's lives here: the app URL that
tells a login is done, the `token/info` check that proves the profile's cookies,
and the harvest. Once the signed-in app is open and `token/info` accepts the
cookies, the accounts are read over plain HTTP while Firefox is still open (the
page renews the token and rotates the cookies). Firefox then stops and the
snapshot waits in memory, keyed by profile, for one `POST /sync`. Status never
carries data.

Cookie values, URLs' query strings and payloads are never logged.
"""

import asyncio
import time
from typing import Any, Awaitable, Callable
from urllib.parse import urlsplit

import httpx
from fastapi import APIRouter, HTTPException
from picsou_sidecar.remote_browser import attempts as shared
from picsou_sidecar.remote_browser import firefox_profile
from picsou_sidecar.remote_browser.routes import make_router

import harvest
import session

START_URL = "https://app.revolut.com/"
REVOLUT_DOMAIN = "revolut.com"
APP_HOST = "app.revolut.com"
# Pages of app.revolut.com that are not a signed-in session: the sign-in redirect and the idle sign-out.
SIGNED_OUT_PATH_PREFIXES = ("/start", "/session-expired", "/signin")
# The whole harvest, Firefox open. A page left alone is signed out in under 10 minutes.
HARVEST_TIMEOUT_SECONDS = 600
# How long a harvested snapshot waits for the member's `/sync`.
SNAPSHOT_TTL_SECONDS = 900

_clock = time.monotonic

Harvester = Callable[..., Awaitable[dict[str, Any]]]


def is_signed_in_url(url: str | None) -> bool:
    """A page of the signed-in app: on app.revolut.com, outside the sign-in and sign-out paths.

    sso.revolut.com (the sign-in itself) is never signed in. Path only, never the query.
    """
    if not url:
        return False
    parts = urlsplit(url)
    return (
        parts.scheme == "https"
        and (parts.hostname or "").lower() == APP_HOST
        and not parts.path.startswith(SIGNED_OUT_PATH_PREFIXES)
    )


def revolut_cookies(profile_dir: str) -> list[dict[str, Any]]:
    """The `*.revolut.com` cookies of the profile; the session store wins over the database."""
    stored = firefox_profile.read_session_store(profile_dir)
    return firefox_profile.merge_cookies(
        REVOLUT_DOMAIN,
        firefox_profile.sqlite_cookies(profile_dir),
        firefox_profile.session_store_cookies(stored) if stored else [],
    )


class Attempts(shared.Attempts):
    def __init__(self) -> None:
        super().__init__(shared.Bank(
            log_name="revolut-auth",
            label="Revolut",
            profiles_env="REVOLUT_PROFILES_DIR",
            profiles_default="/data/revolut-profiles",
            socket_prefix="revolut-vnc-",
            start_url=lambda: START_URL,
            is_signed_in=is_signed_in_url,
            cookies=revolut_cookies,
            complete=self._complete,
        ))
        # Tests replace it; None is the real network.
        self.transport: httpx.AsyncBaseTransport | None = None
        # `harvest_accounts(caller, device_id, on_progress)`; tests replace it.
        self.harvester: Harvester = harvest.harvest_accounts
        # In memory only, keyed by profile key: (expires on the `_clock`, snapshot). Delivered once.
        self._snapshots: dict[str, tuple[float, dict[str, Any]]] = {}
        # What GET /progress/{memberId} reports, keyed by profile key.
        self._progress: dict[str, dict[str, Any]] = {}

    # ── snapshot and progress ───────────────────────────────────────────

    def store_snapshot(self, profile_key: str, snapshot: dict[str, Any]) -> None:
        self._snapshots[profile_key] = (_clock() + SNAPSHOT_TTL_SECONDS, snapshot)

    def take_snapshot(self, profile_key: str) -> dict[str, Any] | None:
        """The member's snapshot, once: it is gone after this call, and after its TTL."""
        entry = self._snapshots.pop(profile_key, None)
        if entry is None or entry[0] <= _clock():
            return None
        return entry[1]

    def set_progress(self, profile_key: str, phase: str, **extra: Any) -> None:
        self._progress[profile_key] = {"phase": phase, "updatedAt": time.time(), **extra}

    def progress(self, profile_key: str) -> dict[str, Any]:
        return self._progress.get(profile_key, {"phase": None})

    # ── what the snapshots add to the shared lifecycle ──────────────────

    async def forget(self, profile_key: str) -> None:
        try:
            await super().forget(profile_key)
        finally:
            self._snapshots.pop(profile_key, None)
            self._progress.pop(profile_key, None)

    async def expire(self) -> None:
        await super().expire()
        now = _clock()
        for key in [key for key, (expires, _) in self._snapshots.items() if expires <= now]:
            del self._snapshots[key]

    async def close_all(self) -> None:
        await super().close_all()
        self._snapshots.clear()
        self._progress.clear()

    # ── completion: the token check, then the harvest ───────────────────

    async def _complete(self, attempt: shared.Attempt, cookies: list[dict[str, Any]]) -> shared.Completion:
        """Done once the accounts are read, Retry while `token/info` refuses the cookies, else Failed."""
        # Not fully signed in yet (the approval, the page's own token), or Revolut is slow: look again shortly.
        if not await session.token_is_valid(cookies, self.transport):
            return shared.Retry()
        try:
            snapshot = await asyncio.wait_for(self._harvest(attempt, cookies), HARVEST_TIMEOUT_SECONDS)
        except session.SessionExpiredError:
            return shared.Failed("SESSION_EXPIRED")
        except asyncio.TimeoutError:
            self.log.warning("Revolut harvest timed out attempt=%s", attempt.process_id[:8])
            return shared.Failed("UPSTREAM_UNAVAILABLE")
        except HTTPException as exc:
            return shared.Failed(exc.detail if isinstance(exc.detail, str) else "UPSTREAM_UNAVAILABLE")
        self.store_snapshot(attempt.profile_key, snapshot)
        return shared.Done()

    async def _harvest(self, attempt: shared.Attempt, cookies: list[dict[str, Any]]) -> dict[str, Any]:
        key = attempt.profile_key
        profile_dir = self.profile_dir(key)

        async def reload() -> list[dict[str, Any]]:
            return await asyncio.to_thread(self.bank.cookies, profile_dir)

        self.set_progress(key, "HARVESTING")
        caller = session.ProfileCaller(cookies, reload, self.transport)
        try:
            return await self.harvester(
                caller, caller.device_id,
                on_progress=lambda found: self.set_progress(key, "HARVESTING", accountsFound=found),
            )
        finally:
            await caller.aclose()


attempts = Attempts()
router: APIRouter = make_router(attempts)
