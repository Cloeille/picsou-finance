# Feature: Favourite accounts on the dashboard

> Last updated: 2026-11-30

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

- Account page header: a "Pin to dashboard" outline toggle button (`PinToDashboardButton`,
  `aria-pressed`, filled star when pinned).
- Dashboard: `FavouriteAccounts` renders one card per pinned account between the wealth hero and
  the charts, in the account list order, linked to the account page. Each card shows the balance
  in the account's currency and, for an account the dashboard marks `hasHoldings`, the PnL over
  the selected range (`/history/pnl` for that one account, live PnL for `ALL`, a dash when
  unknown). No pinned account, no section.

## Known limits

- The cards read `GET /api/accounts`, which leaves hidden accounts out: hiding a pinned account
  removes its card until it is shown again.
- No reordering of the cards apart from the account list order (`orderAccountsForList`: manual
  positions first, then creation order).
- The balance shows in the account's own currency, the performance line in the reference
  currency, like the account page.
