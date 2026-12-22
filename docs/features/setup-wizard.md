# Feature: First-launch Setup Wizard

> Last updated: 2026-12-17 (screens redesigned in Astryx)

## Context

A fresh Picsou install used to require hand-editing `.env` with 13+ values — including
`openssl rand` runs and PKCS8 key juggling — and a malformed `APP_PASSWORD_HASH` hard-
failed Spring at startup with an unfriendly stack trace. The wizard replaces all of that
with a guided, web-based flow the first time the app is opened.

## How it works

The bootstrap runs on two levels.

- **Invisible (`SecretBootstrap`)** generates `JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY` into
  `$PICSOU_SECRETS_DIR` (`/data/.secrets` in the Docker image) when the corresponding env vars
  are unset. It reads `POSTGRES_PASSWORD` from the environment or an existing file but never
  generates it. It is an `EnvironmentPostProcessor`, so it runs before
  any bean: those secrets are consumed by bean constructors (`JwtUtil`, `CryptoEncryption`)
  and by Flyway before any DB-backed config is available.
- **Visible (web wizard)** is served at `/setup` while `setup.state != COMPLETE`. It
  walks the user through: admin account → CORS & secure cookies → integration picker →
  per-integration sub-flows → Done (with confetti + auto-login).

`SetupFilter` short-circuits every non-setup request with `503 setup_required` before
setup is complete, and with `410 Gone` after — so a stale browser tab can never re-POST
admin creation.

### Restoring an archive from the first screen

On a fresh instance (setup not complete, no account), the welcome screen can restore an encrypted
archive made by `picsou export-archive` or by Settings instead of creating an account:
`POST /api/setup/import-archive` stages it and the server restarts to apply it. While that is
pending, `GET /api/setup/status` returns `archiveImport: {"state": "pending"}`, then, once the
server is back, `done` (with counts) or `failed` (with a `code`). A failed import keeps the
existing data and the setup state as they were. Usually that is the first screen. If another
request created an account after the archive was staged, the start rejects the import
(`TARGET_NOT_EMPTY`), keeps that account, and setup stays where it had advanced to. Details:
[docker-desktop-archive.md](./docker-desktop-archive.md). On PostgreSQL it needs `PICSOU_SECRETS_DIR`, and a `CRYPTO_ENCRYPTION_KEY` in the environment blocks it.

In the UI, the entry point is a ghost button, "J'ai déjà des données Picsou", under the primary action
of the first screen: `DesktopWelcomeStep` on desktop and `SetupStepIntro` on Docker. Both render
`ImportArchiveEntry`, which opens the shared `ImportArchiveDialog` (file, passphrase, upload
progress, restart wait, then a message for `done` or `failed`). It is shown only while
`state === PENDING_ADMIN` and hidden in demo mode; `done` sends the user to `/login`.

### SSO admin step

`GET /api/setup/status` also carries `referenceCurrency`, the ISO 4217 code every converted total
is expressed in (net worth, snapshots, allocation, budget). It is `EUR` on every instance for now
(`REFERENCE_CURRENCY` in `setup_auth/setup.rs`): valuation and FX still convert to EUR, so naming
another currency would only relabel EUR figures. `useSetupStatus` copies it into the app store,
and `useMoney()` formats any amount given without a currency in it (#849).

`GET /api/setup/status` carries `sso: { enabled, providerName, adminBootstrap }`.
`adminBootstrap` is `true` whenever `SSO_ADMIN_GROUP` is set. The admin step then shows no
password form:

- SSO enabled: a **"Continue with <provider>"** button (`SetupAdminSso.tsx`) posts the SSO start
  form with `intent=setup`. The callback requires membership of `SSO_ADMIN_GROUP`
  (`NOT_IN_ADMIN_GROUP` otherwise), and `SetupService.seedSsoAdmin` creates the member, a
  password-less `ADMIN` and the linked identity in one SERIALIZABLE transaction, under the same
  `PENDING_ADMIN` CAS and "no user yet" guards as `seedAdmin`. A lost race redirects with
  `SETUP_ALREADY_CLAIMED`. The audit entry is `setup.admin.created` with `method=sso`. The user
  lands on `/setup/security` signed in with session-scoped cookies; the rest of the wizard is
  unchanged.
- SSO not usable (invalid configuration): a notice explains the misconfiguration. The server
  still refuses `POST /api/setup/admin` with 409 `SSO_ADMIN_REQUIRED` while `SSO_ADMIN_GROUP` is
  set, so whoever reaches a fresh instance first cannot claim it with a password.

The Done screen has no stashed password for an SSO admin, so it probes the session the callback
opened (`POST /api/auth/refresh`) instead of logging in. See [sso-login.md](./sso-login.md).

### Screens

Every step opens with `SetupHeader` (a centred title, one or two sentences under it) and is built
from Astryx components: `TextInput`, `Switch`, `CheckboxInput`, `Banner`, `Button`, and a full-width
stack of buttons, primary first. Forms say nothing until the first press of their button, then
say under each field what blocks, put the focus on the first such field, and send nothing; the
button is never disabled for a missing value, only held (`isLoading`) while a request runs.

- **Security.** One field per allowed address, prefilled with the page's own origin, with a
  button to add one and one to remove each. Addresses are normalised and deduplicated before
  they are sent (`toOrigin`, shared with Administration). Secure cookies are a switch, on by
  default only over HTTPS, with the same warning as Administration for plain HTTP.
- **Integrations.** A search field and a scrolling `TabList` of service types filter one grid of
  `SelectableCard`s; a search that matches nothing offers to show every service again. The line
  under the grid counts the ticked services, and the primary button reads "Passer cette étape"
  while none is ticked.
- **Services that need no setup now** (BNP Paribas, Trade Republic, Revolut, Finary, Bourse
  Direct, Fortuneo, La Banque Postale) share `AcknowledgeStep`: the service's logo and name, what
  happens after setup, and two buttons. The acknowledgement is best effort except for Fortuneo
  and La Banque Postale, whose step stays put and says why when it fails.
- **BoursoBank** checks its connector on arrival and says in a banner whether it answers; a
  connector down without a hint from the server still gets ours. **Crypto** prepares the
  encryption key on arrival and names where it comes from.
- **Done.** A failed `POST /api/setup/complete` is a screen of its own with the server's reason
  and a retry, without confetti and without probing the session.

### Key files

Backend:
- `backend-rs/src/setup_auth/` — all `/api/setup/*`
  endpoints (public, rate-limited by Bucket4j).
- `SetupService.java` — state-machine
  transitions (`PENDING_ADMIN → IN_PROGRESS → COMPLETE`) and admin seeding (`seedAdmin`,
  and `seedSsoAdmin` for the SSO first admin).
- `backend-rs/src/setup_auth/audit.rs` — append-only
  `setup_audit` table writes; swallows its own errors so audit failure never blocks a
  controller response.
- `backend-rs/src/setup_auth/enable_banking.rs` —
  idempotent RSA-2048 PEM generation at `/data/keys/enablebanking-private.pem` (POSIX
  `0600`).
- `CryptoKeyGeneratorService.java` —
  idempotent AES-256 key checker/writer. If `CRYPTO_ENCRYPTION_KEY` is already present
  in the running process (the normal bare-metal `.env.local` flow), the wizard treats
  that as configured and does not touch Docker's `/data` path. Otherwise it writes the
  same `/data/.secrets/crypto_key` path as `SecretBootstrap`.
- `SetupFilter.java` — 503/410 gate.
- `DynamicCorsConfigurationSource.java` — reads
  `cors.allowed-origins` from `app_setting` so the wizard's Security step takes effect
  without a container restart.
- `backend-rs/migrations/V25__setup_state.sql` — conditional seed:
  `setup.state='COMPLETE'` for existing installs (admin already present), else
  `'PENDING_ADMIN'`.
- `backend-rs/src/crypto/secrets.rs`: resolves the secrets from
  `PICSOU_SECRETS_DIR` before any bean exists, generating the JWT and encryption keys (Docker
  and bare metal).

Frontend:
- `frontend/src/pages/setup/SetupLayout.tsx` — the centered hero layout, top progress
  bar, language switcher, step pill.
- `frontend/src/pages/setup/HelloGreeting.tsx` — the opener: "Bonjour", "Hello", "Hallo" and
  "Hola", one per language the app speaks, the reader's own first, in the heading face (Libre
  Franklin, as the title after it); `prefers-reduced-motion` aware.
- `frontend/src/pages/setup/SetupStep{Intro,Admin,Security,Integrations,Complete}.tsx`
  — the main-line steps; `SetupAdminSso.tsx` is the admin step's SSO mode.
- `frontend/src/pages/setup/integrations/SetupStepEnableBanking.tsx` + 5 substep
  components under `enablebanking/` — the guided EB flow.
- `frontend/src/pages/setup/integrations/SetupStep{BoursoBank,Crypto}.tsx` — the steps that check
  something on arrival; `AcknowledgeStep.tsx` and its one-line wrappers
  (`SetupStep{Bnp,BourseDirect,TradeRepublic,Revolut,Finary,Fortuneo,Lbp}.tsx`) — the others.
- `frontend/src/pages/setup/components/Import{ArchiveEntry,ArchiveDialog}.tsx` — the archive import
  from the first screen.
- `frontend/src/features/setup/{api,hooks,schemas,guards}.tsx` — dedicated axios
  client (no 401 interceptor), react-query hooks, zod schemas, route guards.
- `frontend/src/stores/setup-flow-store.ts` — Zustand (persisted to sessionStorage) for
  selected integrations, EB draft, admin display name.
- `frontend/src/stores/setup-credentials.ts` — in-memory-only admin credentials for
  post-setup auto-login. Deliberately not persisted.

### Flow

```
First boot
    │
    ▼
SecretBootstrap       ──► writes $PICSOU_SECRETS_DIR/{jwt_secret,crypto_key}
                              (generated when unset; a supplied value is copied
                               when its file is missing; an existing file is never
                               overwritten; postgres_password is only read, never written)
    │
    ▼
Spring boots → Flyway V25 seeds setup.state='PENDING_ADMIN'
    │
    ▼
User opens http://host:8080  ──► RequireSetup redirects /login → /setup
    │
    ▼
Hello greeting → Admin (password, or SSO when SSO_ADMIN_GROUP is set) → Security → Integration picker
    │                                    │
    │                                    ├─ Enable Banking: 5 substeps
    │                                    ├─ BoursoBank: sidecar ping
    │                                    ├─ Bourse Direct: post-setup login acknowledgement
    │                                    ├─ Trade Republic: ack
    │                                    ├─ Finary: ack
    │                                    └─ Crypto: ensure key exists
    │
    ▼
Done → POST /api/setup/complete → auto-login (or session probe after SSO) → /
```

### Enable Banking registration and key import

Upgrading the RSA library leaves the stored PKCS#8 key in place. The wizard derives the
public key from that file when it exists. Both the connection test and the sync connector
sign with the same validated RSA key, including older two-prime keys whose factors
differ in bit length. New server-generated keys use the operating
system's random number generator and retain the RSA-2048 format.

The wizard keeps five substeps, framed by `EBSubstepShell`: the step count, a bar that fills
with it, and "Passer Enable Banking", which changes nothing on the server. Each step replaces the
page in place, so moving on scrolls back to the top and puts the focus on the new title.
Registration guidance appears before the Application ID and key forms:

1. Explain Enable Banking. The sign-in page accepts an email address and sends a one-time
   link. It creates the account on first sign-in.
2. Register a **Production** application. Copy the callback URL and fill in the name,
   description, data-protection contact email, Privacy URL, and Terms URL. The wizard
   links to `SECURITY.md` and `LICENSE` as possible values for a personal instance.
   Operators must review whether these describe their own use. Keep the default browser
   key generation and retain the downloaded `<application-id>.pem` file. Before continuing,
   choose **Activate by linking accounts** and authorise the accounts. **Request activation**
   is the commercial path. Restricted mode permits only accounts linked in the Control Panel.
   Link another bank's accounts there before adding it in Picsou later.
3. Enter the Application ID. The downloaded filename without `.pem` contains the same ID.
4. The application's key, worded and laid out as in Administration. Choosing the downloaded
   file imports it at once. "Advanced" holds pasting its content and having the server make a
   key whose public part (`EnableBankingPublicKey`, shared with Administration) is registered at
   Enable Banking. Entering the step never makes a key. A server public key is not a
   certificate. If registration asks for a certificate, use Enable Banking's default browser
   generation and import its PEM.
5. Test the configuration. Success names Enable Banking and waits for **Continue** before
   opening the next selected integration. The confirmation explains that connecting accounts
   in Picsou happens after setup. The configuration test does not import bank accounts.

The draft stores a `keyPair` containing how the key came (`import` or `generate`) and its public
PEM. Returning to the key step shows an imported key as imported, and reopens "Advanced" on a
key made here with its public part. Older drafts without this metadata ask for the key again:
Continue without a key says so under the file field. A key made here is never shown as an
imported one. The private PEM stays in component memory and is cleared after import. Transport
failures use the shared translated error formatter.

This change retains the existing step order. A separate activation substep or a combined
Application ID and PEM form remains possible follow-up work.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Two-layer bootstrap (`SecretBootstrap` + web) | `JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY` are consumed in bean constructors before the DB is available, so they can't live in DB. | Storing every secret in DB (wouldn't boot). |
| `setup.state` as a DB row | Survives container restarts; single source of truth; Flyway can conditionally seed it. | Env var (ephemeral); file on disk (hard to CAS). |
| SERIALIZABLE + CAS on admin creation | Two concurrent POST /admin calls on a fresh install can't both succeed. | Optimistic Hibernate version (doesn't block the second transaction). |
| In-memory stash for auto-login | Password must never hit sessionStorage; refresh loses auto-login but never leaks credentials. | Persisting credentials in the Zustand store. |
| Pure-CSS confetti | Zero new dep, gzip-free celebration, trivial `prefers-reduced-motion` guard. | `canvas-confetti` (~7kB, yet another supply-chain concern). |
| Dedicated axios client for `/api/setup/*` | The main `api` instance has a 401 → refresh → `/login` interceptor that would bounce unauthenticated wizard calls. | Sharing the main client and special-casing 401 (fragile). |
| Idempotent EB keypair | Re-generating the public PEM from an existing private key never invalidates what the user already uploaded to Enable Banking. | Overwriting on every call (silent data loss). |
| Greeting in the heading face, in the app's four languages | One type family everywhere (DESIGN.md's Two-Family Rule), no extra font to ship, and only languages the app can then be used in. | A handwritten face (Homemade Apple, never committed: browsers drew a system cursive instead) and twelve greetings, eight in languages Picsou does not offer. |
| Spring-level CSP + security headers | Spring serves `index.html` too, so one header customizer covers the SPA, the API and the authorization server ([ADR](../decisions/2026-11-03-spring-serves-the-spa.md)). | nginx-level headers (a second copy to keep in sync, and missing on direct backend access). |

## Gotchas / Pitfalls

- **`CryptoKeyGeneratorService` must not write Docker's `/data` path when
  `CRYPTO_ENCRYPTION_KEY` is already loaded from `.env.local`.** Bare-metal macOS
  installs often cannot create `/data`; the runtime env key is already sufficient for
  encryption. If a file fallback is needed, `CryptoKeyGeneratorService` and
  `SecretBootstrap` still share `/data/.secrets/crypto_key`. Covered by
  `CryptoKeyGeneratorServiceTest.ensureKey_treatsConfiguredRuntimeKeyAsExistingWithoutWritingFile`
  and `ensureKey_isIdempotent_neverOverwritesExistingKey`.
- **V25 migration seeding logic** reads `EXISTS(SELECT 1 FROM app_user)` and seeds
  `setup.state='COMPLETE'` for existing installs. If you rename `app_user` don't
  forget this query.
- **`SetupFilter` returns 410 Gone (not 404) after setup completes**, per the plan's
  production-hardening section. The frontend interceptor recognizes both 503 (redirect
  to `/setup`) and 410 (redirect to `/`).
- **`SetupAuditService.record()` swallows its own exceptions**. A DB hiccup during
  audit must never block the controller response — audit is observability, not
  correctness. It writes in a transaction of its own (`REQUIRES_NEW`) and catches outside
  it: a failed insert inside the caller's transaction would otherwise mark that
  transaction rollback-only, and an activation or role change would roll back with it.
  The flip side: an audit row commits even if the caller's transaction fails afterwards.
- **The EB keypair endpoint is idempotent but the underlying file is the source of
  truth.** Deleting `/data/keys/enablebanking-private.pem` out-of-band and re-running
  the wizard will hand the user a new public PEM and invalidate what they uploaded to
  Enable Banking. A proper key-rotation flow is explicitly out of scope for this
  wizard.
- **Auto-login at the Done screen is best-effort.** If the user refreshes mid-wizard,
  the in-memory credentials are lost; the Done screen then probes the existing session
  (the path an SSO admin always takes) and falls back to the login page if it is gone.
  setup.state is COMPLETE either way; no data is lost. `SetupOnly` keeps `/setup/done`
  mounted after `POST /api/setup/complete` flips `needsSetup` to `false` only when the
  user entered `/setup/done` while setup was still needed, so auto-login, the summary,
  and the CTA can complete; direct visits to `/setup/done` after setup is complete still
  redirect to `/`.
- **The "pick integrations" step writes nothing to the DB.** Flags only flip when the
  corresponding sub-step completion endpoint is hit (e.g., `/enablebanking/test`
  returning `ok: true`). This is deliberate: ticking EB but then skipping the substeps
  should not leave the app thinking EB is configured.
- **Client-side admin validation errors are i18n keys.** `setupAdminSchema` uses
  `auth.validation.*` messages; every new key must exist in both locale files or the
  wizard will show raw translation keys under the form fields. Inline errors should
  only be shown after the user has typed into the field; empty untouched fields keep
  their neutral helper copy.
- **Setup loading is a delayed centred spinner.** The `/setup` guards and the
  `SetupLayout` fallback use `RouteSpinner`, which paints nothing for the first 200 ms
  and then a centred spinner. Step fallbacks inside the wizard frame stay `null`. The
  dashboard `LoadingSkeleton` must not be used there; it flashes dashboard-shaped grey
  placeholders before the wizard appears.
- **Setup form scale is intentionally consistent.** Single-column steps are `max-w-md`
  (Enable Banking `max-w-xl`, for its checklist), open with `SetupHeader`, and stack their
  buttons full width, primary first, with no decorative uppercase surtitles. New wizard steps
  should keep that frame unless the page has a distinct reason.
- **`SetupFilter` must anchor its `addFilterBefore(...)` to a Spring-Security-registered
  filter class (e.g. `UsernamePasswordAuthenticationFilter`), not to a custom one like
  `JwtAuthenticationFilter`.** Passing a custom class as the anchor throws
  `IllegalArgumentException: "... does not have a registered order"` at context-load
  time because Spring Security's `FilterOrderRegistration` only knows the order of its
  own filters. No unit/slice test in the current suite instantiates `SecurityConfig`'s
  real `filterChain` bean, so this class of bug only fails at container boot — verify
  wiring changes with a live `docker compose up`.

## Accessibility

Manually verified for the touched components (no axe-core in CI yet — documented as
future work):

- Every interactive element meets `4.5:1` contrast against its background.
- Full keyboard traversal works on every step (Tab / Shift+Tab / Enter / Space / Esc).
- The admin password field includes a keyboard-focusable visibility toggle with a
  translated `aria-label`; toggling it only changes the input type (`password`/`text`).
- Each `IntegrationCard` is an Astryx `SelectableCard`: a checkbox named after the service,
  the whole card being the hit target.
- `aria-live="polite"` on the greeting announcer and the integrations-selected counter;
  outcomes (BoursoBank, crypto key, Enable Banking test) are banners with `role="status"`
  or `role="alert"`.
- `prefers-reduced-motion` honored by: HelloGreeting (collapses to a static render),
  step transitions (`animate-setup-slide-in` → no-op), confetti (pieces hidden).
- Focus styling uses the global `:focus-visible` ring from `index.css`.
- Skip-to-content link at the top of `SetupLayout`; it is visually hidden by default
  and becomes visible when focused.

## Security posture

- **Rate limiting** on `/api/setup/*` via Bucket4j (10 rpm / IP). 429 on breach.
- **Headers** (set by Spring Security, app-wide):
  `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy:
  strict-origin-when-cross-origin`, `Permissions-Policy: camera=(), microphone=(), geolocation=()`.
- **`Strict-Transport-Security` is opt-in**, not app-wide: it is only sent when
  `HSTS_ENABLED=true` (see [docker-deployment.md](./docker-deployment.md)). Enabling it
  with a locally-issued certificate locks users out — the browser drops the
  "proceed anyway" bypass. Do not assume HSTS is enforced on a deployment.
- **CSP** (Spring Security):
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src
  'self' data: https:; font-src 'self'; connect-src 'self'; frame-ancestors 'none'`.
  `'unsafe-inline'` is only in `style-src` because Tailwind's JIT injects inline
  styles; there is no inline script allowance.
- **Audit trail** in the `setup_audit` table for `setup.admin.created`,
  `setup.integration.enabled`, `setup.security.updated`, `setup.completed` — valuable
  forensics for a self-host admin who wants to know "who ran setup on this machine".
- **Single-account seeding.** The wizard seeds exactly one account. `SetupService.seedAdmin`
  rejects any call once one user already exists (`AppUserRepository.count() > 0`),
  regardless of `setup.state` — so a second, differently-named `role=ADMIN` account can no
  longer be planted through `POST /api/setup/admin` during the `IN_PROGRESS` window (after
  the first admin is seeded but before `/api/setup/complete` is called). Further accounts
  are created from the authenticated Family admin UI, never from the wizard.
  `seedSsoAdmin` applies the same guards.
- **SSO bootstrap only through the group.** With `SSO_ADMIN_GROUP` set, the password admin
  form is refused server-side (`SSO_ADMIN_REQUIRED`), even when the rest of the SSO settings
  are invalid. `APP_USERNAME`/`APP_PASSWORD_HASH` still win if set (a WARN is logged).

## Running without Docker

Bare-metal installs (`mvn spring-boot:run`) set `PICSOU_SECRETS_DIR`. The app generates
`JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY` there on first start and reuses them afterwards. The
Maven project is `backend/` (there is no root `pom.xml`), so the path is relative to it, and
`backend/.local/` is gitignored:

```bash
cd backend
export PICSOU_SECRETS_DIR=.local/secrets
mvn spring-boot:run
```

Spring does not read `.env`: export every variable you set, `PICSOU_SECRETS_DIR` included, in the
shell that starts Maven.

The app never generates the database password, because it cannot change the database's own.
It stays `picsou`, which matches the PostgreSQL container in
[CONTRIBUTING.md](../../CONTRIBUTING.md), unless you export `POSTGRES_PASSWORD` or
`SPRING_DATASOURCE_PASSWORD`. Exporting `JWT_SECRET`, `CRYPTO_ENCRYPTION_KEY` or
`POSTGRES_PASSWORD` yourself wins over the files. The wizard itself works identically.

## Privacy

The wizard makes zero outbound requests on first load:

- Its only faces are the app's own bundled fonts — no Google Fonts CDN hit.
- No analytics, no telemetry, no Sentry-style error reporter. Opt-in telemetry
  ([telemetry.md](./telemetry.md)) is never active before an admin consents, and the
  wizard runs before any admin exists.
- The only outbound call is the user-initiated "Test connection" for Enable Banking,
  which goes to EB's official API.

## Tests

- `SetupServiceTest` — state transitions (`PENDING_ADMIN → IN_PROGRESS → COMPLETE`),
  SERIALIZABLE CAS on admin claim, bcrypt-hash rejection, idempotent seed when user
  already exists, rejection when any account already exists (second-admin backdoor),
  CSV origin persistence, empty-origin rejection, consistent integration-key formatting,
  and `seedSsoAdmin` (password-less admin + identity, same guards).
- `SsoLoginIntegrationTest` (scenarios 1-2) — an SSO `login` while setup is pending never
  authorizes; the `setup` intent claims the first admin exactly once.
- `SetupControllerTest` — endpoint-level: admin seed returns 410 after completion,
  EB keypair regenerate-flag on first call vs. idempotent subsequent calls, EB
  `test` only flips the integration flag on success, BoursoBank health / Bourse Direct / TR / Finary
  acknowledge flows, crypto-key flagging for existing vs. freshly generated, rate
  limit returns 429 after bucket drain.
- `EnableBankingKeyPairServiceTest` — first-call persistence of private PEM, idempotent
  second call returning the same public half, POSIX 0600 perms on the private-key file.
- `CryptoKeyGeneratorServiceTest` — Base64 AES-256 shape on first call, never
  overwrites on re-run, `exists()` reports absence then presence.

`IntegrationsHealthService` is tested indirectly through `SetupControllerTest` mocks
— no dedicated unit test today, since its logic is a thin HTTP-client wrapper whose
failure modes are better exercised at the controller boundary.

`frontend/src/pages/setup/integrations/enablebanking/EnableBankingSetup.test.tsx` covers
registration guidance, email-link sign-in, the move to the next step's title, the per-field
errors of the ID step, importing a chosen or pasted key, explicit generation, old drafts,
pending imports, transport errors, and the success-to-Revolut transition.
`SetupStepSecurity.test.tsx`, `SetupStepIntegrations.test.tsx` and
`integrations/SetupStepServiceChecks.test.tsx` cover the address list, the service filters and
count, and the BoursoBank and crypto checks.
It renders the components with real setup hooks and synthetic responses from the setup API.
`SetupStepAdmin.test.tsx` and `SetupStepComplete.test.tsx` cover the SSO mode, the
misconfiguration notice, the session-probe fallback, and `/setup/done` completion
inside the real `SetupOnly`/`RequireSetup` guards (including direct post-setup visits).
`HelloGreeting.test.tsx` covers the `prefers-reduced-motion: reduce` static greeting
and automatic intro transition.
`frontend/src/lib/errors.test.ts` covers transport-error formatting, and
`frontend/src/i18n/locales-parity.test.ts` checks all four locales.

## Links

- Enable Banking [quick start](https://enablebanking.com/docs/api/quick-start/) documents
  email-link sign-in, browser key generation, and the Application ID in the PEM filename.
- Related ADR: [`docs/decisions/2026-04-23-first-launch-wizard.md`](../decisions/2026-04-23-first-launch-wizard.md)
- Encryption-at-rest ADR (context for CryptoKeyGeneratorService): [`docs/decisions/2026-04-08-mandatory-encryption-key.md`](../decisions/2026-04-08-mandatory-encryption-key.md)
- Docker deployment feature: [`docs/features/docker-deployment.md`](./docker-deployment.md)
