# ADR: La Première Brique loans as the lines of one account

> Date: 2026-12-14
> Status: 🟡 Proposed

## Context

The first La Première Brique connector (#1107, decision 3 of issue #1045) wrote one
`CROWDFUNDING` account per loan and per subscription still collecting. A member holds dozens of
loans: on a live account, 48 accounts crowded the account list. Each account was valued at the
capital still owed against the amount invested, so every euro of capital repaid read as a loss.
The interest the loans pay is imported as the wallet's transactions (`revenus-capital`).

## Decision

One `CROWDFUNDING` account, `premiere_brique_loans`, holds a line (`account_holding`, quantity 1)
per project still owing capital and per subscription still collecting, written through
`sidecar::portfolio::write` as CORUM does. A line is a product (`OPERATION` or `RENTAL`) and a
project key, never the sidecar's loan id, which carries the collection date. A line is valued at
the capital still owed and costs the same (`average_buy_in`, `provider_pnl_eur` = 0): no gain, no
loss. The account's cost basis is its value. The wallet stays a `CHECKING` account. The next import migrates the accounts per loan: their history is copied into the loans account (one point a day, checked on yesterday), their goals follow, then they are deleted for good.

## Alternatives considered

### One account per loan (the first version)

- **Pros**: each loan has its own history and its own page.
- **Cons**: dozens of accounts; repaid capital reads as a loss.

### Lines with `provider_pnl_eur` = value − invested

- **Pros**: the CORUM convention, no schedule needed.
- **Cons**: the same loss on repaid capital, now in one account.

### Lines whose gain is the interest the schedule says was paid

- **Pros**: the line's P&L reads as what the loan earned.
- **Cons**: the generic line derives its cost as value − gain, which goes negative once the
  interest passes the capital still owed; capping it shrinks the gain as the capital comes back,
  and a repaid loan takes its gain with it when it leaves. The interest would also be counted
  twice next to the wallet's transactions.

## Reasoning

A member reads La Première Brique as one investment with many loans, which is what lines are for.
The generic line has no field for capital returned or interest received, so it says only what is
still out; what each loan earned needs a view of its own, with the schedule stored.

## Trade-offs accepted

- The account shows no gain: the interest is read from the wallet's transactions until the
  dedicated view exists.
- The accounts per loan are deleted for good, not soft-deleted: none is left to restore next to
  the loans account. A maintainer may prefer a soft delete with restore refused for them.
- Every `CROWDFUNDING` account now shows its lines on the account page (`HOLDING_ACCOUNT_TYPES`).

## Consequences

- `premiere_brique/portfolio.rs` builds the lines; `sync.rs` writes them and retires the old accounts.
- La Première Brique is never market priced (`NEVER_MARKET_PRICED`, `LPB-` in `is_fund_code`).
- Storing each loan and its schedule (with a migration), then a crowdfunding positions view
  (invested, capital returned, still owed, interest received, finished loans, upcoming
  instalments), are left to later changes.

## Supersedes

Decision 3 of issue #1045 (one account per loan), never written as an ADR.
