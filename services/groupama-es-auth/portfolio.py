"""Read PEE valuations from Groupama's French detailed situation page."""

import hashlib
import re
from decimal import Decimal

from fastapi import HTTPException


# The outer table gives the plan balance. Its support table and any other
# nested tables (such as the release schedule) must never supply that balance.
_EXTRACT = r"""() => {
    const text = node => (node?.textContent ?? '').replace(/\s+/g, ' ').trim()
    const fragments = node => {
        if (!node) return []
        const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT)
        const parts = []
        while (walker.nextNode()) {
            const value = text(walker.currentNode)
            if (value) parts.push(value)
        }
        return parts
    }
    const marker = node => node?.querySelector('span[id*="rootSpan"]')
    const fund = row => {
        const [name, value, gain] = row.cells
        const link = name.querySelector('a')
        const href = link?.getAttribute('href') ?? ''
        const id = new URLSearchParams(href.split('?')[1]).get('id')
        const anchor = marker(gain)?.id
        const popup = anchor && document.getElementById('dv::s::' + anchor.slice(0, anchor.lastIndexOf(':')))
        return {name: text(link) || text(name), id, value: fragments(value), gain: fragments(popup || gain)}
    }
    const plans = []
    for (const table of document.querySelectorAll('table')) {
        const direct = selector => [...table.querySelectorAll(selector)].filter(e => e.closest('table') === table)
        const name = direct('th, h2, h3').map(el => text(el.querySelector(':scope > div') || el)).find(label =>
            /\bp\.?e\.?e\b|[ée]pargne (?:d['’])?entreprise\b/i.test(label) && !/retraite|perco/i.test(label))
        if (!name) continue
        const total = direct('span').find(e => /^montant total(?: estimé)?\s*:?$/i.test(text(e)))
        let amount = total?.nextElementSibling
        if (amount?.tagName === 'BR') amount = amount.nextElementSibling
        const supports = [...table.querySelectorAll('table')].filter(inner =>
            [...inner.rows].some(row => /^nom du support$/i.test(text(row.cells[0]))))
        if (supports.length !== 1) return []
        const rows = [...supports[0].rows].filter(row =>
            row.cells[0]?.tagName === 'TD' && !row.closest('tfoot') &&
            !/^(?:sous-total|total|montant total)\b/i.test(text(row.cells[0])))
        // Older layouts use popup anchors to distinguish holdings from
        // numeric summary lines. Current Euro-Information rows use a link.
        const marked = rows.filter(row => marker(row) || row.querySelector('a.es_fund-clickable'))
        plans.push({name, balance: fragments(amount), rows: (marked.length ? marked : rows).map(fund)})
    }
    return plans
}"""


def _digest(value: str) -> str:
    return hashlib.sha256(value.encode()).hexdigest()[:24]


def _money(parts: list[str], *, gain: bool = False) -> Decimal | None:
    # Footnotes, availability labels and percentages can surround a single
    # monetary fragment. Never choose between competing amounts.
    amounts = set()
    for index, part in enumerate(parts):
        # Check the whole fragment before removing a gain label. A second label
        # can introduce fees after the gain. Accept 30EUR, but ignore "valeur".
        currencies = re.findall(r"€|(?<![a-z])EUR\b", part, re.I)
        if not currencies:
            continue
        if len(currencies) != 1:
            raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
        raw = part.rsplit(":", 1)[-1].strip() if gain else part
        if index and (sign_prefix := re.search(r"(?:^|:) *([+−-])$", parts[index - 1])):
            raw = sign_prefix[1] + raw
        match = re.fullmatch(
            r"([+−-]?) *([0-9]{1,3}(?: [0-9]{3})+|[0-9]+)([,.][0-9]{1,2})? *(?:€|EUR)", raw, re.I,
        )
        if not match or len(raw) > 32:
            raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
        sign, whole, cents = match.groups()
        amount = Decimal(whole.replace(" ", "") + (cents or "").replace(",", "."))
        if sign in ("−", "-"):
            if not gain:
                raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
            amount = -amount
        amounts.add(amount)
    if not amounts and gain:
        return None
    if len(amounts) != 1:
        raise HTTPException(502, "PORTFOLIO_INCOMPLETE")
    return amounts.pop()


async def read_plans(page) -> list[dict]:
    plans = []
    seen = set()
    for plan in await page.evaluate(_EXTRACT):
        name = plan["name"].casefold().replace("’", "'")
        key = re.sub(r"\bp\.?e\.?e\b\.?", "pee", name)
        external_id = "groupama_es_" + _digest(key)
        if external_id in seen:
            raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
        seen.add(external_id)
        balance = _money(plan["balance"])
        positions = {}
        for row in plan["rows"]:
            value = _money(row["value"])
            gain = _money(row["gain"], gain=True)
            code = _digest(row["id"] or row["name"])
            if not row["name"] or code in positions:
                raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
            if value:
                # The overview gives only the fund total. With no unit count,
                # leave the price and the derived unit cost unset. The ledger
                # keeps zero-quantity positions with a provider valuation.
                positions[code] = {
                    "fundCode": code, "label": row["name"][:200], "quantity": "0",
                    "unitValue": None, "valueEur": str(value),
                    "pnlEur": str(gain) if gain is not None else None,
                }
        total = sum(Decimal(p["valueEur"]) for p in positions.values())
        if bool(total) != bool(balance) or abs(total - balance) > Decimal("0.05"):
            raise HTTPException(502, "PORTFOLIO_INCOMPLETE")
        plans.append({
            "externalId": external_id, "name": plan["name"][:200], "planKind": "PEE",
            "balanceEur": str(balance), "snapshotComplete": True, "positions": list(positions.values()),
        })
    if not plans:
        raise HTTPException(502, "UPSTREAM_FORMAT_CHANGED")
    return plans
