"""Current-account operations through the detail-dav journey (the probe's `step_detail_dav`, #794).

The customer space opens the journey by single sign-on: `context/sso/v1`, the journey page, its public
`app-config.json`, then the journey's own login (standalone logout, `security/user` state, a silent
CA-Connect `authorize` with the journey's client id, `security/login`) and its launch `context`.
Seen live: the hop, `operations/imputees` (the first call returned every operation, `hasNext` false) and
the operation keys. Not seen: a pending operation (`operationBlocs` were null), so pending ones are
counted and skipped, and an answer with `hasNext` true (#794 describes cumulative pages).

Any failure here costs the account its operations, never its balance. Logs carry stages, statuses and
counts only.
"""

import asyncio
import hashlib
import json
import logging
import re
import time
import unicodedata
import uuid
from datetime import date
from decimal import Decimal
from typing import Any
from urllib.parse import parse_qs, parse_qsl, urlencode, urljoin, urlsplit, urlunsplit

import httpx

import bank

log = logging.getLogger("credit-agricole-auth")

DEFAULT_JOURNEY = "DETAIL-COMPTE-DAV"
CONFIG_PATHS = ("assets/configuration/app-config.json", "assets/config/app-config.json")
MAX_PAGES = 10
MAX_OPERATIONS = 5000
MAX_HOPS = 8
MIN_SECONDS_FOR_A_HOP = 10
UNUSED_READ_SECONDS = 10
# Per account, as the BoursoBank sidecar names them.
UNAVAILABLE = "TRANSACTIONS_UNAVAILABLE"
INCOMPLETE = "TRANSACTIONS_INCOMPLETE"
MONTHS = {
    "janvier": 1, "fevrier": 2, "mars": 3, "avril": 4, "mai": 5, "juin": 6, "juillet": 7, "aout": 8,
    "septembre": 9, "octobre": 10, "novembre": 11, "decembre": 12,
}
# "lundi 7 décembre 2026", optionally " à 14h05"; the weekday and "1er" tolerated.
DATE_RE = re.compile(r"(?:[^\W\d_]+\s+)?(\d{1,2})(?:er)?\s+([^\W\d_]+)\s+(\d{4})(?:\s+à\s+\d{1,2}h\d{2})?", re.I)
_ACCENTS = str.maketrans("éèêëàâäûüôöîïç", "eeeeaaauuooiic")


def _now() -> float:
    return time.monotonic()


class Stop(Exception):
    """The hop cannot go on; `stage` is a fixed name, never bank data."""

    def __init__(self, stage: str, status: int | None = None) -> None:
        super().__init__(stage)
        self.stage = stage
        self.status = status


# ─── pure parsers ───────────────────────────────────────────────────────────


def french_date(value: Any) -> date | None:
    if not isinstance(value, str):
        return None
    match = DATE_RE.fullmatch(unicodedata.normalize("NFC", value).strip())
    if not match:
        return None
    day, month, year = match.groups()
    number = MONTHS.get(month.lower().translate(_ACCENTS))
    if number is None:
        return None
    try:
        return date(int(year), number, int(day))
    except ValueError:
        return None


def _text(value: Any) -> str:
    return " ".join(value.split())[:300] if isinstance(value, str) else ""


def _items(value: Any) -> list | None:
    """A list the bank may send as null; None for anything else, so `{}` or `false` never reads as empty."""
    return [] if value is None else value if isinstance(value, list) else None


def _description(op: dict) -> str | None:
    """`libelleEnrichi` or `libelleOperation`, then `libelleComplementaire` (a SEPA counterparty) if new."""
    label = _text(op.get("libelleEnrichi")) or _text(op.get("libelleOperation"))
    extra = _text(op.get("libelleComplementaire"))
    if extra and extra not in label:
        label = f"{label} – {extra}" if label else extra
    return label[:300] or None


# Fields the bank sets once an operation is booked. The operation `id` is NOT among them: live, the same
# operation comes back with a new uuid in every session. `libelleEnrichi` and the imputation date are left
# out too, as enrichment can change after booking.
KEY_FIELDS = ("dateOperationAffichee", "dateValeurAffichee", "montant", "codeTypeOperation", "libelleOperation",
              "libelleComplementaire", "libelleComplementaire2", "referenceClient", "referenceMandat",
              "idCreancier", "idEmetteur")


def _number(value: Any) -> str:
    """An amount in the bank's own spelling (live: 1500.0, 12.5): 1500 and 1500.00 are the same operation."""
    whole, _, cents = format(Decimal(value), "f").partition(".")
    return f"{whole}.{cents.rstrip('0') or '0'}"


def _content_key(op: dict, when: date) -> str:
    parts = [when.isoformat()]
    for field in KEY_FIELDS[1:]:
        value = op.get(field)
        if field == "dateValeurAffichee":
            value = french_date(value)
            value = value.isoformat() if value else ""
        elif field == "montant":
            value = _number(value)  # checked by the caller
        else:
            value = " ".join(str(value).split()) if value is not None else ""
        parts.append(value)
    return hashlib.sha256("\x1f".join(parts).encode()).hexdigest()[:32]


def _page_operations(page: dict) -> tuple[dict[str, dict], dict[str, int]]:
    """One page's booked operations by key, and its unreadable items counted by field name."""
    rows: dict[str, dict] = {}
    skipped: dict[str, int] = {}
    ids: set[str] = set()
    ranks: dict[str, int] = {}

    def skip(problem: str) -> None:
        skipped[problem] = skipped.get(problem, 0) + 1

    for bloc in _items(page.get("operationBlocs")) or []:
        details = _items(bloc.get("operationDetails")) if isinstance(bloc, dict) else None
        if details is None:
            skip("shape")
            continue
        for op in details:
            if not isinstance(op, dict):
                skip("shape")
                continue
            ident = op.get("id")
            when = french_date(op.get("dateOperationAffichee")) or french_date(bloc.get("dateOperationAffichee"))
            amount = op.get("montant")
            problem = ("id" if not isinstance(ident, str) or not ident.strip()
                       else "date" if when is None
                       else "montant" if isinstance(amount, bool) or not isinstance(amount, (int, Decimal))
                       else None)
            if problem:
                skip(problem)
                continue
            if ident in ids:
                continue
            ids.add(ident)
            base = _content_key(op, when)
            rank = ranks.get(base, 0)
            ranks[base] = rank + 1
            key = f"c{base}-{rank}"
            rows[key] = {
                "externalId": key,
                "date": when.isoformat(),
                "description": _description(op),
                "amount": format(Decimal(amount), "f"),
                "kind": _text(op.get("libelleTypeOperation"))[:40] or None,
            }
    return rows, skipped


def operations(pages: list[Any]) -> tuple[list[dict], dict[str, int], int]:
    """Booked operations as sidecar transactions, merged by key across the cumulative pages.

    `externalId` is a digest of the operation's booked content plus its rank among the page's identical
    operations, so the same operation keeps the same key from one session to the next, and from one page to the
    next even if the bank's id changed in between.

    Returns (rows, skipped, cut): `skipped` counts unreadable items by field name (the worst page: pages are
    cumulative), `cut` the operations dropped past MAX_OPERATIONS.
    """
    rows: dict[str, dict] = {}
    skipped: dict[str, int] = {}
    for page in pages:
        found, unread = _page_operations(page)
        rows.update(found)
        for problem, count in unread.items():
            skipped[problem] = max(count, skipped.get(problem, 0))
    merged = list(rows.values())
    return merged[:MAX_OPERATIONS], skipped, max(0, len(merged) - MAX_OPERATIONS)


def journeys(sitemap: Any) -> dict[str, str]:
    """`id_parcours` -> `url_parcours` (directly or under `remote`), wherever they sit in the sitemap."""
    found: dict[str, str] = {}

    def walk(node: Any) -> None:
        if isinstance(node, dict):
            journey = node.get("id_parcours") or node.get("idParcours") or node.get("id")
            remote = node.get("remote")
            url = remote.get("url_parcours") if isinstance(remote, dict) else node.get("url_parcours")
            if isinstance(journey, str) and isinstance(url, str):
                found.setdefault(journey, url)
            for value in node.values():
                walk(value)
        elif isinstance(node, list):
            for value in node:
                walk(value)

    walk(sitemap)
    return found


# ─── the hop ────────────────────────────────────────────────────────────────


class Hop:
    """One journey login for one account, on the customer space's cookie jar."""

    def __init__(self, client: httpx.AsyncClient, until: float) -> None:
        self.client = client
        self.until = until

    async def call(self, stage: str, method: str, url: str, *, headers: dict, body: dict | None = None,
                   accept: str = "application/json", limit: float | None = None) -> httpx.Response:
        remaining = self.until - _now()
        if limit is not None:
            remaining = min(remaining, limit)
        if remaining < 1:
            raise Stop(f"{stage}_budget")
        if not bank.is_bank_url(url):
            raise Stop(f"{stage}_off_site")
        kwargs: dict[str, Any] = {"headers": {"Accept": accept, **headers},
                                  "timeout": min(bank.REQUEST_TIMEOUT_SECONDS, remaining)}
        if body is not None:
            kwargs["json"] = body
        before = bank.jar_snapshot(self.client)
        try:
            # A hard bound: the per-phase httpx timeouts alone could add up past the route's budget.
            async with asyncio.timeout(remaining):
                return await self.client.request(method, url, **kwargs)
        except TimeoutError:
            raise Stop(f"{stage}_budget") from None
        finally:
            # At once: one that cannot be sent back would fail every request after it, the next account's too.
            bank.drop_unsendable(self.client, before, stage)

    def headers(self, host: str) -> dict:
        h = {"correlationId": str(uuid.uuid4()), "Origin": f"https://{host}", "Referer": f"https://{host}/"}
        xsrf = bank.cookie_for(self.client, "XSRF-TOKEN", host)
        if xsrf:
            h["X-XSRF-TOKEN"] = bank.xsrf_header(xsrf)
        return h

    async def json(self, stage: str, method: str, url: str, host: str, body: dict | None = None,
                   limit: float | None = None) -> dict:
        resp = await self.call(stage, method, url, headers=self.headers(host), body=body, limit=limit)
        data = bank.parse_json(resp.content)
        if resp.status_code != 200 or not isinstance(data, dict):
            raise Stop(stage, resp.status_code)
        return data

    async def follow(self, stage: str, url: str, host: str) -> tuple[str, dict, httpx.Response | None]:
        """Redirects by hand; stops at a `host` URL carrying code and state, or at a page."""
        for _ in range(MAX_HOPS):
            parts = urlsplit(url)
            query = parse_qs(parts.query)
            if parts.hostname == host and "code" in query and "state" in query:
                return url, query, None
            resp = await self.call(stage, "GET", url, accept="*/*", headers={"Referer": f"https://{host}/"})
            location = resp.headers.get("location")
            if resp.status_code in (301, 302, 303, 307, 308) and location:
                url = urljoin(url, location)
                continue
            if resp.status_code != 200:
                raise Stop(stage, resp.status_code)
            return url, {}, resp
        raise Stop(f"{stage}_redirects")

    async def run(self, row: dict, journey_url: str) -> tuple[list[dict], bool]:
        """(rows, complete): `complete` is False when the list is known to be partial."""
        journey = row.get("id_parcours") or DEFAULT_JOURNEY
        spec = {k: row[k] for k in ("numero_compte", "id_element_contrat") if row.get(k) is not None}
        if "numero_compte" not in spec:
            raise Stop("numero_compte")
        # Same body as the site: nav_context is the JSON string of {"contexte_specifique": {...}}.
        v1 = await self.json("sso_v1", "POST", f"{bank.EC}/context/sso/v1", bank.HOST_EC, {
            "id_parcours": journey,
            "nav_context": json.dumps({"contexte_specifique": spec}, separators=(",", ":")),
        })
        context_id, nav_id = v1.get("context_id"), v1.get("nav_context_id")
        if not isinstance(context_id, str) or not context_id:
            raise Stop("sso_v1_context")

        # The site's frame URL: url_parcours + context_id, sso=AzCode (+ nav_context_id when given).
        parts = urlsplit(journey_url)
        host = parts.hostname or ""
        extra = {"context_id": context_id, "sso": "AzCode", **({"nav_context_id": nav_id} if nav_id else {})}
        page_url = urlunsplit((parts.scheme, parts.netloc, parts.path,
                               urlencode(parse_qsl(parts.query) + list(extra.items())), ""))
        final, _, page = await self.follow("journey_page", page_url, host)
        if page is None or urlsplit(final).hostname != host:
            raise Stop("journey_page_host")
        base_href = re.search(r'<base href="([^"]*)"', page.text)
        base = urljoin(final, base_href.group(1) if base_href else "./")
        env = await self.config(base, urlsplit(final).path.split("/")[1])

        bff = env["bffRootUrl"].rstrip("/")
        await self.login(env, bff, host)
        query = {"contextId": context_id, **({"navContextId": nav_id} if nav_id else {})}
        await self.json("context", "GET", f"{bff}/context?{urlencode(query)}", host)
        # The order the probe verified live; their content is not used.
        for name in ("compte/detail", "operations/a-venir/information"):
            try:
                resp = await self.call(name, "GET", f"{bff}/{name}", headers=self.headers(host),
                                       limit=UNUSED_READ_SECONDS)
            except (Stop, httpx.HTTPError) as exc:
                log.warning("Crédit Agricole %s skipped: %s", name, type(exc).__name__)
                continue
            if resp.status_code != 200:
                log.warning("Crédit Agricole %s answered %s", name, resp.status_code)

        pages = []
        complete = True
        for _ in range(MAX_PAGES):
            # The site's "more" calls the same URL again; each answer is cumulative.
            try:
                page_data = await self.json("operations", "GET", f"{bff}/operations/imputees", host)
                if _items(page_data.get("operationBlocs")) is None:
                    raise Stop("operations_shape")
            except (Stop, httpx.HTTPError) as exc:
                if not pages:
                    raise
                log.warning("Crédit Agricole operations: page %d not read (%s), the ones before are kept",
                            len(pages) + 1, getattr(exc, "stage", type(exc).__name__))
                complete = False
                break
            pages.append(page_data)
            if page_data.get("hasError") is True:
                log.warning("Crédit Agricole operations: the bank flags an error")
                complete = False
            if page_data.get("hasNext") is not True:
                break
        else:
            log.warning("Crédit Agricole operations: still more after %d pages", MAX_PAGES)
            complete = False
        rows, skipped, cut = operations(pages)
        if skipped:
            log.warning("Crédit Agricole operations skipped: %s", dict(sorted(skipped.items())))
            complete = False
        if cut:
            log.warning("Crédit Agricole operations past the cap dropped: %d", cut)
            complete = False
        announced = pages[-1].get("nombreOperations")
        read = len(rows) + cut + sum(skipped.values())
        if isinstance(announced, int) and not isinstance(announced, bool) and announced > read:
            log.warning("Crédit Agricole operations: %d announced, %d read", announced, read)
            complete = False
        await self.pending(bff, host)
        log.info("Crédit Agricole operations read: %d (pages=%d)", len(rows), len(pages))
        return rows, complete

    async def config(self, base: str, segment: str) -> dict:
        if not re.fullmatch(r"[A-Za-z0-9_.-]{1,60}", segment):
            raise Stop("journey_segment")
        for rel in CONFIG_PATHS:
            resp = await self.call("journey_config", "GET", urljoin(base, rel), headers={})
            # As the journey's replaceCr(): $1 is the first path segment of the page, set in the raw text.
            env = bank.parse_json(resp.content.replace(b"$1", segment.encode())) if resp.status_code == 200 else None
            if isinstance(env, dict):
                break
        else:
            raise Stop("journey_config")
        if not isinstance(env.get("bffRootUrl"), str) or not isinstance(env.get("clientId"), str):
            raise Stop("journey_config_keys")
        if not bank.is_bank_url(env["bffRootUrl"]):
            raise Stop("journey_config_bff")
        return env

    async def login(self, env: dict, bff: str, host: str) -> None:
        """The journey's own login, as its auth library does it."""
        def path(key: str, default: str) -> str:
            return "/" + str(env.get(key) or default).lstrip("/")

        resp = await self.call("standalonelogout", "POST", f"{bff}{path('logoutPath', '/security/standalonelogout')}",
                               headers=self.headers(host), body={})
        if resp.status_code >= 400:
            raise Stop("standalonelogout", resp.status_code)
        user = await self.json("journey_user", "GET", f"{bff}{path('userPath', '/security/user')}", host)
        if user.get("sid"):
            return
        state = user.get("state")
        if not isinstance(state, str) or not state:
            raise Stop("journey_user_state")
        redirect = env.get("redirectUrl")
        if not isinstance(redirect, str) or urlsplit(redirect).hostname != host:
            raise Stop("journey_redirect_url")
        # As the probe: the CA-Connect base, whether the config gives it or its full authorize URL.
        connect = urlsplit(env.get("xConnectUrl") if isinstance(env.get("xConnectUrl"), str) else bank.CAC)
        connect_base = f"{connect.scheme}://{connect.netloc}{connect.path}".replace("/authorize", "").rstrip("/")
        query = {"client_id": env["clientId"], "redirect_uri": redirect, "response_type": "code", "scope": "openid",
                 "marche_derive": env.get("marche", "particulier"), "state": state}
        _, callback, _ = await self.follow("journey_authorize", f"{connect_base}/authorize?{urlencode(query)}", host)
        if not callback or callback["state"][0] != state:
            raise Stop("journey_authorize")
        redirect_key = env.get("redirectUriParameterName", "redirectUrl")
        body = {"code": callback["code"][0], "state": state, redirect_key: redirect}
        login_url = f"{bff}{path('loginPath', '/security/login')}"
        if str(env.get("loginMethod", "POST")).upper() == "GET":
            resp = await self.call("journey_login", "GET", f"{login_url}?{urlencode(body)}", headers=self.headers(host))
        else:
            resp = await self.call("journey_login", "POST", login_url, headers=self.headers(host), body=body)
        if resp.status_code != 200:
            raise Stop("journey_login", resp.status_code)

    async def pending(self, bff: str, host: str) -> None:
        """Pending operations are counted only: their item shape was never seen, and a pending one
        imported now would come back booked under another id."""
        try:
            data = await self.json("pending", "GET", f"{bff}/operations/a-venir/detail", host,
                                   limit=UNUSED_READ_SECONDS)
        except Exception:  # the booked operations already read are kept
            return
        count = data.get("nombreOperations")
        if isinstance(count, int) and not isinstance(count, bool) and count:
            log.info("Crédit Agricole pending operations not imported: %d", count)


async def attach(client: httpx.AsyncClient, rows: list[dict], public: list[dict], until: float,
                 action_required: str | None = None) -> None:
    """Adds `transactions` and `transactionWarning` to each current account, read through detail-dav.

    An account whose operations could not be read keeps its balance, has no `transactions` key (not fetched,
    unlike `[]`) and warns TRANSACTIONS_UNAVAILABLE. A list known to be partial is kept and warns
    TRANSACTIONS_INCOMPLETE.
    """
    targets = [(row, out) for row, out in zip(rows, public) if row["kind"] == "CURRENT_ACCOUNT"]
    if not targets:
        return
    for _, out in targets:
        out["transactionWarning"] = UNAVAILABLE  # until read
    if action_required:
        # A pending interstitial blocks every journey (sso/v1 answers 403): not even tried.
        log.warning("Crédit Agricole operations not read: %s", action_required)
        return
    try:
        resp = await Hop(client, until).call("sitemap", "GET", f"{bank.EC}/navigation/sitemap",
                                             headers=bank.ec_headers(client))
        urls = journeys(bank.parse_json(resp.content)) if resp.status_code == 200 else {}
        if resp.status_code != 200:
            log.warning("Crédit Agricole operations: sitemap answered %s", resp.status_code)
    except Exception as exc:
        log.warning("Crédit Agricole operations: sitemap failed (%s)", getattr(exc, "stage", type(exc).__name__))
        return
    for row, out in targets:
        journey = row.get("id_parcours") or DEFAULT_JOURNEY
        url = urls.get(journey)
        if url is None or not bank.is_bank_url(url):
            log.warning("Crédit Agricole operations: journey %s not in the sitemap", bank._enum(journey))
            continue
        if until - _now() < MIN_SECONDS_FOR_A_HOP:
            log.warning("Crédit Agricole operations: no time left for another account")
            continue
        try:
            out["transactions"], whole = await Hop(client, until).run(row, url)
            out["transactionWarning"] = None if whole else INCOMPLETE
        except Stop as exc:
            log.warning("Crédit Agricole operations not read (stage=%s, status=%s)", exc.stage,
                        exc.status if exc.status is not None else "-")
        except Exception as exc:  # the balances must survive any failure here
            log.warning("Crédit Agricole operations not read (%s)", type(exc).__name__)
