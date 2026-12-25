"""From what Example Club answers to the snapshot Picsou reads.

This is where a real connector spends its lines: the provider's own words on one
side (`provider.json` stands for its API), the contract's on the other. The models
of `picsou_sidecar.external` refuse what Picsou would refuse, so a mistake made
here fails in this connector's tests and not in somebody's sync.
"""

import base64
from datetime import date
from decimal import Decimal

from picsou_sidecar.external import (
    CONTRACT_VERSION,
    MAX_LOGOS,
    MAX_SNAPSHOT_BYTES,
    Account,
    Holding,
    Operation,
    Point,
    Snapshot,
    Weight,
    png_logo,
)

# What each movement of the provider's wallet is to Picsou, which settles how it
# counts. One this table does not know is OTHER by choice: the member's rules decide.
KINDS = {"TOP_UP": "TRANSFER", "WITHDRAWAL": "TRANSFER", "SUBSCRIPTION": "INVESTMENT", "TAX": "TAX", "FEE": "FEE"}
# What each line of the portfolio's cash statement is to Picsou: what a position paid or cost,
# and cash taken out. On an account that holds positions OTHER is not read, so a line this
# table does not know fails the whole reading instead of being guessed.
STATEMENT = {"DIVIDEND": "DIVIDEND", "COUPON": "INTEREST", "WITHHOLDING": "TAX", "CUSTODY": "FEE",
             "PAYOUT": "TRANSFER"}
# The provider's own word for an industry, in the sector Picsou files it under. One this table
# does not know is left out, never guessed: the member can still classify the line themselves.
SECTORS = {"ROBOTICS": "technology", "BIOTECH": "healthcare", "UTILITIES": "utilities"}


def euros(cents: int) -> str:
    """Cents as the contract writes an amount: a decimal string, never through a float."""
    if type(cents) is not int:
        raise TypeError("an amount of the provider is a whole number of cents")
    return f"{Decimal(cents) / 100:.2f}"


def units(value: int | Decimal, places: int = 8) -> str:
    """A quantity or a share as the contract writes it: no exponent, and no digit beyond `places`."""
    return format(round(Decimal(value), places).normalize(), "f")


def _operations(movement: dict) -> list[Operation]:
    said = {"date": movement["on"], "description": movement["label"]}
    if movement["kind"] == "REPAYMENT":
        # Capital coming back and the interest it earned do not count the same way: two
        # operations, each under an id of its own. Only the connector knows the split. A half
        # that is nothing is no operation: Picsou reads no amount of zero, here or below.
        halves = (("capital", "INVESTMENT"), ("interest", "INTEREST"))
        return [
            Operation(external_id=f"{movement['ref']}-{half}", amount=euros(movement[f"{half}_cents"]), type=kind, **said)
            for half, kind in halves if movement[f"{half}_cents"] != 0
        ]
    if movement["cents"] == 0:
        return []
    kind = KINDS.get(movement["kind"], "OTHER")
    return [Operation(external_id=movement["ref"], amount=euros(movement["cents"]), type=kind, **said)]


def _mark(badge: str | None) -> str | None:
    """A badge Picsou reads, or none: an image that changed must not stop the member's figures."""
    try:
        return None if badge is None else png_logo(base64.b64decode(badge, validate=True))
    except (TypeError, ValueError):
        return None


def _belongs(deal: dict) -> dict:
    """What the provider knows of where an unlisted deal belongs: every field is optional, and
    one left out changes nothing in Picsou. A listed deal only says its place in the wealth
    pyramid: Picsou has its own sources for the rest of an instrument a market quotes, and would
    only count what is sent as skipped."""
    if deal.get("isin") is not None:
        return {"wealth_tier": "EQUITY"}
    said = {"wealth_tier": "EQUITY", "sector": SECTORS.get(deal.get("industry")), "logo": _mark(deal.get("badge_png"))}
    # Where the company works, in percent: a breakdown, as a fund would give for its sectors.
    shares = {country: units(share, 3) for country, share in (deal.get("footprint") or {}).items()}
    if shares := {country: share for country, share in shares.items() if Decimal(share) > 0}:
        said["countries"] = [Weight(key=country, weight=share) for country, share in shares.items()]
    return said


def _holding(deal: dict) -> Holding:
    # A position states what it cost once: its gain when the provider gives what was
    # paid, else its average price. With neither, both are left out, never guessed.
    if deal.get("paid_cents") is not None:
        cost = {"pnl": euros(deal["valued_cents"] - deal["paid_cents"])}
    elif deal.get("unit_cost_cents") is not None:
        cost = {"average_buy_in": euros(deal["unit_cost_cents"])}
    else:
        cost = {}
    return Holding(
        id=f"deal-{deal['id']}",  # the provider's own id: stable from one sync to the next
        name=deal["company"],
        isin=deal.get("isin"),  # no ticker: nothing here is quoted on a market
        quantity=units(deal["units"]),
        value=euros(deal["valued_cents"]),
        price_date=deal.get("valued_on"),
        **cost,
        **_belongs(deal),
    )


def _instrument(line: dict) -> dict:
    """The position a line of the provider is about: by the id it has or had in `holdings`, and by
    what the provider says of it, without which Picsou cannot tell what a position sold out was."""
    return {"holding_id": f"deal-{line['deal']}", "name": line["company"], "isin": line.get("isin")}


def _trade(order: dict) -> Operation:
    # Its amount is the cash that moved, fees included: negative on a BUY.
    return Operation(
        external_id=order["ref"],
        date=order["on"],
        description=f"{order['side'].capitalize()} order {order['ref']}",
        amount=euros(order["cents"]),
        type=order["side"],
        quantity=units(order["units"]),
        unit_price=euros(order["unit_cents"]),
        fees=euros(order["fee_cents"]),
        **_instrument(order),
    )


def _paid(line: dict) -> Operation:
    # What a position paid or cost names it the way a trade does, when the provider says which
    # one: Picsou files the row under that line. A fee of the whole account names none. Income
    # counts in the budget; a tax or a fee of a securities account does not.
    return Operation(
        external_id=line["ref"],
        date=line["on"],
        description=line["label"],
        amount=euros(line["cents"]),
        type=STATEMENT[line["kind"]],
        **(_instrument(line) if line.get("deal") is not None else {}),
    )


def _past(month_end: dict) -> Point:
    # What the portfolio was worth at the end of a past day, and what it had cost by then when
    # the provider says. Today's value is the account's `balance`: `read` drops it from the list.
    paid = month_end.get("paid_cents")
    return Point(date=month_end["on"], balance=euros(month_end["valued_cents"]),
                 invested=None if paid is None else euros(paid))


def read(provider: dict) -> Snapshot:
    """The whole reading, or an exception when the provider no longer answers what this
    connector knows (`/sync` in main.py names them): nothing is ever half read."""
    wallet = provider["wallet"]
    holdings = [_holding(deal) for deal in provider["deals"]]
    # A snapshot carries so many images and so many bytes, and no more: the positions beyond stay
    # without theirs. A connector whose members hold more sends others at another sync, Picsou
    # keeps what it has.
    images = size = 0
    for holding in holdings:
        marks = [mark for mark in (holding.logo, holding.logo_dark) if mark is not None]
        images, size = images + len(marks), size + sum(map(len, marks))
        if images > MAX_LOGOS or size > MAX_SNAPSHOT_BYTES // 2:
            holding.logo = holding.logo_dark = None
    return Snapshot(
        contract_version=CONTRACT_VERSION,
        snapshot_complete=True,
        accounts=[
            Account(
                id="portfolio",
                name="Example Club portfolio",
                type="BROKERAGE",
                currency="EUR",
                # The provider's own total, not a sum made here: when the positions do not
                # add up to it, something was misread and Picsou must write nothing.
                balance=euros(provider["portfolio_cents"]),
                holdings=holdings,  # [] when the member holds nothing: never left out on this type
                transactions=[_trade(order) for order in provider.get("orders", []) if order["cents"] != 0]
                + [_paid(line) for line in provider.get("statement", []) if line["cents"] != 0],
                history=[_past(day) for day in provider.get("month_ends", []) if day["on"] < date.today().isoformat()],
                opened_at=provider.get("opened_on"),
            ),
            Account(
                id="wallet",
                name="Example Club wallet",
                type="CHECKING",
                currency="EUR",
                balance=euros(wallet["balance_cents"]),
                transactions=[operation for movement in wallet["movements"] for operation in _operations(movement)],
                opened_at=wallet.get("opened_on"),
            ),
        ],
    )
