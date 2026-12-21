# Feature: Security Insight (asset type + ETF composition)

> Last updated: 2026-12-21

## Context

The holding detail panel (`HoldingDetailSheet`) names a security's kind among the position's
facts ("Kind": ETF, share, crypto) and, for a fund, shows a **Composition** section: its companies,
countries and sectors. It answers "what am I actually holding?" without leaving the dashboard or
account page.

## How it works

The frontend opens the drawer and calls `GET /api/securities/{ticker}/insight?name=…`.
The endpoint also looks up any stored `security_profile.isin` for `ticker` and forwards it to
`get_insight`. The backend classifies the asset type, and for ETFs resolves the composition from
Boursorama + justETF, then caches the result in memory for a few days.

The position panel also sends `accountId` and `line`, the line shown. When that line follows
another instrument's price ([price alias](./price-alias.md), #1034, the owner's alias, checked
like the price chart's: a line the caller cannot read is a 404) and its own insight is `UNKNOWN`
without a composition, the endpoint answers the followed instrument's insight instead, one hop,
with `followed` naming it; the panel shows the kind as "Stock (from <instrument>)", and the
composition section starts with "Composition of <instrument>" under its title, composition or
not. The borrowed
answer is never cached under the line.

- **Type detection** — `SecurityInsightService.classify()`: crypto if the ticker is
  known to `CoinGeckoPriceProvider`; otherwise map Yahoo `meta.instrumentType`
  (`ETF`/`MUTUALFUND` → `ETF`, `EQUITY` → `STOCK`, `CRYPTOCURRENCY` → `CRYPTO`, else
  `UNKNOWN`). When `assetType` is `UNKNOWN` and an ISIN is known (or the ticker itself has ISIN
  shape, which Yahoo's chart endpoint rejects), `get_insight` still queries the ETF composition
  providers and upgrades `assetType` to `ETF` if a composition or fund facts come back. When
  that still leaves `UNKNOWN` and an ISIN is known (the line's own, or the ticker itself), the
  type is the `quoteType` Yahoo's search gives the listings it indexes under that ISIN, mapped the
  same way: a share held under its ISIN, or under a ticker Yahoo does not chart, is a `STOCK`.
  Only an ISIN whose check digit holds (`normalize_isin`) is searched, so a 12-character symbol
  is never taken for one. Yahoo files an exchange-traded commodity as `EQUITY` on some exchanges,
  so a fund type on any listing wins (an `ETF` without a composition), and `EQUITY` alone is
  believed only when a listing carries a sector, as a share's does; that sector travels with the
  insight (`listing_sector`, not serialised) for the profile refresh. Otherwise the type stays
  `UNKNOWN`.
- **Composition** — the service iterates the registered `EtfCompositionProvider`s; the
  first whose `supports(ticker, name)` matches and whose `fetch(...)` returns a
  composition with **any** data supplies the breakdown, while fund facts come from whichever
  provider supplies them. When a synthetic ETF (`replication = SYNTHETIC`) receives physical
  (non-swap) equity holdings from the primary provider — meaning the provider exposed its
  substitution/collateral basket rather than the tracked index — `resolve_composition` replaces
  the breakdown with the physical index proxy ETF (`fetch_index_proxy`, restricted to exact broad
  indices with neutral suffixes) or the secondary provider's index breakdown; if neither is
  available, the substitution basket is dropped with a warning and treated as unknown. Distinct raw
  labels mapping to the same canonical key are summed, while identical raw labels are never summed
  (known Boursorama collisions are disambiguated against justETF's top-4 or routed to `other`).
- **Cache** — `ConcurrentHashMap<uppercased-ticker, CachedInsight>` with a 3-day TTL
  (longer than `PriceService`, since composition changes slowly). `clearCache()` drops
  it; it is also lost on restart. The Rust cache holds at most 1,024 tickers: a new entry first
  sweeps the expired ones, then evicts the oldest. An `UNKNOWN` response with no composition
  obtained while the instrument-type provider is in a rate-limit cooldown is skipped from the cache
  so it retries once the cooldown clears.

### The Boursorama provider

`BoursoramaCompositionProvider` is the only composition adapter. It resolves a security
by **ticker** and parses all three breakdowns from Boursorama's public, server-rendered
tracker pages — no authentication, no JS execution. Two steps:

1. **Symbol resolution** — `GET /recherche/?query={bareTicker}` returns a `302` whose
   `Location: /cours/{SYMBOL}/` header carries Boursorama's internal symbol
   (e.g. `NQSE` → `1zNQSE`). The redirect is **not** followed; the `Location` is read
   directly. The exchange suffix is stripped first (`PUST.PA` → `PUST`).
2. **Composition fetch + parse** — `GET /bourse/trackers/cours/composition/{SYMBOL}/`
   (with `/bourse/opcvm/cours/composition/{SYMBOL}/` as a fallback for funds). The first
   page that actually contains `amChartData` is parsed:
   - **Countries** ← inline amCharts JSON block with `"id":"regional"`, field
     `amChartData`: `[{"name":"Etats-Unis","value":97.25}, …]`.
   - **Sectors** ← inline amCharts JSON block with `"id":"sector"`.
   - **Companies** ← HTML table `c-table-gauge`: the header cell is the holding name,
     `data-gauge-current-step` is the weight %. Top 10 rows; swap lines filtered.
   - **asOf** ← `"Date du portefeuille : DD/MM/YYYY"`; **source** = `"Boursorama"`.

Anything that goes wrong (no symbol, no page, malformed JSON) is swallowed and surfaces
upstream as "composition unavailable" — the provider never throws.

### Label i18n (sectors + countries translated)

Boursorama's labels are French. To keep the API locale-agnostic:

- The **backend normalises** French labels to **stable keys** in `WeightedSlice.label`
  via `BoursoramaLabels.sectorKey()` / `countryKey()` (e.g. `"Technologie"` →
  `technology`, `"Etats-Unis"` → `US`). An **unmapped** label is passed through
  **verbatim** (the raw French string), so a slice is never blank.
- The **frontend translates** those keys through react-i18next under
  `holdings.insight.sectorNames.*` and `holdings.insight.countryNames.*`, with the
  received value as the **fallback** when no key exists (so passthrough French still
  renders). **Company names are real names, not keys**, and are always rendered verbatim.

### Key files

Backend:
- `backend-rs/src/accounts/security.rs` — `GET /api/securities/{ticker}/insight`, optional `name` query param. Not member-scoped (market data, like `PriceController`).
- `backend-rs/src/accounts/security.rs` — type classification, provider orchestration, in-memory cache. No aggregation (providers return pre-aggregated data).
- `backend-rs/src/accounts/analysis/seams.rs` — port: `supports(ticker, name)` + `fetch(ticker, name) → Optional<EtfComposition>`.
- `backend-rs/src/market/boursorama.rs` — **the** composition adapter (symbol resolution → composition page → parse). WebClient with `followRedirect(false)` and a 16 MB in-memory limit.
- `backend-rs/src/market/boursorama.rs` — FR→key maps for ~11 sectors and the common countries; accent-insensitive normalisation; verbatim passthrough on miss.
- `backend-rs/src/market/yahoo.rs` — `getInstrumentType(ticker)` + `instrumentType` on the `Meta` record; `isin_listing(isin)` reads the search quotes' `quoteType` and sector for a line held under its ISIN.
- `backend-rs/src/accounts/security.rs`, `EtfComposition.java` (adds `source` + `asOf`), `WeightedSlice.java`.

Frontend:
- `frontend/src/components/ui/partition-bar.tsx` — partition-bar primitive (proportional flex segments).
- `frontend/src/components/shared/HoldingInsightSection.tsx` — the **Composition** section of a fund: three breakdowns (Companies / Countries / Sectors), with a **view toggle** (Astryx `SegmentedControl` named "View", default **line**) switching all three between two renderings sharing the same slice ramp (`sliceColor()`, the green `--slice-1..10` from the largest slice down, never cycled) and `OTHERS_SLICE_COLOR` (`style.backgroundColor`):
  - **block** — a responsive wrapping grid of proportional-fill cards (`minmax(8.5rem, 1fr)`), one per slice, showing the full label, tabular Ledger Ink percentage, and an `h-2` pill progress bar so 10+ countries/sectors stay legible inside the side drawer and on mobile.
  - **line** — a slim `PartitionBar` above a **wrapping legend** (swatch + label + %) for a compact overview.

  Both share the `Others` remainder; both translate country/sector keys (`labelNs`) and render company names verbatim. A `source · asOf` footnote sits below. View state is component-local (resets when the panel closes). A share, an unknown ticker and a fund still loading render nothing: most lines are shares, and a placeholder would only make the panel jump when it went away.
- `frontend/src/components/shared/HoldingDetailSheet.tsx` — reads the same query for the "Kind" fact, then renders `<HoldingInsightSection>` after the facts; gated on the panel being open.
- `frontend/src/features/accounts/api.ts` (`securityInsight`) and `frontend/src/features/accounts/hooks.ts` (`useSecurityInsight`).
- `frontend/src/i18n/locales/{en,fr}.json` — `holdings.insight.sectorNames` + `holdings.insight.countryNames` key maps.
- `frontend/src/demo/index.ts` — mock handlers for the demo holdings (stocks, crypto, and two ETFs whose countries/sectors use the same keys, `source: 'Boursorama'`).

### Flow

```
HoldingDetailSheet (open)
  → useSecurityInsight(ticker, name)
    → GET /api/securities/{ticker}/insight?name=…
       → SecurityInsightService.getInsight()
          ├─ cache hit (by uppercased ticker)? → return
          ├─ classify(): CoinGecko? → CRYPTO | Yahoo instrumentType → ETF/STOCK/CRYPTO/UNKNOWN
          ├─ if ETF: first supporting EtfCompositionProvider.fetch() → pre-aggregated EtfComposition
          │           └─ Boursorama: /recherche → 302 /cours/{SYMBOL}/ → composition page → parse
          └─ still UNKNOWN and an ISIN is known: Yahoo search quoteType of that ISIN's listing
       → cache + return SecurityInsightResponse
  → HoldingDetailSheet: the "Kind" fact (unless UNKNOWN)
  → HoldingInsightSection: for a fund, 3 breakdowns (line or block view, Others remainder, source/asOf)
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Yahoo `chart` for instrument type | Already called for prices, no auth | Yahoo `quoteSummary` (needs cookie + crumb) |
| Single Boursorama provider for composition | One source covers companies + countries + sectors, incl. country breakdown no free Yahoo endpoint exposes; same vendor already used for sync; server-rendered (no auth/crumb); works for synthetic ETFs | Per-issuer holdings files (broke in practice); Yahoo `quoteSummary` (no country, needs crumb, empty for synthetics) |
| Resolve by ticker, not fund name | The synced `name` is often just the ticker; ticker resolution sidesteps the issuer-name matching problem entirely | Issuer-name matching (the previous design's fatal flaw) |
| Provider returns pre-aggregated data | Boursorama is already aggregated; no backend grouping needed | Backend aggregating raw holdings |
| Backend normalises FR labels to keys; frontend translates | Locale-agnostic API; unchanged `WeightedSlice` shape | Translating in the backend; shipping raw French to the client |
| In-memory cache, 3-day TTL | Composition changes slowly; matches `PriceService` style | Persisting to DB |
| Frontend adds `Others` remainder | Bars stay honest about coverage (top-10 companies don't sum to 100) | Backend fabricating a 100% total |
| Block/line view toggle, default **line** | Line (stacked bar + wrapping legend) gives a compact overview, while block (wrapping proportional-fill cards) gives each country/sector/holding its own readable card without crushing small slices inside the detail drawer | Single-row labelled `PartitionBar` (crushed 10+ country breakdowns like MSCI World into 1-letter slivers) |

## Gotchas / Pitfalls

- **`name` is now vestigial.** The Boursorama provider resolves purely by ticker;
  `supports()` accepts any non-blank ticker and `fetch()` ignores `name`. The
  `/insight?name=…` query param and the port's `name` argument are retained for API
  stability and possible future providers, but nothing consumes `name` today. (The cache
  therefore keys on ticker alone, which is correct given `name` is unused.)
- **Bare-ticker resolution can, rarely, collide.** The exchange suffix is stripped before
  searching, so a bare ticker shared by two instruments could resolve to the wrong one.
  This fails soft (wrong-or-no composition → "unavailable"); ISIN-based disambiguation is
  a noted future enhancement (ISINs already arrive from sync + `OpenFigiIsinConverter`).
- **Synthetic ETFs have no company breakdown anywhere.** Their holdings table lists only
  the swap line (`TRS …` / `SWAP …`), which is filtered out, so companies is empty while
  countries + sectors (the index look-through) are still shown. This is **not**
  "unavailable".
- **"Unavailable" means all three breakdowns are empty** — typically when Boursorama has
  no composition page for the security. The frontend renders only non-empty bars, and the
  "Composition unavailable" note shows only for an ETF with a null composition.
- **French labels are normalised to keys**; unmapped sectors/countries fall back to the
  raw French string (never blank). Adding a country/sector means adding the key to both
  `BoursoramaLabels` and the two i18n locale files.
- **The amChart regex is greedy-safe but bracket-fragile**: the `[^\]]*` capture truncates
  the JSON array if a label contains a literal `]`; `readTree()` then throws and that
  breakdown comes back empty (fail-soft, acceptable).
- **The query is gated on the modal being open** (`enabled`), so it doesn't fire for every
  rendered (but closed) modal.
- **Shared composition math and slice palette:** `CompositionBar` computes `labelOf`, the `Others` remainder, and the `sliceColor()` / `OTHERS_SLICE_COLOR` assignments once and passes `items` to both `BlockView` (wrapping card grid) and `LineView` (`PartitionBar` + wrapping legend), applying CSS color values via `style={{ backgroundColor }}` (not `className`). The toggle drives all three breakdowns together via one component-local `view` state (resets on drawer close — per [ADR 2026-04-05](../decisions/2026-04-05-component-local-state-for-ui-filters.md)).
- **Demo mode keys on the exact path** (`GET /securities/{ticker}/insight`, query
  stripped); unmatched tickers fall through to `{}`, which the UI treats as "no insight"
  and renders nothing.

## Tests

- `BoursoramaLabelsTest` — FR→key mapping for sectors and countries, accent-insensitive
  normalisation, verbatim passthrough on an unmapped label.
- `BoursoramaCompositionProviderTest` — parsing against saved HTML fixtures: a physical
  ETF (NQSE — companies + countries + sectors + `asOf`) and a synthetic ETF (PUST — empty
  companies, countries + sectors present); symbol parsing from a redirect `Location`;
  exchange-suffix stripping; empty HTML → empty composition; non-numeric slice value
  skipped.
- `SecurityInsightServiceTest` — crypto/equity/unknown classification, ETF composition via
  the provider, null composition when no provider resolves data, non-ETF skips the
  provider, caching.
- `tests/integration/accounts/security.rs` — a share asked by its ISIN is a `STOCK` (a quote
  Yahoo does not index itself is ignored); an ISIN with a fund listing, or filed as `EQUITY`
  without a sector, is not.
- `HoldingInsightSection.test.tsx` — three breakdowns from a mock ETF composition, the `Others`
  remainder, country/sector key translation (with verbatim fallback), the **block/line view
  toggle** (three `PartitionBar`s in line view vs three card grids in block view, CSS palette
  colors applied via `style.backgroundColor`, clamping/zero-slice/tiny-remainder edge cases),
  nothing for a share, unavailable ETF note, empty-response no-render, nothing while loading.
  `HoldingDetailSheet.test.tsx` checks the "Kind" fact, asked for the line shown and naming the
  followed instrument.
- `tests/integration/accounts/price_alias_profile.rs` — a line whose own insight says nothing
  gets the followed instrument's with `followed`, only when the line is named, and an unreadable
  account is a 404.

## What builds on this

The portfolio-wide breakdown ([portfolio-diversification.md](./portfolio-diversification.md), 2026-08-13)
reuses this pipeline and adds two things it deliberately does not have:

- **Persistence.** The `ConcurrentHashMap` here is right for one user-initiated lookup and wrong
  for N of them on a page render, so `security_profile` stores what gets resolved and
  `SchedulerService` warms it weekly. This service keeps its own cache; merging the two is a
  separate change.
- **Equity coverage.** A `STOCK` gets no composition here. `EquityProfileProvider` answers its
  sector (Yahoo search) and country (the ISIN on the Boursorama quote page), merged field by
  field — deliberately unlike `resolveComposition`, which stops at the first provider with data.

`BoursoramaCompositionProvider` no longer owns its `WebClient`: symbol resolution moved to
`BoursoramaClient`, shared with the equity provider so a change at Boursorama is one repair.

## Links

- Related ADR: [ETF composition via Boursorama (single source)](../decisions/2026-06-01-etf-composition-via-boursorama.md)
- Superseded ADR: [ETF composition from issuer holdings files](../decisions/2026-05-31-etf-composition-issuer-holdings.md)
- Related: [Price service](./price-service.md), [Live prices (holdings)](./live-prices-holdings.md)
