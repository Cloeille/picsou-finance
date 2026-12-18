"""AMEX's side of the remote-browser login (`/remote/*`): the card member drives a Firefox through VNC.

The attempts, the display, the profile readers and the routes are shared
(picsou_sidecar.remote_browser). What is AMEX's lives here: the login page, the
dashboard URL that tells a login is done, the member check that proves the
session with the profile's cookies over plain HTTP and hands it back as the
`sessionState`, and `/remote/relogin`.

`/remote/relogin` is the one exception to "the sidecar types nothing", opted into
by the member: the backend sends the stored login and password and relogin.py
types them over the VNC protocol into the same Firefox. Outcomes still go through
the shared watcher.

Cookie values, URLs' query strings, payloads and credentials are never logged.
"""

import logging
import os
import unicodedata
from typing import Any
from urllib.parse import urlsplit

import httpx
from fastapi import APIRouter
from picsou_sidecar.remote_browser import attempts as shared
from picsou_sidecar.remote_browser import firefox_profile
from picsou_sidecar.remote_browser.models import PROFILE_KEY_PATTERN, StartResponse
from picsou_sidecar.remote_browser.routes import make_router
from pydantic import BaseModel, ConfigDict, Field, field_validator

import a11y
import relogin
import rfb
import session

log = logging.getLogger("amex-auth")

LOGIN_URL = "https://www.americanexpress.com/fr-fr/account/login/"
# Test seam: a local page standing in for AMEX. Only a file: URL is accepted, so a stray
# variable can never send a member's typed credentials to another site.
LOGIN_URL_ENV = "AMEX_LOGIN_URL"
AMEX_DOMAIN = "americanexpress.com"
DASHBOARD_HOST = "global.americanexpress.com"
DASHBOARD_PATH_PREFIXES = ("/dashboard", "/overview")
# A desktop-sized page: the login form is laid out as on a computer, no one watches it.
RELOGIN_VIEWPORT = (1280, 900)


def login_url() -> str:
    override = os.environ.get(LOGIN_URL_ENV)
    if override and urlsplit(override).scheme == "file":
        return override
    return LOGIN_URL


def is_dashboard_url(url: str | None) -> bool:
    """A logged-in page: the dashboard or overview on the servicing host. Path only, never the query."""
    if not url:
        return False
    parts = urlsplit(url)
    return (
        parts.scheme == "https"
        and (parts.hostname or "").lower() == DASHBOARD_HOST
        and parts.path.startswith(DASHBOARD_PATH_PREFIXES)
    )


def amex_cookies(profile_dir: str) -> list[dict[str, Any]]:
    """The `*.americanexpress.com` cookies of the profile; the session store wins over the database."""
    stored = firefox_profile.read_session_store(profile_dir)
    return firefox_profile.merge_cookies(
        AMEX_DOMAIN,
        firefox_profile.sqlite_cookies(profile_dir),
        firefox_profile.session_store_cookies(stored) if stored else [],
    )


class ReloginRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)
    login: str = Field(min_length=1, max_length=100)
    password: str = Field(min_length=1, max_length=200)

    @field_validator("login", "password")
    @classmethod
    def _typeable(cls, value: str) -> str:
        # A tab, newline or other control character would be typed as a key press, not as text.
        if any(unicodedata.category(char) == "Cc" for char in value):
            raise ValueError("control character")
        return value


class Attempts(shared.Attempts):
    def __init__(self) -> None:
        super().__init__(shared.Bank(
            log_name="amex-auth",
            label="AMEX",
            profiles_env="AMEX_PROFILES_DIR",
            profiles_default="/data/profiles",
            socket_prefix="amex-vnc-",
            start_url=login_url,
            is_signed_in=is_dashboard_url,
            cookies=amex_cookies,
            complete=self._complete,
        ))
        # Tests replace it; None is the real network.
        self.transport: httpx.AsyncBaseTransport | None = None
        # Relogin collaborators, replaced by tests: the accessibility reader and the RFB connection.
        self.scan = a11y.scan
        self.connect = rfb.connect

    async def start(
        self, profile_key: str, width: int, height: int, credentials: tuple[str, str] | None = None,
    ) -> shared.Attempt:
        """Starts an attempt. With `credentials` (login, password) it is a relogin: an accessible display and a typist."""
        if credentials is None:
            return await super().start(profile_key, width, height)
        # A list the typist empties: no frame may keep the password alive during the wait.
        held = list(credentials)
        del credentials
        return await super().start(
            profile_key, width, height, accessible=True, kind="relogin",
            companion=lambda attempt: self._fill(attempt, held),
        )

    async def _fill(self, attempt: shared.Attempt, held: list[str]) -> None:
        async def end(status: str, error_code: str) -> None:
            await self._end(attempt, status, error_code)

        await relogin.run(attempt.display, lambda: attempt.live, end, self.scan, self.connect, held)

    async def _complete(self, attempt: shared.Attempt, cookies: list[dict[str, Any]]) -> shared.Completion:
        """Done with the sessionState when AMEX's member API accepts the profile's cookies, else Retry."""
        if not cookies:
            return shared.Retry()
        client = session.new_client(cookies, session.account_token_from_cookies(cookies), self.transport)
        try:
            response = await client.get(session.MEMBER_PATH)
            if response.status_code != 200:
                log.info("AMEX remote login member check status=%s", response.status_code)
                return shared.Retry()
            token = session.account_token_from_member_payload(response.json())
        except (httpx.HTTPError, ValueError) as exc:
            log.info("AMEX remote login member check failed error_type=%s", type(exc).__name__)
            return shared.Retry()
        finally:
            await client.aclose()
        token = token or session.account_token_from_cookies(cookies)
        if not token:
            return shared.Retry()
        return shared.Done({"sessionState": session.serialize_cookies(cookies, token)})


attempts = Attempts()
router: APIRouter = make_router(attempts)


@router.post("/relogin", response_model=StartResponse)
async def relogin_start(req: ReloginRequest) -> StartResponse:
    attempt = await attempts.start(req.profileKey, *RELOGIN_VIEWPORT, (req.login, req.password))
    return StartResponse(processId=attempt.process_id, status=attempt.status)
