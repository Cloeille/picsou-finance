"""The contract of a connector that lives outside the repository (#1264), in Python.

What such a connector says of itself (`Manifest`), what it answers to a sync
(`Snapshot`, inside `SyncAnswer`) and the error codes it may answer with. The
models follow the backend's rules (`backend-rs/src/connectors/external/manifest.rs`
and `connectors/snapshot/`) and err on the strict side: no unknown field, no
coercion, and a few forms Picsou tolerates are refused (spaces around a ticker, a
date not written YYYY-MM-DD). What only Picsou can check stays its own: the accounts
it already stores, the names of its built-in connectors. Picsou remains the
authority: this is a convenience for the sender, and the contract itself is HTTP
and JSON.

Version 1 is experimental: as long as docs/features/snapshot-contract.md says so,
the contract, and these models with it, may change from one release of Picsou to
the next with no transition period. Run the contract test against each release.
"""

import base64
import binascii
import json
import logging
import re
import unicodedata
import zlib
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal
from pathlib import Path
from typing import Annotated, Any, Literal, Self

from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import JSONResponse
from pydantic import AfterValidator, BaseModel, ConfigDict, Field, create_model, model_validator
from pydantic.alias_generators import to_camel

from .app import create_app

CONTRACT_VERSION = 1
REVISION = 5
# Picsou says which contract it speaks on every call.
VERSION_HEADER = "X-Picsou-Contract-Version"
REVISION_HEADER = "X-Picsou-Contract-Revision"

# Every answer that is not a success is {"detail": "<CODE>"}: a code of this list and
# never a sentence, since Picsou shows its own words. The status is the usual one.
STATUS = {
    "INVALID_CREDENTIALS": 401,  # the provider refused the login
    "INVALID_OTP": 401,  # wrong code: the same processId can try again
    "AUTH_ATTEMPT_EXPIRED": 410,  # the processId is unknown, used or too old
    "APP_VALIDATION_TIMEOUT": 408,  # nobody approved in the provider's app
    "APP_VALIDATION_CANCELLED": 403,  # the approval was refused
    "MFA_TYPE_UNSUPPORTED": 422,  # a second factor the connector cannot drive
    "ACTION_REQUIRED": 409,  # something only the member can accept on the provider's site
    "CAPTCHA_BLOCKED": 403,  # never retried by itself
    "RATE_LIMITED": 429,  # never retried by itself
    "SESSION_EXPIRED": 401,  # the provider no longer accepts the stored session
    "INVALID_SESSION_STATE": 400,  # the sessionState is not one this connector wrote
    "PORTFOLIO_INCOMPLETE": 502,  # the read was partial: nothing must be written
    "UPSTREAM_FORMAT_CHANGED": 502,  # the provider changed a page or an answer
    "UPSTREAM_UNAVAILABLE": 502,  # the provider is down or unreachable
    "INVALID_DATA": 400,  # a malformed call (400), or data that cannot be trusted (502)
    "INTERNAL_ERROR": 500,  # an unexpected failure of the connector
}
ERROR_CODES = frozenset(STATUS)
(INVALID_CREDENTIALS, INVALID_OTP, AUTH_ATTEMPT_EXPIRED, APP_VALIDATION_TIMEOUT, APP_VALIDATION_CANCELLED,
 MFA_TYPE_UNSUPPORTED, ACTION_REQUIRED, CAPTCHA_BLOCKED, RATE_LIMITED, SESSION_EXPIRED, INVALID_SESSION_STATE,
 PORTFOLIO_INCOMPLETE, UPSTREAM_FORMAT_CHANGED, UPSTREAM_UNAVAILABLE, INVALID_DATA, INTERNAL_ERROR) = STATUS


def error(code: str, status_code: int | None = None) -> HTTPException:
    """The answer for a failure: `raise error(INVALID_CREDENTIALS)`."""
    if code not in ERROR_CODES:
        raise ValueError(f"{code!r} is not an error code of contract version {CONTRACT_VERSION}")
    return HTTPException(status_code=status_code or STATUS[code], detail=code)


class Strict(BaseModel):
    """A document of the contract: camelCase on the wire, no unknown field, no coercion."""

    # Inputs are left out of an error's message: they are balances and logins, and errors get
    # logged. `errors()` still holds them: log `str(error)`, or nothing.
    model_config = ConfigDict(extra="forbid", strict=True, alias_generator=to_camel, populate_by_name=True,
                              hide_input_in_errors=True)

    def document(self) -> dict[str, Any]:
        """The JSON to answer: fields left out when they have no value, as Picsou reads them."""
        return self.model_dump(by_alias=True, exclude_none=True)

    @classmethod
    def read(cls, document: Any) -> Self:
        """A document as it travels: the contract's camelCase names alone. The constructor also takes
        Python's, which Picsou would refuse."""
        return cls.model_validate(document, by_alias=True, by_name=False)


def _matching(pattern: str, says: str):
    compiled = re.compile(pattern)

    def check(value: str) -> str:
        if not compiled.fullmatch(value):
            raise ValueError(says)
        return value

    return Annotated[str, AfterValidator(check)]


# What hides, turns or leaves blank the text around it (what joins an emoji or some scripts is let through): a connector's name must not look like another's.
_UNSEEN = {0xAD, 0x34F, 0x61C, 0x115F, 0x1160, 0x17B4, 0x17B5, *range(0x180B, 0x1810), 0x200B, 0x200E, 0x200F,
           *range(0x2028, 0x202F), *range(0x2060, 0x2070), 0x2800, 0x3164, *range(0xFE00, 0xFE0F), 0xFEFF, 0xFFA0,
           *range(0xE0000, 0xE1000)}
_UNSEEN = {chr(code) for code in _UNSEEN}


def _text(limit: int, *, utf16: bool = False):
    """1 to `limit` printable characters. The snapshot counts in UTF-16 units, as its columns do,
    and takes the provider's labels as they come: only the manifest refuses what is not seen."""
    refused = frozenset() if utf16 else _UNSEEN

    def check(value: str) -> str:
        length = len(value.encode("utf-16-le")) // 2 if utf16 else len(value)
        seen = value if utf16 else re.sub("[\u200c\u200d\ufe0f]", "", value)
        if not seen.strip() or length > limit or any(unicodedata.category(c) == "Cc" or c in refused for c in value):
            raise ValueError(f"must be 1 to {limit} printable characters")
        return value

    return Annotated[str, AfterValidator(check)]


def _this_version(value: int) -> int:
    if value != CONTRACT_VERSION:
        raise ValueError(f"must be {CONTRACT_VERSION}")
    return value


# An integer and nothing else: `Literal[1]` would read `true` and `1.0` as 1.
Version = Annotated[int, AfterValidator(_this_version)]


def _unique(values: list, says: str) -> None:
    if len(set(values)) != len(values):
        raise ValueError(says)


# --- the snapshot -------------------------------------------------------------

MAX_ACCOUNTS, MAX_HOLDINGS, MAX_OPERATIONS, MAX_POINTS = 50, 2_000, 5_000, 4_000
MAX_LOGOS = 100  # in a whole snapshot, a dark one counted apart: one left out keeps the stored one
MAX_SNAPSHOT_BYTES = 2 * 1024 * 1024
MAX_SESSION_BYTES = 256 * 1024
MAX_PROCESS_ID_BYTES = 200
MAX_MANIFEST_BYTES = 160 * 1024  # Picsou reads no manifest larger than this: fields, and two logos
_AMOUNT = re.compile(r"-?(?P<whole>[0-9]+)(\.(?P<fraction>[0-9]+))?")


def _amount(value: str) -> str:
    written = _AMOUNT.fullmatch(value)
    if not written:
        raise ValueError('must be a decimal string such as "1234.56"')
    # Counted on the text: a Decimal would round what the backend reads digit for digit.
    whole, fraction = written["whole"].lstrip("0"), written["fraction"] or ""
    if len(whole) > 12 or len(fraction.rstrip("0")) > 8 or len(whole) + len(fraction) > 28:
        raise ValueError("must be below 10^12 with at most 8 decimals")
    return value


def _not_negative(value: str) -> str:
    if Decimal(value) < 0:
        raise ValueError("must be greater than or equal to 0")
    return value


def _dated(value: str) -> str:
    try:
        year = date.fromisoformat(value).year if re.fullmatch(r"\d{4}-\d{2}-\d{2}", value) else 0
    except ValueError:
        year = 0
    if not 1900 <= year <= 2100:
        raise ValueError("must be a date between 1900 and 2100, as YYYY-MM-DD")
    return value


def _latest_today() -> date:
    """The day it is where it comes first. Picsou's own time zone decides, and is not known here: a
    day that may be over there is let through."""
    return datetime.now(timezone(timedelta(hours=14))).date()


def _past(value: str) -> str:
    if date.fromisoformat(value) >= _latest_today():
        raise ValueError("must be before today: today's point is the account's balance")
    return value


def _opened(value: str) -> str:
    if not date(1901, 1, 1) <= date.fromisoformat(value) <= _latest_today():
        raise ValueError("must be a date from 1901 to today")
    return value


def _currency(value: str) -> str:
    if value not in CURRENCIES:
        raise ValueError("must be the ISO 4217 code of a currency, in capitals (EUR, USD)")
    return value


def _symbol(value: str) -> str:
    if value.upper().startswith("UNLISTED-"):
        raise ValueError("must not start with UNLISTED-, which is Picsou's own: leave it out")
    return value


def wire_size(document: Any) -> int:
    """The bytes of a document as it is sent: compact JSON in UTF-8."""
    return len(json.dumps(document, ensure_ascii=False, separators=(",", ":")).encode())


def _isin(value: str) -> str:
    # As written: Picsou trims spaces around an ISIN and a ticker, a connector sends none.
    if not re.fullmatch(r"[A-Za-z]{2}[A-Za-z0-9]{9}[0-9]", value) or value.upper().startswith("XF000"):
        raise ValueError("must be a 12-character ISIN")
    return value


# --- a logo -------------------------------------------------------------------

MAX_LOGO_BYTES = 48 * 1024
MIN_LOGO_SIDE, MAX_LOGO_SIDE = 32, 256
_PNG = b"\x89PNG\r\n\x1a\n"


def _whole(png: bytes, width: int, height: int) -> bool:
    """Whether every chunk is there and intact, down to the pixels of each row."""
    at, packed, header = len(_PNG), b"", b""
    while True:
        size, kind = int.from_bytes(png[at:at + 4], "big"), png[at + 4:at + 8]
        data, crc = png[at + 8:at + 8 + size], png[at + 8 + size:at + 12 + size]
        if len(crc) != 4 or zlib.crc32(kind + data) != int.from_bytes(crc, "big"):
            return False
        if kind == b"IEND":
            break
        header = header or data
        packed += data if kind == b"IDAT" else b""
        at += 12 + size
    samples = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(header[9]) if len(header) == 13 else None
    if samples is None:
        return False
    # One filter byte a row. An interlaced image holds more: never less than this.
    expected = height * (1 + (width * samples * header[8] + 7) // 8)
    try:
        return len(zlib.decompressobj().decompress(packed, expected)) == expected
    except zlib.error:
        return False


def png_logo(png: bytes) -> str:
    """The text a `logo` field takes: the bytes of a PNG, in base64. Never a URL.

    Picsou reads a PNG and nothing else, 32 to 256 pixels a side, 48 KB at most. It decodes the
    image, writes it again as a plain PNG and serves that from its own origin. Convert any
    other format before the connector is built, for instance with ImageMagick:

        magick logo.svg -background none -resize 128x128 -strip logo.png

    Raises ValueError when Picsou would refuse the image: another format, another size, a file cut
    short or damaged. What only decoding the pixels tells is left to Picsou.
    """
    if len(png) > MAX_LOGO_BYTES:
        raise ValueError(f"must be at most {MAX_LOGO_BYTES // 1024} KB once decoded")
    if not png.startswith(_PNG):
        raise ValueError("must be a PNG image: no other format is read")
    # The header chunk comes first: its length, "IHDR", then the width and the height.
    if len(png) < 24 or png[12:16] != b"IHDR":
        raise ValueError("is not a PNG that can be read")
    width, height = int.from_bytes(png[16:20], "big"), int.from_bytes(png[20:24], "big")
    if not (MIN_LOGO_SIDE <= width <= MAX_LOGO_SIDE and MIN_LOGO_SIDE <= height <= MAX_LOGO_SIDE):
        raise ValueError(f"must be {MIN_LOGO_SIDE} to {MAX_LOGO_SIDE} pixels a side")
    if not _whole(png, width, height):
        raise ValueError("is not a PNG that can be read")
    return base64.b64encode(png).decode("ascii")


def _logo(value: str) -> str:
    try:
        png = base64.b64decode(value, validate=True)
    except (binascii.Error, ValueError):
        raise ValueError("must be the base64 of a PNG image") from None
    png_logo(png)
    return value


Logo = Annotated[str, AfterValidator(_logo)]


# --- where a position belongs ---------------------------------------------------

SECTORS = ("technology", "communication_services", "consumer_cyclical", "consumer_defensive", "healthcare",
           "industrials", "utilities", "basic_materials", "energy", "financial_services", "real_estate",
           "private_equity")
Sector = Literal["technology", "communication_services", "consumer_cyclical", "consumer_defensive", "healthcare",
                 "industrials", "utilities", "basic_materials", "energy", "financial_services", "real_estate",
                 "private_equity"]
# ISO 3166-1, two capitals; XU is what sits outside the listed world.
Country = _matching("[A-Z]{2}", "must be an ISO 3166-1 code in two capitals")
WealthTier = Literal["SAFETY_NET", "REAL_ESTATE", "EQUITY", "CRYPTO", "ALTERNATIVE"]


def _share(value: str) -> str:
    share = Decimal(value)
    if not 0 < share <= 100 or -share.normalize().as_tuple().exponent > 3:
        raise ValueError("must be a share in percent, above 0 and at most 100, with at most 3 decimals")
    return value


class Weight(Strict):
    """One share of a breakdown: a key of the axis, or `other`, and its weight in percent."""

    key: str
    weight: Annotated[str, AfterValidator(_amount), AfterValidator(_share)]


def _breakdown(axis: str, slices: list[Weight] | None, known) -> None:
    if slices is None:
        return
    if not slices:
        raise ValueError(f"{axis} must hold at least one share: leave it out to say nothing")
    for share in slices:
        if share.key != "other" and not known(share.key):
            raise ValueError(f"a key of {axis} is not one this axis reads")
    _unique([share.key for share in slices], f"a key must appear once in {axis}")
    if sum(Decimal(share.weight) for share in slices) > 101:
        raise ValueError(f"the weights of {axis} must add up to 101 at most")


# A decimal string, never a JSON number: a float would have rounded it already.
Amount = Annotated[str, AfterValidator(_amount)]
Unsigned = Annotated[Amount, AfterValidator(_not_negative)]
IsoDate = Annotated[str, AfterValidator(_dated)]
Id = _matching(r"[A-Za-z0-9._-]{1,64}", "must be 1 to 64 letters, digits, dots, dashes or underscores")
AccountType = Literal["BROKERAGE", "COMPTE_TITRES", "PEA", "ASSURANCE_VIE", "PER", "CRYPTO", "CROWDFUNDING",
                      "EMPLOYEE_SAVINGS", "CHECKING", "SAVINGS", "LIVRET_A", "LDDS", "LEP", "LIVRET_JEUNE", "PEL",
                      "CEL", "OTHER"]
OperationType = Literal["TRANSFER", "INVESTMENT", "INTEREST", "DIVIDEND", "TAX", "FEE", "OTHER", "BUY", "SELL"]
TRADES = frozenset({"BUY", "SELL"})
# What a position paid or cost its account: such an operation may say which position (`holding_id`).
OF_A_POSITION = frozenset({"INTEREST", "DIVIDEND", "TAX", "FEE"})
Ticker = Annotated[_matching("[A-Za-z0-9.=^-]{1,30}", "must be 1 to 30 letters, digits, dots, dashes, = or ^"),
                   AfterValidator(_symbol)]
# The currencies Picsou reads (`backend-rs/src/sync/simplefin/currency.rs`): no metal, no made-up code.
CURRENCIES = frozenset((
    "ADP AED AFA AFN ALL AMD ANG AOA ARS ATS AUD AWG AYM AZM AZN BAM BBD BDT BEF BGL BGN BHD BIF BMD BND BOB "
    "BOV BRL BSD BTN BWP BYB BYN BYR BZD CAD CDF CHE CHF CHW CLF CLP CNY COP COU CRC CSD CUC CUP CVE CYP CZK "
    "DEM DJF DKK DOP DZD EEK EGP ERN ESP ETB EUR FIM FJD FKP FRF GBP GEL GHC GHS GIP GMD GNF GRD GTQ GWP GYD "
    "HKD HNL HRK HTG HUF IDR IEP ILS INR IQD IRR ISK ITL JMD JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK "
    "LBP LKR LRD LSL LTL LUF LVL LYD MAD MDL MGA MGF MKD MMK MNT MOP MRO MRU MTL MUR MVR MWK MXN MXV MYR MZM "
    "MZN NAD NGN NIO NLG NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PTE PYG QAR ROL RON RSD RUB RUR RWF SAR SBD "
    "SCR SDD SDG SEK SGD SHP SIT SKK SLE SLL SOS SRD SRG SSP STD STN SVC SYP SZL THB TJS TMM TMT TND TOP TPE "
    "TRL TRY TTD TWD TZS UAH UGX USD USN USS UYI UYU UZS VEB VED VEF VES VND VUV WST XAF XCD XCG XOF XPF YER "
    "YUM ZAR ZMK ZMW ZWD ZWL ZWN ZWR "
).split())
# The types whose value is their positions: `holdings` is required there, `[]` when empty.
INVESTMENT_TYPES = frozenset({"BROKERAGE", "COMPTE_TITRES", "PEA", "ASSURANCE_VIE", "PER", "CRYPTO"})
# A balance and the operations of its cash: the regulated savings books read like SAVINGS.
CASH_TYPES = frozenset({"CHECKING", "SAVINGS", "LIVRET_A", "LDDS", "LEP", "LIVRET_JEUNE", "PEL", "CEL"})
# Positions are read there without being required: a balance alone is an account too.
POSITION_TYPES = INVESTMENT_TYPES | {"CROWDFUNDING", "EMPLOYEE_SAVINGS"}


class Holding(Strict):
    """One position. It states what it cost once: `pnl` or `average_buy_in`, never both."""

    id: Id
    name: _text(255, utf16=True)
    isin: Annotated[str, AfterValidator(_isin)] | None = None
    # A market symbol, trusted as one: leave it out for a position no market quotes.
    ticker: Ticker | None = None
    quantity: Unsigned
    average_buy_in: Unsigned | None = None  # per unit, in the account's currency
    unit_price: Unsigned | None = None  # per unit, in quote_currency
    quote_currency: _matching("[A-Z]{3}", "must be a three-letter ISO 4217 code in capitals") | None = None
    value: Unsigned  # the provider's own valuation, in the account's currency
    pnl: Amount | None = None
    price_date: IsoDate | None = None
    # Revision 4, each optional. Left out, Picsou keeps what it has: absent never erases.
    wealth_tier: WealthTier | None = None  # the line's place in the wealth pyramid; the member's own wins
    # Where the position belongs, each axis stated once: one key, or a breakdown for a fund.
    # Written for a position no market quotes (no isin, no ticker); counted as skipped on a
    # listed one, whose sector, country and logo are Picsou's own for every member.
    sector: Sector | None = None
    sectors: list[Weight] | None = Field(default=None, max_length=20)
    country: Country | None = None
    countries: list[Weight] | None = Field(default=None, max_length=60)
    logo: Logo | None = None  # `png_logo(bytes)`: a PNG in base64, never a URL
    logo_dark: Logo | None = None  # the same mark drawn for a dark background

    @model_validator(mode="after")
    def _states_its_cost_once(self):
        if self.pnl is not None and self.average_buy_in is not None:
            raise ValueError("averageBuyIn must be left out when pnl is given: a position states its cost once")
        if self.pnl is not None and Decimal(self.pnl) > Decimal(self.value):
            raise ValueError("pnl must not exceed value")
        if self.sector is not None and self.sectors is not None:
            raise ValueError("sector must be left out when sectors is given: an axis is stated once")
        if self.country is not None and self.countries is not None:
            raise ValueError("country must be left out when countries is given: an axis is stated once")
        _breakdown("sectors", self.sectors, lambda key: key in SECTORS)
        _breakdown("countries", self.countries, lambda key: re.fullmatch("[A-Z]{2}", key) is not None)
        if self.logo_dark is not None and self.logo is None:
            raise ValueError("logoDark is only read with logo")
        return self


class Operation(Strict):
    """One posted operation, known by its `external_id`: of the cash of a cash account, or of an
    account that holds positions (revision 2). There it is a trade (`BUY`, `SELL`), what a
    position paid or cost (`DIVIDEND`, `INTEREST`, `TAX`, `FEE`) or cash paid in or taken out
    (`TRANSFER`).

    A trade names its position by `holding_id`, the id it has or had in `holdings`, with a
    quantity and a unit price. A dividend, an interest, a tax or a fee may name the position
    that paid or was charged the same way, and need not. When the position is sold out and no
    longer listed, `isin`, `ticker` and `name` say what it was. No operation changes a
    position: the lines stay `holdings`.
    """

    external_id: _matching("[!-~]{1,96}", "must be 1 to 96 printable ASCII characters without spaces")
    date: IsoDate
    description: _text(255, utf16=True)
    amount: Amount  # signed: money leaving the account is negative, whatever the type
    type: OperationType
    counterparty: _text(255, utf16=True) | None = None
    holding_id: Id | None = None
    isin: Annotated[str, AfterValidator(_isin)] | None = None
    ticker: Ticker | None = None
    name: _text(255, utf16=True) | None = None
    quantity: Unsigned | None = None  # the units traded, above zero: the type says which way
    unit_price: Unsigned | None = None  # per unit, in the account's currency, fees left out
    fees: Unsigned | None = None  # what the trade cost on top, already counted in `amount`

    @model_validator(mode="after")
    def _moves_money(self):
        if Decimal(self.amount) == 0:
            raise ValueError("amount must not be zero")
        said = {"holdingId": self.holding_id, "isin": self.isin, "ticker": self.ticker, "name": self.name,
                "quantity": self.quantity, "unitPrice": self.unit_price, "fees": self.fees}
        if self.type not in TRADES:
            for field in ("quantity", "unitPrice", "fees"):
                if said[field] is not None:
                    raise ValueError(f"{field} is only read on a BUY or SELL")
            named = [field for field in ("holdingId", "isin", "ticker", "name") if said[field] is not None]
            if named and self.type not in OF_A_POSITION:
                raise ValueError(f"{named[0]} is only read on what a position paid or cost, or on a BUY or SELL")
            if named and self.holding_id is None:
                raise ValueError(f"{named[0]} is only read with holdingId")
            return self
        for field in ("holdingId", "quantity", "unitPrice"):
            if said[field] is None:
                raise ValueError(f"{field} is required on a BUY or SELL")
        if Decimal(self.quantity) == 0:
            raise ValueError("quantity must not be zero")
        # Only the direction is checked: taxes and rounding stand between amount and quantity x price.
        if (self.type == "BUY") != (Decimal(self.amount) < 0):
            raise ValueError("amount must be negative on a BUY and positive on a SELL")
        return self


class Point(Strict):
    """What an account was worth at the end of a past day (revision 3). Picsou creates the day,
    or corrects the point it had worked out; a statement the member typed is never touched."""

    date: Annotated[IsoDate, AfterValidator(_past)]  # today's point is the account's `balance`
    balance: Amount
    # What the content had cost by then, when the provider says: below zero on an overdrawn day alone.
    invested: Amount | None = None


class Account(Strict):
    """One account, its amounts in its own currency.

    `holdings=None` and `holdings=[]` are two things: None says the snapshot carries no
    positions for the account, `[]` that the account holds none any more and is emptied.

    A currency other than EUR is read on an account that is a balance alone: no positions, no
    operations, no past days. Picsou keeps the balance in its currency and converts it at its
    own rate of the day; without a rate it stores the balance and no point on the curve.
    """

    id: Id
    name: _text(100, utf16=True)
    type: AccountType
    currency: Annotated[str, AfterValidator(_currency)]
    balance: Amount
    cash: Unsigned | None = None
    holdings: list[Holding] | None = Field(default=None, max_length=MAX_HOLDINGS)
    transactions: list[Operation] | None = Field(default=None, max_length=MAX_OPERATIONS)
    # The day the account was opened, kept only when Picsou has none: the member's own stays.
    opened_at: Annotated[IsoDate, AfterValidator(_opened)] | None = None
    # Past days only. Left out, nothing stored is touched: absent never erases.
    history: list[Point] | None = Field(default=None, max_length=MAX_POINTS)

    @model_validator(mode="after")
    def _fits_its_type(self):
        if self.type != "CHECKING" and Decimal(self.balance) < 0:
            raise ValueError("balance must be greater than or equal to 0: only a CHECKING account is overdrawn")
        if self.currency != "EUR":
            if self.type in POSITION_TYPES:
                raise ValueError("currency must be EUR on an account that holds positions")
            for field, sent in (("transactions", self.transactions), ("history", self.history)):
                if sent is not None:
                    raise ValueError(f"{field} is only read on an account in EUR")
        _unique([point.date for point in self.history or []], "a history date must be unique in the account")
        if self.type != "CHECKING" and any(Decimal(point.balance) < 0 for point in self.history or []):
            raise ValueError("a history balance must be greater than or equal to 0")
        for point in self.history or []:
            overdrawn = self.type == "CHECKING" and Decimal(point.balance) < 0
            if point.invested is not None and Decimal(point.invested) < 0 and not overdrawn:
                raise ValueError("invested must be greater than or equal to 0, except on an overdrawn CHECKING day")
        self._reads_its_operations()
        if self.cash is not None and (self.holdings is None or self.type not in POSITION_TYPES):
            raise ValueError("cash is only read with holdings, on an account that holds positions")
        if self.holdings is None:
            if self.type in INVESTMENT_TYPES:
                raise ValueError("holdings is required on this account type ([] when it holds nothing)")
            return self
        if self.holdings and self.type not in POSITION_TYPES:
            raise ValueError("holdings must be empty on this account type, which holds no positions")
        if self.type == "CRYPTO" and any(h.ticker is None for h in self.holdings):
            raise ValueError("ticker is required on a CRYPTO account")
        _unique([h.id for h in self.holdings], "a position id must be unique in the account")
        # One line per instrument: a position is stored under its ticker, else its ISIN.
        stored = [(h.ticker or h.isin).upper() for h in self.holdings if h.ticker or h.isin]
        _unique(stored, "two positions of the account name the same instrument")
        # It is priced under its ISIN, else its ticker, which another position may give as the other.
        priced = [(h.isin or h.ticker).upper() for h in self.holdings if h.isin or h.ticker]
        _unique(priced, "two positions of the account name the same instrument")
        if abs(self._cost()) >= 10**12:
            raise ValueError("holdings cost more than 10^12 together: check averageBuyIn, quantity and pnl")
        return self

    def _reads_its_operations(self) -> None:
        """A cash account gives the operations of its cash. One that holds positions gives its
        trades, what its positions paid or cost, and the cash paid in or taken out."""
        holds_positions = self.type in POSITION_TYPES
        if self.transactions is not None and self.type not in CASH_TYPES and not holds_positions:
            raise ValueError("transactions is only read on a CHECKING or SAVINGS account, or on one that holds positions")
        _unique([o.external_id for o in self.transactions or []], "externalId must be unique in the account")
        held = {holding.id: holding for holding in self.holdings or []}
        for operation in self.transactions or []:
            trade = operation.type in TRADES
            if holds_positions and not trade and operation.type not in OF_A_POSITION | {"TRANSFER"}:
                raise ValueError("an operation must be TRANSFER, INTEREST, DIVIDEND, TAX, FEE, BUY or SELL "
                                 "on an account that holds positions")
            if trade and not holds_positions:
                raise ValueError("BUY and SELL are only read on an account that holds positions")
            if operation.holding_id is None:
                continue
            if not holds_positions:
                raise ValueError("holdingId is only read on an account that holds positions")
            position = held.get(operation.holding_id)
            if position is None:
                if self.type == "CRYPTO" and operation.ticker is None:
                    raise ValueError("ticker is required on a CRYPTO account")
                continue
            # The position says what the instrument is: an operation never names another one.
            if operation.isin is not None and operation.isin.upper() != (position.isin or "").upper():
                raise ValueError("an operation's isin must be the one of the position holdingId names")
            if operation.ticker is not None and operation.ticker != position.ticker:
                raise ValueError("an operation's ticker must be the one of the position holdingId names")

    def _cost(self) -> Decimal:
        """What the content cost, as Picsou works it out: the balance once a position gives no cost."""
        total = Decimal(self.cash or "0")
        for holding in self.holdings or []:
            if holding.pnl is not None:
                total += Decimal(holding.value) - Decimal(holding.pnl)
            elif holding.average_buy_in is not None:
                total += Decimal(holding.average_buy_in) * Decimal(holding.quantity)
            else:
                return Decimal(self.balance)
        return total

    def adds_up(self) -> bool:
        """Whether positions and cash make the balance, to a cent a position and 1.00 over the account."""
        if self.holdings is None or self.type not in POSITION_TYPES:
            return True
        total = sum((Decimal(h.value) for h in self.holdings), Decimal(self.cash or "0"))
        tolerance = min(Decimal("0.01") * max(len(self.holdings), 1), Decimal(1))
        return abs(total - Decimal(self.balance)) <= tolerance


class Snapshot(Strict):
    """What the connector read of a member's accounts, whole."""

    contract_version: Version  # required, as every field Picsou requires: nothing is defaulted
    # False when something could not be read: Picsou then writes nothing at all.
    snapshot_complete: bool
    accounts: list[Account] = Field(max_length=MAX_ACCOUNTS)

    @model_validator(mode="after")
    def _names_each_account_once(self):
        _unique([account.id for account in self.accounts], "an account id must be unique in the snapshot")
        held = [holding for account in self.accounts for holding in account.holdings or []]
        if sum((h.logo is not None) + (h.logo_dark is not None) for h in held) > MAX_LOGOS:
            raise ValueError(f"a snapshot carries at most {MAX_LOGOS} images: send the others another time")
        return self

    def refusal(self) -> str | None:
        """Why Picsou would answer PORTFOLIO_INCOMPLETE and write nothing, None when it would write."""
        if not self.snapshot_complete:
            return "the snapshot says it is incomplete"
        broken = next((account.id for account in self.accounts if not account.adds_up()), None)
        return broken and f"the positions and cash of account '{broken}' do not add up to its balance"


class SyncAnswer(Strict):
    """What /sync answers: the snapshot, and the session to store from now on."""

    session_state: str
    snapshot: Snapshot

    @model_validator(mode="after")
    def _fits(self):
        if not self.session_state.strip() or len(self.session_state.encode()) > MAX_SESSION_BYTES:
            raise ValueError(f"sessionState must be 1 to {MAX_SESSION_BYTES} bytes")
        if wire_size(self.snapshot.document()) > MAX_SNAPSHOT_BYTES:
            raise ValueError(f"the snapshot must be at most {MAX_SNAPSHOT_BYTES} bytes")
        return self


# --- the manifest ---------------------------------------------------------------


def _localized(limit: int) -> type[Strict]:
    """A text by language, English required: plain text, which Picsou renders itself."""
    text = _text(limit)
    others = {lang: (text | None, None) for lang in ("fr", "de", "es")}
    return create_model(f"Localized{limit}", __base__=Strict, en=(text, ...), **others)


Label, Description, Notice = _localized(60), _localized(200), _localized(500)


class FieldOption(Strict):
    value: _text(60)
    label: Label


class LoginField(Strict):
    """One field of the sign-in form. /initiate receives its value under `id`."""

    id: _matching("[a-z][a-zA-Z0-9]{0,29}", "must be 1 to 30 letters or digits, starting with a lowercase letter")
    type: Literal["text", "email", "password", "tel", "numeric", "select"]
    label: Label
    hint: Description | None = None
    required: bool | None = None
    min_length: Annotated[int, Field(ge=0, le=1000)] | None = None
    max_length: Annotated[int, Field(ge=1, le=1000)] | None = None
    options: list[FieldOption] | None = Field(default=None, max_length=30)

    @model_validator(mode="after")
    def _is_consistent(self):
        if None not in (self.min_length, self.max_length) and self.min_length > self.max_length:
            raise ValueError("minLength must not exceed maxLength")
        if (self.type == "select") == (not self.options):
            raise ValueError("options must hold 1 to 30 choices for a select, and none otherwise")
        _unique([option.value for option in self.options or []], "options must not repeat a value")
        least, most = 1 if self.min_length is None else self.min_length, self.max_length or 1000
        if not all(least <= len(option.value) <= most for option in self.options or []):
            raise ValueError("options must respect minLength and maxLength: the form would refuse the choice")
        return self


class SecondFactor(Strict):
    """A second step of the sign-in. Its `id` is what /initiate answers as `mfaType`."""

    id: _matching("[A-Z][A-Z0-9_]{0,29}", "must be 1 to 30 capital letters, digits or underscores")
    type: Literal["code", "app"]
    label: Label
    hint: Description | None = None
    length: Annotated[int, Field(ge=1, le=12)] | None = None
    numeric: bool | None = None


class Login(Strict):
    type: Literal["form"]
    notice: Notice | None = None
    fields: list[LoginField] = Field(min_length=1, max_length=6)
    second_factors: list[SecondFactor] | None = Field(default=None, max_length=4)

    @model_validator(mode="after")
    def _names_each_step_once(self):
        _unique([field.id for field in self.fields], "a field id must be unique in the form")
        _unique([factor.id for factor in self.second_factors or []], "a second factor id must be unique")
        return self


class Capabilities(Strict):
    transactions: bool | None = None
    logout: bool | None = None  # Picsou calls /logout when a member removes the connection
    unattended_sync: bool | None = None  # a scheduled sync may run with the stored session


class Timeouts(Strict):
    """How long Picsou waits for each call, in seconds."""

    initiate_seconds: Annotated[int, Field(ge=1, le=180)] | None = None
    complete_seconds: Annotated[int, Field(ge=1, le=300)] | None = None
    sync_seconds: Annotated[int, Field(ge=1, le=600)] | None = None


class Manifest(Strict):
    """What a connector says of itself at GET /manifest."""

    contract_version: Version  # required, as every field Picsou requires: nothing is defaulted
    name: _text(40)  # shown in the app and on the accounts; never the name of a built-in connector
    version: _text(20) | None = None
    description: Description | None = None
    category: Literal["banks", "investing", "cryptoAndWealth"]
    keywords: list[_text(30)] | None = Field(default=None, max_length=10)
    color: _matching("#[0-9a-fA-F]{6}", "must be a colour such as #0f766e") | None = None
    # The connector's own mark, `png_logo(bytes)`: Picsou stores it and serves it itself.
    logo: Logo | None = None
    logo_dark: Logo | None = None  # the same mark drawn for a dark background
    account_types: list[AccountType] = Field(min_length=1)
    login: Login
    capabilities: Capabilities | None = None
    timeouts: Timeouts | None = None

    @model_validator(mode="after")
    def _is_consistent(self):
        _unique(self.account_types, "accountTypes must name each account type once")
        if self.logo_dark is not None and self.logo is None:
            raise ValueError("logoDark is only read with logo")
        return self


# --- the sidecar's side ---------------------------------------------------------


def encode_session(state: dict[str, Any]) -> str:
    """A `sessionState` for what the connector needs at the next call (cookies, a token).

    Picsou stores it encrypted and hands it back as it is; it never reads it.
    """
    return base64.urlsafe_b64encode(json.dumps(state, separators=(",", ":")).encode()).decode()


def decode_session(session_state: str) -> dict[str, Any]:
    """The state `encode_session` wrote, or INVALID_SESSION_STATE for anything else."""
    try:
        state = json.loads(base64.b64decode(session_state, altchars=b"-_", validate=True))
    except (binascii.Error, ValueError, RecursionError):
        state = None
    if not isinstance(state, dict):
        raise error(INVALID_SESSION_STATE)
    return state


def create_connector_app(manifest: Manifest | dict | Path, *, log: logging.Logger, **create_app_kwargs) -> FastAPI:
    """`create_app`, with what the contract asks of every external connector.

    It serves `manifest` (a model, a dict, or the path of a JSON file) at GET /manifest,
    and refuses to start on one outside the contract. A malformed body is answered
    400 INVALID_DATA, and a failure the routes did not foresee 500 INTERNAL_ERROR.
    """
    if isinstance(manifest, Path):
        manifest = json.loads(manifest.read_bytes())
    elif isinstance(manifest, Manifest):
        manifest = manifest.document()  # checked again: an instance can be changed after it was read
    document = Manifest.read(manifest).document()
    if wire_size(document) > MAX_MANIFEST_BYTES:
        raise ValueError(f"the manifest must be at most {MAX_MANIFEST_BYTES} bytes")
    create_app_kwargs.setdefault("validation_detail", INVALID_DATA)
    create_app_kwargs.setdefault("request_log", (log, document["name"]))
    app = create_app(docs_url=None, redoc_url=None, **create_app_kwargs)

    @app.get("/manifest")
    async def serve_manifest() -> dict:
        return document

    # A middleware and not an exception handler: after a handler the server still logs the
    # exception whole, and its message may carry a URL, a login or a balance.
    @app.middleware("http")
    async def answer_an_unexpected_failure(request: Request, call_next):
        try:
            return await call_next(request)
        except Exception as exc:
            log.error("Unexpected failure error_type=%s", type(exc).__name__)
            return JSONResponse(status_code=STATUS[INTERNAL_ERROR], content={"detail": INTERNAL_ERROR})

    return app
