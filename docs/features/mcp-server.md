# Feature: Embedded MCP server + scoped access-keys

> Last updated: 2026-12-17

## Context

Picsou exposes a rich, member-scoped REST API, but until now an external **app** (an AI
assistant / MCP client such as Claude Desktop) had no way to read or act on a user's finances —
auth was JWT-in-HttpOnly-cookie only, with no API-key concept. This feature serves Picsou over
the **Model Context Protocol** so an AI app can analyse and help manage finances, gated by
**access-keys** that each member creates in Settings and whose **scopes** they control. A key is
hard-bound to its owner's data and can only ever reach a small, curated, audited set of tools.

## How it works

The MCP server is **embedded in the Rust backend** (`backend-rs/src/mcp/`) and serves **both**
Streamable HTTP (`2025-11-25`, `POST /mcp`) and legacy HTTP+SSE (`2024-11-05`, `GET /mcp` +
`POST /mcp/message`) simultaneously by default (`MCP_PROTOCOL=AUTO`). A bearer **access-key**
(`psk_…`) provides a second authentication principal alongside the cookie.
An app points an MCP client at `https://<host>/mcp` with `Authorization: Bearer psk_…`; the
tools resolve the key owner's member and delegate to the existing, already
member-scoped services, so member isolation is automatic.

### Transport selection (`MCP_PROTOCOL`)

By default, `MCP_PROTOCOL=AUTO` runs both transports on the same `/mcp` URL:

- **Streamable HTTP (`2025-11-25`)**: `POST /mcp`, `DELETE /mcp`, and `GET /mcp` with a valid
  `Mcp-Session-Id` (sending `MCP-Protocol-Version` on `GET /mcp` also selects the Streamable
  branch, which requires a valid `Mcp-Session-Id` to open the stream and returns `400` without
  one). Used automatically by Claude Code, Codex CLI, Antigravity, Gemini CLI, hosted `claude.ai`,
  and modern `mcp-remote`.
- **Legacy SSE (`2024-11-05`)**: `GET /mcp` without `Mcp-Session-Id` / `MCP-Protocol-Version`
  followed by `POST /mcp/message?sessionId=<id>`. Preserved for older SSE-only clients.

Operators who want to restrict the server to a single transport can set `MCP_PROTOCOL=STREAMABLE`
or `MCP_PROTOCOL=SSE` and recreate the app container (`docker compose up -d --force-recreate app`).
Unknown `MCP_PROTOCOL` values are rejected at startup.
`MCP_KEEP_ALIVE_INTERVAL` defaults to `60s` for both transports. Both transports share the same
authentication, scopes, curated tools, and member isolation. See
[the dual-transport decision](../decisions/2026-12-02-mcp-auto-dual-transport.md).

### Security properties

Both transports send `Cache-Control: no-cache, no-store` on event streams, including a
single tool result sent as an SSE response to a POST. This keeps session identifiers and
financial results out of HTTP caches. `X-Accel-Buffering: no` allows immediate delivery.

Three security properties are guaranteed structurally (not by per-call checks):

- **A — Keys authenticate ONLY `/mcp/**`, never `/api/**`.** `AccessKeyAuthFilter.shouldNotFilter()`
  returns `true` for any non-`/mcp` path, so a `psk_` token presented to `/api/**` is never even
  validated → 401. A key therefore cannot bypass the curated surface by calling excluded REST
  endpoints directly (e.g. bank-auth).
- **B — No impersonation for keys.** The principal is the owning `AppUser` (so `UserContext` works
  unchanged), but the `Authentication` is a distinct `AccessKeyAuthentication`;
  `UserContext.getMemberIdOverride()` short-circuits to `null` for that type, so the admin
  `?memberId=` override can never apply to a key — even an admin-owned one.
- **C — Keys never carry `ROLE_ADMIN`.** Authorities are scope strings only → `/api/admin/**` and
  any `isAdmin()`-gated logic stay unreachable.

One plain REST route shares this surface: `POST /mcp/hooks/transactions`, which books a payment
from an automation with a `transactions:write` key. See [Transaction hook](./transaction-hook.md).
So does `POST /mcp/hooks/snapshots`, which writes the accounts a member's own script read from a
source without a connector, with an `accounts:write` key. See [Snapshot hook](./snapshot-hook.md).

### Key files

**Backend — auth & data**
- `backend-rs/src/auth/access_key.rs` — issue / validate / list / revoke keys; SHA-256 hashing, throttled `last_used_at`.
- `AccessKeyUsageRecorder.java` — `REQUIRES_NEW` best-effort `last_used_at` writer (off the hot path).
- `backend-rs/src/identity/scopes.rs` — the scope vocabulary (`domain:action`) and the `ALL` allowlist.
- `ScopeSetConverter.java` — `Set<String>` ↔ space-delimited column.
- `AccessKeyAuthentication.java` — the `Authentication` a key runs as (principal = owner `AppUser`; authorities = scopes).
- `AccessKeyAuthFilter.java` — validates the Bearer key for `/mcp/**` only; per-key Bucket4j throttle (429).
- `SecurityConfig.java` — registers the filter (4th, anchored to `UsernamePasswordAuthenticationFilter`) and `requestMatchers("/mcp/**").authenticated()`.
- `McpSecurityContextPropagationConfig.java` + `SecurityContextThreadLocalAccessor.java` — carry the authenticated `SecurityContext` from the servlet thread to Spring AI's reactive tool-execution thread (see Gotchas: scope enforcement across the thread hop).
- `UserContext.java` — Property B guard at the top of `getMemberIdOverride()`.
- `AccessKey.java` + `AccessKeyRepository.java` + `backend-rs/migrations/V37__access_keys.sql`.

**Backend — MCP surface**
- `McpToolConfig.java` — the single `ToolCallbackProvider` bean; the one place tools are wired.
- `backend-rs/src/mcp/tools/` (`accounts.rs`, `transactions.rs`, `goals.rs`, `insights.rs`, `sync.rs`, `analysis.rs`, `budget.rs`, `oauth2.rs`, `ai.rs`, `peer_loans.rs`) — the tools, each gated by a scope.
- `RequiresScope.java` + `ScopeEnforcementAspect.java` + `MissingScopeException.java` — scope enforcement (AOP) and its clean error.
- `backend-rs/src/identity/access_keys.rs` + `dto/AccessKey{CreateRequest,Response,CreatedResponse}.java` — self-service management REST API under `/api/access-keys`.
- `backend-rs/src/http/rate_limit.rs` — `mcpKeyBuckets`, `accessKeyCreateBuckets`, and the bucket factories.
- `backend-rs/src/config.rs` — the MCP settings (`MCP_PROTOCOL`, default `AUTO` serving both Streamable HTTP and legacy SSE; explicit `STREAMABLE` or `SSE` lock to one transport; `MCP_KEEP_ALIVE_INTERVAL`, 60 s; `MCP_ENABLED` gate).

**Frontend**
- `frontend/src/features/accessKeys/{api,hooks,scopes,snippets,status,transport}.ts` — TanStack Query layer + scope/status/snippet helpers; `transport.ts` tells whether the page is plain HTTP off this computer.
- `frontend/src/pages/settings/sections/AccessKeysSection.tsx` + `McpQuickConnect.tsx` + `scope-summary.ts` — the Settings → Applications UI (key list, create dialog, one-time secret reveal, multi-client quick-connect block, revoke), in Astryx.
- `i18n/locales/{fr,en,de,es}.json` — the `accessKeys.*` namespace.

**Deployment — reverse proxy** (the public `https://<host>/mcp` path; see Gotchas)
- The app image has no proxy: Tomcat serves `/mcp` directly. An external proxy in front of it needs the SSE settings below.
- `frontend/vite.config.ts` — dev proxy `/mcp` → `VITE_API_TARGET`.

Each key row says what the key may do in words (`scopeSummary`: "Read: Accounts, Dashboard", or
"Read: all" for a whole group), never the server's scope ids, then, one a line, its last use, the date that matters for its
state (when it expires, when it expired, or when it was revoked; nothing for a key without an
end) and its prefix. A revoked key
has no revoke button left. Each revoke button is named after its key for a screen reader.

The create dialog (600 px, Astryx `Dialog` with a `DialogForm`) asks for a name, an expiry preset
(7, 30, 60 or 90 days, 90 by default, or never) and the permissions. Each group, reading and
"write and actions", has its own checkbox over its permissions: ticked, empty, or mixed when the
group is partly ticked; from mixed it completes the group, as a header checkbox does. Each group's
list is a named `role="group"`, so a screen reader can tell the two "Accounts" apart. The name field
takes the focus, except on a touch screen, where it would open the keyboard over the form. Create
pressed without a name or without a permission says which is missing, under the name or under
the permissions.

The "Connect an assistant" card shows a tab per client (`McpQuickConnect.tsx`, command builders in
`features/accessKeys/snippets.ts`) with one-command Streamable HTTP setups for **Claude Code**,
**Codex**, **Antigravity** and **Gemini CLI** alongside the **Claude Desktop (`mcp-remote`)** JSON
block, then the server address with a labelled copy button. A command scrolls sideways rather than
wrapping: wrapped, it breaks inside its quotes and reads as several lines. When the page is plain
HTTP on another machine (`isPlainHttpRemote`), a warning says the key would cross the network
unencrypted. Immediately after creating a key, the one-time secret dialog (`purpose="required"`:
neither Escape nor a click beside it closes it) shows the key with a copy button and the same tabs
with the secret pre-filled for inline clients (Codex keeps its `PICSOU_API_KEY` env-var reference
and says so). "Done" is the only way out, and it clears the secret from component state.

### Flow

```
AI app / MCP client ──HTTP  GET /mcp (SSE)  +  POST /mcp/message──▶ Spring backend
   │  Authorization: Bearer psk_…
   │
   │  Security filter chain (all anchored to UsernamePasswordAuthenticationFilter):
   │    SetupFilter → JwtAuthenticationFilter → PersistentTokenAuthFilter → AccessKeyAuthFilter
   │      • AccessKeyAuthFilter.shouldNotFilter == true for any non-/mcp path           (Property A)
   │      • validate(psk_…): prefix lookup → constant-time SHA-256 compare → usable? → owner active?
   │      • per-key Bucket4j throttle (429 on overflow)
   │      • set AccessKeyAuthentication(owner AppUser, scope authorities)            (Properties B/C)
   ▼
 Spring AI MCP endpoint  /mcp   (SYNC)   ← tool runs on a Reactor thread; the SecurityContext is
   ▼                                       propagated there (McpSecurityContextPropagationConfig)
 @Tool method  ──@RequiresScope──▶ ScopeEnforcementAspect (throws MissingScopeException if absent)
   ▼
 userContext.currentMemberId()  ← AccessKeyAuthentication ⇒ override refused (Property B)
   ▼
 existing service (findByIdAndMemberId(...)) → member-isolated data
```

Key creation goes the other way, over the cookie-authenticated management API:

```
WebApp (Settings) ──cookie──▶ POST /api/access-keys {name, scopes, expiresAt?}
   ▼  validate scopes ⊆ Scopes.ALL (400 on unknown) · per-member create throttle
 AccessKeyService.create → psk_ + 32 base62 chars · store SHA-256 only
   ▼
 201 { rawSecret (shown ONCE), key }     ← the only time the secret exists in plaintext
```

## Tool catalogue

Every tool acts only on the key owner's own data. The curated write surface covers record
maintenance, **manual account creation**, **refresh-existing-sync** triggers, and account deletion.
`McpToolCatalogTest` pins this exact set.

With `accounts:write`, `delete_account` can soft-delete both manual and synced accounts. Deleting
the last account on a connection also removes that connection: it can clear stored provider
sessions/credentials, remove a wallet or exchange connection, delete an IBKR, SimpleFIN or Wise connection,
or delete an Enable Banking requisition. A connection still used by another live account is kept.
The tool returns the `DeletionImpact` of what the deletion actually removed, in the same
transaction: the removed connection's label, or `false` / `null` when the connection is kept or
there was nothing left to remove (wallet row or exchange session already gone, unknown exchange
type, no stored session).
`get_account_deletion_impact` requires only `accounts:read` and makes no changes. It is a preview,
a prediction that can become stale before deletion, so callers should report the result returned
by `delete_account`.

| Scope | Tools |
|-------|-------|
| `accounts:read` | `list_accounts`, `get_account`, `get_account_holdings`, `get_account_balance_history`, `get_account_deletion_impact`, `get_savings_interest`, `get_property_valuations`, `get_loan_summary`, `get_realized_pnl`, `get_exchange_positions`, `get_peer_loan`, `get_peer_loans_overview` |
| `transactions:read` | `list_account_transactions` |
| `goals:read` | `list_goals`, `get_goal`, `get_goal_monthly_entries` |
| `dashboard:read` | `get_dashboard`, `get_net_worth_history`, `get_profit_and_loss` |
| `family:read` | `get_family_dashboard` |
| `analysis:read` | `get_allocation`, `get_wealth_pyramid`, `get_portfolio_diversification`, `get_wealth_projection`, `get_allocation_targets`, `get_essential_expense_estimate`, `get_savings_suggestions`, `get_real_estate_summary` |
| `sync:read` | `get_sync_status` |
| `prices:read` | `get_price`, `get_security_insight` |
| `accounts:write` | `create_manual_account`, `update_account`, `delete_account`, `add_balance_snapshot`, `upsert_holding`, `delete_holding`, `set_scpi_position`, `add_peer_loan_repayment`, `close_peer_loan` |
| `transactions:write` | `add_transaction`, `update_transaction`, `delete_transaction` |
| `goals:write` | `create_goal`, `update_goal`, `delete_goal`, `set_goal_month_contribution` |
| `sync:trigger` | `trigger_full_sync`, `trigger_bank_sync`, `trigger_broker_sync`, `trigger_crypto_exchange_sync`, `trigger_crypto_wallet_sync` |

`get_profit_and_loss` takes an optional `accountIds` list. Omitted or empty, it covers the key
owner's accounts that hold positions, as the dashboard's P&L does, so cash accounts no longer turn
`total` into the net worth. When no account holds a position, `total`, `invested` and `pnl` are all
`0`. An explicit `accountIds` list is used as given. An insurer contract (PER, assurance vie) whose
cost basis is unknown is left out of `invested` and `pnl` and listed in `excludedAccountIds`, so the
other accounts keep their P&L. With nothing else to measure, `invested` and `pnl` are absent.

`upsert_holding` creates or updates one line of an account by ticker. Its optional
`averageBuyIn` is the per-unit cost basis in EUR that the P&L is computed from, the value the
holdings form sends to `PUT /api/accounts/{id}/holdings/{ticker}`. Omitted, an existing line keeps
its stored cost basis and a new line starts at `currentPriceEur`. A negative value, or one whose
product with the quantity is out of bounds, is rejected before anything is written. When it is
given on an existing line, the broker's value and P&L are invalidated as the form edit does
(`invalidate_provider_valuation`), so the P&L is recomputed from the new cost basis.
An explicit `null` or a missing key keeps the stored cost basis, so the tool cannot clear it, as
the form cannot. A blank string, or a quantity, price or cost basis of 10^12 or more (the
`NUMERIC(20, 8)` columns), is rejected before anything is written. On an account a connector
syncs, the next sync rewrites its lines, cost basis included.

For a [synced Bitvavo wallet](crypto-tracking.md#bitvavo-adapter), `upsert_holding`
requires an existing ticker and an explicit `averageBuyIn`. The usual quantity and price
fields are still required by the tool schema but do not change the imported position.
The cost survives subsequent syncs. A price entered in the tool can never be reused
as an exchange quote when a market is unavailable. `delete_holding` rejects a synced
Bitvavo position, even after the member reclassifies the account.

`set_scpi_position` is to a SCPI account what `upsert_holding` is to a brokerage account: it
records the share count and the prices of the one fund the account holds. It calls
`ScpiPositionService.save`, the method behind `PUT /api/accounts/{id}/scpi`, so the balance
follows the same rule as the form: withdrawal price times share count (zero shares give a zero
balance), or the previous balance with `PRICE_INCOMPLETE` when shares are held but the withdrawal
price is missing. The arguments go through the same
bean validation the controller applies with `@Valid`. Like the form, a call replaces the share
count, both prices, the management company, the ISIN, the dividend policy and the jouissance
date, so the tool description tells the agent to read `get_account` (its `scpi` field) first.
Omitted distribution fields keep their stored value. Unlike the form, the tool cannot clear them:
a JSON null and an omitted argument reach the tool the same way, so both mean "keep". The CORUM and Sofidy fund codes are never
sent, so a call cannot detach a fund from its sync or set an ignore tombstone. Reading needs no
new tool: `get_account` and `list_accounts` already return the position.

The wealth-analysis tools (`AnalysisTools`) are read-only. Each calls the service behind its REST
counterpart with the caller's member and returns the same payload. Whole-wealth judgements
(allocation, pyramid, diversification, projection, targets, expense estimate, savings suggestions,
real-estate summary) need `analysis:read`, a scope separate from `accounts:read`. It is not a
summary-only scope: each tool returns the same payload as its analysis page, so granting it shares
everything those pages show. That includes account names and current values, position lines
(ticker, name, account, value), flow figures derived from transactions (net contributions per
account, average monthly spending), the essential expenses the member declared and full property and loan details
(names, city, costs, rents, area, SCPI manager and shares, lender, monthly payment, end date). It
returns no individual transaction and no balance history. Tools that take an account id read one account, so they stay under
`accounts:read` like `get_account_holdings`. An account of another member gets the same not-found
error as every other account tool. `get_security_insight` is market reference data, not member
data, so it sits next to `get_price` under `prices:read`. `get_wealth_projection` keeps the REST
default of 20 years and the service's 1 to 40 clamp. Deliberately not exposed: the security-profile
refresh (a rate-limited fan-out to external providers) and every analysis write (allocation
targets, savings config, real-estate, debt, ownership and visibility settings).

The `budget:*` and `oauth2:*` scopes (including `budget:recurring-write` for recurring-series
triage and `budget:ai-write` for the AI categorization job) and their tools are listed in [Budget + OAuth2 tools in MCP](./mcp-budget-oauth2.md).

**Never exposed** (no `@Tool` exists, so no scope can initiate them): authentication flows,
credential submission or retrieval, connecting a new bank / broker / exchange / wallet, MFA,
admin settings, member management, and GDPR data export. This does not prohibit removing stored
sessions/credentials as the documented side effect of deleting a connection's last account.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| MCP server **embedded** in the backend | Tools call existing member-scoped services in-process; one deployable; smallest new attack surface | Standalone MCP sidecar proxying the REST API (extra hop, duplicated auth, more to secure) |
| **Access-key** principal, separate from the JWT cookie | A distinct `Authentication` type is the seam for Properties B/C; keys are revocable and scope-limited without touching the login | Reuse cookie/JWT for MCP (no scoping, full surface, no per-app revoke) |
| **SHA-256 + constant-time compare** for key hashes | The secret is high-entropy (~190 bits), so a fast hash is safe; enables O(1) prefix lookup then `MessageDigest.isEqual` | bcrypt (needed for low-entropy passwords; here it only adds latency to the hot auth path) |
| **Dual-transport `AUTO` default** (`MCP_PROTOCOL=AUTO`) | Serves Streamable HTTP (`2025-11-25`) and legacy SSE (`2024-11-05`) on `/mcp` simultaneously so modern CLIs and hosted connectors work out of the box without breaking SSE-only clients | Single-transport default (breaks either modern Streamable HTTP clients or legacy SSE clients) |
| **Server keep-alive** on the SSE stream (`keep-alive-interval: 60s`) | The SDK pings every open session, so an idle stream is never silent long enough for a client to drop it | No keep-alive (Bun's fetch drops the stream after ~6 min, the Python client after 300 s, and the next call times out) |
| **Reactor automatic context propagation** to carry the security context to the tool thread | Spring AI runs tools off the servlet thread; this restores the `SecurityContext` there so the existing thread-local check works unchanged | `MODE_INHERITABLETHREADLOCAL` (misses pooled scheduler threads) · making the aspect read auth some other way (leaks the thread concern into every tool) |
| **Curated** write surface (record maintenance, manual account creation, resync, and account deletion with idle-connection cleanup) | No credential submission/retrieval or new authentication flow; deleting the last synced account can remove its stored session/credentials | Expose the full REST surface as tools (uncontrolled blast radius) |
| Scopes as one **space-delimited column** via `@Convert` | Read in full on every auth, never queried individually; no join table | Join table (a query per auth for data that's always read whole) |
| Per-key + per-member **in-memory Bucket4j** throttles | Single-instance self-host; matches the existing `RateLimitConfig` pattern | Distributed rate store (unwarranted for a self-hosted single instance) |

## Gotchas / Pitfalls

- **Limits of the Rust server.** One user keeps at most 16 legacy SSE sessions: a 17th evicts
  the oldest. Each session buffers at most 64 outbound messages; a client that stops reading is
  evicted and its next message answers `503`. Each `tools/call` has 30 s, as the Java request
  timeout gave it; past that the call returns a tool result with `isError: true`.

- **Streamable responses need authentication on async dispatch.** `AccessKeyAuthFilter` saves
  the access-key or MCP-JWT principal in `RequestAttributeSecurityContextRepository`, which the
  stateless security chain reads when the servlet resumes. A thread-local context alone disappears
  after the initial dispatch. Spring Security then denies completion of an already-written SSE
  response, and clients see `chunked transfer encoding, state: READING_LENGTH` during `tools/list`.
  Request attributes preserve the principal and scopes only for that HTTP request. Redispatch
  does not validate the credential again or consume another rate-limit token, and no HTTP session
  is created. Reactor tool execution still needs the separate context propagation described below.
- **Scope enforcement needs the security context across a thread hop.** `AccessKeyAuthFilter`
  authenticates on the Tomcat servlet thread, but Spring AI (WebMvc+SSE) executes `@Tool` methods on a
  Reactor scheduler thread. Because `SecurityContextHolder` is a plain `ThreadLocal`, that tool thread
  saw no `Authentication`, so `ScopeEnforcementAspect` (and `UserContext`) found **no scopes** — every
  scoped `tools/call` failed with `Missing required scope`, even for a key that holds the scope. Fixed by
  `McpSecurityContextPropagationConfig`: it registers `SecurityContextThreadLocalAccessor` with the
  Micrometer `ContextRegistry` and calls `Hooks.enableAutomaticContextPropagation()`, so Reactor captures
  the `SecurityContext` at subscription and restores it around tool execution. The accessor is null-safe on
  `restore()` because `SecurityContextHolder.setContext(null)` throws. Unit tests can't catch this — they
  set the context on the test thread — so it only shows up driving the real SSE transport.
- **The reverse proxy must forward `/mcp` with SSE settings.** An MCP client connects to the public origin
  (`https://<host>/mcp`), not the backend port, so any proxy in front (Vite in dev, a user's reverse proxy) must route `/mcp` to the backend with
  `proxy_buffering off` + a long `proxy_read_timeout` (the GET `/mcp` stream is long-lived) — otherwise the
  SSE events are withheld and the stream stalls. The app image has no proxy since #342;
  the Vite dev proxy is configured in (`frontend/vite.config.ts`). Forgetting it yields a `404` (or, if `/` is a SPA
  fallback, an HTML page) on `/mcp` while the backend is perfectly healthy on `:8080/mcp`.
- **MCP sync triggers share one per-member cooldown.** `trigger_full_sync` and the four older
  trigger tools all call `MemberSyncService` and share `mcpMemberSyncBuckets`: one sync per member
  every 15 minutes, and four per day. Every advertised trigger description and the blocked-call
  response explain that this cooldown is shared across tools: a bank-only trigger can therefore
  block a subsequent broker-only trigger. The response includes `Try again in N min` and does not
  touch the banks. `get_sync_status` (`sync:read`) does not consume the cooldown. The 08:00
  scheduler does not use the bucket. This dedicated store expires entries 24 hours after creation,
  rather than using the other limiters' one-hour idle eviction, so hourly calls cannot reset the
  daily budget. The store is in-memory, like the other limiters, so a restart
  clears it — it stops an agent loop, it is not a durable PSD2 counter. Trade Republic has no
  last-sync column, so its status line says `lastSync=none`.
- **A sync outlives the tool call that started it.** `tools/call` is cut after 30 s, and connections
  sync one after the other, so several banks could take longer: the last one was never read, and a
  retry started from the first again (#975). The trigger now runs the sync as its own task and
  answers after 24 s at most, with the usual summary or with « still running ». The server keeps the
  summary of each member's last triggered sync in memory: `get_sync_status` ends with it (or with
  « still running »), and so does the answer of a trigger refused by the cooldown, for a key that has
  `sync:trigger` without `sync:read`. A source shown as `QUEUED` there only got its job: how it ended
  is in the status of its connection. The run counts once against the cooldown and is not repeated.
  The 15 minutes run from the start of that sync, on top of the limiter's fixed periods, one of which can end
  a minute later: asking again meanwhile never starts a second sync over the first one's result.
- **Sofidy participates in full and broker sync.** It only reads positions with an active
  session. The status tool lists typed bank connectors in member sync order.
- **Status reflects the last recorded result.** `get_sync_status` does not decrypt
  sessions or ask a bank whether they are valid. It can still show `CONNECTED`
  until a sync detects and records an expired Sofidy session or an unreadable
  BNP or La Banque Postale session. It then reports `NEEDS_REAUTH`.
- **Full sync includes Caisse d'Épargne, Banque Populaire and DEGIRO.** It
  uses the same active sessions as the daily job. The bank and broker tools
  keep their existing source lists. Check `get_sync_status` after a queued import.
- **A queued import can still be recovering.** Full and broker sync use the
  [shared retry policy](bank-sync.md#recovering-a-snapshot-after-a-brief-outage).
  An eligible read can run a second time within the same job. Check
  `get_sync_status` for the outcome.
- **American Express participates in the same pipeline.** Its existing scheduled refresh and
  broker-tool refresh are preserved through `MemberSyncService`, immediately after Fortuneo and
  before IBKR. Full sync includes it once; `get_sync_status` exposes its queue/failure state and
  last completion time. These calls only reuse the stored session, never initiate authentication.
- **Triggers only reuse existing connections.** When their session has expired,
  BoursoBank, Crédit Mutuel / CIC Épargne Salariale, CIC, and CORUM (only when the member ticked
  "remember my credentials") log in again with their stored credentials (`reauthenticateAndFetch`).
  `corum`, `lbp`, `bnp` and `bricks` are part of `trigger_broker_sync`. La Banque Postale,
  BNP Paribas / Hello bank! and Bricks store no credentials, so an expired session reads as
  `NEEDS_REAUTH`. The first two are renewed on their Sync-page tab; Bricks has no tab yet, so it is
  renewed through `/api/bricks/auth/initiate` and `/api/bricks/auth/complete`. No source completes a
  new second factor: one that asks for it reads as `NEEDS_REAUTH`.
- **SimpleFIN is a bank source.** `MemberSyncService` runs it right after IBKR. Full sync includes
  it once, and `trigger_bank_sync` runs it with Enable Banking. A revoked access (HTTP 403) is
  `NEEDS_REAUTH` in the trigger summary. `get_sync_status` reads the stored connection: `ERROR`
  is `FAILED` with `reauth=false`, because the stored status does not keep the reason.
- **Wise jars are a bank source too.** They run right after SimpleFIN. A refused token (HTTP 401
  or 403) is `NEEDS_REAUTH` in the trigger summary and, because the connection stores
  `REAUTH_REQUIRED`, in `get_sync_status` too (`reauth=true`).
- **The sync summary distinguishes failures from missing connections and expired credentials.**
  An unconnected Finary source is `SKIPPED_NOT_CONNECTED`, and an IBKR connection in `ERROR`
  is `FAILED` in `get_sync_status`. A crypto-exchange batch keeps running after a session fails,
  reports `FAILED`, and names the exchanges that failed. Each exchange runs in its own
  `REQUIRES_NEW` transaction; both batch entry points suspend any calling transaction so a
  failed exchange cannot roll back a successful neighbour. Transient connector errors do not ask
  the user to reconnect; `NEEDS_REAUTH` is reserved for authentication/session-expiry codes.
- **Inactive browser sessions preserve their stored failure reason.** BoursoBank, Bourse Direct,
  Amundi, Crédit Mutuel / CIC Épargne Salariale (`cmes`), CIC (`cic`), CORUM (`corum`), La Banque
  Postale (`lbp`), Natixis Interépargne (`natixis`), BNP Paribas / Hello bank! (`bnp`), Bricks (`bricks`), and Fortuneo report `NEEDS_REAUTH` for
  `SESSION_EXPIRED` (also `INVALID_CREDENTIALS` for BoursoBank, `cmes`, `cic`, `corum`, `lbp`, `natixis`, `bnp`, and `bricks`, and `INVALID_SESSION_STATE` for `bricks`; the
  credential-storing ones clear a rejected password), `FAILED` for another stored error, and `SKIPPED_NOT_CONNECTED` only when no error is
  recorded. Database failures and sync exceptions retain their throwable in server logs; raw
  database messages are never returned in their MCP summary.
- **Exception details stay server-side across all trigger paths.** The shared exception classifier,
  member-level fallback, DEGIRO, Revolut, Trade Republic, IBKR and crypto-exchange reporting return
  fixed failure labels rather than truncated exception text. DEGIRO's stored last error is also
  omitted from `get_sync_status`; its failure/reauthentication flag remains visible.
  The cause is not lost: Revolut and Trade Republic log a reporting-path `SyncException` at WARN
  with its code and stack trace before returning the fixed label, like the queued brokers do.
- **Status reads do not share a transaction.** `SyncStatusService.describe` suspends a caller's
  transaction with `NOT_SUPPORTED`. Each reader owns its transaction, so one caught database
  failure cannot mark the whole report rollback-only or roll back an unrelated caller's writes.
- **`SyncTools` must be named `@Component("picsouSyncTools")`.** Spring AI's
  `ToolCallbackConverterAutoConfiguration` already defines a bean named `syncTools` (the SYNC server's tool-spec
  list). A `@Component` defaulting to `syncTools` collides with it and aborts the context
  (bean-definition overriding is disabled). The other tool components use unreserved default names.
- **Transport mode changes require recreating the app container.** `MCP_PROTOCOL=AUTO` (default)
  serves both transports on `/mcp`: Streamable HTTP (`POST`, `DELETE`, and `GET` with
  `Mcp-Session-Id` or `MCP-Protocol-Version`) and legacy SSE (`GET /mcp` without those headers +
  `POST /mcp/message`). Explicit `STREAMABLE` or `SSE` restricts the instance to one transport. Both
  stay under `/mcp/**` so Property A's prefix check covers them.
- **`/mcp` must stay a backend path.** Spring serves `index.html` for unmatched paths, except the
  prefixes in `SpaPaths.isBackend`. Dropping `/mcp` from that list would give clients
  `index.html` (HTTP 200 HTML) instead of the MCP transport. Tomcat streams `/mcp` itself; an
  external proxy needs SSE-friendly settings (`proxy_buffering off`, long `proxy_read_timeout`).
- **The SSE stream needs the server keep-alive.** Between two replies the stream carries nothing, and
  clients abort a response body that stays silent: Bun's `fetch` (Claude Code) after ~6 min, the
  Python MCP SDK's SSE client after 300 s. The server keeps accepting `POST /mcp/message` for the
  dropped session and writes the reply on a stream nobody reads, so the client sees a timeout, not an
  error. `keep-alive-interval` (default 60 s, `MCP_KEEP_ALIVE_INTERVAL`) makes the SDK send a JSON-RPC
  `ping` to every open session; the client answers it on `/mcp/message` with its access key. Keep the
  interval well under 300 s. The proxies were ruled out: curl holds the stream for 7 min through a
  reverse proxy and directly against the backend.
- **Property B lives in `UserContext`, not the filter.** The guard is the first statement in
  `getMemberIdOverride()`: if the current `Authentication` is an `AccessKeyAuthentication`, return
  `null` *before* `isAdmin()` can open the `?memberId=` override. Removing it would let an
  admin-owned key impersonate another member via a query param.
- **Scope enforcement is authority-based, not type-based** (`ScopeEnforcementAspect`). A cookie
  principal carries only `ROLE_*`, never a scope, so even if a tool were somehow reached over a
  cookie it would fail the scope check — defense in depth on top of Property A. This needs
  `spring-boot-starter-aop`; the **denial** test fails loudly if proxying is ever off.
- **`tools/list` advertises every tool name regardless of the key's scopes** (names + schemas only,
  no data). A scope a key lacks fails at call time with a clear "missing scope" error. Scope-filtered
  advertisement is a possible later enhancement.
- **`last_used_at` is throttled** (≤ once per key per ~5 min, via a `REQUIRES_NEW` write) and is
  best-effort — a failure there is logged and never breaks authentication.
- **`MCP_ENABLED`** (default `true`) gates the whole server. `SetupFilter` still blocks `/mcp` until
  first-launch setup completes.

## Tests

Backend (H2, `make test-backend`):
- `mcp/AccessKeyServiceTest` — generate/format, SHA-256 hashing, validate (unknown / forged / revoked / expired / inactive owner), scope validation, member-scoped revoke.
- `mcp/AccessKeyUsageRecorderTest` — throttled `last_used_at` write.
- `mcp/ScopesTest`, `mcp/ScopeSetConverterTest` — vocabulary + converter round-trip.
- `mcp/ScopeEnforcementAspectTest` — **denial** when the required scope is absent.
- `mcp/tools/McpToolCatalogTest` — **curation guard**: pins the exact advertised tool set (no auth/credential/admin tool).
- `mcp/tools/{Account,Transaction,Goal,Insight,Sync}ToolsTest` — delegation + member-scoping per tool; account deletion reports the cleanup decision even when the earlier read-only preview has become stale.
- `mcp/tools/AnalysisToolsTest` — delegation per tool, another member's account surfaces the service's not-found, the scope each tool carries, and every tool rejected through the real `ScopeEnforcementAspect` proxy when its scope is missing.
- `mcp/tools/PeerLoanToolsTest` — delegation to `PeerLoanService`, the request built from the arguments, bean validation of the amount/date/note, the refusal of a standalone write-off, the `accounts:*` scope each tool carries, and scope denial before any service call.
- `mcp/tools/SyncToolsTest` — every trigger is a filter over `MemberSyncService`, failures stay visible, and the cooldown blocks a second call.
- `service/BrokerSyncReportingTest` — all four browser brokers preserve inactive-session errors,
  queue active sessions, retain exception-bearing logs and hide database details.
- `service/SyncStatusTransactionIsolationTest` — real Spring transaction proxies and H2 reproduce
  a rollback-only reader while preserving the report and an outer transaction's committed writes.
- `config/RateLimitConfigTest` — the member-sync bucket survives hourly calls, denies a fifth sync
  before 24 hours, expires at the daily boundary, and leaves ordinary one-hour limiter stores unchanged.
- `service/sync/SourceSyncResultTest` — exact authentication signals versus transient and unknown
  errors for the reporting connectors; IBKR invalid-query errors are not token expiry.
- `service/CryptoExchangeSyncServiceTest` — mixed-success batches keep attempting member-scoped
  sessions, name failed exchanges, and never expose adapter exception text in that summary.
- `service/CryptoExchangeSyncTransactionIsolationTest` — real PostgreSQL constraint failure in
  one exchange does not undo another exchange's committed positions, including the legacy batch
  entry point invoked inside a caller's transaction.
- `service/IbkrSyncServiceTest` — unexpected reporting errors retain an exception-bearing server log.
- `service/TradeRepublicSyncServiceTest`, `service/sync/MemberSyncServiceTest` — session lookup,
  Finary failures and transaction-proxy exit errors retain their throwable and do not stop later sources.
- `service/SyncStatusServiceTest` — last sync, status and reauth flag per connection; a secret never appears in the text.
- `mcp/McpStreamableHttpTest` — opt-in transport over HTTP with both an access key and an OAuth-shaped MCP JWT: exact `2025-11-25` negotiation, tool discovery, member isolation, scope denial, API rejection, and session cleanup. Requires Docker and PostgreSQL.
- `mcp/McpSseKeepAliveTest` — real SSE transport with a 1 s keep-alive: after `initialize`, a server `ping` arrives on the idle stream with no client traffic.
- `mcp/SyncToolsSseTest` — real SSE transport: `GET /mcp`, then `tools/call trigger_full_sync` with a `sync:trigger` key, and the per-source summary comes back. The sync itself is stubbed so the test does not call a bank.
- `service/AccountConnectionServiceTest` — last-account cleanup, connection preservation, and deletion results with labels captured before the connection is removed.
- `config/AccessKeyAuthFilterTest` — Property A (key on `/api/**` ⇒ not authenticated; on `/mcp` ⇒ authenticated), Property C (scope authorities only), throttle 429.
  Access-key and MCP-JWT authentication survives async dispatch without repeat validation, extra
  rate-limit consumption, or HTTP sessions. A subsequent request and an unauthenticated async
  dispatch remain denied.
- `service/UserContextTest` — Property B (`AccessKeyAuthentication` ⇒ override returns `null`, even for an admin-owned key).
- `controller/AccessKeyControllerTest` — create/list/revoke, one-time secret, unknown-scope 400, member isolation, create throttle.
- `model/AccessKeyTest` — `isUsable` (revoked / expired / live).

Frontend (`make test-frontend`):
- `frontend/src/features/accessKeys/scopes.test.ts` — scope grouping, i18n-key mapping, a **vocabulary guard** reading `pub const ALL` in `backend-rs/src/identity/scopes.rs` and asserting the frontend list equals it, and a label guard so no scope reaches the consent screen as a raw key.
- `frontend/src/features/accessKeys/status.test.ts` — `keyStatus` (revoked > expired > active, boundary at "now").
- `frontend/src/features/accessKeys/snippets.test.ts` — one-command CLI snippets, flag ordering, IPv6 shell quoting, and Claude Desktop JSON preservation.
- `frontend/src/pages/settings/sections/AccessKeysSection.test.tsx` — key rows in words with their state's date and named revoke buttons, client tabs wired to their panel, the plain-HTTP warning, group checkboxes (mixed, complete, empty), expiry presets, the one-time secret that Escape cannot close and Done clears, the endpoint copy, the revoke confirmation.
- `frontend/src/pages/settings/sections/scope-summary.test.ts` and `frontend/src/features/accessKeys/transport.test.ts` — the scope summary lines and the plain-HTTP rule (loopback and `*.localhost` count as this computer).

**Not covered by unit tests** (they run on a single thread, so they can't reproduce it): the
cross-thread `SecurityContext` propagation. `SyncToolsSseTest` covers that hop for
`trigger_full_sync` against the embedded server. The `/mcp` reverse-proxy route is still only
verified by driving the same exchange against the public origin.

## Links

- ADR: [Access-key auth + embedded MCP server](../decisions/2026-06-05-access-key-auth-and-embedded-mcp.md), [Dual-transport MCP (`AUTO`) by default](../decisions/2026-12-02-mcp-auto-dual-transport.md), [Transaction hook under `/mcp`](../decisions/2026-12-03-transaction-hook-under-mcp.md)
- Related: [Multi-account family system](./multi-account-family.md), [2FA (TOTP) and Remember Me](./mfa-and-remember-me.md), [CORS & cookie security](./security-cors-cookies.md)
