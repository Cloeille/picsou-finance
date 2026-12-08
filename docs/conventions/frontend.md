# Convention: Frontend

## State management

### Server state — TanStack Query

All remote data lives in TanStack Query. Feature hooks in `features/*/hooks.ts` own query keys and fetch functions.

- Stale times configured in `frontend/src/lib/constants.ts`.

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

Only for auth and app-wide UI state (e.g., demo mode toggle). Log out through `useLogout()`
(`features/auth/hooks.ts`), never the store's raw `logout()` action: only the hook also revokes
the server session and clears the query cache, so a later session probe cannot bring back a session
the UI shows as signed out.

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

### 401 auto-refresh interceptor

On 401, the interceptor calls `POST /api/auth/refresh` and retries the failed request. Only the unauthenticated `/auth/*` endpoints (`login`, `refresh`, `logout`, `desktop-bootstrap`, `desktop-autologin`, `mfa/verify`, `sso`, `activate/*`, matching the backend's `permit_all` routes), `POST /auth/change-password` (which returns 401 `BadCredentials` on a wrong current password without `REAUTH_FAILED`), and `REAUTH_FAILED` responses skip auto-refresh; authenticated `/auth/*` routes (MFA settings, sessions, username, sign-in methods) and bank connector `/*/auth/*` routes refresh normally, and all authenticated routes (including `change-password`) participate in offline connectivity detection. Concurrent 401s are marked `_retry` before queuing, replayed after a single refresh, and drained and rejected if refresh fails.

### Demo mode interceptor

When `VITE_DEMO_MODE=true` (or runtime toggle via `app-store.ts`), a request interceptor short-circuits to mock handlers with simulated 200-600ms delay. Mock data lives in `demo/data/`.

## Routing and code splitting

React Router v8 with `lazy()` per page:

Routing APIs come from `react-router`. The browser entry point imports
`RouterProvider` from `react-router/dom`, which wires in `ReactDOM.flushSync`
automatically. Use this DOM provider instead of a custom callback adapter so
synchronous router updates preserve the callback's return value required by v8.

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


#### Focus styling

Picsou uses a centralized `:focus-visible` ring in `index.css` for keyboard focus
on interactive elements. Avoid one-off `focus:*`, `focus-visible:*`,
`group-focus:*`, or `focus-within:*` Tailwind classes on normal controls unless a
component needs to become visible only when focused, such as a skip link.

#### Page layout

Top-level app pages should start flush with the main content column, not centered inside `mx-auto` wrappers. Use `PageHeader` so every page title carries the same date surtitle and action alignment as the dashboard. Sub-pages pass `back={{ to: '<logical-parent>' }}` to `PageHeader` (or render `<BackLink to="..." />` directly when mounted inside a parent section layout or standalone auth card) in every state (loading, error, not found) so the Back link stays top-left above the title and separate from right-hand actions. Cross-section callers can pass `{ state: buildBackState(location) }` from `@/lib/back-navigation`; `BackLink` validates `location.state.from` as an internal relative path before overriding the logical parent. An empty primary page state wraps its `EmptyState` in a `Card` (`design-guardrails.test.ts` refuses viewport-tall floating empty states).

#### Color tokens — always semantic, never raw palette

All theme color tokens are defined in the `@theme` block of `frontend/src/index.css`; `conventions.test.ts` refuses the raw gray palette.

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

## Charts

Recharts v3 for all data visualizations. Chart color tokens (`--chart-1` through `--chart-5`) are defined in the Tailwind theme.

Size a new or touched money Y axis with `yAxisWidth(values, money.tick)` (`lib/chart-axis.ts`), passing the same `money.tick` formatter the axis uses, rather than a fixed `width`. A fixed width clips the longer labels, such as "-250.000 €" (German). `NetWorthChart` and `AccountsStackedChart` use it. `LoanAmortizationChart`, `PropertyValuationChart`, `BalanceHistoryChart` and `ProjectionSection` use the fixed `MONEY_AXIS_WIDTH`; `AllocationTrajectory` is a percent axis.

## Form controls

Chart axes spread `AXIS_PROPS` (`lib/chart-axis.ts`: `tickLine={false} axisLine={false} tickMargin={8}`) instead of repeating the three props; `AXIS_PROPS_FLUSH` omits the margin. Keep `XAxis`/`YAxis` as direct children of the chart.

A failed query on a tab renders `ErrorState`; pass `messageOnly` for the compact message plus retry button without the icon and heading.

A destructive error banner (message, optional icon, optional dismiss) goes through `AlertBanner` (`components/shared/AlertBanner.tsx`); its `variant` picks the padding and shape of the older hand-rolled strings.

A new native `<select>` goes through `NativeSelect` (`components/shared/NativeSelect.tsx`), which shares `Input`'s 40px height, border and fill. A date field goes through `DateInput`, which displays the user's date format. A range input takes the `range-input` class and sets `--range-fill` to its value's percentage.

## Don'ts

- **Never create hooks outside `features/`** — domain hooks live in `features/*/hooks.ts`. Only generic UI hooks (like `use-mobile`) go in `hooks/`.
- **Never put one-off product styling in `components/ui/`**: an app-wide standard may live there (see shadcn/ui above), a page's tweak goes in the page.
- **Never hardcode user-visible strings** — always use `useTranslation()`.
- **Never seed/reset form state in a `useEffect(…, [open])`** — use the key-remount + lazy-init pattern (`set-state-in-effect`).
