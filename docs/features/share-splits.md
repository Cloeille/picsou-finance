# Feature: Share splits

> Last updated: 2026-12-23

## Context

Yahoo adjusts its past prices for every later split, while a ledger keeps the quantities as they
were traded. Multiplying one by the other gives wrong past values (#1515). Picsou stores the splits
Yahoo publishes, so that both can be brought to the same basis.

**Only the reading and the storage exist so far. No amount is changed by them yet.**

## How it works

`market::splits` stores one row per split in `price_split` (a 1-for-25 reverse split is numerator 1,
denominator 25) and, in `price_split_check`, the period each ticker was read for. "No split" is
therefore told from "never asked", and a failed request is never read as "no split".

Splits come from two places:

- **The price backfill.** Its daily chart request also asks for `events=split`, at no extra request.
  The backfill of an ISIN priced through its Yahoo listing stores the splits of that answer under
  the ISIN, as its prices are.
- **A weekly pass**, Sunday at 04:45 (`weekly-splits`), for the tickers whose prices are already
  stored and are not asked again. It covers every ticker bought or sold outside crypto accounts,
  sold lines included, those received in an exchange or a conversion, and the instrument such a
  line follows through a price alias: at most 40 per
  pass, never read first (held before sold, and what a held line follows is held), then the
  longest unread. It stops at the first 429. The request starts the day before the month of the
  first trade, so the exact day stays local.

### Key files

- `backend-rs/src/market/splits.rs` — parsing, storage, weekly pass
- `backend-rs/src/market/yahoo.rs` — `historical_series_eur`, `listing_series_eur`, `split_history`
- `backend-rs/src/market/isin_prices.rs` — `daily_series`, the history of an ISIN with its splits
- `backend-rs/src/market/prices.rs` — `backfill_historical_prices`, `backfill_isin_history`
- `backend-rs/src/jobs/scheduler.rs` — `refresh_splits`

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Splits dated by Yahoo | Exact ratio and date | Ratio of the execution price to the stored price: a currency, pence, or the wrong listing gives one too |
| A contradiction marks the split `doubtful` | A changed or withdrawn event is never applied twice nor silently dropped | Taking the new ratio at its first reading: it may be a glitch |

## Gotchas / Pitfalls

- **Yahoo lists a split only when its date is inside the window asked**, but adjusts the prices
  whatever the window. Only a reading that runs up to today is recorded.
- **Yahoo files spin-offs as splits** (a ratio such as 1100 for 1000). The price is adjusted, the number
  of shares does not change.
- A stored split follows Yahoo, but a contradiction makes it doubtful: another ratio on its date,
  two readings in a row on different days that cover its date without listing it, or a single one
  that lists instead the same ratio within a month, or another ratio within five days. Only an
  event that reading brings, changes or brings back counts for another ratio: a neighbour listed as
  it was stored and trusted says nothing. A reading on a later day that lists it as stored, on the same date,
  clears the doubt. The day of a reading is the one its answer was received on, in the
  application's time zone. An answer received less than an hour before the last one recorded is
  ignored; an older one means the clock was set back.
- An event with the same ratio within five days of a stored one is the same event: the row takes
  the new date. The ratio decides, because a company can split and spin off in one week.
- A ticker of the coin registry is never read, whatever its account: Yahoo may list a company under
  the same symbol. A ticker learned as a coin loses its stored splits with its prices.
- A chart may start after the first trade (a share relisted under a new symbol). The period kept
  starts at its first trade day, and an older split is neither confirmed nor missed.
- The lines of accounts never priced from market quotes (`providers::NEVER_MARKET_PRICED`, synced
  Linxea contracts) are not read: their codes may be another company's symbol.
- An answer with an event that cannot be read (no date, a zero ratio), or whose list of splits is
  not an object, counts as no reading.
- Two events on one day are stored as one ratio, their product: the prices are adjusted for both.
  The same ratio listed twice that day counts once: 2:1, 1.1:1 and 2:1 give 2.2, not 4.4.
- Only the weekly pass asks for the whole period, so only it moves `last_pass_at`. A backfill of a
  few days must not make a ticker look freshly read.
- A reading that starts after the day of the previous one leaves a hole. A backfill keeps the period
  known before as it was. The weekly pass starts the period again from what it read when the line
  was first traded after its last reading, or it would never be read up to today. When it was
  traded before, a chart that starts after that reading is cut short: the period stays as it was. The backfill of an ISIN, the only
  reader of that key, starts it again when it covers as many days as the period known, or a year:
  a member's few days since a recent first trade do not replace a longer period. A chart whose
  first bar is after today is no reading.
- An event is dated on its exchange (`meta.gmtoffset`): a Sydney open is the day before in UTC.
- A line known only by its ISIN is not read by the weekly pass. Its price history goes through the
  Yahoo symbol of the ISIN (`isin_prices`): only the splits that answer lists are stored, for the
  days it covers, and none when justETF or Boursorama gave the history. An ISIN whose prices are
  already stored without a hole is not asked again, so its later splits are not read, nor are those
  of an answer that was not stored (no usable close, a failed write, a newer answer recorded first).

## Tests

- `backend-rs/tests/integration/market/splits.rs` — on PostgreSQL and SQLite, Yahoo stubbed

## Links

- [Price service](./price-service.md)
- [Missed scheduled jobs](./scheduler-catch-up.md)
