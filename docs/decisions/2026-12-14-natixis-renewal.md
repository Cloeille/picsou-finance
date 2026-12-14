# ADR: Keep a Natixis renewal when plan collection fails

> Date: 2026-12-14
> Status: ✅ Active

## Context

Natixis can issue a refresh token before the adapter reads the plans. If
the token changes, losing it on a later read failure can force another login.
The original observation of an unchanged token gives no lifetime guarantee.

## Decision

Both adapters keep the replacement across the positions deadline. When
collection fails after rotation, they can return HTTP 200 with exactly
`sessionState` and `collectionError`. The backend accepts only a known
collection code and a changed token for the same version, employee and device.
It uses the [existing session write](./2026-12-14-scheduled-sidecars.md),
then fails the import with the collection code. An authentication failure
still follows the ordinary error path.

## Alternatives considered

### Return an empty list of plans

This would reuse the existing schema, but could close accounts.

### Retry the entire request

A second attempt might recover a brief outage. It could also replay a
grant with a token the bank has already replaced.

## Reasoning

An explicit response keeps secrets out of error envelopes and makes it
impossible for the importer to mistake the failure for a complete portfolio.

## Trade-offs accepted

The grant and the database write remain separate. A process crash, lost
response or failed session write can still require a new code.

## Consequences

Update the backend and the Python adapter together for the original error
code to reach the member. No new credentials, migrations or retries are needed.
Other connectors reject this response by default. The [scheduled import decision](./2026-12-14-scheduled-sidecars.md)
lists the browser adapters that opt in with their own cookie checks.

## Supersedes

Only the failed-read trade-off in the [original Natixis decision](./2026-11-06-natixis-interepargne-httpx-sidecar.md)
changes. The login flow and storage policy remain in effect.
