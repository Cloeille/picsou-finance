"""
Revolut account harvest: the in-page API calls and the parsing of what they return.

Pure data path, separate from the login and browser lifecycle in main.py: it takes a logged-in
Playwright page and the device id, and returns `{"accounts": [...]}`.
"""

import logging
import math
import re
from collections import Counter
from datetime import datetime, timezone
from typing import Any, Callable, Dict, List, Optional, Tuple

from fastapi import HTTPException

# Same logger object as main.py's `configure_logging("revolut-auth")`, which owns the handler setup.
log = logging.getLogger("revolut-auth")

# Sized for the smallest page seen live (three rows, one of them read again): about 1,000 rows for
# one pocket in the window.
MAX_TRANSACTION_PAGES = 500
TRANSACTION_WINDOW_DAYS = 90

NOISE_POCKET_TYPES = {"MERCHANT", "REVX_FIAT"}
FIAT_FALLBACK = {"EUR", "USD", "GBP", "CHF", "JPY", "CAD", "AUD", "SEK", "NOK", "DKK",
                 "PLN", "CZK", "HUF", "RON", "BGN", "TRY", "ZAR", "SGD", "HKD", "NZD",
                 "MXN", "ILS", "AED", "THB"}


def _pick(d: Optional[Dict[str, Any]], *keys: str, default: Any = None) -> Any:
    if not isinstance(d, dict):
        return default
    for k in keys:
        if k in d and d[k] is not None:
            return d[k]
    return default


def _minor_to_major(value: Any) -> float:
    """Revolut balances are integer MINOR units (cents): 12345 == 123.45."""
    try:
        return float(value) / 100.0
    except (TypeError, ValueError):
        return 0.0


# ponytail: crypto scale taken from a community client (tducret/revolut-python), not from a
# captured payload; per-currency precision from /api/retail/currencies if Revolut ever differs.
# Every fiat leg is read as cents, which is wrong for 0-decimal (JPY) and 3-decimal (KWD, BHD)
# currencies. Harmless while the importer keeps only EUR legs; fix it before booking any other.
_CRYPTO_MINOR_UNITS = 100_000_000
_CURRENCY_RE = re.compile(r"^[A-Z0-9]{1,10}$")
_FIAT_CODE_RE = re.compile(r"^[A-Z]{3}$")


def _transaction_currency(raw: Any) -> Optional[str]:
    """A leg's own currency. Absent means the pocket's; anything else malformed fails closed."""
    if raw is None:
        return None
    if not isinstance(raw, str) or not _CURRENCY_RE.match(raw.strip().upper()):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    return raw.strip().upper()


def _transaction_major(amount: float, currency: Optional[str], fiat: set) -> float:
    """Fiat legs are cents; a crypto leg (e.g. the source of "Exchanged to EUR") is 1e-8 units."""
    if currency is None or currency in fiat:
        return amount / 100.0
    return amount / _CRYPTO_MINOR_UNITS


# ─── In-page authenticated fetch (below the app's JS, per docs §3.4) ────────────

_JS_FETCH = """
async ({ path, method, deviceId, params }) => {
    try {
        const url = new URL(path, window.location.origin);
        if (params) for (const [k, v] of Object.entries(params)) {
            if (v !== undefined && v !== null) url.searchParams.set(k, v);
        }
        const r = await fetch(url.toString(), {
            method, credentials: 'include',
            headers: { 'x-device-id': deviceId || '', 'x-browser-application': 'WEB_CLIENT',
                       'x-client-version': '100.0' },
        });
        let data = null; try { data = await r.json(); } catch (e) { data = null; }
        return { status: r.status, data };
    } catch (e) { return { status: 0, data: null, error: String(e) }; }
}
"""


async def api_call(page, path, device_id, method="GET", params=None) -> Dict[str, Any]:
    for attempt in range(3):
        try:
            return await page.evaluate(_JS_FETCH, {"path": path, "method": method,
                                                    "deviceId": device_id, "params": params or {}})
        except Exception as e:  # noqa: BLE001
            msg = str(e).lower()
            # A failed page evaluation can hide a successful token refresh.
            if method == "GET" and attempt < 2 and ("context was destroyed" in msg or "execution context" in msg
                                or "navigation" in msg):
                await page.wait_for_timeout(1500)
                continue
            log.warning("api_call failed for %s %s error_type=%s", method, path, type(e).__name__)
            return {"status": 0, "data": None}
    return {"status": 0, "data": None}


async def refresh_access_token(page, device_id) -> int:
    return (await api_call(page, "/api/retail/token", device_id, method="PUT")).get("status", 0)


# ─── Harvest ────────────────────────────────────────────────────────────────

async def _fetch_wallets(page, device_id) -> List[Tuple[Optional[str], List[Dict[str, Any]]]]:
    """/api/retail/wallets is a dict keyed by account type -- {"PERSONAL": [wallet,...],
    "PERSONAL_JOINT": [...], ...} -- each wallet has a `pockets` list. Prefer it (covers
    joint accounts); fall back to the singular /user/current/wallet."""
    out: List[Tuple[Optional[str], List[Dict[str, Any]]]] = []
    resp = await api_call(page, "/api/retail/wallets", device_id)
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        for group in resp["data"].values():
            if isinstance(group, list):
                for w in group:
                    out.append((_pick(w, "id", "walletId"),
                                (w.get("pockets") or []) + (w.get("sharedPockets") or [])))
    if not out:
        resp = await api_call(page, "/api/retail/user/current/wallet", device_id)
        if resp.get("status") == 200 and isinstance(resp.get("data"), dict) and resp["data"].get("pockets"):
            out.append((_pick(resp["data"], "id", "walletId"), resp["data"].get("pockets") or []))
    if not out:
        log.warning("no wallet found")
    return out


async def _fetch_money_boxes(page, device_id) -> List[Dict[str, Any]]:
    seen, boxes = set(), []
    for params in ({"accountType": "PERSONAL"}, {"accountType": "PERSONAL_JOINT"}, None):
        resp = await api_call(page, "/api/retail/user/current/money-boxes", device_id, params=params)
        if resp.get("status") != 200 or not resp.get("data"):
            continue
        data = resp["data"]
        for mb in (data if isinstance(data, list) else data.get("moneyBoxes", [])) or []:
            mb_id = _pick(mb, "id")
            if mb_id and mb_id not in seen:
                seen.add(mb_id)
                boxes.append(mb)
    return boxes


async def _fetch_fiat_currencies(page, device_id) -> set:
    resp = await api_call(page, "/api/retail/currencies", device_id, params={"type": "fiat"})
    codes: set = set()
    if resp.get("status") == 200 and resp.get("data"):
        data = resp["data"]
        items = data if isinstance(data, list) else (list(data.values()) if isinstance(data, dict) else [])
        for it in items:
            c = it if isinstance(it, str) else _pick(it, "code", "currency", "isoCode", "id") \
                if isinstance(it, dict) else None
            if isinstance(c, str) and _FIAT_CODE_RE.match(c.strip().upper()):
                codes.add(c.strip().upper())
    # A set without EUR is not a fiat list we can trust: it would read EUR legs as crypto.
    return codes if "EUR" in codes else set(FIAT_FALLBACK)


async def _fetch_iban(page, device_id, wallet_id, currency) -> Optional[str]:
    resp = await api_call(page, "/api/retail/bank-accounts/account-details", device_id, params={
        "currency": currency, "pocketType": "CURRENT", "locale": "fr-FR", "walletId": wallet_id})
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        return _pick(resp["data"], "iban", "IBAN")
    return None


def _timestamp_ms(value: Any) -> Optional[float]:
    """A millisecond timestamp, or None when the value is not a positive finite number."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except (OverflowError, ValueError):
        return None
    return number if math.isfinite(number) and number > 0 else None


async def _transactions_page(page, device_id, pocket_id, to: int) -> List[Any]:
    """One page of `transactions/last`: the rows created strictly before `to`, newest created first."""
    resp = await api_call(page, "/api/retail/user/current/transactions/last", device_id,
                          params={"internalPocketId": pocket_id, "to": to})
    if not isinstance(resp, dict) or resp.get("status") != 200:
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    data = resp.get("data")
    if isinstance(data, list):
        return data
    if isinstance(data, dict) and isinstance(data.get("transactions"), list):
        return data["transactions"]
    raise HTTPException(status_code=502, detail="INVALID_DATA")


async def _fetch_transactions(page, device_id, pocket_id,
                              fiat: Optional[set] = None) -> List[Dict[str, Any]]:
    """The pocket's transactions created in the last TRANSACTION_WINDOW_DAYS days.

    `transactions/last` pages on `createdDate`: `to` is an exclusive bound on it and the newest created
    row comes first (seen live). So the cursor and the window both follow `createdDate`. A payment
    settles after it was created, sometimes days after: moving the cursor with the booking date made the
    next page overlap the last one and stalled the read. The booking date of a row is still its
    `completedDate`, else `startedDate`. A row without `createdDate` pages on its booking timestamp.

    Each next page asks again for the instant the last one ended on (`to` = oldest + 1): rows created in
    the same millisecond, such as the two legs of an exchange, are not lost when a page cuts between
    them. Rows read twice are dropped by `seen`. A one-row page cannot hold two rows of one instant,
    so there the bound stays exclusive."""
    fiat = fiat or FIAT_FALLBACK
    now_ms = int(datetime.now(timezone.utc).timestamp() * 1000)
    cutoff = now_ms - TRANSACTION_WINDOW_DAYS * 24 * 3600 * 1000
    out, seen, to, largest_page, paged_on_booking_date = [], set(), now_ms, 0, False
    for page_number in range(MAX_TRANSACTION_PAGES):
        batch = await _transactions_page(page, device_id, pocket_id, to)
        if not batch:
            break
        largest_page = max(largest_page, len(batch))
        new_count, oldest = 0, math.inf
        for t in batch:
            if not isinstance(t, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            tid = _pick(t, "id")
            if not isinstance(tid, str) or not tid.strip():
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            ts = _timestamp_ms(_pick(t, "completedDate", "startedDate"))
            if ts is None:
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            try:
                date = datetime.fromtimestamp(ts / 1000, tz=timezone.utc).strftime("%Y-%m-%d")
            except (OverflowError, OSError, ValueError):
                raise HTTPException(status_code=502, detail="INVALID_DATA") from None
            if t.get("createdDate") is None:
                created, paged_on_booking_date = ts, True
            else:
                created = _timestamp_ms(t["createdDate"])
                if created is None:
                    raise HTTPException(status_code=502, detail="INVALID_DATA")
            oldest = min(oldest, created)
            merchant = t.get("merchant")
            if merchant is None:
                merchant = {}
            if not isinstance(merchant, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            raw_amount = _pick(t, "amount", default=0)
            if isinstance(raw_amount, bool) or not isinstance(raw_amount, (int, float)):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            try:
                amount = float(raw_amount)
            except (OverflowError, ValueError):
                raise HTTPException(status_code=502, detail="INVALID_DATA") from None
            if not math.isfinite(amount):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            # Both legs of an exchange can sit in one pocket's feed under one id. Keyed by id
            # alone, whichever came first won, and the EUR leg was lost when it came second.
            currency = _transaction_currency(t.get("currency"))
            if (tid, currency) in seen:
                continue
            seen.add((tid, currency))
            new_count += 1
            if created < cutoff:
                continue
            out.append({
                "externalId": tid,
                "date": date,
                "description": _pick(t, "description") or _pick(merchant, "name") or "",
                "amount": _transaction_major(amount, currency, fiat),
                "currency": currency,
                "counterparty": _pick(merchant, "name"),
                "_sourceType": _pick(t, "type"),
            })
        if oldest <= cutoff:
            break
        if new_count == 0:
            # Only rows read before: the page held nothing but the instant asked for again. Nothing
            # strictly older means the history is over. Otherwise that instant may hold more rows than
            # a page, or the cursor is stuck: what is missing cannot be told, so fail closed.
            if not await _transactions_page(page, device_id, pocket_id, int(oldest)):
                break
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if oldest >= to:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if page_number == MAX_TRANSACTION_PAGES - 1:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        to = int(oldest) + (1 if largest_page > 1 else 0)
    if paged_on_booking_date:
        log.warning("Revolut transactions without createdDate: paged on the booking date")
    return out


def _classify_internal_transfers(accounts: List[Dict[str, Any]]) -> None:
    """Classify only transfer legs with a deterministic, cross-pocket mirror."""
    # Keep full legs only for transfers. A card payment with the same id invalidates
    # a mirror even when it appears before either transfer.
    by_transaction_id: Dict[str, List[tuple]] = {}
    other_ids = set()
    for account in accounts:
        account_id = account.get("externalId")
        currency = account.get("currency")
        for transaction in account.get("transactions", []):
            transaction_id = transaction.get("externalId")
            source_type = transaction.pop("_sourceType", None)
            if not transaction_id:
                continue
            if source_type != "TRANSFER":
                other_ids.add(transaction_id)
                continue
            by_transaction_id.setdefault(transaction_id, []).append(
                (account_id, currency, transaction)
            )

    for transaction_id, entries in by_transaction_id.items():
        if len(entries) != 2 or transaction_id in other_ids:
            continue
        (account_a, currency_a, transaction_a), (account_b, currency_b, transaction_b) = entries
        amount_a = transaction_a.get("amount")
        amount_b = transaction_b.get("amount")
        if (account_a != account_b and currency_a == currency_b
                and transaction_a.get("date") == transaction_b.get("date")
                and isinstance(amount_a, (int, float)) and amount_a != 0
                and isinstance(amount_b, (int, float)) and amount_a == -amount_b):
            transaction_a["kind"] = "TRANSFER"
            transaction_b["kind"] = "TRANSFER"


def _with_wallet_parents(accounts: List[Dict[str, Any]], wallet_currencies: Dict[str, str],
                          ibans: Dict[str, Optional[str]]) -> List[Dict[str, Any]]:
    """Revolut never hands out an account object for the wallet itself -- only its pockets
    and money-boxes -- so without this step every pocket/vault surfaces as its own
    top-level account instead of nesting under one wallet. Synthesizes that missing
    parent (one per entry in `wallet_currencies`) and re-parents same-currency children
    under it. Pure / no I/O so it's unit-testable without a live `page`; harvest_accounts
    does the awaiting (each wallet's dominant currency + IBAN) before calling this.

    A child only nests if its currency matches the wallet's dominant currency (Python does
    no FX conversion): a different-currency pocket/vault is re-parented to top-level
    instead of being silently folded in and losing its balance. A parentExternalId that
    doesn't match any known wallet at all (money-boxes report theirs via a looser
    accountId/walletId/podId fallback -- see harvest_accounts) is equally untrusted and
    demoted to top-level, with a warning.

    The parent's balance is set to the sum of its same-currency children's balances --
    REQUIRED because the backend/dashboard excludes children from net-worth and counts
    only the parent (see Account.java)."""
    existing_ids = {a["externalId"] for a in accounts}
    sums: Dict[str, float] = {wallet_id: 0.0 for wallet_id in wallet_currencies}
    out: List[Dict[str, Any]] = []
    for acc in accounts:
        wallet_id = acc.get("parentExternalId")
        if wallet_id is not None:
            acc = dict(acc)
            if wallet_id not in wallet_currencies:
                log.warning("account %s has unresolvable parent %s -- keeping it top-level",
                            acc["externalId"], wallet_id)
                acc["parentExternalId"] = None
            elif acc["currency"] != wallet_currencies[wallet_id]:
                acc["parentExternalId"] = None
            else:
                sums[wallet_id] += acc["balance"]
        out.append(acc)
    for wallet_id, ccy in wallet_currencies.items():
        if wallet_id in existing_ids:
            # Revolut sometimes hands a pocket the same id as its own wallet (the pocket
            # loop below already refuses to self-parent it); don't emit a second account
            # under that externalId on top of it.
            log.warning("wallet %s already has an account with that externalId -- "
                        "skipping its synthetic parent", wallet_id)
            continue
        out.append({
            "externalId": wallet_id, "name": "Revolut", "type": "CHECKING",
            "iban": ibans.get(wallet_id), "balance": sums[wallet_id], "currency": ccy,
            "parentExternalId": None, "transactions": [],
        })
    return out


async def harvest_accounts(page, device_id, on_progress: Optional[Callable[[int], None]] = None) -> Dict[str, Any]:
    accounts: List[Dict[str, Any]] = []
    transaction_pocket_ids: Dict[str, str] = {}

    # Money-boxes (vaults) first -- record their pocket ids so those pockets are not
    # also surfaced as current accounts (a vault would otherwise appear twice).
    mb_pocket_ids: set = set()
    for mb in await _fetch_money_boxes(page, device_id):
        mb_id = _pick(mb, "id")
        if not mb_id:
            continue
        mb_pocket = _pick(mb, "pocket", default={})
        if isinstance(mb_pocket, dict) and _pick(mb_pocket, "id"):
            mb_pocket_id = _pick(mb_pocket, "id")
            mb_pocket_ids.add(mb_pocket_id)
            transaction_pocket_ids[mb_id] = mb_pocket_id
        bal = _pick(mb, "balance", default={})  # nested {"amount": cents, "currency": "EUR"}
        balance = _minor_to_major(_pick(bal, "amount", default=0)) if isinstance(bal, dict) else _minor_to_major(bal)
        currency = _pick(bal, "currency") if isinstance(bal, dict) else None
        accounts.append({
            "externalId": mb_id, "name": _pick(mb, "name", default="Vault"), "type": "SAVINGS",
            "iban": None, "balance": balance,
            "currency": currency or _pick(mb, "currency", "currencyCode", default="EUR"),
            "parentExternalId": _pick(mb, "accountId", "walletId", "podId"), "transactions": [],
        })
    if on_progress:
        on_progress(len(accounts))

    fiat = await _fetch_fiat_currencies(page, device_id)

    # Current-account pockets: keep only real fiat CURRENT pockets; drop closed ones,
    # money-box pockets (dedup), MERCHANT/REVX_FIAT sleeves, and non-fiat (crypto) pockets.
    # `current_ccy` records each wallet's CURRENT-typed pocket currency -- its "home"
    # currency, and the one its IBAN is issued in (see _with_wallet_parents).
    wallets = await _fetch_wallets(page, device_id)
    current_ccys: Dict[str, set] = {}
    for wallet_id, pockets in wallets:
        for pocket in pockets:
            pid = _pick(pocket, "id")
            ptype = _pick(pocket, "type", default="")
            currency = _pick(pocket, "currency", "currencyCode", default="EUR")
            if (not pid or pocket.get("closed") or pid in mb_pocket_ids
                    or ptype in NOISE_POCKET_TYPES or currency not in fiat):
                continue
            explicit_name = _pick(pocket, "name")
            if explicit_name and str(explicit_name).upper() != "CURRENT":
                pocket_name = explicit_name
            elif str(ptype).upper() == "CURRENT":
                pocket_name = f"Revolut {currency}"
            else:
                pocket_name = ptype or "Revolut"
            accounts.append({
                "externalId": pid, "name": pocket_name,
                "type": "CHECKING", "iban": None,
                "balance": _minor_to_major(_pick(pocket, "balance", "amount", default=0)),
                "currency": currency,
                "parentExternalId": wallet_id if wallet_id and wallet_id != pid else None,
                "transactions": [],
            })
            transaction_pocket_ids[pid] = pid
            if wallet_id and ptype == "CURRENT":
                current_ccys.setdefault(wallet_id, set()).add(currency)
    if on_progress:
        on_progress(len(accounts))

    # Each wallet's dominant currency: prefer the CURRENT pocket currency with the most
    # sibling accounts (pockets + vaults), breaking ties by highest balance then EUR, so an
    # empty trailing USD pocket never hijacks a primary EUR wallet.
    wallet_ids = {wallet_id for wallet_id, _ in wallets if wallet_id}
    wallet_currencies: Dict[str, str] = {}
    for wallet_id in wallet_ids:
        siblings = [a for a in accounts if a["parentExternalId"] == wallet_id]
        counts = Counter(a["currency"] for a in siblings)
        totals: Dict[str, float] = {}
        for a in siblings:
            totals[a["currency"]] = totals.get(a["currency"], 0.0) + a["balance"]
        candidates = current_ccys.get(wallet_id) or set(counts.keys())
        if candidates:
            wallet_currencies[wallet_id] = max(
                candidates,
                key=lambda c: (counts.get(c, 0), totals.get(c, 0.0), c == "EUR", c),
            )
        else:
            wallet_currencies[wallet_id] = "EUR"
    ibans: Dict[str, Optional[str]] = {}
    for wallet_id, ccy in wallet_currencies.items():
        ibans[wallet_id] = await _fetch_iban(page, device_id, wallet_id, ccy)

    accounts = _with_wallet_parents(accounts, wallet_currencies, ibans)

    for acc in accounts:
        pocket_id = transaction_pocket_ids.get(acc["externalId"])
        if pocket_id:
            acc["transactions"] = await _fetch_transactions(page, device_id, pocket_id, fiat)
            if on_progress:
                on_progress(len(accounts))

    _classify_internal_transfers(accounts)
    return {"accounts": accounts}
