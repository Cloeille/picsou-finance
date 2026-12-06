# ADR: The transaction hook lives under /mcp, behind the access key

> Date: 2026-12-03
> Status: ✅ Active

## Context

Issue #721 asks for one REST call that books a payment from an automation (iOS Shortcuts on a
bank SMS or an Apple Pay payment). Access keys and the scopes already exist, but by Property A of
the [access-key ADR](./2026-06-05-access-key-auth-and-embedded-mcp.md) a key authenticates only
`/mcp/**`, and Shortcuts cannot drive the MCP session handshake.

## Decision

Serve the hook at `POST /mcp/hooks/transactions`, authenticated by an access key with the
existing `transactions:write` scope, and gated by `MCP_ENABLED` like the rest of `/mcp`. It calls
the manual-entry service and answers the row plus the envelope of its category.

## Alternatives considered

### `/api/hooks/transactions` with keys allowed on that one path

- **Pros**: the URL reads as a REST API.
- **Cons**: it breaks Property A. The auth layer would need a second allow-list of `/api` paths
  that keys may reach, and every later addition to it widens what a leaked key can touch.

### A new `transactions:hook` scope

- **Pros**: a key could be limited to the hook only.
- **Cons**: `transactions:write` already grants the same write through the `add_transaction`
  tool, so the new scope would restrict nothing. It costs a vocabulary entry in the backend, the
  frontend list and four locales.

## Reasoning

`/mcp/**` is already the access-key surface: it has the bearer check, the per-key rate limit,
the RFC 9728 challenge and the cookie refusal. Putting the hook there adds a route, not a security
rule.

## Trade-offs accepted

- The hook URL sits under `/mcp` although it is not MCP.
- A reverse proxy that exposes only `/mcp` (no subpath) must also pass `/mcp/hooks/transactions`.

## Consequences

- `backend-rs/src/mcp/hook.rs`, registered in `mcp::register`.
- `TransactionRequest` gains a server-set `external_id` (never read from a body), used for the
  idempotency key.
