# ADR: Dual-transport MCP (`AUTO`) by default

> Date: 2026-12-02
> Status: Active
> Supersedes: [Opt-in Streamable HTTP for modern MCP clients](./2026-10-31-opt-in-streamable-mcp.md)

## Context

The earlier decision ([2026-10-31](./2026-10-31-opt-in-streamable-mcp.md)) defaulted `MCP_PROTOCOL` to legacy `SSE` and deferred running both transports simultaneously solely because Spring AI's starter only registered one server transport bean at a time.

Since the backend moved to Rust (`backend-rs/src/mcp/`), Picsou implements both transports directly in Axum with separate session maps (`sse` and `streamable`) inside `mcp::Runtime`. Keeping `MCP_PROTOCOL=SSE` as the default caused `POST /mcp` to return `405 Method Not Allowed`, breaking modern Streamable HTTP clients (Codex CLI, Antigravity, Claude Code `--transport http`, Gemini CLI `--transport http`, hosted `claude.ai`) out of the box—especially in Picsou Desktop, where users do not edit environment variables.

## Decision

Add `ProtocolMode::Auto` and make `MCP_PROTOCOL=AUTO` the default:

- `POST /mcp` and `DELETE /mcp` serve Streamable HTTP (`2025-11-25`) in `AUTO` and `STREAMABLE` modes (returning `405` only in `SSE`-only mode).
- `POST /mcp/message?sessionId=...` serves legacy SSE (`2024-11-05`) in `AUTO` and `SSE` modes (returning `404` only in `STREAMABLE`-only mode).
- `GET /mcp` in `AUTO` mode routes to Streamable HTTP SSE when `Mcp-Session-Id` or `MCP-Protocol-Version` is present, and opens a legacy SSE stream otherwise.
- `Config::load` validates `MCP_PROTOCOL` (`AUTO`, `SSE`, `STREAMABLE`, case-insensitive; blank defaults to `AUTO`) and rejects unknown values at startup instead of silently falling back.
- Separate `TransportKind { Sse, Streamable }` from `ProtocolMode` in `mcp::protocol` so version negotiation only handles concrete wire transports.

## Alternatives considered

- **Switch default to `STREAMABLE` only.** Rejected because existing legacy SSE-only clients would break on upgrade without a manual env var change.
- **Keep `SSE` as default and document `--transport sse`.** Rejected because Codex CLI, Antigravity, and hosted `claude.ai` require Streamable HTTP and do not support legacy SSE.

## Consequences

- Every modern CLI/desktop MCP client works against Picsou (Docker and Desktop) with zero transport configuration.
- Existing `mcp-remote` and standard legacy SSE clients keep working unchanged (`mcp-remote` automatically negotiates Streamable HTTP first and falls back to SSE if needed). One narrow edge case: a legacy SSE client that sends `MCP-Protocol-Version` on `GET /mcp` without `Mcp-Session-Id` now receives `400 Missing Mcp-Session-Id header` in `AUTO` mode instead of opening an SSE stream; operators affected by such a client can set `MCP_PROTOCOL=SSE`.
- Operators who want to lock down a single transport can still set `MCP_PROTOCOL=STREAMABLE` or `MCP_PROTOCOL=SSE`.
