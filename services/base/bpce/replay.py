"""Session replay transport for the BPCE web front ends (Caisse d'Epargne, Banque Populaire).

These direct connectors use a short-lived Bearer token
that the browser obtains with an OAuth2 PKCE + SAML chain; the SSO cookies
captured at login are enough to replay that chain without a browser. Observed
on the real banks (Caisse d'Epargne 2026-10-06/07, Banque Populaire 2026-11-05):

  1. POST {authorize}?<params>  (fresh PKCE challenge + nonce)
       -> {action, parameters{SAMLRequest}}
  2. POST action  form SAMLRequest  (cookies carry the SSO session)
       -> {response{status: "AUTHENTICATION_SUCCESS", saml2_post{action, samlResponse}}}
  3. POST saml2_post.action  form SAMLResponse
       -> {parameters{code}}
  4. POST {token}  form grant_type/client_id/code/code_verifier/redirect_uri
       -> {access_token, token_type: "Bearer", expires_in ~ 267 s}

Some customers are on the bank's `iag` identity provider instead of `icg` (#1298). Step 1
then answers an OAuth authorize request in place of the SAMLRequest. The calls below are
those of the bank's own public login app (read 2026-12-24); they replace steps 2 and 3:

  2. GET action?<parameters>&response_mode=form_post
       -> an HTML form, or {authenticate_url} when the SSO session must be presented:
          POST authenticate_url (no body) -> {successUrl}; GET successUrl -> the form
  3. GET form action?iss&code&state&client_id
       -> {parameters{code}}

There, `authenticate_url` answers 401 once the session is over, or `callbacks` when it asks
for a factor (password, Sécur'Pass): both mean a new login, and nothing is ever sent in reply.

The AUTHENTICATION_SUCCESS status of step 2 is the session-validity signal.
`/gsu/sessions/me/status` is not: it answers 202 on live sessions too.

The hosts, and the optional second OAuth apps, come from the `Site` passed at
call time; every URL must pass that site's `is_allowed_url`.

Only a verified cookie change can go back to the backend for encryption.
Never log it or expose access tokens, SAML payloads or authorization codes.

Deliberately absent: login initiation, password, virtual keypad, Securpass,
logout and accounts reading.
"""

import asyncio
import base64
import functools
import hashlib
import html
import json
import logging
import re
import secrets
import time
import urllib.parse
import weakref
from dataclasses import dataclass, field
from typing import Any, Callable

import httpx

from .site import ChainProfile, Site

log = logging.getLogger("bpce")
# httpx logs every request URL at INFO and the authorize URL carries the
# authorize parameters (including a login hint) in its query string.
for _noisy in ("httpx", "httpcore"):
    logging.getLogger(_noisy).setLevel(logging.WARNING)

AUTHN_SUCCESS = "AUTHENTICATION_SUCCESS"
# The hidden fields of the `iag` form that go back to the bank's callback.
IAG_FORM_FIELDS = ("iss", "code", "state", "client_id")
MAX_IAG_REDIRECTS = 3
# Set and cleared by `iag` during one sign-in to carry the login hint. Losing it is not a
# logout, and must not discard the session cookie that `iag` rotates in the same replay.
IAG_TRANSIENT_COOKIES = frozenset({"oidcLoginHint"})

REQUEST_TIMEOUT_SECONDS = 25.0
CONNECT_TIMEOUT_SECONDS = 10.0
MAX_RESPONSE_BYTES = 1_048_576
# The token is dropped this long before the bank says it expires.
TOKEN_SAFETY_MARGIN_SECONDS = 30.0
MAX_TOKEN_LIFETIME_SECONDS = 3600.0
MAX_CACHED_TOKENS = 64

USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"
)

_LABEL = r"[a-z0-9](?:[a-z0-9-]*[a-z0-9])?"


# --- Typed errors ------------------------------------------------------------


class ReplayError(Exception):
    """Base class. `code` is the stable, caller-facing error code.

    Messages are fixed strings: they never embed upstream or caller data.
    """

    code = "UPSTREAM_ERROR"

    def __init__(self, message: str | None = None):
        super().__init__(message or self.code)


class InvalidSessionState(ReplayError):
    code = "INVALID_SESSION_STATE"


class SessionExpired(ReplayError):
    code = "SESSION_EXPIRED"


class UpstreamError(ReplayError):
    code = "UPSTREAM_ERROR"


class HostNotAllowed(UpstreamError):
    """A URL left the site's https allow-list; nothing was sent."""


# --- SSRF guard --------------------------------------------------------------


@functools.lru_cache(maxsize=8)
def _host_pattern(domain: str) -> re.Pattern[str]:
    return re.compile(rf"^(?:{_LABEL}\.)+{re.escape(domain)}$")


def is_allowed_url(site: Site, url: Any) -> bool:
    """True only for an https URL on a strict `*.<site.domain>` host or one of `site.extra_hosts`."""
    if not isinstance(url, str) or not url or "\\" in url:
        return False
    if any(ord(char) <= 0x20 or ord(char) == 0x7F for char in url):
        return False
    try:
        parsed = urllib.parse.urlsplit(url)
        host = parsed.hostname
        port = parsed.port
    except ValueError:
        return False
    if parsed.scheme != "https" or parsed.username is not None or parsed.password is not None:
        return False
    if port not in (None, 443) or not host:
        return False
    return _host_pattern(site.domain).match(host) is not None or host in site.extra_hosts


def _require_allowed(site: Site, url: Any) -> str:
    if not is_allowed_url(site, url):
        raise HostNotAllowed(f"Refused a URL outside https *.{site.domain}")
    return url


# --- Session state -----------------------------------------------------------


@dataclass(frozen=True)
class SessionState:
    cookies: list[dict[str, str]] = field(repr=False)
    authorize_params: dict[str, str] = field(repr=False)


def parse_session_state(raw: Any) -> SessionState:
    """Validate `{cookies:[{name,value,domain,path}], authorizeParams:{...}}`.

    `authorizeParams` is the authorize query as captured at login; its content
    is opaque apart from the two fields the token request repeats.
    """
    if not isinstance(raw, str):
        raise InvalidSessionState("Session state is not a string")
    try:
        decoded = json.loads(raw)
    except ValueError as exc:
        raise InvalidSessionState("Session state is not JSON") from exc
    if not isinstance(decoded, dict):
        raise InvalidSessionState("Session state is not an object")

    cookies = decoded.get("cookies")
    if not isinstance(cookies, list) or not cookies:
        raise InvalidSessionState("Session state has no cookies")
    clean_cookies: list[dict[str, str]] = []
    for cookie in cookies:
        if (
            not isinstance(cookie, dict)
            or not isinstance(cookie.get("name"), str)
            or not cookie["name"]
            or not isinstance(cookie.get("value"), str)
            or not isinstance(cookie.get("domain"), str)
            or not cookie["domain"]
            or not isinstance(cookie.get("path", "/"), str)
        ):
            raise InvalidSessionState("Session state has a malformed cookie")
        clean_cookies.append(
            {
                "name": cookie["name"],
                "value": cookie["value"],
                "domain": cookie["domain"],
                "path": cookie.get("path") or "/",
            }
        )

    params = decoded.get("authorizeParams")
    if not isinstance(params, dict) or not params:
        raise InvalidSessionState("Session state has no authorize parameters")
    if not all(isinstance(k, str) and isinstance(v, str) for k, v in params.items()):
        raise InvalidSessionState("Authorize parameters must be strings")
    for required in ("client_id", "redirect_uri"):
        if not params.get(required):
            raise InvalidSessionState("Authorize parameters are incomplete")

    return SessionState(cookies=clean_cookies, authorize_params=dict(params))


# --- HTTP client and cookies ---------------------------------------------------


def new_client(transport: httpx.AsyncBaseTransport | None = None) -> httpx.AsyncClient:
    return httpx.AsyncClient(
        timeout=httpx.Timeout(REQUEST_TIMEOUT_SECONDS, connect=CONNECT_TIMEOUT_SECONDS),
        # A redirect would hand the cookies to a host this module never vetted.
        follow_redirects=False,
        headers={"User-Agent": USER_AGENT, "Accept": "application/json, text/plain, */*"},
        transport=transport,
    )


def restore_cookies(client: httpx.AsyncClient, cookies: list[dict[str, str]]) -> None:
    for cookie in cookies:
        client.cookies.set(
            cookie["name"],
            cookie["value"],
            domain=cookie["domain"],
            path=cookie.get("path") or "/",
        )


# --- Bounded HTTP helpers --------------------------------------------------------


async def _request(
    site: Site,
    client: httpx.AsyncClient,
    method: str,
    url: str,
    *,
    form: dict[str, str] | None = None,
    xhr: bool = False,
) -> tuple[int, bytes, str | None]:
    """Send and return (status, body, Location); body capped at MAX_RESPONSE_BYTES."""
    _require_allowed(site, url)
    headers: dict[str, str] = {}
    if xhr:
        headers["X-Requested-With"] = "XMLHttpRequest"
    elif method == "POST" and form is None:
        headers["Content-Type"] = "application/x-www-form-urlencoded"
    try:
        async with client.stream(method, url, data=form, headers=headers) as response:
            chunks: list[bytes] = []
            size = 0
            async for chunk in response.aiter_bytes():
                size += len(chunk)
                if size > MAX_RESPONSE_BYTES:
                    raise UpstreamError("Upstream response too large")
                chunks.append(chunk)
            return response.status_code, b"".join(chunks), response.headers.get("location")
    except httpx.HTTPError:
        # Fixed message, no chained cause: httpx errors can embed URLs.
        raise UpstreamError("Upstream request failed") from None


async def _send(
    site: Site,
    client: httpx.AsyncClient,
    url: str,
    *,
    form: dict[str, str] | None = None,
) -> tuple[int, bytes]:
    """POST and return (status, body); the body is capped at MAX_RESPONSE_BYTES."""
    status, body, _ = await _request(site, client, "POST", url, form=form)
    return status, body


async def _send_authn(
    site: Site, client: httpx.AsyncClient, url: str, form: dict[str, str]
) -> tuple[int, bytes]:
    """POST the AuthnRequest, following at most ONE 303 on the same https host.

    Observed live 2026-10-07: the servlet answers `303 Location:
    /dacsrest/api/v1u0/transaction/<ctx>` and the JSON comes from a GET there.
    A redirect to any other host, scheme or a second redirect is refused before
    anything is sent, so the SSO cookies never leave the vetted host.
    """
    status, body, location = await _request(site, client, "POST", url, form=form)
    if status != 303:
        return status, body
    if not location:
        raise UpstreamError("Authentication redirect without a location")
    target = urllib.parse.urljoin(url, location)
    source, dest = urllib.parse.urlsplit(url), urllib.parse.urlsplit(target)
    if dest.scheme != "https" or dest.netloc.lower() != source.netloc.lower():
        raise HostNotAllowed("Refused an authentication redirect to another host")
    status, body, _ = await _request(site, client, "GET", target)
    if 300 <= status < 400:
        raise UpstreamError("Authentication step redirected twice")
    return status, body


def _join(base: str, location: str) -> str:
    """`urljoin` for an address the bank sent, which may be malformed."""
    try:
        return urllib.parse.urljoin(base, location)
    except ValueError:
        raise UpstreamError("Provider address is malformed") from None


async def _get_same_host(site: Site, client: httpx.AsyncClient, url: str) -> bytes:
    """GET an `iag` page, following a few redirects that stay on its own https host."""
    origin = urllib.parse.urlsplit(url).netloc.lower().removesuffix(":443")
    for _ in range(MAX_IAG_REDIRECTS + 1):
        status, body, location = await _request(site, client, "GET", url)
        if status in (401, 403):
            raise SessionExpired("Session no longer accepted")
        if status not in (301, 302, 303, 307, 308):
            if status != 200:
                raise UpstreamError("Provider step failed")
            return body
        if not location:
            raise UpstreamError("Provider redirect without a location")
        url = _join(url, location)
        target = urllib.parse.urlsplit(url)
        if target.netloc.lower().removesuffix(":443") != origin or target.scheme != "https":
            raise HostNotAllowed("Refused a provider redirect to another host")
    raise UpstreamError("Provider redirected too many times")


def _iag_form(body: bytes) -> tuple[str, dict[str, str]] | None:
    """`(action, hidden fields)` of the auto-submitted form, or None if one is missing."""
    text = body.decode("utf-8", "replace")
    action = re.search(r'action="([^"]+)"', text)
    fields = {}
    for name in IAG_FORM_FIELDS:
        match = re.search(rf'name="{name}" value="([^"]+)"', text)
        if match is None:
            return None
        fields[name] = html.unescape(match.group(1))
    return (html.unescape(action.group(1)), fields) if action else None


async def _iag_code(
    site: Site, client: httpx.AsyncClient, action: Any, parameters: dict[str, Any]
) -> str:
    """The authorization code of a session held by the `iag` provider (steps 2 and 3)."""
    url = _require_allowed(site, action)
    if urllib.parse.urlsplit(url).query or not all(
        isinstance(value, str) for value in parameters.values()
    ):
        raise UpstreamError("Provider request is not usable")
    query = urllib.parse.urlencode({**parameters, "response_mode": "form_post"})
    body = await _get_same_host(site, client, f"{url}?{query}")

    pending = _json_object(body)
    if pending is not None:
        authenticate_url = pending.get("authenticate_url")
        if not _non_empty_str(authenticate_url):
            raise UpstreamError("Provider returned no authentication step")
        _require_allowed(site, authenticate_url)
        status, body, _ = await _request(site, client, "POST", authenticate_url, xhr=True)
        if status in (401, 403):
            raise SessionExpired("Session no longer accepted")
        if status != 200:
            raise UpstreamError("Provider authentication step failed")
        answer = _json_object(body)
        if answer is None:
            raise UpstreamError("Provider authentication step is unreadable")
        success_url = answer.get("successUrl")
        if not _non_empty_str(success_url):
            if answer.get("callbacks"):
                # A factor is asked for: only the customer can answer, at a new login.
                raise SessionExpired("Session no longer accepted")
            raise UpstreamError("Provider authentication step returned no address")
        success_url = _join(authenticate_url, success_url)
        body = await _get_same_host(site, client, _require_allowed(site, success_url))

    form = _iag_form(body)
    if form is None:
        raise UpstreamError("Provider returned no authorization form")
    callback, fields = form
    if urllib.parse.urlsplit(_require_allowed(site, callback)).query:
        raise UpstreamError("Provider callback is not usable")
    status, body, _ = await _request(
        site, client, "GET", f"{callback}?{urllib.parse.urlencode(fields)}"
    )
    answer = _json_object(body)
    returned = answer.get("parameters") if answer else None
    code = returned.get("code") if isinstance(returned, dict) else None
    if status != 200 or not _non_empty_str(code):
        raise UpstreamError("Provider callback step failed")
    return code


async def _icg_code(site: Site, client: httpx.AsyncClient, action: Any, saml_request: str) -> str:
    """The authorization code of a session held by the `icg` provider (steps 2 and 3)."""
    authn_url = _require_allowed(site, action)

    # 2. AuthnRequest: the status is the session-validity signal.
    status, body = await _send_authn(site, client, authn_url, {"SAMLRequest": saml_request})
    if status in (401, 403):
        raise SessionExpired("Session no longer accepted")
    if status != 200:
        raise UpstreamError("Authentication step failed")
    authn = _json_object(body)
    authn_response = authn.get("response") if authn else None
    if not isinstance(authn_response, dict) or authn_response.get("status") != AUTHN_SUCCESS:
        raise SessionExpired("Session no longer accepted")
    saml2_post = authn_response.get("saml2_post")
    if not isinstance(saml2_post, dict):
        raise SessionExpired("Session no longer accepted")
    consume_url = _require_allowed(site, saml2_post.get("action"))
    saml_response = saml2_post.get("samlResponse")
    if not _non_empty_str(saml_response):
        raise SessionExpired("Session no longer accepted")

    # 3. consume
    status, body = await _send(site, client, consume_url, form={"SAMLResponse": saml_response})
    consume = _json_object(body)
    consume_params = consume.get("parameters") if consume else None
    code = consume_params.get("code") if isinstance(consume_params, dict) else None
    if status != 200 or not _non_empty_str(code):
        raise UpstreamError("Consume step failed")
    return code


def _json_object(body: bytes) -> dict[str, Any] | None:
    try:
        decoded = json.loads(body)
    except ValueError:
        return None
    return decoded if isinstance(decoded, dict) else None


def _non_empty_str(value: Any) -> bool:
    return isinstance(value, str) and bool(value)


def _s256_challenge(verifier: str) -> str:
    digest = hashlib.sha256(verifier.encode("ascii")).digest()
    return base64.urlsafe_b64encode(digest).decode("ascii").rstrip("=")


# --- The replay chain --------------------------------------------------------------


@dataclass(frozen=True)
class TokenResult:
    access_token: str = field(repr=False)
    expires_in: float
    renewed_state: str | None = field(default=None, repr=False)


def _renewed_state(site: Site, state: SessionState, client: httpx.AsyncClient) -> str | None:
    """Keep only value changes within the original bank cookie scope."""
    current = {(c.name, c.domain, c.path): c for c in client.cookies.jar}
    cookies = []
    for old in state.cookies:
        host = old["domain"].lstrip(".")
        if host != site.domain and not host.endswith("." + site.domain):
            return None
        fresh = current.get((old["name"], old["domain"], old["path"]))
        # A missing or deleted cookie could be a logout. Never graft a new
        # cookie, path or host onto the jar captured at interactive login.
        if fresh is not None and not fresh.is_expired() and (fresh.value or "") == old["value"]:
            # Untouched. The login pages leave some cookies blank: that is not a deletion.
            cookies.append(old)
            continue
        if fresh is None or fresh.is_expired() or not (fresh.value or "").strip():
            if old["name"] in IAG_TRANSIENT_COOKIES:
                cookies.append(old)
                continue
            return None
        cookies.append({**old, "value": fresh.value})
    if cookies == state.cookies:
        return None
    raw = json.dumps({"cookies": cookies, "authorizeParams": state.authorize_params})
    return raw if len(raw) <= 200_000 else None


# The token used for accounts and transactions: the query captured at login, as is.
# The other chains (personal loan, home loan, PER) are the site's own.
MAIN_CHAIN = ChainProfile(name="main")


async def replay_chain(
    site: Site,
    state: SessionState,
    *,
    transport: httpx.AsyncBaseTransport | None = None,
    authorize_url: str | None = None,
    token_url: str | None = None,
    chain: ChainProfile = MAIN_CHAIN,
) -> TokenResult:
    """Run authorize -> AuthnRequest -> consume -> token with the session cookies.

    `chain` selects which token is minted (MAIN_CHAIN or one of the site's apps);
    the authorize and token URLs default to the site's own.

    Raises SessionExpired when the bank no longer accepts the SSO session,
    HostNotAllowed (an UpstreamError) when any URL leaves the allow-list, and
    UpstreamError for every other failure. Nothing is sent before the
    authorize/token URLs pass the allow-list.
    """
    authorize_url = site.authorize_url if authorize_url is None else authorize_url
    token_url = site.token_url if token_url is None else token_url
    _require_allowed(site, authorize_url)
    _require_allowed(site, token_url)
    params = chain.authorize_params(state.authorize_params)

    verifier = secrets.token_urlsafe(48)
    query = {
        **params,
        "code_challenge": _s256_challenge(verifier),
        "code_challenge_method": "S256",
        "nonce": secrets.token_urlsafe(24),
    }

    client = new_client(transport)
    try:
        restore_cookies(client, state.cookies)

        # 1. authorize
        status, body = await _send(site, client, f"{authorize_url}?{urllib.parse.urlencode(query)}")
        authorize = _json_object(body)
        if status != 200 or authorize is None:
            raise UpstreamError("Authorize step failed")
        authorize_params = authorize.get("parameters")
        if not isinstance(authorize_params, dict):
            raise UpstreamError("Authorize step returned no parameters")
        saml_request = authorize_params.get("SAMLRequest")
        if _non_empty_str(saml_request):
            code = await _icg_code(site, client, authorize.get("action"), saml_request)
        elif _non_empty_str(authorize_params.get("request")):
            code = await _iag_code(site, client, authorize.get("action"), authorize_params)
        else:
            raise UpstreamError("Authorize step returned neither a SAML nor an OAuth request")

        # 4. token
        status, body = await _send(
            site,
            client,
            token_url,
            form={
                "grant_type": "authorization_code",
                "client_id": params["client_id"],
                "code": code,
                "code_verifier": verifier,
                "redirect_uri": params["redirect_uri"],
            },
        )
        token = _json_object(body)
        if status != 200 or token is None:
            raise UpstreamError("Token step failed")
        access_token = token.get("access_token")
        expires_in = token.get("expires_in")
        token_type = token.get("token_type")
        if (
            not _non_empty_str(access_token)
            or not isinstance(token_type, str)
            or token_type.lower() != "bearer"
            or isinstance(expires_in, bool)
            or not isinstance(expires_in, (int, float))
            or not 0 < expires_in <= MAX_TOKEN_LIFETIME_SECONDS
        ):
            raise UpstreamError("Token step returned an unusable token")
        # Cookies issued during a challenge or an incomplete exchange are untrusted.
        return TokenResult(access_token, expires_in, _renewed_state(site, state, client))
    except ReplayError as exc:
        log.warning("token replay failed: %s", exc.code)
        raise
    finally:
        await client.aclose()


# --- In-memory token cache -------------------------------------------------------------


class TokenCache:
    """Holds access tokens in memory only, until `expires_in - 30 s`.

    Keyed by a hash of the session state so neither cookies nor tokens are
    used as dictionary keys; never persisted, never logged.
    """

    def __init__(self, site: Site, clock: Callable[[], float] = time.monotonic):
        self._site = site
        self._clock = clock
        self._entries: dict[str, tuple[str, float]] = {}
        # One lock per session, so concurrent callers share a single replay chain.
        # Weak values: a lock disappears once no caller holds or awaits it.
        self._locks: weakref.WeakValueDictionary[str, asyncio.Lock] = weakref.WeakValueDictionary()

    def __len__(self) -> int:
        return len(self._entries)

    def _evict(self, now: float) -> None:
        for key in [k for k, (_, expiry) in self._entries.items() if expiry <= now]:
            del self._entries[key]
        while len(self._entries) >= MAX_CACHED_TOKENS:
            del self._entries[next(iter(self._entries))]

    @staticmethod
    def _key(state: "SessionState", chain: ChainProfile = MAIN_CHAIN) -> str:
        # The chain name is part of the key: one session holds one token per chain.
        return hashlib.sha256(
            json.dumps([chain.name, state.cookies, state.authorize_params], sort_keys=True).encode()
        ).hexdigest()

    def evict(self, raw_state: Any, *, chain: ChainProfile = MAIN_CHAIN) -> None:
        """Forget this session's token for `chain` (e.g. after the bank rejected it)."""
        self._entries.pop(self._key(parse_session_state(raw_state), chain), None)

    async def get(
        self,
        raw_state: Any,
        *,
        transport: httpx.AsyncBaseTransport | None = None,
        authorize_url: str | None = None,
        token_url: str | None = None,
        chain: ChainProfile = MAIN_CHAIN,
        minimum_ttl: float = 0,
    ) -> TokenResult:
        state = parse_session_state(raw_state)
        key = self._key(state, chain)
        lock = self._locks.get(key)
        if lock is None:
            lock = self._locks[key] = asyncio.Lock()

        async with lock:
            now = self._clock()
            cached = self._entries.get(key)
            if cached is not None:
                token, expiry = cached
                # Refresh on demand before a long import can outlive its bearer.
                if now < expiry - max(TOKEN_SAFETY_MARGIN_SECONDS, minimum_ttl):
                    return TokenResult(access_token=token, expires_in=expiry - now)
                del self._entries[key]

            result = await replay_chain(
                self._site,
                state,
                transport=transport,
                authorize_url=authorize_url,
                token_url=token_url,
                chain=chain,
            )
            now = self._clock()
            if result.expires_in > TOKEN_SAFETY_MARGIN_SECONDS:
                self._evict(now)
                # Cache under the new jar only. The cache keeps neither jar in memory.
                if result.renewed_state is not None:
                    key = self._key(parse_session_state(result.renewed_state), chain)
                self._entries[key] = (result.access_token, now + result.expires_in)
            return result
