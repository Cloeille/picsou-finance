"""Société Générale (SG) retail sidecar: read-only sign-in and account snapshot.

  POST /initiate  {identifier, code}  -> {processId, mfaRequired}
  POST /complete  {processId}         -> {sessionState}   (waits for the approval in the SG app)
  POST /accounts  {sessionState}      -> {accounts, unsupported, sessionState}

The secret code is typed on the bank's own keypad in a real browser and submitted exactly once;
it is never stored, logged or returned. Only cookies leave this process, in `sessionState`,
which the backend encrypts. See docs/features/societe-generale.md.
"""

from fastapi import Request
from picsou_sidecar import configure_logging, create_app
from pydantic import BaseModel, ConfigDict, Field

from bank import Bank

log = configure_logging("sg-auth", quiet=("httpx", "httpcore"))

# Test seam: tests bind a fake. Production drives Chromium.
bank_client = Bank()


def _validation_detail(request: Request, exc) -> str:
    # Never echo the validation errors: they quote the offending input.
    return "INVALID_SESSION_STATE" if request.url.path == "/accounts" else "INVALID_REQUEST"


class _Pending:
    async def sweeper(self):
        await bank_client.pending.sweeper()

    async def close_all(self):
        await bank_client.pending.close_all()


app = create_app(title="picsou-sg-auth", request_log=(log, "SG"), background=_Pending(),
                 validation_detail=_validation_detail)


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    identifier: str = Field(pattern=r"^[0-9]{8}$")
    code: str = Field(pattern=r"^[0-9]{6}$")


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    processId: str = Field(min_length=1, max_length=200)


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    sessionState: str = Field(min_length=2, max_length=200_000)


@app.post("/initiate")
async def initiate(req: InitiateRequest) -> dict:
    return await bank_client.initiate(req.identifier, req.code)


@app.post("/complete")
async def complete(req: CompleteRequest) -> dict:
    return {"sessionState": await bank_client.complete(req.processId)}


@app.post("/accounts")
async def accounts(req: AccountsRequest) -> dict:
    return await bank_client.accounts(req.sessionState)
