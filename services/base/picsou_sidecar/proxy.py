"""Outbound proxy for the sidecar's browser, read from the usual variables.

Chromium follows HTTPS_PROXY on its own, but Playwright's API requests
(`context.request`, `page.request`) run in the driver and do not: behind an
egress proxy the page loads and the API call then fails on DNS. Handing the
same proxy to `chromium.launch(proxy=...)` covers both.
"""

import os
from urllib.parse import unquote, urlsplit


def proxy_from_env() -> dict[str, str] | None:
    """Playwright's `proxy` option from HTTPS_PROXY (or HTTP_PROXY), any case,
    with NO_PROXY as the bypass list. None when no proxy is set."""
    raw = next(
        (os.environ[name] for name in ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy")
         if os.environ.get(name, "").strip()),
        None,
    )
    if raw is None:
        return None
    raw = raw.strip()
    parts = urlsplit(raw if "://" in raw else f"http://{raw}")
    try:
        port = parts.port  # raises on a non-numeric or out-of-range port
    except ValueError:
        return None
    if not parts.hostname:
        return None
    host = f"[{parts.hostname}]" if ":" in parts.hostname else parts.hostname
    server = f"{parts.scheme}://{host}" + (f":{port}" if port else "")
    proxy = {"server": server}
    # Playwright wants the credentials apart; a URL with them is refused.
    if parts.username:
        proxy["username"] = unquote(parts.username)
        proxy["password"] = unquote(parts.password or "")
    bypass = next(
        (value for name in ("NO_PROXY", "no_proxy") if (value := os.environ.get(name, "").strip())),
        "",
    )
    if any(entry.strip() == "*" for entry in bypass.split(",")):
        # "Bypass everything". Playwright reads each entry as a domain suffix,
        # so "*" (alone or in a list) would match nothing: launch without a proxy instead.
        return None
    if bypass:
        proxy["bypass"] = bypass
    return proxy
