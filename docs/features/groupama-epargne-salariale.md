# Groupama Épargne Salariale PEE sync

> Last updated: 2026-12-16

## Scope

From Add account or Sync, choose **Groupama Épargne Salariale**. This read-only
connector imports each Plan d'épargne entreprise (PEE) as an `EMPLOYEE_SAVINGS`
account in EUR. It reads fund valuations and any absolute gains or losses shown
on the detailed statement. Retirement plans, unlock dates, contributions and
transactions are outside its scope.

## Authentication and refresh

The Chromium service `groupama-es-auth` opens the [saver login](https://www.gestion-epargne-salariale.fr/groupama-es/espace-client/fr/identification/authentification.html).
The portal handles reCAPTCHA. An interactive challenge or an enrolment step can
prevent sign-in. The connector never resubmits credentials automatically.

A login can succeed directly or require a 4–8 digit code. Each pending attempt
belongs to the member who started it and expires after ten minutes, including
retries. Two browser slots hold logins. A separate slot serves portfolio reads
so abandoned challenges cannot block scheduled imports. Use one process and
one replica because the pending browsers live in memory.

Picsou encrypts the portal cookies scoped to the statement in `sidecar_session`.
It never saves the password or the confirmation code. Signing in queues the
first import. Manual and [scheduled syncs](scheduler-catch-up.md) each use the
stored session once. When the portal ends it, the member signs in again.
Disconnecting invalidates pending challenges and removes the session. Previously
imported accounts remain visible. Deleting the last linked account also
disconnects the session.

## Valuation and identity

The parser reads the plan total separately from its nested fund table.
Every supported plan must reconcile within EUR 0.05. An explicitly empty plan
can have a zero balance. An empty response, duplicate identifiers, ambiguous
amounts or mismatched totals fail the import. The shared `SavingsImport` checks
the whole response before writing accounts, holdings and daily snapshots in one
transaction. An omitted plan keeps its last known balance.

The statement gives each fund's total value. The ledger stores it in
`provider_value_eur`, keeps the unit price and average buy-in unset and uses
zero as the required quantity field for unreported units. The UI shows
unavailable units and no public quote. An absolute gain supplies a cost basis
through the provider valuation. A percentage alone leaves the gain unknown.

A member has one Groupama session. The account key uses the plan label with
case, spacing, apostrophes and PEE punctuation normalized. A renamed plan can
create another account, and a different login with the same plan label can
reuse the account. The connector cannot infer transfers or closures. Fund
keys use the support link's id when present, otherwise the fund label.
Neither key includes the customer number. Internal `GES-` identifiers stay
out of market price and security lookup requests.

## Running and testing

Enable the `groupama-es` Compose profile with the shared `APP_SIDECAR_API_KEY`.
For a local build, use the shared Chromium image and set `GROUPAMA_ES_AUTH_URL`
to the sidecar's loopback address (the dev default is `http://127.0.0.1:8021`).
The [API contract](../../backend-rs/docs/API.md) lists the five member routes.
Migrations V179 (PostgreSQL) and V26 (SQLite) allow Groupama sessions and
their error codes while disallowing stored credentials.

Run `make test-sidecar SIDECAR=groupama-es-auth` for synthetic browser tests
and `make integration-backend TEST=connectors::groupama_es` with each of
`DB=sqlite` and `DB=postgres`. Verify privately that a real PEE matches the
portal, that refreshing it creates no duplicates and that expiry requests a
new login. Keep credentials, cookies, financial information and captures out
of fixtures, logs and pull requests.
