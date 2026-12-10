# Convention: Frontend

## Stack

| Technology | Version | Purpose |
|-----------|---------|---------|
| React | 19 | UI framework |
| TypeScript | 5.9 (strict) | Type system |
| Vite | 8 | Build tool |
| TanStack Query | v5 | Server state (fetching, caching, syncing) |
| Zustand | v5 | Client state (auth, app settings) |
| shadcn/ui | latest | Component library (Radix primitives) |
| Tailwind CSS | v4 | Styling |
| React Router | v8 | Routing with lazy code splitting |
| Axios | latest | HTTP client with interceptors |
| react-i18next | latest | Internationalization (FR/EN/DE/ES) |
| Recharts | v3 | Charts |
| react-hook-form + Zod | latest | Form handling + validation |
| Sonner | latest | Toast notifications |
| Root `.dark` class + `useDarkTheme` | — | Dark/light/system mode |

## Directory structure

```
src/
  app/              Entry: providers.tsx, routes.tsx
  pages/            Route pages (one file per route, lazy-loaded)
  components/
    layout/         AppSidebar, AppLayout (persistent shell)
    ui/             shadcn/ui generated — DO NOT EDIT
    shared/         App-specific reusable components
  features/         Feature slices: api.ts + hooks.ts per domain
  stores/           Zustand stores (auth, app settings, profile, setup flow, connectivity, desktop update)
  hooks/            Generic UI hooks (use-money, use-mobile, use-table-sort, ...)
  lib/              api-client.ts, utils.ts, constants.ts, query-client.ts
  types/            api.ts (mirrors backend DTOs)
  demo/             Demo mode interceptor + mock data
  i18n/             i18next initialization
  main.tsx          Bootstrap + demo mode setup
```

## State management

### Server state — TanStack Query

All remote data lives in TanStack Query. Feature hooks in `features/*/hooks.ts` own query keys and fetch functions.

```typescript
// features/goals/hooks.ts
export function useGoals() {
  return useQuery({ queryKey: ['goals'], queryFn: () => api.get('/goals') })
}
```

- Stale times configured in `frontend/src/lib/constants.ts`.
- No Redux, no Context for server data.

### Mutations that refresh queries — `useInvalidatingMutation`

Mutations that only need to invalidate (and optionally seed) query keys use `useInvalidatingMutation`
(`frontend/src/hooks/use-invalidating-mutation.ts`) instead of repeating `useQueryClient()` and an
`onSuccess` full of `invalidateQueries` calls:

```typescript
export function useUpdateAccount() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: AccountRequest }) => accountsApi.update(id, data),
    invalidates: (_data, { id }) => [['accounts'], ['dashboard'], ['accounts', id]],
  })
}
```

- `invalidates`: a key list, or a function of the result and variables.
- `writesTo`: key that receives the response (`setQueryData`) just before the invalidation.
- `when: 'settled'`: invalidate after a failure too (`onSettled`) instead of only on success.
- `awaitRefresh: true`: hold the mutation open until the refetches end. Off by default, which matches a
  block-bodied `onSuccess`; turn it on only where the caller needs fresh data when `mutateAsync` resolves.
- The caller's own `onSuccess` / `onSettled` still run, first. A mutation that invalidates with a
  predicate or needs `onMutate` keeps plain `useMutation`.

### Client state — Zustand

Only for auth and app-wide UI state (e.g., demo mode toggle).

```typescript
// stores/auth-store.ts
export const useAuthStore = create<AuthState>((set) => ({
  username: sessionStorage.getItem('picsou_user'),
  isAuthenticated: !!sessionStorage.getItem('picsou_user'),
  login: (username) => { sessionStorage.setItem('picsou_user', username); set(...) },
  logout: () => { sessionStorage.removeItem('picsou_user'); set(...) },
}))
```

Auth cookies are HttpOnly — the Zustand store is the JS-readable signal, persisted in `sessionStorage`.

## Hooks and React Compiler rules

`eslint-plugin-react-hooks` v7 ships the **React Compiler** lint rules (`purity`,
`set-state-in-effect`, `set-state-in-render`, `immutability`, `refs`,
`incompatible-library`) on top of the classic `exhaustive-deps`. `bun run lint` is
expected to be **zero-warning** — these are errors, not suggestions. The canonical
fixes below are already applied across the codebase; match them when you hit a rule.

| Rule | What trips it | Canonical fix |
|------|---------------|---------------|
| `purity` | `Math.random()` / `Date.now()` / `new Date()` read during render | Lazy `useState(() => …)` initializer — runs once at mount, value stays stable. Never `useMemo` for impure once-at-mount values (`useMemo` may re-run). |
| `set-state-in-render` | `setState()` inside a `useMemo`/render body | Compute the value and return it: `const x = useMemo(() => ({…}), deps)`. Drop the paired `useState`/`setState`. |
| `immutability` | Mutating a binding during render (`let total = 0; total += …` in JSX) | `reduce` / `useMemo` that *returns* the derived value. |
| `set-state-in-effect` | Synchronous `setState()` in an effect body — populate/reset-on-open effects | **Key-remount pattern** (below). For a genuine fetch-on-mount that syncs an external system, a *documented* `// eslint-disable-next-line react-hooks/set-state-in-effect` is acceptable (see `ConnectionGuard.tsx`). |
| `incompatible-library` | react-hook-form `watch('x')` | `useWatch({ control, name: 'x' })`. |
| `exhaustive-deps` | TanStack mutation in a dep array — `[health.mutate]` makes the rule demand the whole (unstable) mutation object | Destructure the stable fn into a local: `const { mutate: probeHealth } = useXHealth()`, depend on `probeHealth`. Keep the object binding if you also read `.isPending` in render. |

### Key-remount instead of populate/reset-on-open effects

Modals that used to seed/reset form state via `useEffect(…, [open])` now mount a child
form only while open, keyed so it remounts per edited entity. Initial state comes from
props through **lazy `useState` initializers** — no effect, no `set-state-in-effect`:

```tsx
// Parent: mount the form only while open, remount per entity
{open && entity && <EntityForm key={entity.id} entity={entity} … />}

// Child: seed every field from props via lazy initializers
function EntityForm({ entity }) {
  const [qty, setQty] = useState(() => String(entity.quantity))
  // …handlers do the work; no useEffect
}
```

Applied in `AddTransactionModal`, `EditHoldingModal`, `MonthEndBalanceModal`. Auto-fill
that previously lived in an effect (e.g. ticker → holding name) moves into the change
handler so it stays out of render.

### shadcn `ui/` and `react-refresh/only-export-components`

shadcn components dual-export a component plus its `*Variants` cva object, which trips
`react-refresh/only-export-components`. These files are **vendor-generated** (a future
`shadcn add` overwrites them), so the rule is scoped **off** for `src/components/ui/**`
in `eslint.config.js` rather than hand-edited. Do not add disables inside those files.

## Adding a browser-sidecar provider

Browser-sidecar providers (Bourse Direct, Amundi, CMES, CIC, Amex, CORUM, Sofidy...) share one set of
session hooks and one panel. Adding a provider does not mean copying hooks:

1. **Types** (`types/api.ts`): `type XSessionStatus = SidecarSessionStatusOf<XErrorCode, Extra?>` and
   `type XAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>`, plus the `XErrorCode` union.
2. **API** (`features/sync/api.ts`): for the standard `/x/auth/initiate`, `/x/auth/complete`, `/x/sync`,
   `/x/status`, `DELETE /x/session` contract, `export const xApi = sidecarApi<XSessionStatus, XAuthInitResponse>('/x')`.
   A provider that deviates (other body fields, response parsing) writes its own object.
3. **Table entry** (`features/sync/providers.ts`): add the id to `sidecarProviders` with its query key
   (`syncKeys`), `refreshOnSuccess` (the views a finished sync refreshes), and the `getStatus` / `initiate` /
   `complete` / `sync` / `clear` functions, spreading `loginFlow(xApi)` for the standard shape. Quirks are
   flags on the entry: `reconnect`, `refreshOnClear`, `settleMutations`, `singleAttemptComplete`,
   `noSecondFactor`.
4. **Panel**: `<SidecarSessionPanel provider="x" translationPrefix="sync.x" fieldIdPrefix="x" loginIcon={Icon} />`
   and the `sync.x.*` i18n keys. Add the id to `SyncAllModal` through `useProviderStatus('x')` /
   `useProviderSync('x')`.

The hooks are `useProviderStatus(id)`, `useProviderInitiate(id)`, `useProviderComplete(id)`,
`useProviderSync(id)`, `useProviderClear(id)`, `useProviderReconnect(id)`, or all at once with
`useProviderSession(id)`; each is typed from the table entry, so `useProviderStatus('cic').data` is
`CicSessionStatus`.

## API client

The app's Axios instance lives in `frontend/src/lib/api-client.ts` (the public setup wizard has its own interceptor-free client in `features/setup/api.ts`):

```typescript
export const api = axios.create({
  baseURL: '/api',
  withCredentials: true,
  headers: { 'Content-Type': 'application/json' },
})
```

### 401 auto-refresh interceptor

On 401, the interceptor calls `POST /api/auth/refresh` and retries the failed request. Only the unauthenticated `/auth/*` endpoints (`login`, `refresh`, `logout`, `desktop-bootstrap`, `desktop-autologin`, `mfa/verify`, `sso`, `activate/*`, matching the backend's `permit_all` routes), `POST /auth/change-password` (which returns 401 `BadCredentials` on a wrong current password without `REAUTH_FAILED`), and `REAUTH_FAILED` responses skip auto-refresh; authenticated `/auth/*` routes (MFA settings, sessions, username, sign-in methods) and bank connector `/*/auth/*` routes refresh normally, and all authenticated routes (including `change-password`) participate in offline connectivity detection. Concurrent 401s are marked `_retry` before queuing, replayed after a single refresh, and drained and rejected if refresh fails.

```typescript
api.interceptors.response.use(
  res => res,
  async error => {
    if (error.response?.status === 401 && !originalRequest._retry) {
      await api.post('/auth/refresh')
      return api(originalRequest)
    }
    // redirect to /login on refresh failure
  }
)
```

### Demo mode interceptor

When `VITE_DEMO_MODE=true` (or runtime toggle via `app-store.ts`), a request interceptor short-circuits to mock handlers with simulated 200-600ms delay. Mock data lives in `demo/data/`.

## Routing and code splitting

React Router v8 with `lazy()` per page:

Routing APIs come from `react-router`. The browser entry point imports
`RouterProvider` from `react-router/dom`, which wires in `ReactDOM.flushSync`
automatically. Use this DOM provider instead of a custom callback adapter so
synchronous router updates preserve the callback's return value required by v8.

```typescript
const DashboardPage = lazy(() =>
  import('@/pages/dashboard/DashboardPage').then(m => ({ default: m.DashboardPage }))
)
```

- Auth-protected routes wrapped in `<RequireAuth>` guard.
- Public-only routes (login) wrapped in `<PublicOnly>`.
- `SuspensePage` wrapper with a `<RouteFallback />` fallback: a page-header bar and one block, shown only after 200 ms. Routes outside the app shell (guards, setup wizard) use `<RouteSpinner />` instead. `LoadingSkeleton` is the dashboard's own data-loading placeholder, not a route fallback.
- Error routes (`*`, `/error/403`, `/error/500`) sit under `ErrorLayout`, which renders the app shell for a signed-in user and a bare full-screen page otherwise. It probes the cookie session like `RequireAuth`, so a Remember Me user keeps the shell. On `/error/*` the API client never redirects to another error page, because the shell's own queries could fail there and reload the page forever.
- Vite path aliases: `@/` maps to `src/`.

## Styling

### Tailwind CSS v4

- Imported via `@import "tailwindcss"` in `index.css`.
- oklch color tokens for both light and dark themes (defined in `:root` and `.dark`).
- Fonts: **Libre Franklin Variable** (`@fontsource-variable/libre-franklin`, `--font-heading`) for the logo and headings, and **DM Sans Variable** (`@fontsource-variable/dm-sans`, `--font-sans` / `--font-mono`) for everything else (body text, tabular amounts, buttons, inputs, tables, charts). Never add a third family or load remote CDN fonts.
- Radius scale from `--radius` base.

### shadcn/ui

Components in `components/ui/` are **generated** — avoid one-off product styling inside them. App-wide primitive standards such as button or tab sizing may live there when the change deliberately applies across the whole application; document those standards in this file.

#### Controls — input, button, menu, and segment sizing

Text inputs, text buttons, tabs, dropdown menus, segmented controls, and pill filters should use the same readable CTA rhythm as the setup wizard:

- Height: `h-10`
- Horizontal padding: `px-4` for buttons, `px-3.5` for inputs/selects (tab triggers are `h-8` inside their `min-h-10` list)
- Font size: `text-sm`
- Shape: **follow the shadcn theme radius, all derived from `--radius` in `index.css`.** Buttons and inputs are `rounded-lg`; tab triggers and menu items are `rounded-md`; tab lists are `rounded-lg`; dropdown and select popovers are `rounded-xl`. Never hardcode `rounded-full`, `rounded-xl`, or `rounded-2xl` on a text control or its container — a pill button next to `rounded-lg` cards reads as a foreign design system. `rounded-full` is reserved for avatars, switches, badges, and status dots; larger radii (`rounded-xl`/`rounded-2xl`/`rounded-4xl`) belong to cards and large surfaces only.

Avoid local `h-6`, `h-7`, `h-8`, `h-9`, `text-xs`, or narrow `px-2` overrides for text controls, and never re-pill a control with a `rounded-full` className that overrides the shadcn `Button`/`Tabs` primitive. OTP slots should follow the same readable `h-10` control rhythm unless a dense, space-constrained surface has a documented reason to shrink them. Reserve smaller sizing for pure icon buttons, badges, dense table data, chart labels, and non-interactive metadata.

On phones (below `sm`), nothing may be wider than the card that holds it; `e2e/mobile-layout.spec.ts` checks the main pages at 360px. A segmented control stretches to the full width with equal items (`flex-1 basis-0 px-4`), with its label above it, until its card is wide enough for the desktop row. Key that switch to the card's width with a container query (`@container` + `@xl:flex-none @xl:px-8`, as on the Settings page), not to the viewport: from 768px the sidebar takes a third of the screen. A card header with toggles or buttons uses `flex-wrap` so they drop under the title. A tab or filter strip that does not fit stays on one row inside `ScrollStrip` (`components/shared/ScrollStrip.tsx`), which fades the edge that hides more items and scrolls the active one (`aria-selected`, `aria-current` or `aria-pressed`) into view. Pass it the live selection as `activeKey` (control the `Tabs` value; a `defaultValue` never changes), and do not strip its built-in `-m-1 p-1`: that is the room the 4px focus ring needs inside the overflow. The strip re-reveals the active item when it changes width, but not after a swipe when only its content grows. Titles wrap (`line-clamp-2`) rather than `truncate` when the name is what the user came to read.

`Label` and `CardDescription` are app-wide readable primitives (`text-sm`). Do not shrink form labels or section descriptions locally unless the element is truly dense metadata rather than an input label.

Color swatches should use a stable visible size and selection ring. Avoid
`scale-*` transforms on selected or hovered swatches because cards and dialogs
often clip overflow, which makes round swatches look cut off.

Code-copy rows and settings navigation rows follow the same readable scale:
their visible value container should be at least `min-h-10`, use `rounded-xl`
and `px-4`, and the associated action button should be full-width on mobile
then at least `min-w-36` on desktop. Avoid local `p-2`, `px-2 py-1.5`, and
`text-xs` on these rows.

Transitions must name the animated properties explicitly. Do not use
`transition-all`; prefer bounded values such as
`transition-[border-color,background-color,color]`, `transition-[width]`, or
`transition-transform`.

#### Focus styling

Picsou uses a centralized `:focus-visible` ring in `index.css` for keyboard focus
on interactive elements. Avoid one-off `focus:*`, `focus-visible:*`,
`group-focus:*`, or `focus-within:*` Tailwind classes on normal controls unless a
component needs to become visible only when focused, such as a skip link.

#### Page layout

Top-level app pages should start flush with the main content column, not centered inside `mx-auto` wrappers. Use `PageHeader` so every page title carries the same date surtitle and action alignment as the dashboard. Sub-pages pass `back={{ to: '<logical-parent>' }}` to `PageHeader` (or render `<BackLink to="..." />` directly when mounted inside a parent section layout or standalone auth card) in every state (loading, error, not found) so the Back link stays top-left above the title and separate from right-hand actions. Cross-section callers can pass `{ state: buildBackState(location) }` from `@/lib/back-navigation`; `BackLink` validates `location.state.from` as an internal relative path before overriding the logical parent. An empty primary page state wraps its `EmptyState` in a `Card` (`design-guardrails.test.ts` refuses viewport-tall floating empty states).

#### Color tokens — always semantic, never raw palette

All theme color tokens are defined in the `@theme` block of `frontend/src/index.css`. **Never use raw palette classes** (`text-gray-*`, `bg-gray-*`, etc.) — they bypass the theme tokens and do not adapt to dark mode.

| Intent | Use |
|--------|-----|
| Primary text | `text-foreground` |
| Muted / secondary text | `text-muted-foreground` |
| Subtle background | `bg-muted` |
| Card background | `bg-card` |
| Primary action color | `text-primary` / `bg-primary` |
| Destructive / error | `text-destructive` |

**Exception:** intentional green/red status colors are fine as semantic signals (sync status, gain/loss). Always include dark-mode variants. Amber, yellow, orange, violet and purple are refused by `design-guardrails.test.ts` outside its allowlist.

### Icons

Use icons from `@phosphor-icons/react` as direct JSX components (e.g., `<PencilSimple className="size-4" />`). No other icon libraries; `design-guardrails.test.ts` refuses `lucide-react`. `ICON_DEFAULTS` (`lib/icon-defaults.ts`, applied in `app/providers.tsx`) sets the regular weight and `aria-hidden`: an icon that carries meaning on its own passes `aria-hidden={false}` and `alt`, and an icon-only button keeps its `aria-label`.

## Internationalization

- react-i18next with FR (default), EN, DE, ES.
- Translation files: `frontend/src/i18n/locales/{fr,en,de,es}.json` — identical key sets; when adding a key, add it to all four files.
- Supported languages live in the `SUPPORTED_LOCALES` registry (`frontend/src/i18n/locales.ts`); selectors and `Intl` formatting derive from it — never hardcode language lists in components. Normalize raw tags with `resolveLocale()`.
- Keys are nested by feature (`common.errors.network`).
- All user-visible text must use `useTranslation()` — no hardcoded strings in any language.
- A label followed by a value renders through `t('common.labelColon', { label: t('…') })`, never `{t('…')}:`. French needs a space before the colon.
- Counts use i18next plurals (`_one` / `_other` suffixes, or the base key as singular), and the caller passes `count`.
- French copy uses "vous", including imperatives ("Saisissez", "Réessayez").
- Date/number formatting via `Intl.*` through the `frontend/src/lib/utils.ts` helpers (`formatDate`…), which resolve the active locale via `getLocale()`.
- **Amounts go through `<CurrencyDisplay>` or `useMoney()` (`frontend/src/hooks/use-money.ts`), never through `Intl` directly.** Privacy mode blanks every amount on screen, so a figure formatted outside that path stays legible during a demo. The raw formatter is private for that reason, and `frontend/src/lib/money-guard.test.ts` fails the build on a hand-built currency format, a `€` in JSX, or an amount-shaped value printed bare. See [`docs/features/privacy-mode.md`](../features/privacy-mode.md).
- Full details: [`docs/features/i18n.md`](../features/i18n.md).

## Types

`frontend/src/types/api.ts` mirrors backend DTO records exactly (e.g., `Account`, `GoalProgress`). When a backend DTO changes, update this file to match.

## Charts

Recharts v3 for all data visualizations. Chart color tokens (`--chart-1` through `--chart-5`) are defined in the Tailwind theme.

Size a new or touched money Y axis with `yAxisWidth(values, money.tick)` (`lib/chart-axis.ts`), passing the same `money.tick` formatter the axis uses, rather than a fixed `width`. A fixed width clips the longer labels, such as "-250.000 €" (German). `AccountsStackedChart` uses it.

A value-over-time chart fits its Y axis to the range on screen (#1165): `fittedYTicks(values)` pads the span by 10% on each side, rounds to nice ticks, and never lets the padding cross zero: a positive series keeps a zero floor once it comes close to it, a negative one a zero ceiling. The axis goes below zero only when a value does. Pass the ticks as `ticks`, their ends as `domain`, and size the axis with `ticksWidth(ticks, format)`, where `format = fittedTickFormatter(ticks, money)` is also the `tickFormatter` (`money-guard.test.ts` accepts it only when bound to `fittedTickFormatter(ticks, money)` in the same file): it is `money.tick` unless adjacent ticks would read the same, then full amounts. `NetWorthChart` and `BalanceHistoryChart` use it. A stacked chart keeps Recharts' zero baseline: its layers are heights, and a cut axis misreports them. `LoanAmortizationChart`, `PropertyValuationChart` and `ProjectionSection` use the fixed `MONEY_AXIS_WIDTH`; `AllocationTrajectory` is a percent axis.

## Form controls

Chart axes spread `AXIS_PROPS` (`lib/chart-axis.ts`: `tickLine={false} axisLine={false} tickMargin={8}`) instead of repeating the three props; `AXIS_PROPS_FLUSH` omits the margin. Keep `XAxis`/`YAxis` as direct children of the chart.

A failed query on a tab renders `ErrorState`; pass `messageOnly` for the compact message plus retry button without the icon and heading.

A destructive error banner (message, optional icon, optional dismiss) goes through `AlertBanner` (`components/shared/AlertBanner.tsx`); its `variant` picks the padding and shape of the older hand-rolled strings.

A new native `<select>` goes through `NativeSelect` (`components/shared/NativeSelect.tsx`), which shares `Input`'s 40px height, border and fill. A date field goes through `DateInput`, which displays the user's date format. A range input takes the `range-input` class and sets `--range-fill` to its value's percentage.

## Scripts

Build tools and compiled CSS inputs (`@tailwindcss/vite`, `tailwindcss`,
`tw-animate-css`, and the `shadcn` CLI) live in `devDependencies`. The `shadcn` CLI
has no make target: run it with `bunx shadcn` from `frontend/`.

Develop, test and format through `make dev`, `make test-frontend`, `make test-e2e` and `make format`
(Prettier), listed in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#commands). Vitest picks up
`src/**/*.{test,spec}.{ts,tsx}`, Playwright `e2e/*.spec.ts`.

Vitest and Playwright both claim the `.spec.ts` extension, so `vitest.config.ts`
scopes `include` to `src/` — otherwise `vitest run` would try to execute the Playwright
e2e specs (which need a browser) and fail. Keep unit tests under `src/`, e2e under `e2e/`.

## Don'ts

- **Never use raw palette classes** (`text-gray-*`, `bg-gray-*`) — always semantic tokens (`text-foreground`, `bg-muted`). Tailwind's `gray-*` palette is no longer remapped, so raw palette classes bypass the theme tokens and do not adapt to dark mode.
- **Never create API functions in components** — all API calls go in `features/*/api.ts`.
- **Never create hooks outside `features/`** — domain hooks live in `features/*/hooks.ts`. Only generic UI hooks (like `use-mobile`) go in `hooks/`.
- **Never use Redux, Context, or global state for server data** — TanStack Query only.
- **Never edit files in `components/ui/`** — these are shadcn/ui generated. Customize via theme tokens or the shadcn CLI. In particular, never inflate a primitive's radius away from the shadcn scale (e.g. `rounded-lg`→`rounded-full` on `Button`, `rounded-lg`→`rounded-2xl` on `DropdownMenu`).
- **Never hardcode `rounded-full` / `rounded-xl` / `rounded-2xl` on interactive text controls** (buttons, filter chips, tabs, segmented items, menu items) or use a `rounded-full` className to override a shadcn primitive. Shape follows the `--radius` theme and lives in the `components/ui` primitives. `rounded-full` is only for avatars, switches, badges, and status dots.
- **Never use icon libraries other than `@phosphor-icons/react`.**
- **Never hardcode user-visible strings** — always use `useTranslation()`.
- **Never use CSS modules, styled-components, or inline style objects** — Tailwind only.
- **Never call `Math.random()`/`Date.now()` in render** — lazy `useState(() => …)` initializer (React Compiler `purity`).
- **Never seed/reset form state in a `useEffect(…, [open])`** — use the key-remount + lazy-init pattern (`set-state-in-effect`).
- **Never use RHF `watch('x')`** — use `useWatch({ control, name: 'x' })` (`incompatible-library`).
- **Never silence a React Compiler rule with an undocumented `eslint-disable`** — only `ConnectionGuard`'s fetch-on-mount carries a commented one. `bun run lint` must stay at zero.
