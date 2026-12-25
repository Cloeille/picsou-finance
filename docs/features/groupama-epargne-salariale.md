# Groupama Épargne Salariale PEE sync

> Last updated: 2026-12-25

**Unverified connector.** The sign-in and import tests use a simulated portal.
A saver still needs to confirm the flow on a real Groupama account.

## Scope

From Add account or Connections, choose **Groupama Épargne Salariale**. This read-only
connector imports each Plan d'épargne entreprise (PEE) as an `EMPLOYEE_SAVINGS`
account in EUR. It reads fund valuations and any absolute gains or losses shown
on the detailed statement. Retirement plans, unlock dates, contributions and
transactions are outside its scope.
The [snapshot hook](snapshot-hook.md) reserves the full provider name for this
connector. The shorter name `Groupama` remains available for other sources.

## Authentication and refresh

The Chromium service `groupama-es-auth` opens the [saver login](https://www.gestion-epargne-salariale.fr/groupama-es/espace-client/fr/identification/authentification.html).
The portal handles reCAPTCHA. An interactive challenge or an enrolment step can
prevent sign-in. The connector never resubmits credentials automatically.

A login can succeed directly or require a 4–8 digit code. Each pending attempt
belongs to the member who started it and expires after ten minutes, including
retries. Replacing an attempt or disconnecting asks the service to close the
matching browser. A failed cleanup falls back to the original expiry.
Two browser slots hold logins. A separate slot serves portfolio reads
so abandoned challenges cannot block scheduled imports. Use one process and
one replica because the pending browsers live in memory.

Picsou encrypts the statement cookies and customer reference in `sidecar_session`.
It never saves the password or the confirmation code. Signing in queues the
first import. Manual and [scheduled syncs](scheduler-catch-up.md) each use the
stored session once. When the portal ends it, the member signs in again.
Disconnecting invalidates pending challenges and removes the session. Previously
imported accounts remain visible. Deleting the current login's last account
disconnects it, even when accounts from earlier logins remain. Deleting a
login's last account cancels only that login's pending SMS. A challenge for
another customer number can still finish, even if its code is already being checked.
Before the first statement arrives, the preview and deletion count the older
plans you confirmed for this login. Plans already managed by hand and those
of a different customer cannot keep a connection active.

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
The form, API and MCP block unit edits and fund deletion on imported plans.
Only a complete statement can remove a fund. This preserves the reported gain
and the invested amount in daily history.

After a switch to manual management, recording the previously unknown unit
count keeps the fund's last reported valuation and gain. Setting a new
average buy-in updates the cost and gain. Earlier snapshots stay unchanged.
Manual portfolios with the same provider name remain editable. A plan converted
to manual management keeps that choice through later category changes. A waiting
import rechecks ownership under the account lock before writing its statement.
In a manual account that lists holdings, the owner can edit the number of
units and the average buy-in. A recorded quantity appears in the table and
fund details. The internal code stays hidden, including on narrow screens.
Privacy mode masks saved prices for these funds, including when you reopen the edit form.
Use the eye beside the field to reveal a price. Saving leaves a masked price unchanged.

A member can retain accounts from several Groupama customer numbers. Only
the latest login refreshes. The [account key](../decisions/2026-12-24-groupama-session-and-plan-identity.md)
combines a private reference for the member and customer number with the
normalized plan label. Reconnecting with the same number preserves the account
and its history, even after a password change. A different number can have a
plan with the same name. The two histories and deletion choices stay separate.

If you have earlier plans with no known owner, choose **This number** or
**Other number** for each plan at sign-in. Include deleted plans so their
exclusions follow the right customer. Linking keeps the existing account id
and history. Other plans remain separate. If the statement lacks a confirmed
plan or the target already exists, the import stops without changing history.
Sign in again and check the choices. Do not link a plan by name alone.

A renamed plan can still create an account. The connector cannot infer
transfers or closures. Fund keys use the support link's id when present,
otherwise the fund label. Internal `GES-` identifiers stay out of market price
and security lookup requests. Even if a member reclassifies the plan as crypto,
asset discovery excludes the fund codes before contacting Yahoo or CoinGecko.

## Running and testing

Enable the `groupama-es` Compose profile with the shared `APP_SIDECAR_API_KEY`.
Both database variants put the browser API on a private bridge shared only with
the app. A separate bridge provides outbound access to the portal. Keep port
8001 unpublished and other services off both Groupama networks.
For a local build, use the shared Chromium image and set `GROUPAMA_ES_AUTH_URL`
to the sidecar's loopback address (the dev default is `http://127.0.0.1:8023`).
The [API contract](../../backend-rs/docs/API.md) lists the five member routes.
Migrations V185 (PostgreSQL) and V32 (SQLite) allow Groupama sessions and
their error codes while disallowing stored credentials.

In Kubernetes the optional browser requires HTTPS. Follow the
[chart instructions](../../charts/picsou/README.md#groupama-employee-savings)
to provide a certificate for the Service and enable Groupama. When configuring
the browser separately, use HTTPS outside loopback and the private Compose
service `groupama-es-auth`. For a private issuer, set `GROUPAMA_ES_CA_CERT` to
the PEM trust roots. This disables HTTP and limits trust to those roots for
Groupama browser requests, including health checks.

Earlier development builds used V172/V19, V179/V26, V180/V27, V181/V28, V182/V29 or V184/V31.
The main branch now uses those versions for BRICKS, recurring series edits,
opening balances, source balances, cash history and Société Générale sessions. If you applied a Groupama draft pair,
keep the original database and its encryption key. Reconcile the migration
conflict on a restored copy before upgrading. The normal migration checks
reject a conflicting history. Never reset a database holding real accounts
to resolve the conflict.

Run `make test-sidecar SIDECAR=groupama-es-auth` for synthetic browser tests
and `make integration-backend TEST=connectors::groupama_es` with each of
`DB=sqlite` and `DB=postgres`. Verify privately that a real PEE matches the
portal, that refreshing it creates no duplicates and that expiry requests a
new login. Keep credentials, cookies, financial information and captures out
of fixtures, logs and pull requests.
