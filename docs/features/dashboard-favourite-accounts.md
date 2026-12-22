# Feature: Favourite accounts on the dashboard

> Last updated: 2026-12-16

## Context

The dashboard shows instance-wide totals only. Someone who follows one account (a crypto wallet,
a PEA) had to open it to see how it is doing (#805). A member can now pin accounts, and each
pinned account gets a compact card on their dashboard.

## How it works

### Data model

`account_display_pref.dashboard_pinned` (`V160__account_dashboard_pinned.sql`, SQLite `V7`), on
the per-member display-pref row of [account-list-display.md](./account-list-display.md). Absence
of a row, or `FALSE`, means not pinned. Like `list_collapsed`, it is display-only: a pinned
account counts in every total exactly as before, and each viewer pins for themself, a shared
account included.

### Backend

- `PUT /api/accounts/{id}/pinned` `{ pinned: bool }`: the readable guard of
  `PUT /api/accounts/{id}/display`, same upsert, leaves `list_position` and `list_collapsed`
  untouched. Returns the viewer's `AccountResponse`.
- `AccountResponse.dashboardPinned` is serialized only when `true`, so every response recorded
  before the feature keeps its shape.

### Frontend

- Account page header: a "Pin to Home" entry in the page's "More actions" menu, "Unpin from Home"
  once pinned (`usePinToDashboardItem`, an error toast on failure). It was a star toggle of its
  own beside Edit, whose fill alone said whether the account was pinned.
- Home page: `FavouriteAccounts` renders one card per pinned visible account below the wealth,
  to-do and month cards, in the account list order, linked to the account page. Each card shows
  the live EUR valuation (`currentBalanceEur`, weighted by `sharePercent` for shared accounts,
  negative for loans) in the reference currency and, for an account the dashboard marks
  `hasHoldings`, the PnL over the page's period (`pnlFromDate`: `/history/pnl` for that one
  account from the period's first day, live PnL for `ALL`, a loading skeleton while fetching, a
  dash when unknown), followed by the period's name ("over 12 months"). The amount is in
  neutral ink, a loan's included: a debt being repaid is not an alarm, and the PnL keeps the
  gain and loss colours. Each card is an Astryx `ClickableCard`, one to three columns by the
  page's width. No pinned account, no section; on fetch failure, an error state with retry is
  shown.

## Known limits

- The cards read `GET /api/accounts`, which leaves hidden and soft-deleted accounts out: hiding or
  soft-deleting a pinned account removes its card until it is shown or restored again.
- No reordering of the cards apart from the account list order (`orderAccountsForList`: manual
  positions first, then creation order).
- Both the balance and the performance line display in the reference currency, matching the rest of
  the dashboard.
