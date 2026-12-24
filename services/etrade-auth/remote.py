"""E*TRADE stock plan's side of the remote-browser login (`/remote/*`).

The participant signs in to E*TRADE in a plain Firefox shown through VNC: a
browser with remote debugging attached is refused by the login. What belongs
to E*TRADE is the stock-plan page that marks a finished login, the single
session cookie read from the profile, the account-list check that proves the
session, and forgetting the profile as soon as its cookies are handed back.
No password or automatic relogin exists here.
"""

import logging
from typing import Any
from urllib.parse import urlsplit

import httpx
from fastapi import APIRouter
from picsou_sidecar.remote_browser import attempts as shared
from picsou_sidecar.remote_browser import firefox_profile
from picsou_sidecar.remote_browser.routes import make_router

import session

log = logging.getLogger("etrade-auth")

STOCKPLAN_HOST = "us.etrade.com"
STOCKPLAN_PATH_PREFIX = "/etx/sp/stockplan"


def is_stockplan_url(url: str | None) -> bool:
    """A signed-in stock-plan page, path only, never the query or fragment."""
    if not url:
        return False
    parts = urlsplit(url)
    return (
        parts.scheme == "https"
        and (parts.hostname or "").lower() == STOCKPLAN_HOST
        and parts.path.startswith(STOCKPLAN_PATH_PREFIX)
    )


def etrade_cookies(profile_dir: str) -> list[dict[str, Any]]:
    """Only the `SMSESSION` cookie of the profile; the session store wins over the database."""
    stored = firefox_profile.read_session_store(profile_dir)
    return session.keep_session_cookie(
        firefox_profile.merge_cookies(
            session.COOKIE_DOMAIN,
            firefox_profile.sqlite_cookies(profile_dir),
            firefox_profile.session_store_cookies(stored) if stored else [],
        )
    )


class Attempts(shared.Attempts):
    def __init__(self) -> None:
        super().__init__(
            shared.Bank(
                log_name="etrade-auth",
                label="E*TRADE",
                profiles_env="ETRADE_PROFILES_DIR",
                profiles_default="/data/profiles",
                socket_prefix="etrade-vnc-",
                start_url=lambda: f"{session.API_BASE_URL}{session.STOCKPLAN_PATH}",
                is_signed_in=is_stockplan_url,
                cookies=etrade_cookies,
                complete=self._complete,
            )
        )
        # Tests replace it; None is the real network.
        self.transport: httpx.AsyncBaseTransport | None = None

    async def _complete(
        self, attempt: shared.Attempt, cookies: list[dict[str, Any]]
    ) -> shared.Completion:
        if not cookies:
            return shared.Retry()
        try:
            if not await session.check_session(cookies, self.transport):
                return shared.Retry()
        except (
            session.SessionExpired,
            session.FormatChanged,
            session.UpstreamUnavailable,
        ) as exc:
            log.info(
                "E*TRADE remote login check not ready error_type=%s", type(exc).__name__
            )
            return shared.Retry()
        return shared.Done({"sessionState": session.serialize_cookies(cookies)})

    async def _finish(self, attempt: shared.Attempt, outcome: shared.Done) -> None:
        # The session state is in memory now: delete the profile and its cookies at once,
        # so nothing trusted or authenticating stays on the volume.
        await super()._finish(attempt, outcome)
        try:
            await self.forget(attempt.profile_key)
        except Exception as exc:
            log.warning(
                "E*TRADE profile cleanup failed error_type=%s", type(exc).__name__
            )


attempts = Attempts()
router: APIRouter = make_router(attempts)
