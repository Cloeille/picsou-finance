# Yomoni assurance-vie sync

> Date: 2026-12-03
>
> Status: Proposed

## Context

The [account holder's read-only investigation](https://github.com/Cloeille/picsou-finance/issues/894#issuecomment-7253399568)
confirmed Cognito authentication, token refresh and JSON portfolio reads for a
Suravenir assurance-vie contract in discretionary management. Other envelopes
appear in the web client. Their response shapes still need holder verification.

## Proposed first slice

- Implement the provider client in Rust. Use the ID token for portfolio reads
  and keep it in memory. Persist only the encrypted refresh token, scoped to
  the member. An expired or revoked refresh token requires a fresh login.
  A timeout or provider outage must preserve the stored session for retry.
- Import one account per supported contract using a stable provider contract
  identifier. Use the contract valuation for its balance and its net invested
  amount for performance. Map each support's ISIN, units, unit price and
  provider valuation to the corresponding holding fields.
- Reconcile the support valuations with their compartment and contract totals
  before replacing holdings. Follow the [CORUM Life reconciliation convention](./2026-11-05-corum-life-sync.md).
  An incomplete response must leave the last successful snapshot intact.
- Keep operations and historical balances for a later slice. Unsupported
  envelopes and authentication challenges need explicit handling before the
  connector can claim support for them.

## Acceptance checks

Exercise login, refresh, a repeated sync of the same contract, incomplete
holdings, and a revoked session using synthetic fixtures. Verify the persisted
account and holdings on SQLite and PostgreSQL. Verify that a failed read
preserves the prior portfolio and that retrying cannot duplicate it.

The maintainer requests a holder-run login and sync on the actual PR revision
and another run after review changes. Record the revision, outcome, field names
and counts. Keep credentials and account values out of the report.
