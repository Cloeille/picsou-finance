"""Read-only Crédit Mutuel Épargne Salariale authentication and positions sidecar.

The saver's space (www.creditmutuel-ere.fr) has no public API. Its pages are
server-rendered and its login is a plain HTML form with no captcha, so this
service speaks plain HTTPS -- no browser.

Auth flow:
  POST /initiate {login, password, sessionState?}
    → no second factor: {processId: null, mfaRequired: false, sessionState}
    → mobile confirmation: {processId, mfaRequired: true, mfaType: "APP_PUSH"}
    → code by SMS:         {processId, mfaRequired: true, mfaType: "SMS"}
  POST /complete {processId, code?}
    → APP_PUSH: holds open while the user approves in the bank's app
    → SMS: submits the code → {sessionState}
  POST /positions {sessionState}
    → [{externalId, name, planKind, employer, balanceEur, positions[], snapshotComplete}]

Every body takes an optional `bank`, "CREDIT_MUTUEL" (the default) or "CIC":
CIC Épargne Salariale (www.cic-ere.fr) is the same platform on another host,
with its own accounts, whose pages are still in the former saver space
(LEGACY_SAVER_SPACE). Each site keeps its own pending second factors, so a
confirmation started at one cannot be completed at the other.

Once the second factor is passed, the site sets a remembered-device cookie
(`auth_client_state`) that spares the second factor for a while (90 days on the
banking sites built on the same platform). `/initiate` accepts the previous
session so that cookie is replayed: a stored-credentials re-login after the
session expired then needs no one at the phone.

The mobile-confirmation choreography (`transactionId`, state polling, then the
page form submitted) is the one the platform uses on its banking sites, as
documented by woob's `creditmutuel` module; it is reused here rather than
guessed. Only the session cookies are returned to Java, which encrypts them
before storage. Credentials are held in memory for one request and are never
logged; neither are cookies, field values or financial responses.
"""

import asyncio
import hashlib
import os
import re
from dataclasses import dataclass, replace
from decimal import Decimal
from typing import Annotated, Literal
from urllib.parse import urljoin

import httpx
from euro_information.client import (
    TRUST_COOKIE,
    CompleteRequest,
    InitiateRequest,
    InitiateResponse,
    SessionResponse,
    Site,
    UpstreamError,
    diagnose,
    fetch_page,
    fetch_response,
    finish_login,
    follow,
    http_errors,
    is_mfa_page,
    path_of,
    pending_store,
    same_origin,
    start_login,
    with_session,
)
from euro_information.forms import find_form
from picsou_sidecar import configure_logging, create_app, otp_field_detail
from pydantic import BaseModel, ConfigDict, Field

from fund_parser import MY_SAVINGS_PATH_MARKER, my_savings_tab, parse_fund_identity, parse_my_savings
from situation_parser import (
    MAX_EMPLOYER_LENGTH,
    SituationFormatError,
    money_close,
    parse_employer,
    parse_situation,
)

log = configure_logging("cmes-auth", quiet=("httpx",))

BASE_URL = os.environ.get("CMES_BASE_URL", "https://www.creditmutuel-ere.fr").rstrip("/")
LOGIN_PATH = "/fr/identification/authentification.html"
SAVER_SPACE = "/fr/epargnants/espace-client/epargne-salariale"
SITUATION_PATH = f"{SAVER_SPACE}/mon-epargne/situation-financiere-detaillee/index.html"
DASHBOARD_PATH = f"{SAVER_SPACE}/tableau-de-bord/index.html"
# The saver space www.creditmutuel-ere.fr moved away from in November 2026. CIC Épargne Salariale's
# is still there, and so are some Crédit Mutuel savers': the site answers their SITUATION_PATH
# with a redirect to this space's dashboard, which lists no plan.
LEGACY_SAVER_SPACE = "/epargne-salariale/fr/epargnants"
LEGACY_SITUATION_PATH = f"{LEGACY_SAVER_SPACE}/mon-epargne/situation-financiere-detaillee/index.html"
LEGACY_DASHBOARD_PATH = f"{LEGACY_SAVER_SPACE}/tableau-de-bord/index.html"

CIC_BASE_URL = os.environ.get("CIC_ERE_BASE_URL", "https://www.cic-ere.fr").rstrip("/")

SITE = Site(
    name="CMES",
    base_url=BASE_URL,
    login_path=LOGIN_PATH,
    logged_in_marker="ei_tpl_ident_logout",
    # Notices the site parks a login on until the saver acts on the real website.
    action_needed_path_markers=(
        "premiers-pas/saisir-vos-coordonnees",
        "premiers-pas/vos-services",
        "conditions-generales-d-utilisation",
    ),
    # The cookies of a dead session would only confuse the login: only the
    # remembered device is reused.
    replayed_cookies=frozenset({TRUST_COOKIE}),
    unreadable_poll_expires=True,
)
# CIC Épargne Salariale: the same login and pages under its own host.
CIC_SITE = replace(SITE, name="CIC Épargne Salariale", base_url=CIC_BASE_URL)


@dataclass(frozen=True)
class SaverPages:
    """Where a site keeps the saver's pages."""

    situation: str
    dashboard: str


Bank = Literal["CREDIT_MUTUEL", "CIC"]
SITES: dict[str, Site] = {"CREDIT_MUTUEL": SITE, "CIC": CIC_SITE}
PAGES: dict[str, SaverPages] = {
    "CREDIT_MUTUEL": SaverPages(SITUATION_PATH, DASHBOARD_PATH),
    "CIC": SaverPages(LEGACY_SITUATION_PATH, LEGACY_DASHBOARD_PATH),
}

_pending = pending_store(log)
_pending_cic = pending_store(log)
_STORES = {"CREDIT_MUTUEL": _pending, "CIC": _pending_cic}


class _Stores:
    """Both sites' pending second factors, swept and closed with the app."""

    async def sweeper(self) -> None:
        await asyncio.gather(*(store.sweeper() for store in _STORES.values()))

    async def close_all(self) -> None:
        for store in _STORES.values():
            await store.close_all()


app = create_app(
    request_log=(log, "CMES"),
    background=_Stores(),
    validation_detail=otp_field_detail("INVALID_OTP"),
)


class BankInitiateRequest(InitiateRequest):
    bank: Bank = "CREDIT_MUTUEL"


class BankCompleteRequest(CompleteRequest):
    bank: Bank = "CREDIT_MUTUEL"


@app.post("/initiate", response_model=InitiateResponse)
async def initiate(req: BankInitiateRequest) -> dict:
    site = SITES[req.bank]
    with http_errors(site, "login"):
        return await start_login(site, _STORES[req.bank], req)


@app.post("/complete", response_model=SessionResponse)
async def complete(req: BankCompleteRequest) -> dict:
    site = SITES[req.bank]
    with http_errors(site, "second factor"):
        return await finish_login(site, _STORES[req.bank], req)


# ─── Contract ───────────────────────────────────────────────────────────────


class PositionsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid")

    sessionState: str = Field(min_length=2, max_length=2_000_000)
    bank: Bank = "CREDIT_MUTUEL"


class PositionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    isin: str | None = Field(default=None, max_length=12)
    fundCode: str | None = Field(default=None, max_length=20)
    label: str = Field(min_length=1, max_length=200)
    quantity: Decimal
    unitValue: Decimal | None = None
    valueEur: Decimal
    pnlEur: Decimal | None = None


class PlanPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str = Field(min_length=1, max_length=100)
    legacyExternalIds: list[Annotated[str, Field(min_length=1, max_length=100)]] = Field(default_factory=list)
    name: str = Field(min_length=1, max_length=200)
    planKind: str | None = Field(default=None, max_length=30)
    employer: str | None = Field(default=None, max_length=MAX_EMPLOYER_LENGTH)
    balanceEur: Decimal
    positions: list[PositionPayload]
    snapshotComplete: Literal[True]


# ─── Positions ──────────────────────────────────────────────────────────────


def _slug(label: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", label.lower()).strip("-")


def plan_external_id(label: str) -> str:
    """`cmes_<slug>-<digest>`, from the plan's full label alone: a plan keeps its
    id whatever other plans the page lists beside it. The slug only helps a
    human reading the table; the digest of the exact label keeps apart two
    labels that slug alike ("ACME+A" and "ACME A")."""
    digest = hashlib.sha256(label.encode()).hexdigest()[:16]
    return f"cmes_{_slug(label)[:40].rstrip('-')}-{digest}"


def legacy_external_ids(plan: dict) -> list[str]:
    """The ids builds before the digest gave this plan, without the saver
    number they carried (`cmes_<number>_<KIND>`, or with the name added when
    another plan listed at the time shared the kind). The site no longer shows
    that number, so the backend compares an account's id with the number taken
    out, and moves it only if it also carries this plan's label: another plan of
    the family may have held `cmes_<number>_<KIND>`.
    """
    name, kind = _slug(plan["name"]), plan["planKind"]
    slugs = [kind, f"{kind}-{name}"] if kind else [name]
    return [f"cmes_{slug}"[:100] for slug in slugs]


async def _situation(bank: str, client: httpx.AsyncClient) -> httpx.Response:
    site = SITES[bank]
    page = await fetch_response(site, client, PAGES[bank].situation, "Situation")
    path = path_of(page.url)
    if path.startswith(LEGACY_SAVER_SPACE) and path != LEGACY_SITUATION_PATH:
        return await fetch_response(site, client, LEGACY_SITUATION_PATH, "Situation")
    return page


async def _employer(bank: str, client: httpx.AsyncClient) -> str | None:
    """The employer only labels the accounts: a dashboard the site does not
    serve gives none. An expired session or an unavailable site fails the read
    like any other page, rather than renaming every account until the next
    sync."""
    try:
        return parse_employer(await fetch_page(SITES[bank], client, PAGES[bank].dashboard, "Dashboard"))
    except UpstreamError as exc:
        if exc.code != "UPSTREAM_FORMAT_CHANGED":
            raise
        return None


async def _collect_plans(bank: str, client: httpx.AsyncClient) -> list[PlanPayload]:
    employer = await _employer(bank, client)
    plans = parse_situation((await _situation(bank, client)).text)
    external_ids = [plan_external_id(plan["name"]) for plan in plans]
    if len(set(external_ids)) != len(external_ids):
        raise UpstreamError("UPSTREAM_FORMAT_CHANGED", "Two plans share an external id")
    payloads = []
    for plan, external_id in zip(plans, external_ids):
        positions = [await fetch_fund(client, fund, bank) for fund in plan["funds"]]
        payloads.append({
            "externalId": external_id,
            "legacyExternalIds": legacy_external_ids(plan),
            "name": plan["name"],
            "planKind": plan["planKind"],
            "employer": employer,
            "balanceEur": plan["balanceEur"],
            "positions": positions,
            "snapshotComplete": True,
        })
    return [PlanPayload.model_validate(payload) for payload in payloads]


def _require_session(response: httpx.Response) -> httpx.Response:
    """A page that lands on the login or strong-authentication page means the
    session ran out mid-read: say so, so the backend logs in again."""
    if response.status_code in (401, 403) or LOGIN_PATH in path_of(response.url) or is_mfa_page(response):
        raise UpstreamError("SESSION_EXPIRED", "Session expired")
    return response


async def fetch_fund(client: httpx.AsyncClient, fund: dict, bank: str = "CREDIT_MUTUEL") -> dict:
    """Read one fund's units, unit value and code from its own pages.

    The fund button posts the situation page's form, which lands on the fund's
    "Synthèse" tab; its "Mon épargne" tab holds the units. Every fund starts
    from a fresh situation page: the form carries the page state, and one
    posted from a page the server has since moved away from is refused.
    """
    site = SITES[bank]
    page = await _situation(bank, client)
    form = find_form(page.text, button=fund["button"])
    if form is None:
        raise UpstreamError("UPSTREAM_FORMAT_CHANGED", "No form holds the fund button")
    # The pressed button is replayed with the value it was served with.
    fields = {**form.fields, fund["button"]: form.buttons[fund["button"]]}
    target = same_origin(site, urljoin(str(page.url), form.action or path_of(page.url)))
    summary = _require_session(
        await follow(site, client, await client.post(target, data=fields, headers={"Origin": site.base_url}))
    )
    isin, fund_code = parse_fund_identity(summary.text)

    savings = summary
    if MY_SAVINGS_PATH_MARKER not in path_of(summary.url):
        tab = my_savings_tab(summary.text)
        if tab is None:
            diagnose(site, "fund summary", summary)
            raise UpstreamError("UPSTREAM_FORMAT_CHANGED", "No 'Mon épargne' tab on the fund page")
        savings = _require_session(
            await follow(site, client, await client.get(same_origin(site, urljoin(str(summary.url), tab))))
        )
    details = parse_my_savings(savings.text)
    if not money_close(details["valueEur"], fund["valueEur"]):
        # The fund page belongs to another fund, or the two pages were read on
        # either side of a valuation: either way the snapshot is not coherent.
        raise UpstreamError("PORTFOLIO_INCOMPLETE", "Fund page and situation page disagree")
    return {
        "isin": isin,
        "fundCode": fund_code,
        "label": fund["label"],
        "quantity": details["quantity"],
        "unitValue": details["unitValue"],
        "valueEur": fund["valueEur"],
        "pnlEur": details["pnlEur"],
    }


# ─── Routes ─────────────────────────────────────────────────────────────────


@app.post("/positions", response_model=list[PlanPayload])
async def positions(req: PositionsRequest) -> list[PlanPayload]:
    site = SITES[req.bank]
    with http_errors(site, "positions", SituationFormatError, validated=True):
        return await with_session(site, req.sessionState, lambda client: _collect_plans(req.bank, client))
