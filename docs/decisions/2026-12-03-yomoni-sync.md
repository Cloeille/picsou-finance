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

- Implement the provider client directly in Rust (`backend-rs/src/sync/yomoni`),
  using `YOMONI_COGNITO_URL` and `YOMONI_API_URL` overrides for wiremock tests.
  Authenticate via Cognito `InitiateAuth` (`Content-Type: application/x-amz-json-1.1`),
  keep the short-lived ID token in memory, and persist only the AES-256-GCM
  encrypted refresh token scoped to the member (`yomoni_connection`, PostgreSQL
  `V166` / SQLite `V13`). A revoked or unreadable refresh token transitions to
  `REAUTH_REQUIRED` and requires a fresh login; a timeout, rate limit, or
  incomplete portfolio marks `ERROR` and preserves the stored token for retry.
- Import one `ASSURANCE_VIE` account per supported contract keyed by
  `yomoni_life_<contractUuid>`. Follow the
  [CORUM Life valuation convention](./2026-11-05-corum-life-sync.md): treat
  synced Yomoni contracts as provider-valued (`amountEuros` as balance,
  `contributionWithdrawal` as `provider_invested_eur`), populate optional
  contract metadata (`openingDate`, `deposits`, `scheduledPayment`), and map
  each support's ISIN, label, units, NAV price, NAV date and EUR valuation to
  the corresponding holding fields.
- Reconcile support valuations against their compartment and contract totals
  (`lines_close`) and enforce ledger numeric bounds (`fits_ledger_amount`)
  before opening a write transaction. An incomplete response or unsupported
  contract leaves the last successful snapshot intact.
- Fence in-flight resyncs with a session revision under the member lock so a
  disconnect or newer login is never overwritten; serialize last-account
  deletion with the same member lock.
- Keep operations and historical balance backfill for a later slice. Unsupported
  envelopes, multi-compartment setups, and Cognito MFA challenges fail closed
  with explicit error codes until verified live by an account holder.

## Acceptance checks

Exercise login, refresh, repeated sync, user-edit preservation, incomplete
holdings, unsupported envelopes, rate limiting, revoked/corrupted sessions,
concurrent disconnect fencing, last-account deletion, MCP sync status and
SQLite writer-gate non-blocking using synthetic fixtures on SQLite and
PostgreSQL.

The maintainer requests a holder-run login and sync on the actual PR revision
and another run after review changes. Record the revision, outcome, field names
and counts. Keep credentials and account values out of the report.
