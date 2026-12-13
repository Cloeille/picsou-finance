"""The AMEX sessionState and the httpx client that replays it.

Shared by the remote-browser login (remote.py), which produces a sessionState,
and `/accounts` (main.py), which reads one. The format is the one the Desktop
WebView bridge writes too, so it never changes here:
`{"cookies": [{name, value, domain, path, expires, httpOnly, secure}], "accountToken"?: str}`.
"""

import json
from typing import Any

import httpx

API_BASE_URL = "https://global.americanexpress.com"
MEMBER_PATH = "/api/servicing/v1/member"

# AMEX's servicing APIs (balances/transactions) 400 without this header
# identifying which card the SPA is asking about; the member API lists it.
ACCOUNT_TOKEN_HEADER = "account_token"
# A Firefox user agent, like the browser the card member logged in with.
FIREFOX_USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0"
)
REQUEST_TIMEOUT_SECONDS = 30.0


def serialize_cookies(cookies: Any, account_token: str | None = None, enrichment: dict[str, Any] | None = None) -> str:
    state: dict[str, Any] = {"cookies": cookies}
    if account_token:
        state["accountToken"] = account_token
    if enrichment:
        state["enrichment"] = enrichment
    return json.dumps(state, separators=(",", ":"))


def account_token_from_cookies(cookies: list[dict[str, Any]]) -> str | None:
    for cookie in cookies:
        if cookie.get("name") in ("account_token", "axp_account_token"):
            return cookie.get("value")
    return None


def account_token_from_member_payload(payload: Any) -> str | None:
    if not isinstance(payload, dict):
        return None
    accounts = payload.get("accounts")
    if not isinstance(accounts, list):
        return None
    for entry in accounts:
        if isinstance(entry, dict) and entry.get("account_token"):
            return str(entry["account_token"])
    return None


def new_client(
    cookies: list[dict[str, Any]],
    account_token: str | None = None,
    transport: httpx.AsyncBaseTransport | None = None,
) -> httpx.AsyncClient:
    headers = {
        "Accept": "application/json",
        "Accept-Language": "fr-FR,fr;q=0.9",
        "User-Agent": FIREFOX_USER_AGENT,
        "Origin": API_BASE_URL,
        "Referer": f"{API_BASE_URL}/",
    }
    if account_token:
        headers[ACCOUNT_TOKEN_HEADER] = account_token
    client = httpx.AsyncClient(
        base_url=API_BASE_URL,
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS),
        headers=headers,
        transport=transport,
    )
    for cookie in cookies:
        client.cookies.set(
            cookie["name"],
            str(cookie.get("value", "")),
            domain=str(cookie.get("domain") or "").lstrip("."),
            path=str(cookie.get("path") or "/"),
        )
    return client
