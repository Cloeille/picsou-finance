# Feature: Price alias (a line follows another instrument's price)

> Last updated: 2026-12-25

## Context

Some lines a bank reports have no price of their own anywhere while they track a listed
instrument one to one: loyalty-bonus shares quoted under their own ISIN (registered shares with a
"prime de fidélité"), an unquoted fund share class next to a quoted one, a delisted share replaced
by its successor. No price source knows them, so the reconstructed securities history had no
price to replay them with: they were missing from every past day, then appeared at once on the
sync day.

## How it works

- **Data.** `price_alias (member_id, ticker, target)`, unique on `(member_id, ticker)`, both keys
  upper-cased; PostgreSQL `V167__price_alias.sql`, SQLite `V14__price_alias.sql`. Keyed like
  `holding_classification`: per member and per line key (ticker or ISIN), so it outlives resyncs
  (`account_holding` rows are replaced from each snapshot) and applies on every account.
  `ticker` is as wide as `account_holding.ticker` (100); a line cannot follow itself
  (`ck_price_alias_not_itself`).
- **One hop.** A line reads its target's own prices, never the price the target would follow in
  turn. Chains are refused when saving: a target that follows another price, or a line that is
  itself followed, is a 400. So two-line cycles cannot be stored either.
- **API.** `GET /api/accounts/{id}/holdings/{ticker}/price-alias` answers
  `{ticker, target?, editable}`: the owner's alias (the one that values the account) and whether
  the caller is the owner. A co-owner only reads the alias of a line the shared account holds
  (404 otherwise), so the owner's member-wide aliases cannot be probed through a shared account.
  `PUT` with `{target}` (owner only) sets it in one upsert; a blank or null target removes it
  (there is no DELETE route, as for the classification). A blank line ticker or one over 100
  characters, and following itself, are a 400; a malformed target (letters, digits, `.`, `-`,
  `=`, `^`, 30 characters at most) is a 422.
- **Prices of the target.** Saving an alias first fetches the target's daily prices from the
  line's first ledger row (a year at least), outside the transaction: by ISIN for an ISIN (Yahoo
  refuses ISINs; stored under the ISIN, #702), by ticker otherwise. The Fortuneo and IBKR
  backfills add the targets of the lines they import, from the line's first operation (its first
  trade for IBKR), the market backfill splits ISINs from tickers the same way, and the startup
  backfill includes every alias target.
- **History.** `reconstruct::securities` reads, for each line with an alias, the target's daily
  prices on the days the line has no price of its own (an own price always wins). A traded line
  is valued with the positions. A line the trades never move (loyalty-bonus shares attributed,
  shares transferred in), which #1032 counts at the bank's value, counts instead today's shares
  at the followed price each day, from the first day the data shows it held: its first own
  ledger row (the grant), else the day the holding was first stored (in the application time
  zone). Never from another instrument's first trade, which would backdate a 2025 grant to an
  account's 2021 days. A connector that rewrites its holdings at each sync moves that stored day
  to its last sync, so without a grant row the line is drawn late rather than early. A day
  without the followed price is not drawn, like a day a held position has no price. The replay
  starts at the account's first trade: on an account without any purchase or sale it does not
  run, and the line is not drawn in the past.
- **Rebuild.** The reconstruction only fills holes, so a new alias would never reach the days
  already drawn. Saving or removing an alias runs `reconstruct::rebuild_securities_history` on the
  member's synced PEA / securities accounts that hold or traded the line (a line sold or
  converted since included). It only rewrites the rows a reconstruction wrote: a DERIVED row
  stored after its own day. A bank sync and the daily job write the day they run, and their rows
  count the cash the securities replay cannot see, so they stay, like MANUAL rows. Over the
  replay's window (first trade to the day before the anchor), a reconstructed row on a replayed
  day takes the new figures, one on a day the replay no longer draws is removed (the next sync's
  reconstruction fills it again once it can) unless the day is left out for another reason than a
  missing price (a day worth its cash alone that is not proven, orders that contradict the stored
  prices: it keeps its figure, even one drawn with the instrument followed before), and an empty day is filled. Rows before the first
  trade are outside the window. A replay that cannot run (no trade it accepts, no price at all)
  changes nothing. One savepoint per account; a failure is logged and leaves that account
  unchanged, the alias stays saved.

- **Lines that keep the history undrawn (#1513).** `GET /api/accounts/{id}/history-gaps` (owner
  or co-owner, who both see the curve; 404 otherwise) answers `[{ticker, name?, from, to}]`: the
  lines whose missing prices keep a synced PEA's or securities account's past days undrawn, oldest
  period first. A pushed account (`ext_` prefix) has none: its past is what its source states. Computed on each read by `reconstruct::unpriced_lines`, which replays the trades
  against the stored prices up to the latest stored day, as the rebuild after an alias does, with
  every rate at one (amounts are thrown away): it asks no provider and writes nothing. It reads the
  account's known cash as the rebuild does: on an emptied account whose cash is known, the shares
  that left without a trade are taken off, and a line is not named for days on which it had no
  others. With its
  `gaps` flag set, the replay records each day's held lines without a price. Each line's last
  price is read under the exact tickers the replay reads, the line's spellings in the trades and
  holdings and the instrument it follows, so the `(ticker, date)` index serves it. A long gap is at
  least 45 days and three times the line's usual gap between prices, the median one. A run of
  such days blocks when the line, or the instrument it follows, never had a price, when its prices
  stopped before the run's end a long gap before the latest stored day (a delisted share), or when
  the run itself lasts a long gap (a source that starts late, a long suspension). A weekend, a
  holiday, a missed quote, a short outage, a fund still priced once a month or a quarter, or the
  weekend before a latest stored day whose prices are not in yet, are never named. The days they leave
  undrawn are cut from the periods, as are the days a row is stored on and those left out because
  the orders of a line contradict its stored prices ([Fortuneo](./fortuneo.md), balance history):
  the prices are there, and following another one would not draw them. A line without
  any price of its own whose orders contradict the instrument it follows is listed as one without a
  price, however short the holding: that choice can be corrected. Both kinds of days still count in a
  run's length but do not break it.
  A fund priced less than once in five days hides no other line: the days it shares with a blocking
  line are listed for that line, though the fund alone leaves most of them undrawn.
  Known limits: a line whose prices stopped is only named 45 days later, or three of its usual gaps
  if longer, and a daily one hides until then the days it shares with a blocking line; a line sold
  on a Monday and not priced since the Friday can be named for that weekend if no other line was
  held; the days a rarely priced fund leaves undrawn stay empty once the other lines are settled,
  and the fund is not named (nor is a line made to follow such a fund, unless it once had daily
  prices of its own and the fund's are more than 45 days apart). The message shown to the owner
  then says that no long period without a price is left to report, and that a day on which a
  held line has no price stays empty; after a reload, or for a co-owner, nothing is shown.
  On an emptied account whose cash is known, the days whose only shares left without a trade stay
  empty without a word, since following a price would not draw them; a sale not imported yet counts
  as such a departure until it is. A sold line whose orders contradict the instrument it follows is
  not listed for days already drawn, which are not empty: after a reload, the page offers no field
  to correct that choice.
  Every blocking line of a day is named, so following one price never leaves the curve empty for
  another blocking line without a word. The account page shows them under the summary with why the curve starts
  late, in the four locales, and for the owner a "Follows the price of" field per line: saving it
  rebuilds the history (above) and refreshes the list. A line settled that way keeps its field for
  the rest of the visit, since a sold line has no holding panel to correct it from. Nothing is
  estimated. Not reflected: the days left out for contradicting orders, which only the server log
  of a rebuild (or at debug level) explains; a rebuild that fails for want of an FX rate (logged) leaves the days
  undrawn while the line is no longer listed.
- **Charts.** The panel sends the account ID and line ticker as optional `accountId` and
  `line` parameters on `GET /api/prices/{ticker}/history` and `/intraday`. It requests the
  ISIN when available. Daily prices for an aliased line use the requested instrument first,
  then the verified holding’s ticker, then the alias target. The chart follows a single hop.
  Borrowed points carry `followed`, which the panel uses to credit the source below the curve.
  Saving or removing an alias refreshes that curve. Demo mode uses in-memory aliases.
- **Access.** Both routes check read access, the holding and its owner's alias together.
  A named line must belong to the account and match the requested ticker or ISIN. Without
  a line, only tickers held under that key can supply an alias. Without an account the
  instrument keeps its own prices. A malformed account ID returns 400 and an unreadable
  account returns 404.
- **Intraday.** For a verified alias, request the held ticker’s hourly prices even when the
  panel uses the ISIN, including before the first daily backfill. An ISIN with no hourly
  provider skips that request. A daily quote under either key keeps the markets-closed
  view when the ticker has no hourly prices. An unpriced ticker can cost one more
  provider request to fetch the target's hourly prices.
- **Classification.** Axis by axis, a sector or a country the line's own profile does not give
  is taken from the followed instrument's profile when a provider placed that one there: key and
  look-through in the [diversification](./portfolio-diversification.md), and the inferred values
  of the classification editor, which names the instrument on the axis it gave
  (`inferredSectorFrom`, `inferredCountryFrom`; for a co-owner, only on a line the account holds). It stays automatic:
  nothing is written to `holding_classification`, and a manual classification wins. The wealth
  pyramid reads no profile, so the line's tier is unchanged. The weekly and on-demand profile
  refreshes include every alias target.
- **Security insight.** The position panel's "Kind" and composition: a line whose own insight
  is `UNKNOWN` without a composition shows the followed instrument's, named after the kind
  ([security insight](./security-insight.md)).
- **Dividends.** A line without a dividend history of its own is forecast with the followed
  instrument's dividend per share times its quantity, one to one; the weekly history pass
  includes every alias target, an ISIN asked under its symbol
  ([dividend forecast](./dividend-forecast.md)). The +10 % loyalty bonus is not modelled.
- **Logo.** A line without a stored mark shows the followed instrument's
  ([holding logos](./holding-logos.md)), one hop, its own mark winning. The logo pass includes
  the priced alias targets; an ISIN target is resolved to the symbol that quotes it (OpenFIGI,
  then Yahoo) and its mark stored under the ISIN.
- **UI.** On the holding detail panel of a PEA or securities line, behind its folded "Advanced"
  section (few lines need it), a "Follows the price of" field (Astryx `TextInput`, ISIN or ticker,
  one-to-one hint), in the four locales; read-only for a co-owner (`editable: false`), locked while
  a save runs, with a retry when the alias cannot be loaded and a save error on the field itself
  (marked invalid and described by the message, which Astryx announces). Demo mode keeps aliases
  in memory.

## Out of scope

- **Which accounts borrow.** The diversification and the classification editor read aliases on
  equity-tier accounts only (the breakdown covers no other). The dividend forecast reads them on
  the investment and employee-savings accounts it forecasts. The logo, the kind and the chart
  follow the alias wherever the line is, like the price itself.
- **Aliases of lines sold since.** An alias outlives its line on purpose (resyncs replace the
  holdings), so its target stays in the profile, logo and dividend passes until it is removed.
- **Delay after saving.** Saving an alias fetches the target's prices at once. Its profile,
  logo and dividend history come with the next passes (logos hourly, profiles and dividends
  weekly); the analysis page's manual profile refresh brings the profile sooner.

- **Live valuation**: unchanged; so is the unit price above the chart and the positions table,
  which come from the line's value (for a synced line, the bank's). A synced line keeps the bank's own value (#690); a line with no
  quote and no bank value is not yet priced through its alias (valuation reads quotes through
  `PriceRead` without the member's aliases; a follow-up).
- A ratio other than one to one, and detecting loyalty-bonus lines automatically.
- Removing an alias on an account where nothing else has a price leaves the days it drew: with no
  price at all, the replay cannot run, so it changes nothing.

## Tests

- `tests/integration/accounts/holdings.rs`: storage (upper-cased, blank target clears), refusals
  (itself and a blank or over-long line ticker 400, malformed target 422, chains 400), a co-owner
  reads the owner's alias but cannot set it, and cannot read an alias of a line the shared
  account does not hold.
- `tests/integration/ledger/reconstruct.rs`: a line without a price of its own follows its alias,
  its own price still wins; an untraded line follows its alias instead of dropping out; setting an
  alias rebuilds the replayed days and keeps a MANUAL row; the bank's own daily rows are never
  overwritten, a reconstructed row on a day without a price goes, rows before the first trade
  stay; removing an alias removes the days it drew; a line sold since is rebuilt; a rebuild that
  draws nothing changes nothing; a trade without a quantity changes nothing.
- `tests/integration/accounts/history_gaps.rs`: each unpriced line named with its period, weekends,
  a holiday and an overlap included; a co-owner reads them, a stranger gets a 404; a checking,
  manual or pushed account has none; following a price clears the line and draws its days, the other line
  still named; no price at all still names the line; prices that start late are named, a later two-week outage
  is not; a daily line whose prices stopped is named from 45 days on, a monthly or quarterly fund
  with an older last price is not, and does not hide a line without a source, nor does a monthly
  fund still priced; an emptied account with known cash does not name a line that left without a
  trade; 40 lines over four years in one read.
  `ledger::reconstruct::gaps` unit tests: a weekend, a missed quote or a monthly price is no gap,
  a long run is named though priced later, a run within the usual gap or a short outage is not,
  the usual gap is the median, a holiday is cut from a period, a delisting blocks from then, even
  sold soon after, while the weekend before a latest stored day not priced yet does not, every
  line of an overlap is named however brief, stored days are not listed and do not break a gap.
- `tests/integration/accounts/price_alias_chart.rs`: a followed line charts the target's daily
  prices, its own price winning, and a request without `accountId` keeps the own prices; asked by
  ISIN, the alias of the line's ticker applies, and two tickers sharing an ISIN each draw their
  own by `line`, a line the account does not hold none; a co-owner charts the owner's alias only for a line the account holds,
  a stranger gets a 404, a malformed `accountId` a 400; the hourly series of a line without one
  is the target's.
- `tests/integration/accounts/price_alias_profile.rs`: classification and logo through the
  alias (see the diversification note); `tests/integration/market/instrument_logos.rs`: alias
  targets among the logo candidates, an ISIN target's mark stored under the ISIN.
- `HoldingClassificationModal.test.tsx`: the hints name the followed instrument.
- `tests/integration/wealth/dividends.rs`: a line without a history forecast with the followed
  dividend, its own history winning; the history pass covers alias targets and asks Yahoo for an
  ISIN's symbol.
- `frontend/src/features/accounts/api.test.ts` (the chart requests name the line),
  `frontend/src/components/shared/HoldingPriceAliasField.test.tsx`, `HoldingDetailSheet.test.tsx`
  (the panel sends its account, names the followed instrument under the curve in both modes,
  and omits the period change when the two endpoints use different instruments).
