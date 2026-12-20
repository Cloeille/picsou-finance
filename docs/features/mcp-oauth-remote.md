# Feature: Remote-MCP OAuth for third-party clients (claude.ai)

> Last updated: 2026-12-17

## Context

The embedded MCP server ([mcp-server.md](./mcp-server.md)) authenticates apps with static
access-keys (`psk_…`) presented as `Authorization: Bearer`. That is the right model for a headless
key you paste into a config file — but **claude.ai's remote-MCP connector drives OAuth**: its UI
only offers OAuth (client id/secret) and cannot hold a static bearer token (a known gap). So to
connect claude.ai to a self-hosted Picsou, the MCP endpoint has to speak the remote-MCP OAuth
profile: discovery → dynamic client registration → authorize+consent → token, ending in a token the
client sends to `/mcp`.

Picsou already ran a Spring Authorization Server, but **only for the native iOS app** (one in-memory
public client `picsou-ios`, redirect `picsou://callback`, no discovery, no registration). This
feature extends that server into a standards-compliant remote-MCP authorization + resource server,
while keeping the iOS and web-cookie flows byte-for-byte unchanged.

The ADR [2026-07-06 drop oauth2:token scope](../decisions/2026-06-05-access-key-auth-and-embedded-mcp.md)
had explicitly deferred exactly this ("claude.ai should be able to obtain its own OAuth2 access
token … a distinct design problem: new registered client + new grant type + service layer"). This
feature is that design. See the ADR [2026-07-12 remote-MCP OAuth](../decisions/2026-07-12-remote-mcp-oauth-authorization.md).

## How it works

```
1. claude.ai → GET /mcp                        → 401 + WWW-Authenticate: Bearer
                                                  resource_metadata="<base>/.well-known/oauth-protected-resource"
2. GET /.well-known/oauth-protected-resource   → RFC 9728: { resource:"<base>/mcp", authorization_servers:["<base>"], scopes_supported, bearer_methods_supported:["header"] }
3. GET /.well-known/oauth-authorization-server → RFC 8414: issuer, authorize/token/jwks endpoints + registration_endpoint="<base>/oauth2/register", S256
4. POST /oauth2/register                        → RFC 7591 (open): creates a public PKCE client → { client_id }
5. GET /oauth2/authorize?client_id&redirect_uri&code_challenge&scope
     - no session cookie → redirect to SPA /login (existing password + TOTP), bounce back
     - authenticated → redirect to the SPA consent page /consent
     - user ticks scopes, Approve → auth code → redirect to https://claude.ai/api/mcp/auth_callback
6. POST /oauth2/token (code + PKCE verifier)   → { access_token: <MCP JWT>, refresh_token }
7. Authorization: Bearer <MCP JWT> on every /mcp request  → scoped MCP session; tools run under the granted scopes
     - Streamable HTTP (`MCP_PROTOCOL=AUTO` default, or `STREAMABLE`): POST /mcp `initialize` starts the session, then JSON-RPC is POSTed to /mcp
       (GET /mcp with `Mcp-Session-Id` is the optional server stream)
     - Legacy SSE (`MCP_PROTOCOL=AUTO` default, or `SSE`): GET /mcp without `Mcp-Session-Id` or `MCP-Protocol-Version` opens the session stream
```

### Token model — the load-bearing security decision

A remote-MCP client receives a **scope-limited MCP JWT**, never a full web token. Same HS256
`JWT_SECRET` as every Picsou token, distinct claim shape:

| Claim | Web/iOS token (`picsou-ios`) | **MCP token (remote clients)** |
|-------|------------------------------|--------------------------------|
| `type` | `access` | `mcp` |
| `aud` | (default) | `picsou-mcp` |
| `uid` | owner user id | owner user id |
| `scope` | — | space-delimited granted MCP scopes |
| `role` | present | **absent** |
| `tv` | present | present |

`type=mcp` / `aud=picsou-mcp` is what enforces **Property A**: `JwtTokenAuthenticator` accepts
`type=mcp` only on `/mcp` and `type=access` only on `/api`. An MCP token presented to `/api/**`
(which `JwtAuthenticationFilter` also reads as a Bearer) is rejected → an OAuth MCP credential can
never reach the web surface. On `/mcp`, `AccessKeyAuthFilter` turns a valid MCP JWT into the **same
`AccessKeyAuthentication`** (owner `AppUser`, authorities = granted scopes) an access-key produces,
so `ScopeEnforcementAspect`, `UserContext`, and the whole `@Tool` layer work unchanged, and
Properties B (no `?memberId=` override) and C (scope-only authorities, never `ROLE_ADMIN`) hold.

### Consent, registration, persistence

- **Consent** is interactive: the AS `consentPage("/consent")` redirects to a React page (SPA route
  `/consent`, served by Spring's SPA fallback — it is deliberately NOT under `/oauth2`, which
  `SpaPaths.isBackend` keeps for the backend). The page reads the requested scopes via `GET /api/oauth2/consent-info` and
  submits a native form POST to `/oauth2/authorize` with one `scope` field per approved scope (deny =
  submit with none → `access_denied`). Only the logged-in user (password + TOTP) can approve, and
  the consent narrows scopes — it can never widen past `Scopes.ALL`. Every scope starts ticked;
  Picsou's own scopes are grouped as reading or writing, and a standard one such as `openid`
  under « Identité » (« Savoir qui vous êtes »), never among the writes.
- **No `scope` on the authorize request** (claude.ai sends none, #980): a client that requires
  consent is offered its registered scopes (RFC 6749 §3.3 default), and the member narrows them on
  the consent page. Before, the page had nothing to approve and the client got `access_denied`.
  A first-party client without consent (`picsou-ios`) keeps the scope-less grant.
- **Dynamic Client Registration** (`POST /oauth2/register`, RFC 7591) is open (unauthenticated per
  spec — harmless because issuing a token still requires login + consent). It creates public
  (`none` auth) PKCE clients with `requireAuthorizationConsent(true)` and the `picsou-mcp` client
  flag; scopes validated ⊆ `Scopes.ALL`; `redirect_uris` must be `https://` or loopback
  `http://127.0.0.1` / `http://localhost` with no fragment, commas, whitespace, or control
  characters (so comma-delimited storage round-trips identically), capped at 10 entries, 512 bytes
  per entry, and 1000 UTF-16 code units combined, then stored. `/oauth2/authorize` exact-matches
  the `redirect_uri`, except for a loopback one (`localhost`, `127.0.0.0/8`, `[::1]`): it may use
  any port as long as scheme, host, path and query match a registered URI (RFC 8252 §7.3), so MCP
  clients such as Claude Code, which register `http://localhost:<port>/callback`, can authorize.
- **Persistence:** the AS uses the JDBC repositories (`oauth2_registered_client`,
  `oauth2_authorization`, `oauth2_authorization_consent`, Flyway `V54`), so registered clients and
  authorizations survive redeploys. `picsou-ios` is seeded at startup if absent.
- **Revocation:** Settings → "Connected apps" (`GET/DELETE /api/connected-apps`, cookie-authed,
  member-scoped) lists and revokes OAuth authorizations, mirroring access-key revoke. Revoking an
  authorization deletes both the `oauth2_authorization` row and the matching
  `(registered_client_id, principal_name)` row in `oauth2_authorization_consent` in the same
  transaction so the client must go through interactive consent again to reconnect. On every request
  carrying an OAuth2-issued JWT (`type=mcp` or authorization-server `type=access`), the auth layer
  verifies that a live, non-invalidated `oauth2_authorization` row still exists for that token and
  principal, so both connected-app revocation and authorization-code replay invalidation reject the
  token immediately.
- **Username changes and member deletion:** Both `oauth2_authorization` and
  `oauth2_authorization_consent` key rows on `principal_name` (`app_user.username`) with no foreign
  key. `PATCH /api/auth/username` updates `principal_name` in both tables inside the same
  transaction as `app_user.username` (clearing any stale orphaned rows for the target username
  first), and `DELETE /api/family/members/{id}` removes the deleted user's rows from both tables in
  the same transaction.

## Key files

**Backend**
- `backend-rs/src/identity/oauth/mod.rs` — JDBC repos, `picsou-ios` seed, MCP-token claim customizer, `consentPage("/consent")`, metadata customizer (`registration_endpoint`), `MCP_CLIENT_SETTING`.
- `JwtTokenAuthenticator.java` — `authenticateMcpToken` (path-scoped: `type=mcp`+`aud=picsou-mcp` on `/mcp` only; `/api` requires `type=access`).
- `AccessKeyAuthFilter.java` — non-`psk_` Bearer on `/mcp` → MCP JWT → `AccessKeyAuthentication`.
- `McpAuthenticationEntryPoint.java` — `WWW-Authenticate` challenge on `/mcp` 401.
- `ProtectedResourceMetadataController.java` — RFC 9728.
- `backend-rs/src/identity/oauth/clients.rs` + `dto/ClientRegistration{Request,Response}.java` — RFC 7591.
- `backend-rs/src/identity/oauth/clients.rs` — `GET /api/oauth2/consent-info`.
- `backend-rs/src/identity/oauth/apps.rs` + `ConnectedAppResponse.java` — list/revoke.
- `backend-rs/src/mcp/tools/oauth2.rs` — `get_oauth2_session_status` now handles MCP-JWT sessions (no `AccessKey` row; `source="oauth2"`).
- `backend-rs/migrations/V54__oauth2_authorization_server.sql` — AS JDBC schema (blob columns → `text`; see Gotchas).

**Frontend**
- `pages/oauth/ConsentPage.tsx` (route `/consent`) + `features/oauthConsent/`.
- `features/connectedApps/` + `pages/settings/sections/ConnectedAppsSection.tsx` — Settings → Applications, under the access keys: one row per approved app with its permissions in words (`scopeSummary`, shared with the access keys; an unknown scope shows under its own id), the date it was connected and its last use, and a revoke button named after the app (`ConnectedAppsSection.test.tsx`).

**Reverse proxy**
- None in the app image since #342: `/.well-known/oauth-` is a backend prefix in `SpaPaths.isBackend`, so Spring answers it instead of the SPA fallback.

## Gotchas / Pitfalls

- **`oauth2_authorization` blob columns are `text`, not `bytea`.** `JdbcOAuth2AuthorizationService`
  only binds a column as binary when its JDBC-reported type is `Types.BLOB`; pgjdbc reports `bytea`
  as `Types.BINARY`, so a `bytea` column breaks the String write path. The vendor
  `oauth2-authorization-schema.sql` says so in its own comment. The migration keeps `text`.
- **Consent page must live outside `/oauth2`.** `SpaPaths.isBackend` keeps `/oauth2/*` for the
  backend; the SPA consent page is at `/consent` so the SPA fallback serves `index.html`.
- **`McpAuthenticationEntryPoint` uses `ServletUriComponentsBuilder.fromContextPath(request)`**, not
  `fromCurrentContextPath()` — `RequestContextHolder` is not bound when `ExceptionTranslationFilter`
  calls `commence()`. It is wired via two `defaultAuthenticationEntryPointFor(...)` mappings; a plain
  `.authenticationEntryPoint(...)` on the chain would override all default mappings.
- **DCR is open by design.** Registration alone grants nothing — a token requires login + consent.

## Deployment runbook (operator — the homelab edge is NOT in this repo)

For `mcp-picsou.patato.es` (→ `192.168.1.149`) the front reverse-proxy on the box must:
1. Have the Picsou stack **up** (a `502` on `/mcp` means the backend is down — `docker compose ps` / `up -d`).
2. **Publicly expose** (currently these return `403` at the edge): `/mcp`, `/oauth2/*` (authorize,
   token, jwks, **register**), and **`/.well-known/oauth-authorization-server`** +
   **`/.well-known/oauth-protected-resource`**. Without the `.well-known` paths, claude.ai's OAuth
   discovery fails and it falls back to a bogus `/authorize` — the original failure symptom.
3. Serve over HTTPS (Secure cookies during the in-browser login).

### Manual e2e check (once up + exposed)

`MCP_PROTOCOL=AUTO` is now the default and serves Streamable HTTP (`2025-11-25`) alongside legacy
SSE at `/mcp`. Operators who previously set `MCP_PROTOCOL=STREAMABLE` can keep it or remove it. See
[transport selection](./mcp-server.md#transport-selection-mcp_protocol) for details.

1. `curl -i https://<host>/mcp` → 401 + `WWW-Authenticate … resource_metadata=…`.
2. `curl https://<host>/.well-known/oauth-protected-resource` and `…/oauth-authorization-server` → JSON.
3. claude.ai → add custom connector `https://<host>/mcp` → OAuth → login (password+TOTP) → consent → connected.
4. Confirm `initialize` negotiates `2025-11-25` and `tools/list` includes `list_accounts`. Run a
   read tool and check the member's scoped data. OAuth completion alone is not a successful MCP check.
5. Settings → Connected apps → revoke → access lost immediately (subsequent `/mcp` calls return 401).

## Tests

Backend (`make test-backend`, Testcontainers Postgres where DB fidelity matters): schema migration, JDBC repo
wiring + `picsou-ios` seed, MCP-token claim shape, `authenticateMcpToken` path-scoping, `/mcp` JWT →
`AccessKeyAuthentication` + Property A denial, `/mcp` 401 challenge header, PRM/DCR/metadata
endpoints, consent-info, connected-apps list/revoke isolation, `OAuth2Tools` MCP-JWT session.
Frontend (`make test-frontend`): consent page scope selection + form submission,
connected-apps list/revoke.

**Not unit-testable** (needs a live public instance + the homelab edge): the full claude.ai
handshake — covered by the runbook above.

## Links

- ADR: [2026-07-12 remote-MCP OAuth authorization](../decisions/2026-07-12-remote-mcp-oauth-authorization.md)
- Related: [MCP server + access-keys](./mcp-server.md), [Budget + OAuth2 MCP tools](./mcp-budget-oauth2.md), [OAuth2 AS for iOS](../decisions/2026-07-03-oauth2-authorization-server-for-native-app.md)
