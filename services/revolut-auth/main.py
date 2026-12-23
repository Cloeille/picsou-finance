"""Read-only Revolut sidecar: remote-browser login, then a one-shot harvest.

Login (`/remote/*`, remote.py): the member drives a real Firefox, with no
automation protocol attached, through a VNC view the backend relays. Revolut serves
an hCaptcha to an automated browser (Camoufox, Playwright, #241); a plain Firefox a
person types into passes. Once the profile's session store shows the signed-in app
and `token/info` accepts its cookies, the sidecar reads the accounts over httpx
(harvest.py, session.py) while Firefox is still open, stops it, and keeps the
snapshot in memory. `POST /sync` hands it over once, then answers 401
SESSION_EXPIRED. Credentials, cookies and raw financial responses are never logged.
"""

import os
import re

from fastapi import HTTPException
from fastapi.responses import JSONResponse
from picsou_sidecar import configure_logging, create_app
from picsou_sidecar.remote_browser import hardening
from pydantic import BaseModel

import remote

log = configure_logging("revolut-auth")

hardening.make_undumpable()
app = create_app(
    request_log=(log, "REVOLUT"),
    background=remote.attempts,
    validation_detail="INVALID_DATA",
)
app.include_router(remote.router)


def session_expired() -> JSONResponse:
    """Flat 401 the backend parses (not FastAPI's HTTPException, which wraps `detail`)."""
    return JSONResponse(status_code=401, content={"error": "SESSION_EXPIRED"})


def _profile_key(member_id: str) -> str:
    return f"member-{member_id}"


class SyncRequest(BaseModel):
    # Fields of the former login form (phone, passcode, allowLogin) are accepted and ignored.
    memberId: str


@app.post("/sync")
async def sync(req: SyncRequest):
    """The snapshot the member's remote login harvested, once. Nothing cached: the session is over."""
    snapshot = remote.attempts.take_snapshot(_profile_key(req.memberId))
    if snapshot is None:
        return session_expired()
    log.info("Revolut snapshot delivered accounts=%d", len(snapshot.get("accounts", [])))
    return snapshot


@app.get("/progress/{member_id}")
async def progress(member_id: str):
    return remote.attempts.progress(_profile_key(member_id))


@app.delete("/session/{member_id}")
async def forget_profile(member_id: str):
    """Explicit Forget: ends the member's attempt, drops the snapshot and deletes the profile."""
    # Never normalise an untrusted path component into another member's key.
    if not re.fullmatch(r"[1-9][0-9]*", member_id):
        raise HTTPException(400, "INVALID_DATA")
    key = _profile_key(member_id)
    existed = os.path.isdir(remote.attempts.profile_dir(key))
    try:
        await remote.attempts.forget(key)
    except OSError:
        raise HTTPException(503, "UPSTREAM_UNAVAILABLE") from None
    return {"cleared": existed}
