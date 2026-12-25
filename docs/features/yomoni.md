# Yomoni assurance-vie

> Last updated: 2026-12-22

Open **Sync -> Brokerage & Savings -> Yomoni** (or **Add account -> Brokerage & Savings -> Yomoni**)
and sign in with the email address and password used for the Yomoni customer
space. The first sync imports each supported contract as an assurance-vie
account. Subsequent syncs update its balance, net invested amount, paid-in
amount, scheduled payment and fund holdings. User edits to the account name and
opening date are preserved. Reconnecting with only previously deleted contracts returns
`NO_IMPORTABLE_CONTRACT` and does not create a new connection.

The connector supports Suravenir assurance-vie contracts with exactly one compartment, which must be active and
discretionary (`DISCRETIONARY` / `USED`). It fetches and checks the
entire portfolio before opening the financial import transaction or replacing any holdings.
An unsupported envelope or compartment returns `UNSUPPORTED_CONTRACT`, an
unfamiliar Cognito sign-in challenge returns `AUTH_CHALLENGE`, and an incomplete
or unreconciled portfolio returns `PORTFOLIO_INCOMPLETE`, leaving prior holdings
intact. Yomoni states a contract at two amounts, `amountEuros` and `estimatedAmountEuros`, the one its
own site shows. They part by the management fees accrued since the last deduction, and which one the
compartment and the supports carry is not documented. Each must therefore add up to one of the two,
within a cent per line; the account is worth the one its supports add up to (#1417). A `WARN` names the
part that adds up to neither, without amounts. Operations and historical provider balance series are outside this first
version.

Picsou stores only the AES-256-GCM encrypted Cognito refresh token for the
member (never the password), together with `status`, `last_synced_at` and a
session `revision` that fences stale syncs against concurrent reconnects or
disconnects. On resync a changed, nonblank refresh token is encrypted and saved
against the current member and revision before reading the portfolio. This advances
the revision without changing the last successful sync time. If the read fails or
the account write rolls back, the next sync can use the replacement. An omitted or
blank replacement leaves the stored token alone.

Sync All, scheduled member syncs and MCP `get_sync_status` read the
same connection. Transient failures mark `ERROR` while keeping the stored token
for retry. A revoked or unreadable refresh token marks `REAUTH_REQUIRED` and
prompts the member to sign in again on the Yomoni tab. Disconnecting forgets the
local token and keeps imported accounts. Deleting the last linked account also
removes the connection.

The [implementation proposal](../decisions/2026-12-03-yomoni-sync.md) links the
account-holder investigation and describes the live acceptance check.
