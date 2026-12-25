"""The E*TRADE stock-plan sessionState and the httpx client that replays it.

Shared by the remote-browser login (`remote.py`), which produces a sessionState,
and `/accounts` (`main.py`), which reads one. Only the `SMSESSION` cookie is
kept: on a live session it alone opened the stock-plan page and both JSON
endpoints, so the state holds no analytics, advertising or device cookies.
The `stk1` page token is never stored; every read asks the stock-plan page for
a fresh one.
"""

import json
from typing import Any

import httpx

API_BASE_URL = "https://us.etrade.com"
STOCKPLAN_PATH = "/etx/sp/stockplan"
ACCOUNT_LIST_PATH = "/webapisp/stockplan/base/getSPAccountList.json"
HOLDINGS_PATH = "/webapisp/stockplan/mspp/sppHoldPlanDetails.json"
SESSION_COOKIE = "SMSESSION"
COOKIE_DOMAIN = "etrade.com"
TOKEN_HEADER = "stk1"
# A Firefox user agent, like the browser the member logged in with.
FIREFOX_USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64; rv:162.0) Gecko/20100101 Firefox/162.0"
)
REQUEST_TIMEOUT_SECONDS = 30.0
SESSION_STATE_MAX_LENGTH = 2_000_000


class SessionExpired(Exception):
    """E*TRADE sent the browser back to its login page, or refused the session."""


class FormatChanged(Exception):
    """The stock-plan page or JSON no longer has the shape this sidecar parses."""


class UpstreamUnavailable(Exception):
    """E*TRADE timed out, rate-limited or failed."""

    def __init__(
        self, status_code: int | None = None, retry_after: bool = False
    ) -> None:
        super().__init__("upstream unavailable")
        self.status_code = status_code
        self.retry_after = retry_after


def serialize_cookies(cookies: list[dict[str, Any]]) -> str:
    return json.dumps({"cookies": cookies}, separators=(",", ":"))


def keep_session_cookie(cookies: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Only the stock-plan session cookie, and only from E*TRADE."""
    kept: list[dict[str, Any]] = []
    for cookie in cookies:
        if cookie.get("name") != SESSION_COOKIE:
            continue
        domain = str(cookie.get("domain") or "").lstrip(".").lower()
        if domain != COOKIE_DOMAIN and not domain.endswith("." + COOKIE_DOMAIN):
            continue
        if not str(cookie.get("value") or "").strip():
            continue
        kept.append(cookie)
    return kept


def new_client(
    cookies: list[dict[str, Any]],
    transport: httpx.AsyncBaseTransport | None = None,
) -> httpx.AsyncClient:
    client = httpx.AsyncClient(
        base_url=API_BASE_URL,
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS),
        follow_redirects=False,
        headers={
            "Accept": "application/json, text/plain, */*",
            "Accept-Language": "en-US,en;q=0.5",
            "User-Agent": FIREFOX_USER_AGENT,
            "Origin": API_BASE_URL,
            "Referer": f"{API_BASE_URL}{STOCKPLAN_PATH}",
        },
        transport=transport,
    )
    for cookie in cookies:
        client.cookies.set(
            str(cookie["name"]),
            str(cookie.get("value", "")),
            domain=str(cookie.get("domain") or "").lstrip("."),
            path=str(cookie.get("path") or "/"),
        )
    return client


def _status_error(response: httpx.Response) -> Exception:
    status = response.status_code
    if status in (301, 302, 303, 307, 308) or status in (401, 403):
        return SessionExpired()
    if status == 429 or status >= 500:
        return UpstreamUnavailable(status, "retry-after" in response.headers)
    return FormatChanged()


async def _send(
    client: httpx.AsyncClient,
    method: str,
    path: str,
    *,
    data: Any | None = None,
    stk1: str | None = None,
) -> httpx.Response:
    headers = {}
    if stk1 is not None:
        headers[TOKEN_HEADER] = stk1
    try:
        response = await client.request(method, path, json=data, headers=headers)
    except httpx.HTTPError as exc:
        raise UpstreamUnavailable() from exc
    if response.status_code != 200:
        raise _status_error(response)
    return response


async def fetch_stockplan_token(client: httpx.AsyncClient) -> str:
    response = await _send(client, "GET", STOCKPLAN_PATH)
    token = parse_stockplan_token(response.text)
    if not token:
        raise FormatChanged()
    return token


def parse_stockplan_token(html: str) -> str | None:
    marker = "pageConfig['uaa_vt']"
    start = html.find(marker)
    if start < 0:
        return None
    quote = html.find('"', start + len(marker))
    if quote < 0:
        return None
    end = html.find('"', quote + 1)
    if end <= quote + 1:
        return None
    return html[quote + 1 : end]


async def _get_json(client: httpx.AsyncClient, path: str, stk1: str) -> Any:
    response = await _send(client, "GET", path, stk1=stk1)
    try:
        return response.json()
    except ValueError as exc:
        raise FormatChanged() from exc


async def account_list(client: httpx.AsyncClient, stk1: str) -> dict[str, Any]:
    payload = await _get_json(client, ACCOUNT_LIST_PATH, stk1)
    if not isinstance(payload, dict) or payload.get("success") is not True:
        raise FormatChanged()
    data = payload.get("data")
    overview = data.get("SPAccountsOverviewDisplay") if isinstance(data, dict) else None
    if not isinstance(overview, dict):
        raise FormatChanged()
    accounts = overview.get("accountsList")
    if not isinstance(accounts, list):
        raise FormatChanged()
    return overview


async def holdings(
    client: httpx.AsyncClient,
    stk1: str,
    account: dict[str, Any],
    selected_employee_id: str,
    selected_index: int,
) -> dict[str, Any]:
    details = account.get("accountDetailsList")
    detail = details[0] if isinstance(details, list) and details else {}
    if not isinstance(detail, dict):
        raise FormatChanged()
    body = {
        "value": {
            "encryptedEmployeeId": detail.get("encryptedEmployeeId")
            or selected_employee_id,
            "accountId": account.get("accountId"),
            "accountIndex": detail.get("accountIndex", selected_index),
            "includeVesting": "Y",
            "showHistorical": "N",
        },
        "userID": None,
    }
    response = await _send(client, "POST", HOLDINGS_PATH, data=body, stk1=stk1)
    try:
        payload = response.json()
    except ValueError as exc:
        raise FormatChanged() from exc
    if not isinstance(payload, dict) or payload.get("success") is not True:
        raise FormatChanged()
    data = payload.get("data")
    tab = data.get("SPPlanTabDisplay") if isinstance(data, dict) else None
    if not isinstance(tab, dict):
        raise FormatChanged()
    return tab


async def check_session(
    cookies: list[dict[str, Any]],
    transport: httpx.AsyncBaseTransport | None = None,
) -> bool:
    """True when the cookies open the stock-plan page and its account list."""
    if not keep_session_cookie(cookies):
        return False
    client = new_client(cookies, transport)
    try:
        token = await fetch_stockplan_token(client)
        await account_list(client, token)
        return True
    except SessionExpired:
        return False
    finally:
        await client.aclose()
