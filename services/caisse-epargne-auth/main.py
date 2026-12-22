"""Caisse d'Epargne sidecar: session-replay transport.

Scope: log in through a real browser (`POST /initiate` + `POST /complete`, see
bpce/login.py in services/base), prove that a captured SSO session can still mint a Bearer token
(`POST /token-check`) and read the accounts with it (`POST /accounts`). Logout
is NOT implemented.

Safety rules, same as the BoursoBank sidecar:
  * every request but /health needs the shared key (`APP_SIDECAR_API_KEY`);
    the service refuses to start without one;
  * cookies, SAML payloads, authorization codes, tokens and authorize
    parameters are never logged. Only /complete and /accounts may return
    sessionState to the backend for encryption. Bearers stay in memory.

Error codes (JSON `{"detail": CODE}`):
  400 INVALID_SESSION_STATE   unusable request body or session state
  401 SESSION_EXPIRED         the bank no longer accepts the SSO session
  502 UPSTREAM_ERROR          any other bank-side or transport failure
  500 INTERNAL_ERROR          unexpected bug (no detail leaked)
Login (`/initiate`, `/complete`): 400 INVALID_REQUEST, 401 INVALID_CREDENTIALS,
  408 APP_VALIDATION_TIMEOUT, 409 KEYPAD_CHANGED, 410 AUTH_ATTEMPT_EXPIRED,
  429 TOO_MANY_PENDING, 501 MFA_TYPE_UNSUPPORTED (a code by SMS or card reader instead
  of Sécur'Pass), 502 UPSTREAM_UNAVAILABLE / UPSTREAM_FORMAT_CHANGED.
`POST /accounts` uses the bourso-style codes instead of UPSTREAM_ERROR:
  502 UPSTREAM_UNAVAILABLE    bank-side or transport failure (synthesis or current account)
  502 UPSTREAM_FORMAT_CHANGED a payload (synthesis or current account) that does not match
                              the observed format
  Any other account that cannot be read is absent from `accounts` and listed in
  `unavailable` (`{externalId, kind, code}`). The deadline below still drops the whole
  import (502 UPSTREAM_UNAVAILABLE). After a verified cookie change, a collection
  failure returns HTTP 200 with only sessionState and collectionError.
"""

import httpx
from bpce import login, replay
from bpce.accounts import AccountRead
from bpce.site import ChainProfile, HomeLoanApp, PerApp, Site
from fastapi import HTTPException, Request
from picsou_sidecar import configure_logging, create_app
from pydantic import BaseModel, ConfigDict, Field, StrictInt

# httpx logs every request URL at INFO and the authorize URL carries the
# authorize parameters in its query string.
log = configure_logging("caisse-epargne-auth", quiet=("httpx", "httpcore"))

# Hosts and apps observed on the real bank. The login and data paths are the shared
# BPCE ones (services/base/bpce); only these differ from Banque Populaire.
SITE = Site(
    # Seen in one live run (2026-11-06): PEL 3/04, LEP 3/27 and the assurance vie.
    provisional_kinds=frozenset({"PEL", "LEP", "ASSURANCE_VIE"}),
    domain="caisse-epargne.fr",
    login_url="https://www.icgauth.caisse-epargne.fr/se-connecter/sso?service=dei",
    client_host="www.caisse-epargne.fr",
    authorize_url="https://www.as-ext-bad-ce.caisse-epargne.fr/api/oauth/v2/authorize",
    token_url="https://www.as-ext-bad-ce.caisse-epargne.fr/api/oauth/v2/token",
    data_base_url="https://www.rs-ext-bad-ce.caisse-epargne.fr",
    # The home-loan app is served by the BPCE group hosts (observed live
    # 2026-10-25): these two exactly, never a wildcard on bpce.fr.
    extra_hosts=frozenset({"www.as-ext-bad-me.bpce.fr", "www.rs-ext-bad-me.bpce.fr"}),
    # The personal-loan pages of the web front mint their own token (observed live
    # 2026-10-13): another public client, scope and redirect, and no `claims`; every
    # other authorize parameter is the one the main chain sends.
    personal_loan=ChainProfile(
        name="personal-loan",
        overrides=(
            ("client_id", "30c229b8-047f-49a0-aad4-198008c1cdd7"),
            ("scope", "managePersonalLoanPrd readPersonalLoanPrd readUser"),
            ("redirect_uri", "https://www.caisse-epargne.fr/espace-gestion/pret-personnel/postMessage/index.html"),
        ),
        drop=("claims",),
    ),
    # The home-loan app (gestion-client/credit-immobilier) mints its own token on the
    # BPCE authorization server (observed live 2026-10-25): public client and
    # redirect of that app, an empty `scope` (the bank grants `readLoan ...`), no
    # `claims`. Every other authorize parameter is the one the main chain sends.
    home_loan=HomeLoanApp(
        chain=ChainProfile(
            name="home-loan",
            overrides=(
                ("client_id", "873a10ce-67a7-4917-ab31-e5a482617303"),
                ("scope", ""),
                ("redirect_uri", "https://www.caisse-epargne.fr/gestion-client/credit-immobilier/postMessage/index.html"),
            ),
            drop=("claims",),
        ),
        authorize_url="https://www.as-ext-bad-me.bpce.fr/api/oauth/v2/authorize",
        token_url="https://www.as-ext-bad-me.bpce.fr/api/oauth/v2/token",
        base_url="https://www.rs-ext-bad-me.bpce.fr",
    ),
    # The PER insurer app (espace-assurances-de-personnes) mints its own token too
    # (observed live 2026-10-15): public client and redirect from its `conf/conf.json`,
    # an empty `scope` (the bank grants `assuranceVieAuth_get_<id> readUser`), no
    # `claims`. Every other authorize parameter is the one the main chain sends.
    per=PerApp(
        chain=ChainProfile(
            name="per",
            overrides=(
                ("client_id", "4f601b77-a48e-4473-8ddd-eae246505206"),
                ("scope", ""),
                ("redirect_uri", "https://www.espace-assurances-de-personnes.caisse-epargne.fr/postMessage/index.html"),
            ),
            drop=("claims",),
        ),
        gateway_host="www.rs-ext-bad-ce.caisse-epargne.fr",
        insurer_host="www.espace-assurances-de-personnes.caisse-epargne.fr",
    ),
)
LOAN_CHAIN = SITE.personal_loan
HOME_LOAN_CHAIN = SITE.home_loan.chain
PER_CHAIN = SITE.per.chain

# Test seam: tests inject an httpx.MockTransport here. None means real network.
_TRANSPORT: httpx.AsyncBaseTransport | None = None
_token_cache = replay.TokenCache(SITE)

# Overall budget of POST /accounts (token replay + every data call). Kept below the
# backend's 120 s read timeout so the sidecar answers before the caller gives up.
ACCOUNTS_DEADLINE_SECONDS: float = 100


LOGIN_PATHS = {"/initiate", "/keypad", "/complete"}


def _validation_detail(request: Request, _) -> str:
    # Never echo the validation errors: they quote the offending input.
    return "INVALID_REQUEST" if request.url.path in LOGIN_PATHS else "INVALID_SESSION_STATE"


app = create_app(
    request_log=(log, "Caisse d'Epargne"),
    background=login,
    validation_detail=_validation_detail,
)


# --- Contract ---------------------------------------------------------------


class TokenCheckRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=200_000)


class AccountsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=200_000)


class TokenCheckResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    ok: bool
    expiresIn: int


class InitiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    customerId: str = Field(min_length=1, max_length=200)


class KeypadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", repr=False)

    processId: str = Field(min_length=1, max_length=200)
    # The positions the user clicked in the pop-up. The password itself never
    # leaves his browser: it is only ever the page's own script that knows it.
    # StrictInt: a stringified index is a bug on the caller side, not a position.
    positions: list[StrictInt] = Field(min_length=1, max_length=200)


class CompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    processId: str = Field(min_length=1, max_length=200)


# --- Routes -------------------------------------------------------------------


@app.post("/initiate")
async def initiate(req: InitiateRequest) -> dict:
    # One attempt: no retry here or anywhere. Only the identifier goes in; the pad
    # images come back for the user to click himself.
    try:
        return await login.initiate(SITE, req.customerId)
    except login.LoginError as exc:
        raise HTTPException(status_code=exc.status, detail=exc.code) from None
    except Exception:
        log.error("initiate failed unexpectedly")  # no exception text: it may quote input
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from None


@app.post("/keypad")
async def keypad(req: KeypadRequest) -> dict:
    # The clicked positions are never logged; a wrong set costs nothing at the bank
    # (the pad typing is refused before any click).
    try:
        return await login.keypad(req.processId, req.positions)
    except login.LoginError as exc:
        raise HTTPException(status_code=exc.status, detail=exc.code) from None
    except Exception:
        log.error("keypad failed unexpectedly")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from None


@app.post("/complete")
async def complete(req: CompleteRequest) -> dict:
    try:
        return {"sessionState": await login.complete(req.processId)}
    except login.LoginError as exc:
        raise HTTPException(status_code=exc.status, detail=exc.code) from None
    except Exception:
        log.error("complete failed unexpectedly")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from None


@app.post("/token-check", response_model=TokenCheckResponse)
async def token_check(req: TokenCheckRequest) -> dict:
    try:
        result = await _token_cache.get(req.sessionState, transport=_TRANSPORT)
    except replay.InvalidSessionState as exc:
        raise HTTPException(status_code=400, detail=exc.code) from None
    except replay.SessionExpired as exc:
        raise HTTPException(status_code=401, detail=exc.code) from None
    except replay.ReplayError as exc:
        raise HTTPException(status_code=502, detail="UPSTREAM_ERROR") from None
    except Exception:
        # Type only: the message may embed session data.
        log.error("token-check failed unexpectedly")
        raise HTTPException(status_code=500, detail="INTERNAL_ERROR") from None
    # The token itself stays in memory; callers only learn that one can be minted.
    return {"ok": True, "expiresIn": int(result.expires_in)}


def _account_read(state: str) -> AccountRead:
    return AccountRead(SITE, _token_cache, _TRANSPORT, state, ACCOUNTS_DEADLINE_SECONDS)


@app.post("/accounts")
async def accounts(req: AccountsRequest) -> dict:
    return await _account_read(req.sessionState).run()
