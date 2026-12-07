# Frontend — CLAUDE.md

## Commands

See [`CONTRIBUTING.md`](../CONTRIBUTING.md#commands).

## Architecture

Layout: browse `frontend/src/`. `components/ui/` is shadcn-generated: avoid one-off product styling in it. App-wide primitive standards are allowed; see `docs/conventions/frontend.md`.

## Key patterns

**API layer:** `frontend/src/lib/api-client.ts`. Feature API functions live in `features/*/api.ts`.

**Server state:** TanStack Query via hooks in `features/*/hooks.ts`. No Redux, no Context for server data. Query keys co-located in hook files.

**Auth guard:** `frontend/src/features/auth/guards.tsx`. `RequireAuth` caches its cookie-session probe, so **always log out via `useLogout()`** (never the raw `useAuthStore().logout()` action directly): it is the only path that also revokes the session server-side and clears the query cache (`resetClientState`), so a later probe cannot resurrect a session the UI claims is logged out. SSO revalidation and the IdP round trip: `docs/features/sso-login.md`.

**Routing:** `frontend/src/app/routes.tsx`. The SSO routes sit outside every guard; see `docs/features/sso-login.md`.

## Conventions

Full conventions (styling, icons, i18n, charts, state management details): see [`docs/conventions/frontend.md`](../docs/conventions/frontend.md)
