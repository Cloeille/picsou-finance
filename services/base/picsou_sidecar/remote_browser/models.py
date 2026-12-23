"""Request and response bodies of the `/remote/*` routes, and the viewport rules."""

import re
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

PROFILE_KEY_PATTERN = r"^[a-z0-9-]{1,64}$"
PROFILE_KEY_RE = re.compile(PROFILE_KEY_PATTERN)
DEFAULT_VIEWPORT = (412, 860)
WIDTH_RANGE = (320, 1920)
HEIGHT_RANGE = (480, 1200)


def clamp_viewport(width: int | None, height: int | None) -> tuple[int, int]:
    width = DEFAULT_VIEWPORT[0] if width is None else width
    height = DEFAULT_VIEWPORT[1] if height is None else height
    return (
        min(max(width, WIDTH_RANGE[0]), WIDTH_RANGE[1]),
        min(max(height, HEIGHT_RANGE[0]), HEIGHT_RANGE[1]),
    )


class Viewport(BaseModel):
    model_config = ConfigDict(extra="forbid")

    width: int | None = None
    height: int | None = None


class StartRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)
    viewport: Viewport | None = None


class ForgetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    profileKey: str = Field(pattern=PROFILE_KEY_PATTERN)


class ReconcileRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    # Every profile the backend still has a session for. An empty list is valid: no member keeps one.
    keep: list[Annotated[str, Field(pattern=PROFILE_KEY_PATTERN)]] = Field(max_length=10_000)


class ReconcileResponse(BaseModel):
    deleted: int


class StartResponse(BaseModel):
    processId: str
    status: str


class StatusResponse(BaseModel):
    # A bank's `Done(result)` fields (AMEX: `sessionState`) ride along as extra keys.
    model_config = ConfigDict(extra="allow")

    status: str
    errorCode: str | None = None


class CancelResponse(BaseModel):
    cancelled: bool
