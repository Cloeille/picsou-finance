# Yomoni assurance-vie

> Last updated: 2026-12-12

Open **Sync -> Brokerage & Savings -> Yomoni** (or **Add account -> Brokerage & Savings -> Yomoni**)
and sign in with the email address and password used for the Yomoni customer
space. The first sync imports each supported contract as an assurance-vie
account. Subsequent syncs update its balance, net invested amount, paid-in
amount, scheduled payment and fund holdings. User edits to the account name and
opening date are preserved. Reconnecting with only previously deleted contracts returns
`NO_IMPORTABLE_CONTRACT` and does not create a new connection.

The connector supports Suravenir assurance-vie contracts with exactly one compartment, which must be active and
discretionary (`DISCRETIONARY` / `USED`). It fetches and checks the
entire portfolio before opening a write transaction or replacing any holdings.
An unsupported envelope or compartment returns `UNSUPPORTED_CONTRACT`, an
unfamiliar Cognito sign-in challenge returns `AUTH_CHALLENGE`, and an incomplete
or unreconciled portfolio returns `PORTFOLIO_INCOMPLETE`, leaving prior holdings
intact. Operations are outside this version.

## Balance history

Each sync also reads the compartment's daily series,
`GET /users/{userId}/patrimoine/enveloppes/{contractId}/compartiments/{compartmentId}/positions`,
the one the Yomoni customer space charts. `userId` is the ID token's `custom:yomoni_id` claim
(else `sub`), read without checking the signature, as the customer space does; Yomoni checks the
token on the call. A point is `{date, montantEuros, montantEstimeEuros, sommeApport,
sommeRetrait, sommeApportRetrait}`. Picsou takes the customer space's rule for the value
(`montantEstimeEuros`, else `montantEuros`) and `sommeApportRetrait` as the net invested amount,
the same pair as the live contract (`amountEuros` against `contributionWithdrawal`).

- A past day the account has no snapshot for is added as a `DERIVED` snapshot. A day that already
  has one (an earlier sync, the daily job, a hand-typed figure) is never replaced, and today
  stays the live sync's. Repeated syncs add only the missing days.
- The series is all or nothing: an unreadable date (`YYYY-MM-DD`, or a date-time on that day),
  a duplicate date, a missing value or net invested, a negative value or an out-of-range amount
  refuses it.
- A missing user id, a failed read or a refused series never fails the sync: the cause is logged
  (no amount, no identifier), the contract is written without history, and the next sync tries
  again.

Picsou stores only the AES-256-GCM encrypted Cognito refresh token for the
member (never the password), together with `status`, `last_synced_at` and a
session `revision` that fences stale syncs against concurrent reconnects or
disconnects. Sync All, scheduled member syncs and MCP `get_sync_status` read the
same connection. Transient failures mark `ERROR` while keeping the stored token
for retry; a revoked or unreadable refresh token marks `REAUTH_REQUIRED` and
prompts the member to sign in again on the Yomoni tab. Disconnecting forgets the
local token and keeps imported accounts. Deleting the last linked account also
removes the connection.

The [implementation proposal](../decisions/2026-12-03-yomoni-sync.md) links the
account-holder investigation and describes the live acceptance check.

Key files: `backend-rs/src/sync/yomoni/client.rs` (Cognito, portfolio reads, reconciliation),
`backend-rs/src/sync/yomoni/history.rs` (user id, balance series),
`backend-rs/src/sync/yomoni/mod.rs` (routes, session, writes). Tests:
`backend-rs/src/sync/yomoni/client/tests.rs`, `backend-rs/src/sync/yomoni/history/tests.rs` and
`backend-rs/tests/integration/sync/yomoni.rs`.
