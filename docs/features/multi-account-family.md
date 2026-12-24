# Feature: Multi-account family system

> Last updated: 2026-12-22

## Context

Allows a single Picsou instance to host multiple family members under one admin account. The admin can create managed profiles (children, spouse without login), and optionally upgrade them to full login accounts via an activation link. Data is scoped per member; sharing is configurable.

## How it works

### Identity model

Two-tier identity: `AppUser` (authentication) → `FamilyMember` (domain identity).

- `FamilyMember` — profile with displayName, avatarColor, `isManaged` flag
- `AppUser` — login credentials, links to exactly one FamilyMember via `member_id`
- `managed=false` → has login (active member)
- `managed=true` → no login, managed by admin (child, shared account)
- An `AppUser` may have **no password** (`password_hash = ''`) when it signs in only through SSO.
  Its linked identities live in `user_identity`, keyed by `(issuer, subject)`. See
  [sso-login.md](./sso-login.md).

Every data entity (Account, Goal, Requisition, etc.) has a `member_id` FK. All service methods take `Long memberId` and use repository methods like `findByIdAndMemberId()`.

### Member scoping (UserContext)

`UserContext.currentMemberId()` is called by every controller to scope queries.

When an admin switches to a managed profile in the UI, the frontend sends `?memberId=X` on every API request (Axios interceptor in `api-client.ts`). The interceptor **only adds the param when the logged-in user is an admin** (`useAuthStore … role === 'ADMIN'`), mirroring the backend guard so a stale persisted `activeMemberId` can never scope a regular member's requests. The backend `UserContext.getMemberIdOverride()` then checks:
1. Is the current user an admin?
2. Is there a `memberId` query param?
3. If both → return the override memberId instead of the admin's own

Non-admin users always use their own memberId (override is ignored server-side, and the client no longer sends it).

### Client-state isolation across the login boundary

`profile-store` persists `activeMemberId` to **localStorage** (`picsou-profile`) and the TanStack Query cache holds user-agnostic keys (`['dashboard', range]`, `['accounts']`, …). On a **shared family browser** both survive a logout, so without an explicit reset the next person's login would carry the previous user's impersonation target and see their cached balance/history (staleTime is 60 s).

A single helper, `resetClientState(queryClient)` in `frontend/src/lib/reset-client-state.ts`, calls `useProfileStore.getState().reset()` **and** `queryClient.clear()`. It runs on **every** auth-boundary crossing:

- **logout** — `useLogout` (`onSettled`, `frontend/src/features/auth/hooks.ts`);
- **a login that establishes a session** — the non-MFA branch of `useLoginWithRememberMe` and the post-verify branch of `useVerifyMfa` (`frontend/src/features/mfa/hooks.ts`), i.e. the exact moment the new identity is written to the auth store.

It is deliberately **not** called on the `mfaRequired` branch — no session exists yet there (the user is mid-challenge). The reset is the authoritative client-side privacy boundary; the `?memberId` admin-gating and backend scoping are defense-in-depth. Its server-side complement — severing a *different* user's leftover cookies during login so they can't silently re-authenticate — lives in [mfa-and-remember-me.md](./mfa-and-remember-me.md#cross-identity-session-bleed-at-login).

### History endpoints reject foreign / unscoped accounts

`HistoryService.buildHistory / buildIntradayHistory / buildPnl` validate that **every** requested account belongs to the caller's member via a shared `assertOwnership(accounts, memberId)` helper. A `null` memberId is treated as a programming error (`IllegalArgumentException`) rather than a "skip validation" signal — closing a latent path that previously returned accounts unscoped. Foreign accounts raise `ResourceNotFoundException` (404, not 403, so existence isn't leaked).

### Sharing system

The family dashboard reads both sharing levels at once for a single other
member and skips private resources. For several owners it fetches shared
accounts and goals in two queries.
Each manual grant must match both resource and owner, including explicitly selected
hidden accounts. Sharing all accounts excludes hidden ones. Valuations use the
owner’s share, and a wallet offsets only its own listed pockets.

Members choose what to share via `SharingSettings` per resource type (`ACCOUNT`, `GOAL`):

- `NONE` — private (default)
- `ALL` — share everything of that type
- `MANUAL` — share only specific resources via `shared_resource` table

Manual sharing is validated on both sides of the boundary. `FamilyService.updateSharingSettings`
only accepts `ACCOUNT` and `GOAL`, resolves requested manual ids with member-scoped
repository methods (`findByIdInAndMemberId(...)`), and rejects the request before
deleting prior shares if any id is missing, foreign, or null. `FamilyViewService`
also reads manual shares through member-scoped batch lookups, so stale or manually
corrupted `shared_resource` rows are omitted instead of leaking another member's
account or goal.

In Settings → Family (« Partage avec le foyer ») each kind has a three-way choice (Privé /
Tout partager / Choisir) saved at once, with « Annuler » in the notification. « Choisir »
starts from what was shared until then: from « Tout partager » every account that sharing
covered is ticked (hidden ones are not, as `ALL` leaves them out), so switching takes
nothing away by itself. A tick is written to the query cache before the request leaves and
the next tick reads that cache, so two quick ticks both land; a refused save refetches the
server's value and says so in a notification.

The `FamilyViewService` aggregates shared data for the family dashboard. The shared net
worth leaves out a Revolut pocket whose parent wallet is also listed, since the parent's
balance already carries it (see `revolut-sidecar.md`, pocket nesting); the pocket keeps its
own card. A pocket shared without its wallet still counts.

### Profile activation flow

1. Admin creates a managed profile (no login). In **Settings → Members and access**,
   « Ajouter un membre » asks whether the member gets their own access (steps 1–2 in one
   go, profile + login, then the activation link) or stays a managed profile.
2. Admin picks « Créer un accès » in the member's menu → generates an activation token stored on `AppUser`.
   The login **username is derived from the display name** ("Jean Dupont" →
   `jean.dupont`, slugified + made unique with a `.N` suffix) instead of the legacy
   `member_<id>`. See `UsernameDeriver` (extracted from `FamilyService`, also used for SSO
   accounts) and [admin-page.md](./admin-page.md).
3. Admin shares the activation link (`/activate/{token}`)
4. The managed person opens the link, sets a password
5. `AppUser.isManaged` is set to false, `isActivated` to true
6. The person can now log in independently

When SSO is enabled, the activation page also offers **"Activate with SSO"** (after the same
acknowledgement). The invitation token, never the identity's email or username, selects the
account: the IdP identity is bound to it, the account is activated **without a password** (any
old password and local TOTP are removed), and the person lands signed in. Both paths finish in
`ActivationService.complete`, so they bump `tokenVersion` and revoke Remember-Me sessions alike.

Once activated, a managed member becomes **independent** (`isManaged=true && hasLogin && activated`). The admin can no longer regenerate their activation link (`generateActivationToken` rejects activated users) or **impersonate** them. The admin **can** still delete an independent member — see "Member deletion" below.

### Admin access boundary (independent members are private)

Activation also revokes the admin's ability to **impersonate** the member. As soon
as a member has set their own password (`activated=true`), the admin can no longer
switch into their profile and browse their data:

- **Backend (authoritative):** `Auth::effective_member` (`backend-rs/src/auth/mod.rs`) honors `?memberId=X`
  only for an `AuthMethod::Session` admin when X is the admin's own member id, or when member X
  is a managed profile with no independent login (no `app_user`, or a managed `MEMBER` user with
  `is_activated = false` and an empty `password_hash`). Any activated user, any `ADMIN` user
  (including an unactivated peer admin during `ADMIN_RECOVERY_ENABLED=true`), any user with a
  password set, or any non-managed user is treated as independent and rejected with `403 "Cannot
  access an independent member's data"`. This is the single choke point through which every
  handler scopes data (`auth.member_id`), so all endpoints are covered at once.
- **Frontend (UX):** admin users get a visible profile switcher in the account menu. It is
  built from `selectSwitchableMembers()` (`frontend/src/features/family/members.ts` =
  `managed && !activated`) so independent members cannot be impersonated from
  the UI. Non-admin and demo sessions do not call `/family/members`; their
  account menu has no switcher. Independent members remain listed in Family
  settings and on the family dashboard.

This is an automatic confidentiality guarantee, not a toggle. **Voluntary sharing is
unaffected** — anything an independent member chooses to share via `SharingSettings`
still reaches the admin through `FamilyViewService` (family dashboard). The admin's
password-reset capability also stays intact and does not re-open access: a reset keeps
`activated=true` (it only issues a fresh token), so the boundary holds.

### Password reset by an admin

`POST /api/family/members/{id}/reset-password` (admin-only) issues a fresh
`activationToken` with a 7-day expiry on an existing `AppUser` row. The token
reuses the `/activate/{token}` flow so the user lands on the same screen and
sets a new password. The current `passwordHash` is **not** cleared — the old
credential keeps working until the user actually completes the reset, so a
mistakenly-issued reset link does not lock anyone out. Distinct from
`POST /members/{id}/activate`, which deliberately rejects already-activated
users (`FamilyService.generateActivationToken` line 92).

`FamilyMemberResponse` now exposes `loginName` (= `AppUser.username` or `null`)
so the admin UI can show both the display name and the login side-by-side.

A reset link is also how a **password-less** (SSO-only) member gets a password back if the IdP
is unavailable: activating it sets a password like any reset. It only ever sets a password: the
SSO activation (`intent=activate`) refuses a token whose account is already activated
(`ACTIVATION_INVALID`), because it would otherwise replace the password and the second factor with
the IdP identity of whoever holds the link. A reset does not unlink SSO identities either; the admin
does that with **Unlink SSO** below.

### Sign-in methods and SSO-managed admins

`FamilyMemberResponse` also carries `hasPassword` and `ssoLinked`; Admin → Members shows them as
badges. **Unlink SSO** (`DELETE /api/admin/members/{memberId}/identities`, admin only, never on
oneself) removes every identity of a member, bumps their `tokenVersion` and revokes their
Remember-Me sessions, e.g. after an IdP account was compromised. A password-less member then
needs a reset link to sign in again.

With `SSO_ADMIN_GROUP` set, the IdP group manages admins: a group member without an account gets
a new admin account at their first SSO sign-in, and every SSO sign-in promotes or demotes
(password sign-ins do not). Deleting such an admin in Picsou deletes their data, but if they are
still in the group they come back as a new, empty admin at their next SSO sign-in: remove people
at the IdP.

### Member deletion

`DELETE /api/family/members/{id}` (admin-only) removes a member **and, by DB
cascade, all owned data** — every owner table's `member_id` FK is declared
`ON DELETE CASCADE` (see `V20`), so deleting the member wipes accounts, goals,
requisitions, bank/crypto sessions, wallets, debts, sharing settings and
contributions.

**Deletion order matters (JPA flush ordering).** `FamilyService.deleteMember`
loads the target's `AppUser` into the persistence context to run the last-admin
guard. `AppUser.member` is a **non-nullable** `@OneToOne` on `member_id`, so if we
deleted the member while that *managed* `AppUser` still referenced it, Hibernate
would throw `TransientObjectException` **at flush — before any SQL runs**, so the
DB `ON DELETE CASCADE` never gets a chance. The method therefore deletes the loaded
`AppUser` explicitly first, *then* the member:

```java
AppUser user = userRepository.findByMemberId(id).orElse(null);
// ... guards ...
if (user != null) userRepository.delete(user);  // the only managed entity referencing the member
memberRepository.delete(member);                // DB ON DELETE CASCADE wipes the rest
```

Other owned rows (accounts, goals, sessions…) stay **unloaded** in this transaction,
so no managed entity references the removed member at flush and the DB cascade
handles them.

**Regression coverage (and why it's not a flush test).** The ideal guard would
persist a member + linked `AppUser`, flush, and assert `deleteMember` succeeds —
reproducing `TransientObjectException` on the pre-fix code. That isn't feasible
here: the schema is PostgreSQL-specific (`TIMESTAMPTZ`, native enum types, Flyway
`ON DELETE CASCADE`) and does not replay on the H2 in-memory database used for
tests, and the project deliberately avoids Testcontainers (see
`docs/conventions/testing.md`) — every test is a Mockito unit test. The regression
is therefore guarded by `FamilyServiceTest.deleteMember_withLogin_deletesUserBeforeMember`,
which uses Mockito `InOrder` to assert `userRepository.delete(user)` is invoked
**before** `memberRepository.delete(member)`. It cannot reproduce the flush
exception (no live `flush()`), but it locks the fix: it fails the instant the two
deletes are reordered back to the buggy sequence.
`deleteMember_managedWithoutLogin_deletesOnlyMember` covers the no-login branch
(only the member is deleted, no `AppUser`).

An activated (independent) member is **no longer protected** from deletion — the
admin who runs the instance may remove anyone. `FamilyService.deleteMember(id,
requesterMemberId)` keeps only two guards so the instance stays usable:

1. **Self-delete** — an admin cannot delete their own member (`id == auth.user.member_id`
   → 403 "Cannot delete your own account"), avoiding a lock-out. The check always compares against
   the authenticated admin's own `member_id`, never an impersonated `?memberId=` override.
2. **Last administrator** — if the target's `AppUser.role == ADMIN` and
   `AppUserRepository.findAllByRoleForUpdate(ADMIN)` returns at most one row, deletion is
   refused (403 "Cannot delete the last administrator"). The admin rows are locked
   (`PESSIMISTIC_WRITE`) while counting, the same lock the SSO role sync takes, so a deletion
   and a concurrent SSO demotion cannot remove the last two admins.

Frontend: Members and access (`frontend/src/pages/admin/sections/MembersSection.tsx`, the one
member-management screen) offers deletion for every managed member other than the admin themselves.
Because deletion of an **activated** member is irreversible and destroys private
data, the shared `ConfirmDialog` is given a `confirmPhrase` (the member's display
name) that the admin must retype before the destructive call is enabled.

### Username change

`PATCH /api/auth/username` updates the username of the currently authenticated user:
1. Validates format and uniqueness (409 if taken)
2. Updates `AppUser.username`
3. **Re-issues both JWT cookies** (access + refresh) with the new username as subject

Step 3 is critical: without it, the next request would fail because the old JWT still contains the old username, which no longer exists in the DB.

### Key files

**Backend:**
- `backend-rs/src/ledger/model.rs` — member profile entity
- `backend-rs/src/auth/users.rs` — login entity (username, passwordHash, role, member FK)
- `SharingSettings.java` — per-resource sharing level
- `SharedResource.java` — individual resource sharing (MANUAL mode)
- `UserContext.java` — request-scoped helper, handles memberId override for admins
- `FamilyService.java` — member CRUD, activation tokens, sharing settings
- `FamilyViewService.java` — family dashboard aggregation
- `backend-rs/src/family/members.rs` — `/api/family/members` (admin-only), `/api/family/sharing`
- `backend-rs/src/family/view.rs` — `/api/family/dashboard`
- `backend-rs/src/setup_auth/` — `/api/auth/activate/{token}`

**Frontend:**
- `frontend/src/stores/profile-store.ts` — `activeMemberId`, `viewMode` (own/managed/family)
- `frontend/src/features/family/hooks.ts` — TanStack Query hooks for members, sharing, dashboard
- `frontend/src/features/family/api.ts` — API functions
- `frontend/src/features/family/members.ts` — `selectSwitchableMembers()` helper used by the admin switcher; excludes independent members
- `frontend/src/components/layout/AppSidebar.tsx` — the account row and menu, with the admin profile switcher
- `frontend/src/lib/api-client.ts` — Axios interceptor adds `?memberId=X` only when an **admin** has a managed profile active
- `frontend/src/lib/reset-client-state.ts` — `resetClientState(queryClient)`: resets profile-store + clears the Query cache; the one shared auth-boundary reset
- `frontend/src/features/auth/hooks.ts` — `useLogout` calls `resetClientState` (logout side)
- `frontend/src/features/mfa/hooks.ts` — `useLoginWithRememberMe` / `useVerifyMfa` call `resetClientState` before writing the new identity (login side)
- `frontend/src/pages/settings/FamilySettingsPage.tsx` — sharing of accounts and goals, and for an admin the way to Members and access
- `frontend/src/pages/admin/sections/MembersSection.tsx` — member management (see [admin-page.md](./admin-page.md))
- `frontend/src/pages/family/FamilyDashboardPage.tsx` — shared overview
- `frontend/src/pages/activation/ActivationPage.tsx` — activation flow for new members
- `frontend/src/pages/settings/sections/AccountCard.tsx` — username change in a dialog, from Settings → Profile

**Migrations:**
- `V20__create_family_system.sql` — creates family_member, sharing_settings, shared_resource, goal_contributor tables; adds member_id to all owner tables
- `V21__migrate_existing_data.sql` — creates admin member, links existing user, assigns all data to admin
- `V22__make_member_id_not_null.sql` — makes all member_id columns NOT NULL

### Flow: admin switching to managed profile

The app shell exposes a visible profile switcher for admins.

```
Admin selects a managed profile from the sidebar switcher
  → setActiveMember(memberId) in profile-store
  → readAsNewProfile(queryClient) drops what was read for the previous member and the
    answers still on their way (features/family/profile-switch.ts); the page starts over
  → Axios interceptor reads activeMemberId from store
  → Adds ?memberId=X to every outgoing API request
  → UserContext.currentMemberId() sees admin + memberId param → returns X
  → All queries scoped to member X
  → The switcher UI updates to show the managed profile

Admin selects their own account
  → setActiveMember(null) in profile-store
  → readAsNewProfile(queryClient)
  → Axios interceptor stops adding ?memberId
```

Query keys do not name the member, so marking them stale is not enough: a page shows what it has
until the next answer, and keeps it when that answer fails. Everything is therefore dropped, except
the few reads that do not depend on the profile shown (`PROFILE_FREE`). `AppLayout` also keys the
page on the profile, so a draft or a figure kept by the page itself does not pass to the next
member. A save already sent stays with the member it was sent for, even when it is sent again after a
token refresh, and its answer does not enter the next member's cache. One still held back without a network is given
up, with a message, since it would leave for the member shown by then.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Two-tier identity (AppUser + FamilyMember) | Separates auth concerns from domain identity; allows managed profiles without login | Single User entity with flags |
| `?memberId` query param for admin override | Zero changes to existing controllers (they all call `userContext.currentMemberId()`) | Custom header, separate endpoint, request-scoped bean |
| `@JsonIgnore` on all lazy entity relations | Prevents LazyInitializationException when entities are serialized directly (open-in-view is disabled) | Open-in-view: true, DTOs for every entity (too many for existing code) |
| `@JdbcTypeCode(SqlTypes.NAMED_ENUM)` on PG native enums | Required for Hibernate to properly cast Java enum → PG enum on writes | Default `@Enumerated(STRING)` sends varchar, PG rejects it |
| TanStack Query cache dropped on profile switch, except `PROFILE_FREE` | One place, and a new view is covered without being listed | Adding memberId to every query key (invasive, many files to change) |

## Gotchas / Pitfalls

- **LazyInitializationException**: With `open-in-view: false`, any entity with `@ManyToOne(fetch = LAZY)` that gets serialized directly by a controller will 500. All lazy relation fields have `@JsonIgnore` as a safeguard. New entities with lazy relations MUST add `@JsonIgnore`.
- **PG native enum columns**: PostgreSQL enum types (`sharing_level`, `requisition_status`, `account_type`) require `@JdbcTypeCode(SqlTypes.NAMED_ENUM)` + `columnDefinition`. Without it, Hibernate sends a varchar and PG rejects the INSERT/UPDATE.
- **Admin-only endpoints**: `FamilyController` member management methods call `requireAdmin()`. If a non-admin hits these, they get 403, and the global Axios interceptor turns any GET 403 into a full-app redirect to `/error/403`. The frontend must therefore **never call these for non-admins**: `FamilySettingsPage` lists no members (it only links an admin to Members and access), and admin pages sit under `RequireAdmin`. Regression: a non-admin's first login used to fire `/api/family/members` from the sidebar → 403 → `/error/403`.
- **Stale auth store**: The frontend caches user info (including role) at login time. Changing role in DB requires re-login to take effect in the UI.
- **Username change requires token rotation**: `PATCH /api/auth/username` must re-issue the JWT cookies. If you only update the DB row, the existing tokens still carry the old username — the filter can't find the user → immediate 401 on next request.
- **A member's status tests `managed` first**: `memberStatus` in `MemberSummary.tsx` returns Administrator for `!managed` before looking at `activated`. Admins are also `hasLogin && activated`; testing those first would label them as an active access.
- **Member deletion cascades everything — but order matters**: `FamilyService.deleteMember(id, requesterMemberId)` must delete the loaded `AppUser` **before** the member. `AppUser.member` is a non-nullable `@OneToOne`; deleting the member while a managed `AppUser` still references it makes Hibernate throw `TransientObjectException` at flush (before any SQL), so the DB `ON DELETE CASCADE` never runs. After the `AppUser` is removed, `memberRepository.delete(member)` cascades the rest (accounts, goals, sessions…) at the DB level. A Mockito `InOrder` test (`FamilyServiceTest.deleteMember_withLogin_deletesUserBeforeMember`) locks the ordering; a true flush test isn't possible because the PG-specific schema (`TIMESTAMPTZ`, native enums) won't replay on H2 (see "Member deletion" and `docs/conventions/testing.md`). Only two 403 guards remain — self-delete and last-admin (see "Member deletion"). Activated members are deletable (the old "cannot delete an activated member" rule was removed). The frontend requires retyping the display name (`ConfirmDialog confirmPhrase`) before deleting an activated member, and surfaces any backend error inside the dialog via `formatApiError` (see `docs/conventions/error-handling.md`).
- **Cannot impersonate independent members or peer admins**: `Auth::effective_member` returns 403 when an admin's `?memberId=X` targets any activated user, any `ADMIN` user (even when deactivated during `ADMIN_RECOVERY_ENABLED=true`), any user with a password set, or any non-managed profile other than themselves. The sidebar switcher hides them via `selectSwitchableMembers`, but the backend is the authoritative guard — never rely on the frontend filter alone.
- **Yahoo Finance null closes**: Yahoo can return `null` in historical price arrays for non-trading days. Must check `close == null` before unboxing to avoid NPE.
- **Profile switch cache**: TanStack Query cache is global. Every change of `activeMemberId` must be followed by `readAsNewProfile(queryClient)`: marking queries stale leaves the old member's data on screen, and its forms ready to be saved for the next one.
- **Cross-user leak on a shared browser**: query keys are not scoped by user and `activeMemberId` is persisted to localStorage, so every auth-boundary crossing MUST `queryClient.clear()` + `useProfileStore.getState().reset()` — centralised in `resetClientState` (`frontend/src/lib/reset-client-state.ts`), wired into `useLogout` (logout) and `useLoginWithRememberMe`/`useVerifyMfa` (login). Otherwise the next person to log in on the same device briefly sees the previous user's balance/history (and, for an admin re-login, the stale `?memberId` returns another member's real data). Regression that prompted the fix: a member reported seeing "un solde et historique qui n'est pas du tout le sien" on first login. A related **identity** bleed — entering one user's credentials but landing on *another* user's account — is the server-side cookie-severing case in [mfa-and-remember-me.md](./mfa-and-remember-me.md#cross-identity-session-bleed-at-login).

## Tests

- `GoalServiceTest` — goal CRUD scoped by memberId
- `HistoryServiceTest` — history scoped by memberId, incl. `buildHistory_rejectsAccountsOwnedByAnotherMember` and `buildHistory_rejectsNullMemberId`
- `api-client.test.ts` (frontend) — `?memberId` is attached only for admins, never for a non-admin with a stale `activeMemberId`
- `frontend/src/features/mfa/hooks.test.ts` (frontend) — login-side `resetClientState`: wipes the cache + impersonation target on a non-MFA login and on MFA verify, and performs **no** reset on the `mfaRequired` branch
- `frontend/src/pages/settings/FamilySettingsPage.test.tsx` — the way to Members and access for an admin only, « Choisir » starting from what « Tout partager » covered (hidden accounts left out), a change saved at once and put back by « Annuler », two quick ticks both kept, a refused save reported and rolled back
- `UsernameDeriverTest` — username derivation; `ActivationServiceTest` — the shared activation sink
- `AdminIdentityControllerTest` — admin unlink of a member's SSO identities
- `FamilyServiceTest` — activation/reset, `hasPassword`/`ssoLinked`, and **member deletion**:
  `deleteMember_withLogin_deletesUserBeforeMember` (Mockito `InOrder` guard for the
  `TransientObjectException` fix), `deleteMember_managedWithoutLogin_deletesOnlyMember`,
  `deleteMember_self_throwsForbidden`, `deleteMember_lastAdmin_throwsForbidden`,
  `deleteMember_nonLastAdmin_deletes`, `deleteMember_activatedMember_deletes`,
  `deleteMember_notFound_throws`

## Links

- Related ADR: `docs/decisions/2026-01-01-single-user-jwt-cookies.md` (extended for multi-member)
