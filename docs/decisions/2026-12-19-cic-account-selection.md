# ADR: Choose accounts for CIC and Crédit Mutuel

> Date: 2026-12-19
> Status: 🟡 Proposed

## Context

The customer site lists all accounts a login can access. The title alone cannot
distinguish ownership, joint ownership or access under a mandate. Some members
already have years of history for these accounts.

## Decision

Let each member approve additions independently at each bank. Record a revision in
`cic_account_selection` and explicit pauses in `cic_account_pause`, referencing the
existing account id. Preserve these across session renewal and disconnect. Keep
unapproved rows only in a short-lived preview tied to the session and revision.

## Alternatives considered

Ordinary visibility controls leave updates and snapshots running. Soft deletion
requires a restore, and deleting the last account can disconnect the bank.
Storing the entire last listing would retain other people's balances indefinitely.

## Reasoning

Approval, sync and restoration use the same bank-specific identity rules and locks.
An account remains the same row while paused, so resuming preserves the ledger.
The server validates every decision against its own list in one transaction.

## Trade-offs accepted

A preview lives on one server for ten minutes. A restart or a different replica
may require a fresh listing. Existing connections keep their automatic behaviour
until a member saves a selection or signs in with approval enabled.

## Consequences

PostgreSQL V184 and SQLite V31 add empty tables. The previous binary rejects
these migration records even if the tables stay empty. A downgrade requires the
[pre-upgrade database and matching keys](../features/release-deployment.md#backup-rollback-and-api-verification).

Pausing hides the account. It suspends balance imports, automatic zeroing on
closure and daily copies of the latest balance.
Ordinary hidden accounts still receive updates. The bank continues to supply
the entire page, including rows the member has chosen to skip.
