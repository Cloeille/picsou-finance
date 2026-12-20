"""Crédit Agricole sidecar: browserless CA-Connect login, the synthesis balances and current-account operations (#794).

  GET  /banks                                -> [{identifier, structureId, name}] (public regional banks)
  POST /initiate {customerId, structureId}   -> {processId, keypad: {keys[10], columns}, expiresInSeconds}
  POST /keypad   {processId, positions[6]}   -> {processId, status: AUTHENTICATED | APPROVAL_PENDING | CODE_REQUIRED}
  POST /complete {processId, code?}          -> {sessionState} | {processId, status} (another factor asked)
  POST /accounts {sessionState}              -> {accounts, unsupported, actionRequired, transactionsIncomplete,
                                                 listingComplete, completeFamilies, sessionState}

Every route but /health needs the shared key. The identifier, positions and SMS code are held in
memory for one login and never logged or returned; the cookie jar leaves only as `sessionState`,
which the backend encrypts. One login attempt per /initiate; nothing is retried.
"""

from typing import Annotated, Any

import httpx
from fastapi import HTTPException, Request
from picsou_sidecar import configure_logging, create_app, otp_field_detail, upstream_unavailable
from pydantic import BaseModel, ConfigDict, Field, StrictInt

import bank

log = configure_logging("credit-agricole-auth", quiet=("httpx", "httpcore"))

_otp_detail = otp_field_detail("INVALID_OTP")


def _validation_detail(request: Request, exc) -> str:
    # Never the validation errors themselves: they quote the input.
    if request.url.path == "/accounts":
        return "INVALID_SESSION_STATE"
    if any("positions" in error.get("loc", ()) for error in exc.errors()):
        return "INVALID_POSITIONS"
    return _otp_detail(request, exc)


app = create_app(
    title="picsou-credit-agricole-auth",
    request_log=(log, "Crédit Agricole"),
    background=bank.pending,
    validation_detail=_validation_detail,
)


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    # CA identifiers are 11 digits; the bank's own form allows up to 16 (app-config `identifiantMaxLength`).
    customerId: str = Field(pattern=r"^[0-9]{6,16}$")
    structureId: str = Field(pattern=r"^[0-9]{3,6}$")


class KeypadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    processId: str = Field(min_length=1, max_length=200)
    positions: list[Annotated[StrictInt, Field(ge=0, le=9)]] = Field(min_length=6, max_length=6)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    processId: str = Field(min_length=1, max_length=200)
    code: str | None = Field(default=None, pattern=r"^[0-9]{4,8}$")


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    sessionState: str = Field(min_length=2, max_length=200_000)


async def _guarded(step: str, call) -> Any:
    try:
        return await call()
    except HTTPException:
        raise
    except httpx.HTTPError as exc:
        # The type only: httpx messages quote URLs, whose query carries login parameters.
        log.warning("Crédit Agricole %s: network error %s", step, type(exc).__name__)
        raise upstream_unavailable(exc) from None
    except Exception as exc:
        log.error("Crédit Agricole %s failed unexpectedly error_type=%s", step, type(exc).__name__)
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from None


@app.get("/banks")
async def banks() -> list[dict]:
    return await _guarded("banks", bank.regional_banks)


@app.post("/initiate")
async def initiate(req: InitiateRequest) -> dict[str, Any]:
    return await _guarded("initiate", lambda: bank.initiate(req.customerId, req.structureId))


@app.post("/keypad")
async def keypad(req: KeypadRequest) -> dict[str, Any]:
    status = await _guarded("keypad", lambda: bank.keypad(req.processId, req.positions))
    return {"processId": req.processId, "status": status}


@app.post("/complete")
async def complete(req: CompleteRequest) -> dict[str, Any]:
    return await _guarded("complete", lambda: bank.complete(req.processId, req.code))


@app.post("/accounts")
async def accounts(req: AccountsRequest) -> dict[str, Any]:
    return await _guarded("accounts", lambda: bank.read_accounts(req.sessionState))
