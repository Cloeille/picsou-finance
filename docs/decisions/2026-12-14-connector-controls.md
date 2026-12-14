# ADR: Shared controls for direct bank connectors

> Date: 2026-12-14
> Status: Active

## Context

The same bank can appear in the account wizard, its own sync tab and Sync all.
An import can fail after its request succeeds. The tab translated that failure
while the list showed a badge. Separate forms also disagreed with the API on
the lengths of one-time codes.

## Decision

Use the existing session hooks and shared panel for standard logins. Declare
field limits in the provider registry. Share field rendering, submit and session
buttons, and error cards with the banks that need their own flow. Keep a separate
mutation observer for each bank in Sync all so concurrent requests all finish
their own row.

## Alternatives considered

### Copy the nearest connector

A new bank can ship independently, but each fix to validation, accessibility
or error reporting has to be ported to every copy.

### Describe every bank in a single login schema

One renderer could drive simple forms. Supporting virtual keypads, approval in
another app, remote browsers and file imports would require encoding their
different lifetimes and handling of secrets in that schema.

## Reasoning

The API already specifies which fields and session states each connector
supports. Shared controls can enforce these constraints without taking
ownership of credentials, pending logins or retry policy.

## Trade-offs accepted

A bank with a custom challenge still needs code and synthetic tests. Adding a
session provider requires one explicit hook call in Sync all because React
hooks must run in a stable order.

## Consequences

The [frontend convention](../conventions/frontend.md) describes registration.
A batch test checks every registered sidecar. The
[bank sync note](../features/bank-sync.md#direct-connector-controls) covers
manual verification and what a contributor can share.
