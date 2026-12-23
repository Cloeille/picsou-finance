"""Crédit Agricole: the CA-Connect login step machine and the customer-space session.

Plain JSON over HTTPS, no browser. The requests, headers and login steps follow the shape-only probe
run live and reported in issue #794; the strong-authentication (`af/*`) bodies come from the bank's
public JavaScript only.

Never logged: the identifier, the keypad positions, the SMS code, cookies, `code`/`state`, URLs
with a query, account data. Logged: step names, error keys, HTTP statuses, counts.
"""

import asyncio
import base64
import http.cookiejar
import json
import logging
import os
import re
import time
import uuid
from decimal import Decimal
from typing import Any
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit

import httpx
from fastapi import HTTPException
from picsou_sidecar import PendingStore, upstream_unavailable

import accounts
import dav

log = logging.getLogger("credit-agricole-auth")

UA = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0"
HOST_EC = "espace-client.credit-agricole.fr"
HOST_CAC = "client.ca-connect.credit-agricole.fr"
BANK_DOMAIN = "credit-agricole.fr"
EC = f"https://{HOST_EC}/bff/api"
CAC = f"https://{HOST_CAC}"
REDIRECT_URI = f"https://{HOST_EC}/"
APP_CONFIG_URL = f"{CAC}/fe/assets/configuration/app-config.json"
CLIENT_ID = "cb811bccb65f9f25d74430e1cca02fed3a3c1deaccfe2ebfb1b52b7eb68cd284"  # public, from app-config.json

REQUEST_TIMEOUT_SECONDS = 45
APP_CONFIG_TIMEOUT_SECONDS = 10
PENDING_TTL_SECONDS = 300
MAX_PENDING = 8
KEYPAD_COLUMNS = 4  # live: 4 x 3, backspace in the last two cells
MAX_HOPS = 8
MAX_STEPS = 60  # steps other than SécuriPass polls, which the approval deadline bounds
MAX_COOKIES = 200
CA_CONNECT_SESSION = "MAUI_J_SESSION_ID"  # live, set on the parent domain
PARENT_DOMAIN = "credit-agricole.fr"
BANKS_CACHE_SECONDS = 24 * 3600
# The bank's own page polls SécuriPass after 10 s, then every 5 s (public JavaScript).
SECURIPASS_FIRST_POLL_SECONDS = float(os.environ.get("CA_SECURIPASS_FIRST_POLL_SECONDS", "10"))
SECURIPASS_POLL_SECONDS = float(os.environ.get("CA_SECURIPASS_POLL_SECONDS", "5"))
APPROVAL_SECONDS = float(os.environ.get("CA_APPROVAL_SECONDS", "150"))
# Whole-route budgets: every request's timeout is cut to what is left, so a route never runs past it.
INITIATE_SECONDS = 60
KEYPAD_SECONDS = 75
COMPLETE_SECONDS = 175
ACCOUNTS_SECONDS = 165  # the balances, then the detail-dav hop (see dav.py) with what is left
# A read /accounts can do without (interstitials, families only listed): at most this long, so the reads that
# carry the balances keep their time.
OPTIONAL_READ_SECONDS = 10
# PLACEMENTS carries balances but is read tolerantly: capped so a hung answer leaves the interstitials their time.
PLACEMENTS_READ_SECONDS = 20
# Kept after the last SécuriPass poll for the steps that open the session.
POLL_RESERVE_SECONDS = 20

# CA-Connect error keys (public JavaScript). Any other key stops the login as a format change.
ERRORS = {
    "auth_keypad_ko": (401, "INVALID_CREDENTIALS"),
    "auth_keypad_expired": (408, "KEYPAD_EXPIRED"),
    # A locked or suspended access: retyping cannot help. Reported like euro_information's locked access.
    "auth_account_locked": (401, "INVALID_CREDENTIALS"),
    "auth_suspended": (401, "INVALID_CREDENTIALS"),
    "strong_auth_securipass_locked": (401, "INVALID_CREDENTIALS"),
    "strong_auth_no_method_available": (501, "MFA_TYPE_UNSUPPORTED"),
    "technical_error": (502, "UPSTREAM_UNAVAILABLE"),
    "auth_technical_error": (502, "UPSTREAM_UNAVAILABLE"),
    "logged_out": (410, "AUTH_ATTEMPT_EXPIRED"),
}
LOGIN_STEPS = ("LOGIN_INITIATED", "LOGIN_KEYPAD_REQUESTED")

AUTHENTICATED = "AUTHENTICATED"
APPROVAL_PENDING = "APPROVAL_PENDING"
CODE_REQUIRED = "CODE_REQUIRED"

# Test seam: tests set an httpx.MockTransport. Production reaches the bank.
TRANSPORT: httpx.AsyncBaseTransport | None = None


def _enum(value: Any) -> str:
    """A bank enum (step, error key) made safe to log; anything else is masked."""
    return value if isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_.\-]{1,80}", value) else "<other>"


def fail(status: int, code: str, stage: str, *, step: Any = None, errors: list | None = None,
         http_status: int | None = None) -> HTTPException:
    log.warning(
        "Crédit Agricole stopped at %s: %s (step=%s errors=%s status=%s)",
        stage, code, _enum(step) if step is not None else "-",
        [_enum(key) for key in errors or []], http_status if http_status is not None else "-",
    )
    return HTTPException(status_code=status, detail=code)


def parse_json(content: bytes) -> Any:
    """The JSON body with exact decimals; None for an empty or non-JSON body."""
    if not content.strip():
        return None
    try:
        return json.loads(content, parse_float=Decimal)
    except (ValueError, RecursionError):
        return None


def error_keys(data: Any) -> list[str]:
    if isinstance(data, dict) and isinstance(data.get("errors"), list):
        return [e.get("key") for e in data["errors"] if isinstance(e, dict) and isinstance(e.get("key"), str)]
    return []


def unavailable(resp: httpx.Response, stage: str) -> HTTPException:
    log.warning("Crédit Agricole %s answered %s", stage, resp.status_code)
    return upstream_unavailable(resp.status_code, has_retry_after="retry-after" in resp.headers)


async def bounded(stage: str, seconds: float, request) -> httpx.Response:
    """One bank request, body included, cut at `seconds`: httpx's own timeout is per phase (connect, each read),
    so a server trickling its answer would never trip it."""
    try:
        async with asyncio.timeout(seconds):
            return await request
    except TimeoutError:
        raise fail(504, "UPSTREAM_UNAVAILABLE", f"{stage}_budget") from None
    except UnicodeEncodeError:
        # A cookie the bank set that cannot go back in the Cookie header.
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", f"{stage}_cookie_header") from None


def is_bank_url(url: str) -> bool:
    try:
        parts = urlsplit(url)
    except ValueError:  # "https://[": the bank's own data can hold one
        return False
    host = (parts.hostname or "").lower()
    return parts.scheme == "https" and (host == BANK_DOMAIN or host.endswith("." + BANK_DOMAIN))


def new_client() -> httpx.AsyncClient:
    return httpx.AsyncClient(
        transport=TRANSPORT,
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS),
        # Redirects are followed by hand: where `authorize` lands carries the CA-Connect query.
        follow_redirects=False,
        headers={"User-Agent": UA, "Accept-Language": "fr-FR,fr;q=0.9"},
    )


# ─── session state ──────────────────────────────────────────────────────────


# Printable ASCII with no `;` (a cookie name also no space or `=`), and no space at either end: what can go back in
# the Cookie header, and XSRF-TOKEN in X-XSRF-TOKEN (h11 refuses a header value with a space at an end).
_COOKIE_NAME = re.compile(r"[\x21-\x3a\x3c\x3e-\x7e]+")
_HEADER_VALUE = re.compile(r"(?:[\x21-\x3a\x3c-\x7e](?:[\x20-\x3a\x3c-\x7e]*[\x21-\x3a\x3c-\x7e])?)?")


def header_safe(name: str, value: str) -> bool:
    return bool(_COOKIE_NAME.fullmatch(name) and _HEADER_VALUE.fullmatch(value))


def _kept(cookie: http.cookiejar.Cookie) -> bool:
    domain = cookie.domain.lstrip(".")
    return domain == HOST_EC or (cookie.name == CA_CONNECT_SESSION and domain == PARENT_DOMAIN)


def dump_session(client: httpx.AsyncClient) -> str:
    """The customer space's own cookies, and by name CA-Connect's session: the detail-dav hop signs the journey in
    through a silent `authorize` (see dav.py). That cookie can open any journey without the keypad for as long as
    the session lives. Nothing else on the shared parent domain is kept, where a journey could set a cookie too."""
    cookies = [
        {"name": c.name, "value": c.value or "", "domain": c.domain, "path": c.path or "/", "expires": c.expires}
        for c in client.cookies.jar if _kept(c)
    ]
    if not cookies or len(cookies) > MAX_COOKIES or not all(header_safe(c["name"], c["value"]) for c in cookies):
        # Never a session the next /accounts would refuse as INVALID_SESSION_STATE: the bank sent it.
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "session_cookies")
    return json.dumps({"v": 1, "cookies": cookies}, separators=(",", ":"))


def load_session(raw: str) -> httpx.AsyncClient:
    try:
        data = json.loads(raw)
        cookies = data["cookies"]
        if data["v"] != 1 or not isinstance(cookies, list) or not 0 < len(cookies) <= MAX_COOKIES:
            raise ValueError
        jar = []
        for c in cookies:
            name, value, domain, path = c["name"], c["value"], c["domain"], c.get("path") or "/"
            expires = c.get("expires")
            if not all(isinstance(v, str) for v in (name, value, domain, path)):
                raise ValueError
            if not header_safe(name, value):
                raise ValueError
            if not is_bank_url(f"https://{domain.lstrip('.')}/"):
                raise ValueError
            if expires is not None and (not isinstance(expires, int) or isinstance(expires, bool)):
                raise ValueError
            dot = domain.startswith(".")
            jar.append(http.cookiejar.Cookie(
                0, name, value, None, False, domain, dot, dot, path, True, True, expires,
                expires is None, None, None, {},
            ))
    except (ValueError, KeyError, TypeError, AttributeError):
        raise fail(400, "INVALID_SESSION_STATE", "session_state") from None
    client = new_client()
    for cookie in jar:
        client.cookies.jar.set_cookie(cookie)
    return client


# ─── one login attempt ──────────────────────────────────────────────────────


class Login:
    """One CA-Connect login on its own cookie jar. Never retried."""

    def __init__(self, identifier: str) -> None:
        self.client = new_client()
        self.identifier = identifier
        self.identifier_sent = False
        self.cac_query: dict[str, list[str]] = {}
        self.state: str | None = None
        self.csid: str | None = None
        self.pending: dict = {}  # the last CA-Connect answer, a step waiting for the member
        self.initiated: set[str] = set()  # each strong-authentication step is answered once per login
        self.until = time.monotonic() + INITIATE_SECONDS  # the current route's budget, see `budget`

    def budget(self, seconds: float) -> None:
        self.until = time.monotonic() + seconds

    async def aclose(self) -> None:
        try:
            await self.client.aclose()
        except Exception as exc:
            log.warning("Crédit Agricole client cleanup failed error_type=%s", type(exc).__name__)

    # -- plumbing

    def cookie(self, name: str, host: str) -> str | None:
        """The most specific cookie `name` a browser would send to `host` (both hosts set XSRF-TOKEN)."""
        return cookie_for(self.client, name, host)

    def ec_headers(self) -> dict:
        return ec_headers(self.client)

    def cac_headers(self) -> dict:
        h = {"corr_id": str(uuid.uuid4()), "Origin": CAC, "Referer": f"{CAC}/fe/"}
        xsrf = self.cookie("XSRF-TOKEN", HOST_CAC)
        if xsrf:
            h["X-XSRF-TOKEN"] = xsrf_header(xsrf)
        if self.identifier_sent:
            h["X-Auth-Login"] = self.identifier
        return h

    def cac_bff(self, path: str) -> str:
        """Every CA-Connect BFF call carries the `/fe/` query `authorize` landed on, plus fe=true."""
        query = {**self.cac_query, "fe": ["true"]}
        return f"{CAC}/bff/api/{path}?{urlencode(query, doseq=True)}"

    async def call(self, method: str, url: str, *, headers: dict, body: dict | None = None,
                   accept: str = "application/json") -> httpx.Response:
        if not is_bank_url(url):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "off_site_url")
        remaining = self.until - time.monotonic()
        if remaining < 1:
            raise fail(504, "UPSTREAM_UNAVAILABLE", "route_budget")
        kwargs: dict[str, Any] = {"headers": {"Accept": accept, **headers},
                                  "timeout": min(REQUEST_TIMEOUT_SECONDS, remaining)}
        if body is not None:
            kwargs["json"] = body
        return await bounded("request", min(REQUEST_TIMEOUT_SECONDS, remaining),
                             self.client.request(method, url, **kwargs))

    async def cac(self, stage: str, method: str, path: str, body: dict | None = None) -> dict:
        """A CA-Connect BFF answer. Error keys are read on any status, before the status itself."""
        resp = await self.call(method, self.cac_bff(path), headers=self.cac_headers(), body=body)
        data = parse_json(resp.content)
        if error_keys(data):
            return data
        if resp.status_code == 429 or resp.status_code >= 500:
            raise unavailable(resp, stage)
        if not 200 <= resp.status_code < 300 or not isinstance(data, dict):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", stage, http_status=resp.status_code)
        return data

    async def follow(self, stage: str, url: str) -> tuple[str, str, dict]:
        """Follow redirects by hand, stopping at a customer-space URL that carries code and state."""
        for _ in range(MAX_HOPS):
            if not is_bank_url(url):
                raise fail(502, "UPSTREAM_FORMAT_CHANGED", f"{stage}_off_site")
            parts = urlsplit(url)
            query = parse_qs(parts.query)
            if parts.hostname == HOST_EC and "code" in query and "state" in query:
                return "callback", url, query
            resp = await self.call("GET", url, accept="*/*", headers={"Referer": REDIRECT_URI})
            location = resp.headers.get("location")
            if resp.status_code in (301, 302, 303, 307, 308) and location:
                url = urljoin(url, location)
                continue
            if resp.status_code >= 500 or resp.status_code == 429:
                raise unavailable(resp, stage)
            return "page", url, {}
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", f"{stage}_redirects")

    # -- /initiate

    async def start(self, structure_id: str) -> list[str]:
        """Up to the keypad: the ten digits in the bank's order."""
        resp = await self.call("GET", f"{EC}/security/user", headers=self.ec_headers())
        user = parse_json(resp.content)
        if resp.status_code >= 500 or resp.status_code == 429:
            raise unavailable(resp, "security_user")
        if resp.status_code != 200 or not isinstance(user, dict) or not isinstance(user.get("state"), str):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "security_user", http_status=resp.status_code)
        self.state = user["state"]
        self.csid = user.get("csid") if isinstance(user.get("csid"), str) else None

        kind, url, _ = await self.follow("authorize", self.authorize_url(structure_id))
        parts = urlsplit(url)
        if kind != "page" or parts.hostname != HOST_CAC or not parts.path.startswith("/fe"):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "authorize")
        self.cac_query = parse_qs(parts.query, keep_blank_values=True)

        context = await self.cac("context", "GET", "context")
        step = context.get("step")
        if step == "STRUCTURE_CHOICE":
            raise fail(400, "INVALID_DATA", "context", step=step)
        if error_keys(context) or step not in LOGIN_STEPS:
            raise self.stop("context", context)

        self.identifier_sent = True
        answer = await self.cac("username", "POST", "authentication/username", {"username": self.identifier})
        if answer.get("captcha"):
            # Fail closed: the member logs in once on the bank's website. Never retried.
            raise fail(403, "CAPTCHA_BLOCKED", "username", step=answer.get("step"))
        if error_keys(answer):
            raise self.stop("username", answer)

        keypad = await self.cac("keypad", "GET", "authentication/keypad")
        if error_keys(keypad):
            raise self.stop("keypad", keypad)
        return keypad_keys(keypad.get("keys_layout"))

    def authorize_url(self, structure_id: str) -> str:
        nav = {"marche_derive": "particulier", "code_charte": "V", "portail_origine": "PortailClient",
               "theme": "light", "exit_url": ""}
        if self.csid:
            nav["csid"] = self.csid
        query = {"client_id": CLIENT_ID, "redirect_uri": REDIRECT_URI, "response_type": "code",
                 "scope": "openid", "marche_derive": "particulier", "state": self.state,
                 "structure_id": structure_id, "nav_context": b64_json(nav)}
        return f"{CAC}/authorize?{urlencode(query)}"

    # -- /keypad and /complete

    async def submit(self, positions: list[int]) -> str:
        """The single login attempt, then the steps up to a session or the member's second factor."""
        self.budget(KEYPAD_SECONDS)
        body = {"identifiant": self.identifier, "liste_touches": "[" + ",".join(map(str, positions)) + "]"}
        answer = await self.cac("login", "POST", "authentication/login", body)
        return await self.drive(answer)

    async def resume(self, code: str | None) -> str:
        """The parked step, with the member's code if any; a SécuriPass step met on the way is awaited."""
        self.budget(COMPLETE_SECONDS)
        return await self.drive(self.pending, code=code, wait=True)

    def asks_code_again(self) -> bool:
        step = self.pending.get("step") if isinstance(self.pending, dict) else None
        return isinstance(step, str) and "SMS_OTP_RETRY_REQUESTED" in step

    async def drive(self, data: dict, *, code: str | None = None, wait: bool = False) -> str:
        """Walk the CA-Connect steps.

        Returns AUTHENTICATED once the customer-space session is open, else the step the member must
        act on: CODE_REQUIRED (an SMS code, none or no more to send), APPROVAL_PENDING (`wait` False).
        """
        deadline = min(time.monotonic() + APPROVAL_SECONDS, self.until - POLL_RESERVE_SECONDS)
        polls = steps = 0
        while steps - polls < MAX_STEPS:
            steps += 1
            step = data.get("step") if isinstance(data, dict) else None
            name = step if isinstance(step, str) else ""
            log.info("Crédit Agricole step %s", _enum(name or "-"))
            if any(key in ERRORS for key in error_keys(data)):
                raise self.stop("steps", data)  # whatever the step: a locked access must not ask the code again
            if "SMS_OTP_REQUESTED" in name or "SMS_OTP_RETRY_REQUESTED" in name:
                if code is None:
                    self.pending = data
                    return CODE_REQUIRED
                data = await self.cac("af_validate", "POST", "af/validate", {"code_otp": code})
                code = None
                continue
            if error_keys(data) or not name:
                raise self.stop("steps", data)
            if data.get("redirect_url"):
                await self.finish(data["redirect_url"])
                return AUTHENTICATED
            if name == "AUTHENTICATED":
                raise fail(502, "UPSTREAM_FORMAT_CHANGED", "steps", step=name)
            if "STRONG_AUTHENTICATION" in name and name.endswith("_INITIATED"):
                if name in self.initiated:
                    # Back to the same method choice (a push refused or expired): never send another one
                    # unattended. Another step (a device validation after SécuriPass, seen live) goes on.
                    raise fail(401, "APP_VALIDATION_CANCELLED", "steps", step=name)
                self.initiated.add(name)
                methods = data.get("af")
                methods = [] if methods is None else [methods] if isinstance(methods, str) else methods
                if not isinstance(methods, list) or not all(isinstance(m, str) for m in methods):
                    raise fail(502, "UPSTREAM_FORMAT_CHANGED", "steps_af", step=name)
                if "securipass" in methods:  # preferred: nothing to type
                    data = await self.cac("af_securipass_request", "GET", "af/securipass/request")
                elif "sms" in methods:
                    data = await self.cac("af_confirmation", "POST", "af/confirmation")
                else:
                    raise fail(501, "MFA_TYPE_UNSUPPORTED", "steps", step=name, errors=methods)
                continue
            if name.endswith("SECURIPASS_NOTIFICATION_REQUESTED"):
                if not wait:
                    self.pending = data
                    return APPROVAL_PENDING
                pause = SECURIPASS_FIRST_POLL_SECONDS if polls == 0 else SECURIPASS_POLL_SECONDS
                # A poll needs time to answer: none starts with less than a second of approval time left.
                if time.monotonic() + pause + 1 > deadline:
                    raise fail(408, "APP_VALIDATION_TIMEOUT", "securipass", step=name)
                await asyncio.sleep(pause)
                polls += 1
                try:
                    # The poll ends with the approval time: what is left of the route opens the session.
                    async with asyncio.timeout(deadline - time.monotonic()):
                        data = await self.cac("af_securipass_validate", "GET", "af/securipass/validate")
                except TimeoutError:
                    raise fail(408, "APP_VALIDATION_TIMEOUT", "securipass_poll", step=name) from None
                continue
            if name == "NEW_DEVICE_STRONG_AUTHENTICATION_FINALIZED":
                data = await self.cac("af_device_validate", "GET", "af/device/validate")
                continue
            if name.endswith("_VALIDATED"):
                data = await self.cac("context", "GET", "context")
                continue
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "steps", step=name)
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "steps_loop")

    def stop(self, stage: str, data: Any) -> HTTPException:
        errors = error_keys(data)
        step = data.get("step") if isinstance(data, dict) else None
        status, code = next((ERRORS[key] for key in errors if key in ERRORS), (502, "UPSTREAM_FORMAT_CHANGED"))
        return fail(status, code, stage, step=step, errors=errors)

    async def finish(self, redirect_url: Any) -> None:
        """The customer-space login. `code` comes inside the JSON `redirect_url` and is short-lived."""
        if not isinstance(redirect_url, str):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "redirect_url")
        kind, _, query = await self.follow("redirect", redirect_url)
        if kind != "callback":
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "redirect")
        code, state = query["code"][0], query["state"][0]
        if state != self.state:
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "state")
        params = urlencode({"code": code, "state": state, "redirect_uri": REDIRECT_URI})
        resp = await self.call("GET", f"{EC}/security/login?{params}", headers=self.ec_headers())
        if resp.status_code >= 500 or resp.status_code == 429:
            raise unavailable(resp, "security_login")
        if resp.status_code != 200:
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "security_login", http_status=resp.status_code)
        log.info("Crédit Agricole customer-space session opened")

    def session_state(self) -> str:
        return dump_session(self.client)


def cookie_for(client: httpx.AsyncClient, name: str, host: str) -> str | None:
    best = None
    for c in client.cookies.jar:
        domain = c.domain.lstrip(".")
        if c.name == name and (host == domain or host.endswith("." + domain)):
            if best is None or len(domain) > len(best.domain.lstrip(".")):
                best = c
    return best.value if best else None


def ec_headers(client: httpx.AsyncClient) -> dict:
    h = {"correlationId": str(uuid.uuid4()), "Origin": f"https://{HOST_EC}", "Referer": REDIRECT_URI}
    xsrf = cookie_for(client, "XSRF-TOKEN", HOST_EC)
    if xsrf:
        h["X-XSRF-TOKEN"] = xsrf_header(xsrf)
    return h


def xsrf_header(token: str) -> str:
    """The token as a header value; one the bank set that cannot be sent is a format change, never a crash."""
    if not header_safe("XSRF-TOKEN", token):
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "xsrf_token")
    return token


def b64_json(value: dict) -> str:
    # As the site does: btoa(JSON.stringify(ctx)).
    return base64.b64encode(json.dumps(value, separators=(",", ":")).encode()).decode()


def keypad_keys(layout: Any) -> list[str]:
    """`keys_layout` (live: a list of 10 digit strings) as the ten digits, refused unless a permutation of 0-9."""
    if isinstance(layout, str):
        keys = list(layout)
    elif isinstance(layout, list):
        keys = [str(k) if isinstance(k, (str, int)) and not isinstance(k, bool) else "" for k in layout]
    else:
        keys = []
    if sorted(keys) != [str(d) for d in range(10)]:
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "keypad_layout")
    return keys


# ─── regional banks (public) ────────────────────────────────────────────────

_banks_cache: tuple[float, list[dict]] | None = None


async def regional_banks() -> list[dict]:
    """The regional banks of CA-Connect's public app-config.json, cached in memory."""
    global _banks_cache
    if _banks_cache is not None and time.monotonic() - _banks_cache[0] < BANKS_CACHE_SECONDS:
        return _banks_cache[1]
    async with new_client() as client:
        resp = await bounded("app_config", APP_CONFIG_TIMEOUT_SECONDS,
                             client.get(APP_CONFIG_URL, headers={"Accept": "application/json"},
                                        timeout=APP_CONFIG_TIMEOUT_SECONDS))
    if resp.status_code >= 500 or resp.status_code == 429:
        raise unavailable(resp, "app_config")
    config = parse_json(resp.content)
    raw = config.get("regionalBanks") if isinstance(config, dict) else None
    if not isinstance(raw, list):
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "app_config_regional_banks", http_status=resp.status_code)
    banks = [
        {"identifier": b["identifier"], "structureId": b["structureId"], "name": b["name"]}
        for b in raw
        if isinstance(b, dict) and all(isinstance(b.get(k), str) for k in ("identifier", "structureId", "name"))
        and re.fullmatch(r"[0-9]{3,6}", b["structureId"])
        # Banque Chalus has its own customer space (client.banque-chalus.fr), which this sidecar does not speak.
        and b["identifier"].startswith("ca-")
    ]
    if resp.status_code != 200 or not banks:
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", "app_config", http_status=resp.status_code)
    _banks_cache = (time.monotonic(), banks)
    return banks


# ─── the sidecar's login state ──────────────────────────────────────────────


# Logins held, parked or in flight: a slot is taken before the bank is contacted and given back only when the
# login ends, so a login the bank accepted is never refused for room between two routes.
_slots = 0


def _reserve() -> dict:
    global _slots
    if _slots >= MAX_PENDING:
        raise fail(503, "UPSTREAM_UNAVAILABLE", "pending_full")
    _slots += 1
    return {"slot": True}


async def _dispose(state: dict) -> None:
    """Ends a login: closes its client and gives its slot back, once."""
    global _slots
    login = state.pop("login", None)
    if state.pop("slot", False):
        _slots -= 1
    if login is not None:
        await login.aclose()


class _Pending(PendingStore):
    async def take_at(self, process_id: str, stages: tuple[str, ...]) -> dict | None:
        """The attempt, taken only at one of `stages` in the same locked step; None when missing or expired.

        A call out of order (a repeated /keypad, an early /complete) answers 409 and leaves the attempt parked
        for the right call: the siblings' 410 would end a login the bank may already have accepted."""
        async with self._lock:
            state = self._states.get(process_id)
            if state is None:
                return None
            expired = state["created_at"] < time.time() - self.ttl_seconds
            if not expired and state.get("stage") not in stages:
                raise fail(409, "INVALID_DATA", "out_of_order", step=state.get("stage"))
            del self._states[process_id]
        if expired:
            await self._dispose(state)
            return None
        return state


# Unbounded: the slots above bound it, and a store with room of its own could refuse a repark.
pending = _Pending(dispose=_dispose, log=log, ttl_seconds=PENDING_TTL_SECONDS)


def _expired() -> HTTPException:
    return fail(410, "AUTH_ATTEMPT_EXPIRED", "pending")


async def initiate(customer_id: str, structure_id: str) -> dict:
    if structure_id not in {b["structureId"] for b in await regional_banks()}:
        raise fail(400, "INVALID_DATA", "structure_id")
    await pending.expire()
    # Room first, with no await before it is taken: the identifier never reaches the bank for a login that
    # cannot be held.
    state = _reserve()
    parked = False
    try:
        login = state["login"] = Login(customer_id)
        keys = await login.start(structure_id)
        process_id = uuid.uuid4().hex
        state.update(stage="keypad", created_at=time.time())
        await pending.put_or_raise(process_id, state)
        parked = True
        log.info("Crédit Agricole keypad ready")
        return {"processId": process_id, "keypad": {"keys": keys, "columns": KEYPAD_COLUMNS},
                "expiresInSeconds": PENDING_TTL_SECONDS}
    finally:
        if not parked:
            await _dispose(state)


async def keypad(process_id: str, positions: list[int]) -> str:
    state = await pending.take_at(process_id, ("keypad",))
    if state is None:
        raise _expired()
    login: Login = state["login"]
    keep = False
    try:
        status = await login.submit(positions)
        if status == AUTHENTICATED:
            # Finished here: the session clock runs from now. Only the cookies stay parked.
            state.update(stage="authenticated", session=login.session_state())
            await state.pop("login").aclose()
        else:
            state.update(stage="mfa", kind=status)
        state["created_at"] = time.time()
        await pending.repark(process_id, state)
        keep = True
        return status
    finally:
        if not keep:
            await _dispose(state)


async def complete(process_id: str, code: str | None) -> dict:
    """{sessionState}, or {processId, status} when the bank asks for another factor (as /keypad answers)."""
    state = await pending.take_at(process_id, ("authenticated", "mfa"))
    if state is None:
        raise _expired()
    if state["stage"] == "authenticated":
        await _dispose(state)
        return {"sessionState": state["session"]}
    login: Login = state["login"]
    keep = False
    try:
        sends_code = state["kind"] == CODE_REQUIRED
        if sends_code and not code:
            state["created_at"] = time.time()
            await pending.repark(process_id, state)
            keep = True
            raise fail(400, "INVALID_OTP", "complete_no_code")
        status = await login.resume(code if sends_code else None)
        if status == AUTHENTICATED:
            return {"sessionState": login.session_state()}
        if status != CODE_REQUIRED:
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "complete", step=status)
        state.update(kind=status, created_at=time.time())
        await pending.repark(process_id, state)
        keep = True
        if sends_code and login.asks_code_again():
            # A wrong code the bank lets retype; the bank counts the tries.
            raise fail(401, "INVALID_OTP", "af_validate")
        return {"processId": process_id, "status": status}
    finally:
        if not keep:
            await _dispose(state)


# ─── /accounts ──────────────────────────────────────────────────────────────


async def _ec_get(client: httpx.AsyncClient, stage: str, path: str, until: float) -> httpx.Response:
    """A customer-space read; 401/403 means the session is over."""
    remaining = until - time.monotonic()
    if remaining < 1:
        raise fail(504, "UPSTREAM_UNAVAILABLE", "route_budget")
    seconds = min(REQUEST_TIMEOUT_SECONDS, remaining)
    resp = await bounded(stage, seconds, client.get(f"{EC}/{path}", timeout=seconds,
                                                    headers={"Accept": "application/json", **ec_headers(client)}))
    if resp.status_code in (401, 403):
        raise fail(401, "SESSION_EXPIRED", stage, http_status=resp.status_code)
    if resp.status_code >= 500 or resp.status_code == 429:
        raise unavailable(resp, stage)
    return resp


async def _optional_get(client: httpx.AsyncClient, stage: str, path: str, until: float,
                        limit: float | None = None) -> httpx.Response | None:
    """A read whose failure only loses what it adds: another status than 200, a transport error or its own
    time limit (`limit`, OPTIONAL_READ_SECONDS by default) gives None, logged by type. Cookies it sets that could
    not be sent back are dropped, whatever the answer; the others are kept, even on an error, so the reads after it
    never send a stale token."""
    seconds = min(OPTIONAL_READ_SECONDS if limit is None else limit, until - time.monotonic() - 1)
    if seconds <= 0:
        log.warning("Crédit Agricole %s skipped: no time left", stage)
        return None
    before = jar_snapshot(client)
    resp = await _optional_request(client, stage, path, seconds)
    drop_unsendable(client, before, stage)
    return resp


def jar_snapshot(client: httpx.AsyncClient) -> dict[int, http.cookiejar.Cookie]:
    """The jar's cookies by id(). A cookie set or sent again is a new object in the jar. The old objects are held
    until `drop_unsendable` is done: a cookie an answer deletes would be freed, and a new one could take its id()."""
    return {id(c): c for c in client.cookies.jar}


def drop_unsendable(client: httpx.AsyncClient, before: dict[int, http.cookiejar.Cookie], stage: str) -> None:
    """Drops the cookies set since `before` that could not be sent back (logged by name only)."""
    unsafe = [c for c in client.cookies.jar if id(c) not in before and not header_safe(c.name, c.value or "")]
    if unsafe:
        log.warning("Crédit Agricole %s set cookies that cannot be sent back (%s), dropped", stage,
                    ",".join(sorted({_enum(c.name) for c in unsafe})))
        for cookie in unsafe:
            client.cookies.jar.clear(cookie.domain, cookie.path, cookie.name)


async def _optional_request(client: httpx.AsyncClient, stage: str, path: str, seconds: float) -> httpx.Response | None:
    try:
        async with asyncio.timeout(seconds):
            resp = await client.get(f"{EC}/{path}", timeout=seconds,
                                    headers={"Accept": "application/json", **ec_headers(client)})
    except (httpx.HTTPError, TimeoutError) as exc:
        log.warning("Crédit Agricole %s skipped: %s", stage, type(exc).__name__)
        return None
    except UnicodeEncodeError:
        raise fail(502, "UPSTREAM_FORMAT_CHANGED", f"{stage}_cookie_header") from None
    if resp.status_code != 200:
        log.warning("Crédit Agricole %s answered %s", stage, resp.status_code)
        return None
    return resp


async def read_accounts(session_state: str) -> dict:
    until = time.monotonic() + ACCOUNTS_SECONDS
    client = load_session(session_state)
    try:
        resp = await _ec_get(client, "security_user", "security/user", until)
        user = parse_json(resp.content)
        if resp.status_code != 200 or not isinstance(user, dict):
            raise fail(502, "UPSTREAM_FORMAT_CHANGED", "security_user", http_status=resp.status_code)
        if user.get("state"):
            # The anonymous answer (a fresh OAuth state): the session is over.
            raise fail(401, "SESSION_EXPIRED", "security_user_anonymous")

        families: dict[str, list[dict]] = {}
        # How each family answered: only a family that listed every account lets the backend close its missing ones.
        answers: dict[str, str] = {}

        async def read_family(family: str, required: bool, limit: float | None = None) -> None:
            path = f"synthesis/contract/data?code_grande_famille={family}"
            resp = await (_ec_get(client, "synthesis", path, until) if required
                          else _optional_get(client, f"family {family}", path, until, limit))
            answers[family] = accounts.UNREADABLE
            if resp is None:
                return
            try:
                if resp.status_code != 200:
                    raise accounts.FormatError("synthesis_status")
                families[family] = accounts.family_items(family, resp.content)
                answers[family] = accounts.LISTED if accounts.family_listed(family, resp.content) else accounts.EMPTY
            except accounts.FormatError as exc:
                if required:
                    raise fail(502, "UPSTREAM_FORMAT_CHANGED", f"synthesis_{exc.field}",
                               step=family, http_status=resp.status_code) from None
                # Read tolerantly: the other balances are never lost for it.
                log.warning("Crédit Agricole family %s unreadable (%s, status=%s)", family, exc.field, resp.status_code)

        # The balances first: the optional reads (the interstitials, then the families only listed) get what is
        # left, so a slow one never costs them. PLACEMENTS carries balances too, read tolerantly and capped at
        # PLACEMENTS_READ_SECONDS: a hung answer only leaves its family incomplete and, unless the reads before it
        # were slow too, leaves the interstitials their time.
        for family in accounts.REQUIRED_FAMILIES:
            await read_family(family, required=True)
        await read_family("PLACEMENTS", required=False, limit=PLACEMENTS_READ_SECONDS)
        # Read only: the interstitials are the member's to finish (never POST */done).
        resp = await _optional_get(client, "interstitials", "interstitials/post_authentication_journey_sequence", until)
        action = accounts.action_required(parse_json(resp.content) if resp is not None else None)
        for family in accounts.LISTED_FAMILIES:
            await read_family(family, required=False)
        found, unsupported = accounts.rows(families)
        complete_families = accounts.complete_families(answers, unsupported)
        listing_complete = len(complete_families) == len(accounts.IMPORTED_FAMILIES)
        if not listing_complete:
            # Most members hold no placement, and an empty family answers an empty body: not worth a warning.
            no_placements = (answers.get("PLACEMENTS") == accounts.EMPTY
                             and set(accounts.IMPORTED_FAMILIES) - set(complete_families) == {"PLACEMENTS"})
            (log.info if no_placements else log.warning)(
                "Crédit Agricole account listing incomplete (complete: %s), no other account may be closed",
                ",".join(complete_families) or "-")
        log.info("Crédit Agricole synthesis read: %d accounts, %d unsupported, actionRequired=%s",
                 len(found), len(unsupported), action or "-")
        public = [accounts.public(row) for row in found]
        session = dump_session(client)
        await dav.attach(client, found, public, until, action)
        try:
            session = dump_session(client)
        except HTTPException:  # logged by `fail`; the balances must survive whatever the hop left in the jar
            log.warning("Crédit Agricole operations left an unusable session: the one before them is returned")
        return {
            "accounts": public,
            "unsupported": unsupported,
            "actionRequired": action,
            "listingComplete": listing_complete,
            "completeFamilies": complete_families,
            "sessionState": session,
        }
    finally:
        await client.aclose()
