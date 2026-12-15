"""Keep a verified cookie rotation separate from a later collection error."""

from typing import Literal, get_args

from fastapi import HTTPException
from pydantic import BaseModel, ConfigDict

CollectionError = Literal[
    "UPSTREAM_UNAVAILABLE", "UPSTREAM_FORMAT_CHANGED", "PORTFOLIO_INCOMPLETE",
    "RATE_LIMITED", "INVALID_DATA", "INTERNAL_ERROR",
]


class RenewalOnly(BaseModel):
    """No accounts or plans. An empty list could close the member's accounts."""

    model_config = ConfigDict(extra="forbid")
    sessionState: str
    collectionError: CollectionError


def renewal_or_raise(state: str | None, error: HTTPException) -> RenewalOnly:
    if state is None or error.detail not in get_args(CollectionError) or error.status_code in (401, 403):
        raise error
    return RenewalOnly(sessionState=state, collectionError=error.detail)


async def renewed_cookies(context, previous: list[dict], *, in_scope) -> list[dict] | None:
    """Capture only existing first-party cookies, just after an authenticated read.

    The browser may have set third-party cookies or reordered the jar. Retain
    the original order, paths and flags. A missing cookie could indicate logout.
    """
    def key(cookie):
        return cookie["name"], cookie["domain"], cookie.get("path", "/")

    try:
        current = {key(cookie): cookie for cookie in await context.cookies()}
        result = []
        for cookie in previous:
            updated = cookie.copy()
            if in_scope(cookie):
                fresh = current[key(cookie)]
                if not fresh["value"].strip() or fresh.get("expires") == 0:
                    return None
                updated["value"] = fresh["value"]
                if "expires" in fresh:
                    updated["expires"] = fresh["expires"]
            result.append(updated)
        return result if result != previous else None
    except Exception:
        # A browser that cannot export cookies may still finish the portfolio.
        # Keep the original error and never log the contents of the cookie jar.
        return None
