"""The HTTP side of a Revolut session: the profile's cookies replayed with httpx.

The member signs in on a plain Firefox; this module never types or drives it. The
page renews the 280 s access token by itself and rotates the cookies in the
profile, so the caller only reads: it never calls `PUT /api/retail/token` (a
renewal from here once answered 422 and may break the browser's session). When
Revolut answers 401 mid-harvest it re-reads the profile's cookies once and retries
that call; a second 401 means the session is over.

Cookie values are never logged.
"""

import logging
from typing import Any, Awaitable, Callable

import httpx

log = logging.getLogger("revolut-auth")

BASE_URL = "https://app.revolut.com"
TOKEN_INFO_PATH = "/api/retail/token/info"
DEVICE_COOKIE = "revo_device_id"
USER_AGENT = "Mozilla/5.0 (X11; Linux x86_64; rv:160.0) Gecko/20100101 Firefox/160.0"
REQUEST_TIMEOUT_SECONDS = 30.0

CookieLoader = Callable[[], Awaitable[list[dict[str, Any]]]]


class SessionExpiredError(Exception):
    """Revolut answered 401 again after the profile's cookies were read a second time."""


def device_id_from_cookies(cookies: list[dict[str, Any]]) -> str:
    for cookie in cookies:
        if cookie.get("name") == DEVICE_COOKIE and cookie.get("value"):
            return str(cookie["value"])
    return ""


def cookie_jar(cookies: list[dict[str, Any]]) -> httpx.Cookies:
    jar = httpx.Cookies()
    for cookie in cookies:
        jar.set(cookie["name"], cookie["value"], domain=cookie["domain"].lstrip("."), path=cookie.get("path") or "/")
    return jar


def new_client(
    cookies: list[dict[str, Any]], device_id: str, transport: httpx.AsyncBaseTransport | None = None,
) -> httpx.AsyncClient:
    return httpx.AsyncClient(
        base_url=BASE_URL,
        cookies=cookie_jar(cookies),
        headers={
            "user-agent": USER_AGENT,
            "x-device-id": device_id,
            "x-browser-application": "WEB_CLIENT",
            "x-client-version": "100.0",
            "accept": "application/json",
        },
        timeout=REQUEST_TIMEOUT_SECONDS,
        follow_redirects=False,
        transport=transport,
    )


async def token_is_valid(cookies: list[dict[str, Any]], transport: httpx.AsyncBaseTransport | None = None) -> bool:
    """True when `token/info` answers 200 for these cookies: the member is signed in."""
    device_id = device_id_from_cookies(cookies)
    if not device_id:
        return False
    client = new_client(cookies, device_id, transport)
    try:
        response = await client.get(TOKEN_INFO_PATH)
    except httpx.HTTPError as exc:
        log.info("Revolut token check failed error_type=%s", type(exc).__name__)
        return False
    finally:
        await client.aclose()
    if response.status_code != 200:
        log.info("Revolut token check status=%s", response.status_code)
    return response.status_code == 200


class ProfileCaller:
    """Read-only caller with the contract of harvest.api_call: `{"status": int, "data": Any}`.

    `load_cookies` re-reads the profile's cookies; it runs once per call that got a 401.
    """

    def __init__(
        self,
        cookies: list[dict[str, Any]],
        load_cookies: CookieLoader,
        transport: httpx.AsyncBaseTransport | None = None,
    ) -> None:
        self.device_id = device_id_from_cookies(cookies)
        self._load_cookies = load_cookies
        self._client = new_client(cookies, self.device_id, transport)

    async def aclose(self) -> None:
        await self._client.aclose()

    async def _reload(self) -> None:
        cookies = await self._load_cookies()
        if cookies:
            self._client.cookies = cookie_jar(cookies)

    async def _request(self, path: str, device_id: str, params: dict[str, Any] | None) -> dict[str, Any]:
        headers = {"x-device-id": device_id} if device_id else None
        query = {key: value for key, value in (params or {}).items() if value is not None}
        try:
            response = await self._client.get(path, params=query, headers=headers)
        except httpx.HTTPError as exc:
            log.warning("Revolut api call failed error_type=%s", type(exc).__name__)
            return {"status": 0, "data": None}
        try:
            data = response.json()
        except ValueError:
            data = None
        return {"status": response.status_code, "data": data}

    async def call(
        self, path: str, device_id: str, method: str = "GET", params: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        if method != "GET":
            raise ValueError("the Revolut caller only reads")
        response = await self._request(path, device_id, params)
        if response["status"] != 401:
            return response
        await self._reload()
        response = await self._request(path, device_id, params)
        if response["status"] == 401:
            raise SessionExpiredError
        return response
