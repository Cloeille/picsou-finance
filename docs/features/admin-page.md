# Feature: Admin Page (instance settings)

> Last updated: 2026-12-17 (Members and access in Astryx: an add dialog that asks about access, a menu per member)

## Context

After the [first-launch Setup Wizard](./setup-wizard.md) finishes, the user has no way
to change CORS origins, the `Secure` cookie flag, Enable Banking credentials, or
toggle integrations on/off without editing rows in `app_setting` by hand. The Admin
page exposes those same `SetupService` writers behind a role-gated `/admin` route so
a self-host admin can reconfigure the instance from the browser.

The page also surfaces a **Members** section. « Ajouter un membre » opens a dialog that
asks for a name and whether the member gets **their own access** (a managed profile *and*
its login in one step, then a window with the activation link to pass on) or stays a
**profile managed by the administrator** (no login, one can be created later). Each member
row says who they are and how they reach Picsou (login, the sign-in methods with the
provider's own name, two-factor, or why there is no access), and a menu per member
creates or renews the activation link, resets a password by sending the same
`/activate/{token}` link with a fresh token, turns off two-factor, unlinks the provider
account and deletes a managed profile. The actions reuse `FamilyService` writers behind the existing
`/api/family/**` admin gate (`requireAdmin()`).

The login **username is derived from the display name** ("Jean Dupont" →
`jean.dupont`), replacing the legacy `member_<id>` scheme. `FamilyService`
slugifies the name (NFD accent strip, lowercase, non-alphanumeric runs → a single
dot, trimmed) and appends a numeric suffix (`.2`, `.3`, …) until unique. The
"Create user" flow is the two existing endpoints chained client-side
(`POST /api/family/members` then `POST /api/family/members/{id}/activate`) via the
`useCreateUserWithLogin` hook — no new endpoint.

## How it works

A single `AdminController` (`/api/admin/**`) wraps existing `SetupService` writers
(`writeSecurity`, `writeEnableBankingConfig`) and `IntegrationsService.enable / disable`.
URL-level guard: `.requestMatchers("/api/admin/**").hasRole("ADMIN")` in
`SecurityConfig`. The frontend mirrors the gate with a `RequireAdmin` route guard
that redirects non-admins to `/error/403`.

The `GET /settings` endpoint returns one `AdminSettingsResponse` containing the three
sub-sections so the page renders from a single query — no fan-out, single
`adminKeys.settings()` cache key invalidated by every mutation.

### Key files

Backend:
- `backend-rs/src/admin/settings.rs` — endpoints:
  `GET /settings`, `PUT /settings/security`, `PUT /settings/sync-schedule` (1 to 4 distinct
  `HH:MM` daily bank sync times in `APP_TIMEZONE`, stored in `app_setting` under
  `scheduler.daily-sync-times` and applied without restart), `PUT /settings/enablebanking`,
  `PATCH /settings/integrations/{key}?enabled=...`, plus EB keypair management
  `POST /settings/enablebanking/keypair` (idempotent generate) and
  `/keypair/import` (422 on a bad PEM). `GET /settings` reads EB credentials from
  the *resolved* `EnableBankingConfigProvider` (DB-then-env), not raw DB rows, so
  env-configured installs report their real values rather than blanks.
- `AdminSettingsResponse.java` — record with
  nested `SecuritySettings` and `EnableBankingSettings` (the latter carries a
  `privateKeyPresent` boolean so the UI can flag a missing key-file).
- `AdminSecurityRequest.java` — `@NotNull
  @Size(min=1) List<String> allowedOrigins`, `boolean secureCookies`.
- `AdminEnableBankingRequest.java` — three
  `@NotBlank` fields.
- `SecurityConfig.java:57` — the
  `hasRole("ADMIN")` matcher.
- `SetupService.java` — re-used writers
  (`writeSecurity` line 151, `writeEnableBankingConfig` line 168, `readSetting`
  line 186, `INTEGRATIONS` constant line 37).

Frontend:
- `frontend/src/pages/admin/sections/SyncScheduleSection.tsx` — the daily sync times, shown in
  Settings → Synchronisation to administrators (their one place, no longer under Banks and
  integrations): Astryx `TimeInput`s on a 24-hour clock and the server's zone as a city and a zone
  name (`readableTimeZone` in `lib/time-zone.ts`).
- `frontend/src/pages/admin/AdminSettingsSection.tsx` — Administration's four
  sections of Settings (Members and access, Banks and integrations, AI and
  categorisation, Diagnostics), one `useAdminSettings()` query; see
  [settings-page.md](./settings-page.md).
- `frontend/src/pages/admin/AdminPage.tsx` — `/admin` kept as an address: turns
  advanced mode on, then redirects `?tab=` to the section each former tab became.
- `frontend/src/pages/admin/sections/SecuritySection.tsx` — RHF +
  `useFieldArray` for CORS origins, `Controller` + `Switch` for the secure-cookie
  flag, Zod schema requires at least one origin.
- `frontend/src/pages/admin/sections/EnableBankingSection.tsx` — RHF over a
  `FIELDS` array, Zod with `.url()` on `redirectUri`.
- `frontend/src/pages/admin/sections/IntegrationsSection.tsx` — five hardcoded keys
  (`enablebanking, boursobank, traderepublic, finary, crypto`) toggled via
  `useToggleIntegration`.
- `frontend/src/pages/admin/sections/MembersSection.tsx` — Astryx card whose header holds
  « Ajouter un membre »; the add dialog (`DialogForm`, a `RadioList` for own access vs
  managed profile); one row per member (`MemberSummary`: avatar, name, status badge, login,
  sign-in methods, two-factor) with a `MoreMenu` of the actions the member allows (none on
  oneself, removals after a divider in red); the link window (`CopyValue`, the full URL to
  pass on, valid 7 days); confirmations named after the member. No email is sent
  (self-hosted, the admin transmits the link).
- `frontend/src/features/family/hooks.ts` — `useCreateUserWithLogin` chains
  `createMember` + `generateActivationLink` (one loading/error state, returns the
  activation link); plus `useFamilyMembers`, `useDeleteMember`,
  `useGenerateActivationLink`, `useResetMemberPassword`.
- `FamilyService.java` — `deriveUsername`
  slugifier (used by `generateActivationToken`) + member CRUD / token writers.
- `frontend/src/features/admin/api.ts` — `adminApi` (typed endpoints).
- `frontend/src/features/admin/hooks.ts` — `useAdminSettings`,
  `useUpdateSecurity`, `useUpdateEnableBanking`, `useToggleIntegration` (all
  invalidate `adminKeys.settings()`).
- `frontend/src/features/auth/guards.tsx` — appended `RequireAdmin`
  (`user.role !== 'ADMIN'` → `/error/403`).
- `frontend/src/app/routes.tsx` — lazy route
  `{ path: 'admin', element: <SuspensePage><RequireAdmin><AdminPage /></RequireAdmin></SuspensePage> }`,
  now the redirect.
- `frontend/src/components/layout/AppSidebar.tsx` — admin-only `DropdownMenuItem`
  with the `Shield` icon, before Logout, opening Settings → Members and access.
- `frontend/src/pages/settings/settings-sections.ts` — Administration's sections
  in the Settings list, for an administrator in advanced mode.
- `frontend/src/i18n/locales/{fr,en,de,es}.json` — `admin.*` namespace + `nav.admin`.

### Flow

```
User opens an Administration section (Settings list, or the account menu's "Admin")
    │
    ▼
visibleSections: role ADMIN and advanced mode ?  ── no ──► the address falls back
    │ yes                                               (a direct API call answers 403)
    ▼
AdminSettingsSection mounts → useAdminSettings() → GET /api/admin/settings
    │
    ▼
Render the section's blocks (e.g. EnableBankingSection)
    │
    ▼
On submit / toggle ──► PUT or PATCH ──► invalidate adminKeys.settings()
                                          ──► sections re-render with fresh data
```

## Enable Banking call log

The admin page's "Diagnostic API Enable Banking" card (`EnableBankingDebugSection.tsx`) opens
the raw HTTP exchanges with Enable Banking, so a maintainer can ask a user for the provider's
actual answers when a sync goes wrong (`GET` / `DELETE /api/admin/enablebanking/call-log`,
admin role only).

- **Recording is always on.** Every request to Enable Banking goes through one function, `call`
  in `backend-rs/src/sync/enable_banking/connector.rs`, which records each response it receives
  in `EnableBankingCallLog` (`backend-rs/src/admin/mod.rs`), whatever its status: time, method,
  URL with its query, status and body. A call that gets no response (timeout, refused connection,
  a body past the connector's own size limit) is not recorded; the sync error reports those.
- **Memory only, bounded.** At most the 200 newest calls, newest first, lost on restart and
  cleared by "Vider". Each stored body is capped at 256 K characters and then ends with
  `…[truncated, N characters in total]`, cut on a whole character. All stored bodies together
  stay under 8 M characters, the oldest calls going first, so repeated bank searches (the catalog
  answers in megabytes) cannot weigh on a small instance's memory.
- **Request bodies are not captured** (stored as `""`): only `POST /auth` and `POST /sessions`
  send one, and the responses are what diagnose a sync.
- **Raw, not masked.** IBANs, holder names, balances, transactions and session ids stay as the
  bank sent them, because they are what is being debugged (matching a card to its account needs
  the IBAN). The dialog states it, and the `.txt` export (`ebCallLogExport.ts`) opens with an
  English warning to review the file before sharing it publicly. Both name the session ids: the
  server log only ever shows their fingerprint, the call log shows them whole.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| URL-based `hasRole("ADMIN")` in `SecurityConfig` | One line, no annotations on every endpoint, hard to forget. | `@PreAuthorize("hasRole('ADMIN')")` on each method (easy to omit on a new endpoint). |
| Re-use `SetupService` writers | Same persistence path as the wizard → one source of truth for `app_setting` semantics (CSV joining for origins, key naming). | Dedicated `AdminService` duplicating the upsert logic (drift risk). |
| Single `GET /settings` aggregating all three sections | Page renders from one query, one cache key, trivial invalidation. | Three separate endpoints (`/security`, `/enablebanking`, `/integrations`) — more calls, three cache keys to invalidate. |
| `PATCH /settings/integrations/{key}?enabled=bool` | Each toggle is independent; matches the per-integration mental model. | A single `PUT` accepting the full integrations map (a stale UI state could clobber another concurrent change). |
| Frontend `RequireAdmin` mirrors the backend gate | Admin link must not show for non-admins, even if they could be tricked into navigating. | Pure backend gate with a 403 page — UI shows a dead link. |
| `useFieldArray` for CORS origins | The wizard's Security step also takes a list; UX consistency, plus easy add/remove without manual array splice. | Comma-separated text input (parses ambiguously, no per-row validation feedback). |

## Gotchas / Pitfalls

- **`hasRole("ADMIN")` requires the `ROLE_` prefix in the security context.**
  `JwtAuthenticationFilter` builds authorities as `"ROLE_" + user.getRole().name()`,
  so `hasRole("ADMIN")` (which strips the prefix) lines up. If anyone refactors the
  filter to store bare role names, the admin guard silently becomes a no-match and
  every admin user starts getting 403s.
- **CORS origins are stored as a single CSV string** in `app_setting`
  (`cors.allowed-origins`). `getSettings` does `Arrays.asList(s.split(","))` — if the
  value is empty the result is a single empty string, not an empty list. The frontend
  Zod schema (`.min(1)` on each entry) catches the empty-string row, but if you
  bypass the form and POST a single `[""]` you'll write back the literal empty value.
  `SetupService.writeSecurity` is the only safe writer; do not duplicate the CSV
  formatting elsewhere.
- **The integration toggle shows the *effective* state, not the raw flag.**
  `getSettings` reports `integrationsService.isEffectivelyEnabled(key)`, which ORs
  the stored `app_setting` flag with a cheap per-integration config probe: Enable
  Banking → `EnableBankingConfigProvider.isConfiguredLenient()` (creds + key
  present, no parsing); Trade Republic / Finary → a login-session row exists;
  BoursoBank (network-only) / crypto (nothing to detect) → fall back to the flag.
  This is why an install configured purely via `.env` / docker-compose — which
  never ran the wizard, so the flag stayed `false` — still shows its integrations
  *on*. Consequence: an env-configured integration **cannot be turned off** from
  the toggle (the connector reads env directly and ignores the flag, so a `PATCH`
  to `false` snaps back to `on` on the next `GET`). The switch reflects reality
  rather than a stale boolean — to disable, remove the env config / delete the
  session.
- **Toggling an integration off does not delete its credentials** (TR session,
  Bourso session, EB requisitions, encrypted exchange API keys). It only flips the
  `app_setting` flag. Re-enabling restores prior connectivity. By design — flipping
  a sync provider off temporarily must not nuke the user's stored secrets.
- **Changes to `cors.allowed-origins` and `app.secure-cookies` take effect without
  restart** because `DynamicCorsConfigurationSource` reads them from `app_setting`
  on each request and the cookie helper reads `secure-cookies` per response. (The Rust
  backend caches both and invalidates the copy in `settings::upsert_security`, which every
  writer uses; see [security-cors-cookies.md](./security-cors-cookies.md).) If
  someone reverts to `@Value`-based static config, the admin page will appear to
  succeed but nothing will actually change until the container restarts.
- **`PATCH` must remain in CORS allowed methods.** The integrations toggle uses
  `PATCH`; if `SecurityConfig.corsConfigurationSource` ever loses `PATCH` from its
  methods list, every toggle will preflight-fail in the browser with no server-side
  log entry.
- **Settings page card and sidebar dropdown both gate on `user?.role === 'ADMIN'`
  client-side.** This is a usability-only check; the real authorization is the
  backend matcher. Don't be tempted to remove the duplicate gate "to DRY it" — they
  guard different things (link visibility vs. endpoint access).
- **The username is derived only when the login is first created**
  (`generateActivationToken`, `existingUser == null` branch), not at managed-profile
  creation — the `AppUser` doesn't exist until then. Renaming a member afterwards
  (`updateDisplayName`) does **not** change an already-issued login username; that's
  intentional (a login identifier is stable). The slug uses only `[a-z0-9.]`, a
  subset of the `[A-Za-z0-9._-]` setup pattern, so it's always a legal username.
- **Adding a member with their own access is two chained requests, not atomic.** If the
  second call (`/activate`) fails after the profile is created, you get a managed profile
  with no login — recoverable from the same screen via the member's « Créer un accès ».
  No new backend endpoint was added precisely to reuse this idempotent recovery path.
- **Shared `adminKeys.settings()` query must not wipe dirty forms.** Because every admin
  mutation (keypair generate/import, sync schedule, AI settings, telemetry) invalidates
  `adminKeys.settings()` — and TanStack Query also refetches on reconnect or after its
  60 s `staleTime` — `EnableBankingSection` and `SecuritySection` only sync incoming
  `settings` props when the form is pristine (`!formState.isDirty`) and values actually
  changed, and call `reset(...)` explicitly after a successful save or CORS env reload.

## Tests

- `AdminControllerTest.java` —
  Mockito tests covering the four endpoints: `getSettings` aggregation,
  `updateSecurity` and `updateEnableBanking` delegation to `SetupService`,
  `toggleIntegration` with `enabled=true/false`. URL-level role gate is enforced by
  Spring Security and not exercised by these unit tests; coverage relies on the
  `SecurityConfig` matcher being correct.
- `backend-rs/tests/integration/family/members.rs` — Mockito tests
  for the username derivation in `generateActivationToken`: simple slug, accent +
  space normalization (`Jean Dupont` → `jean.dupont`, `Élodie` → `elodie`),
  collision suffix (`alice` → `alice.2`), and the blank/non-alphanumeric fallback
  (`!!!` → `user`).
- No dedicated integration test for the role gate (manual verification — same
  approach as `security-cors-cookies.md`). A future MockMvc slice test asserting a
  USER-role request is rejected with 403 would close the gap.
- `backend-rs/src/admin/mod.rs` (unit tests) — the call log caps a stored body on a whole
  character and says how long it was, and keeps the newest calls within the entry and character
  budgets.
- `sync::enable_banking::connector::every_answer_of_enable_banking_reaches_the_admin_call_log` —
  pins the connector's wiring against a local HTTP server, successful and failed answers alike.
  The writer was once dropped by a merge conflict resolution, and was missing again in the Rust
  port: the panel stayed empty without a failing test.
- `frontend/src/pages/admin/sections/MembersSection.test.tsx` — the rows name the sign-in
  methods with the provider (and fall back to "SSO"), no actions on oneself, adding with an
  access shows the full link while a managed profile mints none, creating access and
  resetting a password show their links, a managed profile deletes after a plain
  confirmation while a member who signed in needs their name typed, and the unlink flows.
- `frontend/src/pages/admin/sections/EnableBankingDebugSection.test.tsx` — the raw-data warning
  in the dialog and at the top of the export.
- `frontend/src/pages/admin/sections/EnableBankingSection.test.tsx` and
  `frontend/src/pages/admin/sections/SecuritySection.test.tsx` — verify dirty forms keep
  unsaved edits across `settings` refetches, pristine forms sync external updates, saves
  reset dirty state only on success, and reloading CORS from env updates origins while
  preserving an unsaved `secureCookies` toggle.
- `frontend/src/pages/admin/AdminSettingsSection.test.tsx` — each section's blocks, the desktop
  app's single member, the retry; `frontend/src/pages/admin/AdminPage.test.tsx` — the `/admin`
  redirect and the state it keeps.
- Other admin sections: `make test-frontend` plus their own Vitest files where present.

## Links

- Related ADR:
  [`docs/decisions/2026-04-25-admin-page-reuses-setup-writers.md`](../decisions/2026-04-25-admin-page-reuses-setup-writers.md)
  — why we reuse the wizard's writers behind a URL-level role gate.
- Sister feature (initial config): [`setup-wizard.md`](./setup-wizard.md) —
  same writers, different surface.
- CORS / cookie semantics this page edits:
  [`security-cors-cookies.md`](./security-cors-cookies.md).
- Frontend error display used by every admin section:
  [`frontend-error-display.md`](./frontend-error-display.md).
