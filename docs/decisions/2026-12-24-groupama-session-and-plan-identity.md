# ADR: Keep Groupama savings history with the same customer

> Date: 2026-12-24
> Status: ✅ Active

## Context

The [Groupama statement](../features/groupama-epargne-salariale.md) identifies
a PEE by its label. Two customers can both have a plan named PEE. A Picsou
member can change the customer number they use and keep earlier accounts.
An account key based on the label alone could overwrite another customer's
balance, carry over a deletion or disconnect an unrelated session.

## Decision

Keep one encrypted browser session per member. Store the scoped cookies,
a customer reference and any confirmed links awaiting their first import.
The reference is the first 128 bits of HMAC-SHA-256 over a Groupama-specific
version tag, the member id and the trimmed customer number, keyed with the
deployment secret. Pair this reference with the existing normalized plan
digest. Password changes leave the account key unchanged. Neither credentials
nor SMS codes go into storage. Only the browser state goes to `/positions`.

The browser receives credentials, scoped cookies and a shared service key.
Compose puts its API on a dedicated network with the app and reserves a
second bridge for its outbound access. In Kubernetes, an ingress policy
limits which pods may connect, but it does not authenticate the destination
or encrypt the traffic. Use HTTPS with the Service name and a dedicated
trust store. The app reads only the CA bundle. The server key stays with
the browser. See the [certificate setup and rotation guide](../../charts/picsou/README.md#groupama-employee-savings).

Before a new login, the member identifies any earlier plans that belong to
this number, including deleted plans. Verify the choices against the member's
rows. Recheck the plan keys and update only those external identifiers in the
same transaction as the first successful import. Keep account ids, deletion
flags, prior snapshots and links intact. A missing match or a competing row
rolls back the import and requires a fresh choice. No automatic history merge.

## Alternatives considered

A label or a display name cannot establish ownership. A password changes and
a browser session expires. An unkeyed hash of a customer number would allow
guessing it from a small set of possible values. Storing the number or the
password solely to renew a session would retain unnecessary credentials.

## Reasoning

The session row lock already serializes writes against disconnect and account
removal. The shared savings writer can preserve an existing row and honour a
prior deletion once it has the right external id. The same owner check in
deletion preview and removal prevents an older account from keeping or
removing a different login's session. A pending sign-in can target a different
customer from the stored session. Until the first statement commits, a login
owns plans carrying its customer reference and the older rows it confirmed.
The stored session, each SMS challenge and each in-flight sign-in count
their own remaining plans. The same removal can end one login and leave
another running. Under the write lock, notify those sign-ins only after the
deletion commits. A delayed reply checks the changes that occurred during
its request. Release matching browsers asynchronously.
An explicit disconnect still invalidates every attempt by the member.

## Trade-offs accepted

Only one login can refresh at a time. A renamed plan, a different customer
number or a different deployment key may give a new identity. Keep the
original encryption key with the database backup. This connector cannot
reconstruct histories already mixed before the change.

## Consequences

The service uses two login slots and a separate read slot. Pending challenges
are local to one process. Deploy a single replica, opt in explicitly, and
sign in again after expiry. No credentials column or account-table migration
is needed for plan identity.
