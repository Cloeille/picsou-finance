"""A reference connector for Picsou's external connector contract (#1264).

It talks to no platform: Example Club does not exist and its data is invented
(`provider.json`). It exists so that the contract is exercised from both sides,
and as the folder to copy when writing a real connector
(docs/features/external-connector-kit.md). The contract is experimental: it may
change from one release of Picsou to the next with no transition period, and this
connector changes with it.

Picsou calls it with the key it shares with this connector alone
(APP_SIDECAR_API_KEY here, APP_EXTERNAL_CONNECTOR_KEY_<ID> on Picsou's side):

- GET /manifest: what the connector is and the form its member signs in with.
- POST /initiate: the values of that form. Any e-mail signs in with the password
  below; `trusted@…` is not asked for a code, `expired@…` gets a session already over.
- POST /complete: the code of the second factor.
- POST /sync: the stored session; answers the snapshot and the session to keep.
- POST /logout: the stored session, when the member removes the connection.

No login, code or session is ever logged, and none is kept: only `sessionState`
lets the connector in again, and Picsou stores it encrypted.
"""

import json
import secrets
import time
from decimal import Decimal
from pathlib import Path

from fastapi import HTTPException, Response
from picsou_sidecar import PendingStore, configure_logging
from picsou_sidecar.external import (
    AUTH_ATTEMPT_EXPIRED,
    INVALID_CREDENTIALS,
    INVALID_DATA,
    INVALID_OTP,
    INVALID_SESSION_STATE,
    PORTFOLIO_INCOMPLETE,
    SESSION_EXPIRED,
    UPSTREAM_FORMAT_CHANGED,
    SyncAnswer,
    create_connector_app,
    decode_session,
    encode_session,
    error,
)
from pydantic import BaseModel, Field

from snapshot import read

# httpx logs the URL of every request, and a provider's URL may carry a token: kept quiet, for
# the calls a real connector makes.
log = configure_logging("example-connector", quiet=("httpx", "httpcore"))
HERE = Path(__file__).parent

# What the invented provider accepts, in place of a real one checking a login.
PASSWORD = "open-sesame"
CODE = "424242"
SECOND_FACTOR = "OTP"  # the id of the step in manifest.json
SESSION_SECONDS = 90 * 24 * 3600
MAX_CODE_TRIES = 3


async def _release(_: dict) -> None:
    """A real connector closes here what a pending sign-in holds: a browser, an HTTP client.
    The store calls it for an attempt that expires; an attempt taken out of it is its caller's
    to release, whatever comes next."""


_pending = PendingStore(dispose=_release, log=log, ttl_seconds=300, max_size=100)
# The manifest is checked against the contract here: a connector outside it does not start.
app = create_connector_app(HERE / "manifest.json", log=log, background=_pending, title="Example connector")


# A field these bodies do not name is ignored, so that a later revision of Picsou may
# add one. What the connector answers is the opposite: strict, and checked before it leaves.
class Initiate(BaseModel):
    fields: dict[str, str] = Field(max_length=6)


class Complete(BaseModel):
    processId: str = Field(min_length=1, max_length=100)
    code: str | None = Field(default=None, max_length=12)


class Session(BaseModel):
    sessionState: str = Field(min_length=1, max_length=256 * 1024)


def _new_session(seconds: int = SESSION_SECONDS) -> str:
    # A real connector stores here what lets it in again (cookies, a refresh token),
    # and never the login itself.
    return encode_session({"v": 1, "until": int(time.time()) + seconds})


def _stored(session_state: str) -> dict:
    state = decode_session(session_state)
    if state.get("v") != 1 or type(state.get("until")) is not int:
        raise error(INVALID_SESSION_STATE)
    return state


@app.post("/initiate")
async def initiate(call: Initiate) -> dict:
    email, password = call.fields.get("email", ""), call.fields.get("password", "")
    if "@" not in email or not secrets.compare_digest(password.encode(), PASSWORD.encode()):
        raise error(INVALID_CREDENTIALS)
    if email.startswith("trusted@"):
        return {"mfaRequired": False, "sessionState": _new_session()}
    if email.startswith("expired@"):
        return {"mfaRequired": False, "sessionState": _new_session(-1)}
    process_id = secrets.token_urlsafe(24)
    attempt = {"created_at": time.time(), "tries": 0}
    try:
        await _pending.put_or_raise(process_id, attempt)
    except HTTPException:  # no room: the attempt is still ours
        await _release(attempt)
        raise
    return {"mfaRequired": True, "processId": process_id, "mfaType": SECOND_FACTOR}


@app.post("/complete")
async def complete(call: Complete) -> dict:
    attempt = await _pending.take(call.processId)
    if attempt is None:
        raise error(AUTH_ATTEMPT_EXPIRED)
    parked = False
    try:
        if secrets.compare_digest((call.code or "").encode(), CODE.encode()):
            return {"sessionState": _new_session()}
        attempt["tries"] += 1
        if attempt["tries"] < MAX_CODE_TRIES:
            # The same processId can try again; after the last try the attempt is gone.
            parked = True  # the store's again, which releases it itself when it cannot keep it
            await _pending.repark(call.processId, attempt)
        raise error(INVALID_OTP)
    finally:
        if not parked:
            await _release(attempt)


@app.post("/sync")
async def sync(call: Session) -> dict:
    if _stored(call.sessionState)["until"] < time.time():
        raise error(SESSION_EXPIRED)
    try:
        # A real connector calls its provider here, with what the session holds.
        snapshot = read(json.loads((HERE / "provider.json").read_text(encoding="utf-8"), parse_float=Decimal))
    except (LookupError, TypeError, ValueError, AttributeError, ArithmeticError) as exc:
        # The values are the member's accounts: only the kind of failure is logged.
        log.warning("The provider's answer is not the one this connector reads error_type=%s", type(exc).__name__)
        raise error(UPSTREAM_FORMAT_CHANGED) from None
    if snapshot.refusal() is not None:
        raise error(PORTFOLIO_INCOMPLETE)
    try:
        return SyncAnswer(session_state=_new_session(), snapshot=snapshot).document()
    except ValueError:  # its message holds no value, but says no more than this
        log.warning("The snapshot is larger than Picsou reads")
        raise error(INVALID_DATA, 502) from None


@app.post("/logout", status_code=204)
async def logout(call: Session) -> Response:
    _stored(call.sessionState)  # a real connector ends the provider's session here
    return Response(status_code=204)
