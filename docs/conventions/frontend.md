# Convention: Frontend

## Stack and layout

Versions and dependencies: `frontend/package.json`. Source layout: browse `frontend/src/`. Components in `components/ui/` are shadcn-generated: avoid one-off product styling in them. App-wide primitive standards are allowed; see the shadcn/ui note in the styling section.

## State management

### Server state — TanStack Query

All remote data lives in TanStack Query. Feature hooks in `features/*/hooks.ts` own query keys and fetch functions.

```typescript
// features/goals/hooks.ts
export function useGoals() {
  return useQuery({ queryKey: ['goals'], queryFn: () => api.get('/goals') })
}
```

- No Redux, no Context for server data.

### Mutations that refresh queries — `useInvalidatingMutation`

Mutations that only need to invalidate (and optionally seed) query keys use `useInvalidatingMutation`
(`frontend/src/hooks/use-invalidating-mutation.ts`, options documented there) instead of repeating
`useQueryClient()` and an `onSuccess` full of `invalidateQueries` calls. Leave `awaitRefresh` off unless
the caller needs fresh data when `mutateAsync` resolves. A mutation that invalidates with a predicate or
needs `onMutate` keeps plain `useMutation`.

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
From a UI action, log out through `useLogout()` (`features/auth/hooks.ts`), never the store's
`logout()`: only the hook revokes the server session and clears the query cache, so `RequireAuth`'s
cached session probe cannot bring back a session the UI shows as logged out.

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

Browser-sidecar providers share one set of session hooks and one panel. Adding a provider does not mean
copying hooks. For a standard provider:

1. Add `export const <id>Api = sidecarApi<<Id>SessionStatus, <Id>AuthInitResponse>('/<id>')` in
   `frontend/src/features/sync/api.ts`. `sidecarApi` has no default type parameters. Declare both types
   in `frontend/src/types/api.ts` from `SidecarSessionStatusOf` and `SidecarAuthInitResponse`, as the
   neighbouring providers do. A provider that deviates from the standard contract writes its own API
   object instead.
2. Add a query key to `syncKeys` in `frontend/src/features/sync/keys.ts`.
3. Add an entry to `sidecarProviders` in `frontend/src/features/sync/providers.ts` (copy `amundi`,
   which spreads `loginFlow(amundiApi)`). `cic` adds `reconnect` and a third `initiateAuth`
   argument: copy it only for a provider with the same API.
4. Add the slug to `BANK_CONNECTOR_IDS` and a key to `SIDECAR_PROVIDER_TO_CONNECTOR_ID` in
   `frontend/src/lib/connector-report.ts`. Type-checking fails until both exist.
5. Mount `SidecarSessionPanel` with `translationPrefix="sync.<id>"`. Set the
   `panelFields` entry in `providers.ts` from the backend validators. For example,
   Fortuneo uses `otp: [6, 6]` and Natixis uses `otp: [4, 12]`. Provide the translations
   in all four locales. For a custom challenge, reuse `ConnectorField`, `ConnectorSubmit`
   and `ConnectorSessionActions` from `components/sync/ConnectorControls.tsx` around it.
   Keep the bank's keypad positions and pending challenge in the component.
   Pass `unverified` while nobody has run the connector on a real account
   ([rule 9](../../CONTRIBUTING.md#before-you-open-a-pull-request)): the panel then says so.
6. In `components/sync/SyncAllModal.tsx`, add the icon and one unconditional
   `useSidecarRow('<id>', 'Display name')` call. Supply a third argument if the
   account provider differs from the display name. The connector slug is the tab id.
   The hook handles status, polling, retries and batch dispatch.
7. For a new error, check the code allowlist in `lib/connector-report.ts` and the
   message and recovery action in `features/sync/sidecar-errors.ts`. Use
   `useSidecarErrors` and `ConnectorErrorCard` for custom sidecar panels. Test a
   queued import that later fails, recovery and an unexpected response on synthetic data.
   The Sync all batch test checks that each registered provider gets exactly one request.

`SidecarProviderId` is derived from the `sidecarProviders` keys: do not declare a separate ID type.

## API client

The app's Axios instance and its 401 auto-refresh interceptor live in `frontend/src/lib/api-client.ts`
(the public setup wizard has its own interceptor-free client in `features/setup/api.ts`); the path
skip rules are the `UNAUTHENTICATED_AUTH_PATH` and `CREDENTIAL_CHECK_AUTH_PATH` constants in that file,
and the 401 branch of the interceptor also skips any response whose error code is `REAUTH_FAILED`.
Unauthenticated `/auth/*` endpoints and `POST /auth/change-password` must never trigger a silent
refresh: a 401 there means refused credentials (or a failed refresh itself), and replaying it would
loop or resend bad credentials.

Demo mode (`VITE_DEMO_MODE=true`): see `frontend/src/demo/index.ts`.

## Routing and code splitting

Routes are declared in `frontend/src/app/routes.tsx`, lazy page components in `frontend/src/app/lazy-pages.tsx`.

- `vite.config.ts` puts everything the entry imports statically into one `initial` chunk; each lazy page
  keeps its own. Without it the build spreads those modules over about 145 files, which a browser fetches
  six at a time over HTTP/1.1, the protocol of an install without a reverse proxy.
  - The cost comes after an update. The chunk changes with every release, and so does the name of each
    lazy page that imports it: from 1.3.15 to 1.3.16, a returning browser downloads 853 kB again to open
    the dashboard, against 417 kB with the scattered files. The sign-in form then shows sooner on a
    local network, at the same time at 30 Mbit/s and about 0.2 s later at 10 Mbit/s.
  - A separate group for the libraries does not lower that cost: tree shaking changes their file whenever
    the app uses one more icon or component. Cutting a group with `maxSize` makes its pieces import each
    other, and the page crashes at startup.
  - `scripts/bundle-budget.mjs` caps the size of the first load and its number of files. `e2e-build/` opens
    the production build in a browser: the other end-to-end tests use the dev server, which has no chunks.
- The browser entry point imports `RouterProvider` from `react-router/dom`, which wires in `ReactDOM.flushSync`
  automatically. Use it instead of a custom callback adapter so synchronous router updates preserve the
  callback's return value required by v8.
- Routes outside the app shell (guards, setup wizard) use `<RouteSpinner />`, not `<RouteFallback />`.
  `LoadingSkeleton` is the dashboard's own data-loading placeholder, not a route fallback.
- Error routes sit under `ErrorLayout`, which probes the cookie session like `RequireAuth`, so a Remember Me
  user keeps the shell. On `/error/*` the API client never redirects to another error page, because the
  shell's own queries could fail there and reload the page forever.

## Styling

### Tailwind CSS v4

- Theme tokens (light and dark) and the radius scale live in `frontend/src/index.css`.
- Fonts: **Libre Franklin Variable** (`@fontsource-variable/libre-franklin`, `--font-heading`) for the logo and headings, and **Picsou Text** (`--font-sans` / `--font-mono`) for everything else (body text, tabular amounts, buttons, inputs, tables, charts): Hubot Sans Variable (`@fontsource-variable/hubot-sans`) letters with Libre Franklin figures, declared in `index.css`. Never add a third family or load remote CDN fonts.

### Astryx

The interface moves from shadcn/ui to [Astryx](https://astryx.atmeta.com/) (`@astryxdesign/core`)
area by area ([ADR](../decisions/2026-12-16-astryx-redesign.md)); the two coexist until the last
shadcn screen goes.

- **Packages** at exact versions: `@astryxdesign/core` and `@astryxdesign/theme-neutral`, with
  the `@astryxdesign/cli` for docs and the theme build (`bunx astryx docs <topic>` from
  `frontend/`). An upgrade is a pull request of its own.
- **Theme.** `src/astryx/theme.ts` extends the neutral theme: the emerald accent, Picsou Text,
  Libre Franklin, and Phosphor for every icon slot (`src/astryx/icons.ts`). The app loads the
  compiled `src/astryx/picsou.{js,css}`: after changing the source, run `bun run theme` and
  commit the outputs; `make lint-frontend` fails while they are stale. The theme also pins the
  status colours DESIGN.md allows: `info` and `warning` take neutral greys (no blue, no amber),
  `success` the emerald, `error` the red. A `warning` banner or badge is therefore grey with its
  icon; a delay, an overrun or a failure that must read as red is an `error`.
- **Cascade layers.** `index.css` names them first (`reset, theme, base, astryx-base,
  astryx-theme, components, utilities`) and `main.tsx` imports it first; `astryx-setup.test.ts`
  checks both. A stylesheet imported without a layer beats every layer: never add one.
- **Providers.** The root `Theme` and `InternationalizationProvider` (`app/providers.tsx`) follow
  the app's state: the mode from the `.dark` class, the locale from i18next. Astryx's strings
  for German and Spanish load with Picsou's bundle for that language (`i18n/astryx.ts`).
- **Icons in Astryx slots** (`icon`, `startContent`, `endContent`) go through Astryx's `Icon`
  (`<Icon icon="close" />`), which takes the control's icon size and maps the name to the
  Phosphor glyph in `src/astryx/icons.ts`, or the glyph itself (`<Icon icon={Tag} />`). A bare
  Phosphor component there takes the size of its text instead, and one wrapped in a box of its
  own drew at that box's size: the home's to-do rows had 32 px icons where every list has 20 px.
- **Touch targets.** A small Astryx button takes `picsou-touch-hit` (`index.css`): its drawn size
  stays, and a coarse pointer gets a 44 px hit area. Leave room around it for that area.
- **List rows.** An Astryx `ListItem` keeps its action on an inner link or button around the
  label. `index.css` stretches that control's hit area over the whole row, so a click on the
  padding, the icon or the trailing figure activates the row. The label's children sit above
  that hit area, so a truncated title still receives hover and can show its tooltip. A nested
  control in the row (Connect, a switch, a menu) stays above that hit area.
- **Dialogs with a form** render `DialogForm` (`components/shared/DialogForm.tsx`) inside an
  Astryx `Dialog` with `purpose="form"`: the title, the fields, which scroll between a fixed header
  and footer, then Cancel and the one primary button, stacked full width on a phone. Enter
  submits. A field the form cannot take gets `status={{ type: 'error', message }}` and the focus
  goes to the first such field; what the server refused goes in the banner under the fields. A
  dialog of several steps uses `DialogLayout` with its own footer and names each `step`, so the
  focus returns to the title when the step changes. Mount the form inside the dialog only while
  it is open, keyed by what it edits (see the key-remount rule above).
- **A button is never greyed out for an entry.** Pressed with a field empty or wrong, it does
  nothing but say what is missing, under that field, and move the focus there; the messages wait
  for that first press. A greyed-out button gave no reason. It is disabled only for a state the
  member cannot fix in the form: a save under way, nothing changed, nothing to act on, a lock.
  A field the browser checks (`required`, `pattern`, a length) keeps its native check, and
  `useNativeFieldError` (`hooks/use-native-field-error.ts`) writes what it found as the field's
  Astryx status instead of the browser's bubble. Astryx also speaks each message through a live
  region that keeps its text for a while, so a test that a message is gone queries with `SHOWN`
  (`test/visible-text.ts`).
- **Amounts in a form** go through `NumericField` (`components/shared/NumericInput.tsx`): an
  Astryx `TextInput` with the decimal keypad, which takes a comma or a point and keeps digits
  only. Seed it with `editableAmount(value, locale)` (`lib/utils.ts`), which writes the locale's
  separator, no grouping and up to eight decimals, and read it back with `parseAmount`. Astryx's
  `NumberInput` is not used: it shows `12.5` at rest in French and writes tiny values with an
  exponent. A read-only field keeps its full contrast on a tinted surface (`index.css`).
- **Screens not migrated yet** keep their look: `index.css` makes bare `p`, `small`, `h1`-`h6`,
  `code` and `pre` inherit instead of taking Astryx's prose type, and makes the root `Theme`
  wrapper inherit the page's type. Migrated screens set text with Astryx's `Text` and `Heading`.

### shadcn/ui

Components in `components/ui/` are **generated** — avoid one-off product styling inside them. App-wide primitive standards such as button or tab sizing may live there when the change deliberately applies across the whole application; document those standards in this file.

#### Controls — input, button, menu, and segment sizing

Text inputs, text buttons, tabs, dropdown menus, segmented controls, and pill filters should use the same readable CTA rhythm as the setup wizard:

- Height: `h-10`
- Horizontal padding: `px-4` for buttons, `px-3.5` for inputs/selects (tab triggers are `h-8` inside their `min-h-10` list)
- Font size: `text-sm`
- Shape: **follow the shadcn theme radius, all derived from `--radius` in `index.css`.** Buttons and inputs are `rounded-lg`; tab triggers and menu items are `rounded-md`; tab lists are `rounded-lg`; dropdown and select popovers are `rounded-xl`. A pill button next to `rounded-lg` cards reads as a foreign design system, so `design-guardrails.test.ts` refuses a radius override on a control primitive. The code-copy and settings rows below are display containers, not controls, and use `rounded-xl`. `rounded-full` is reserved for avatars, switches, badges, and status dots; larger radii (`rounded-xl`/`rounded-2xl`/`rounded-4xl`) belong to cards and large surfaces only.

Avoid local `h-6`, `h-7`, `h-8`, `h-9`, `text-xs`, or narrow `px-2` overrides for text controls. OTP slots should follow the same readable `h-10` control rhythm unless a dense, space-constrained surface has a documented reason to shrink them. Reserve smaller sizing for pure icon buttons, badges, dense table data, chart labels, and non-interactive metadata.

On phones (below `sm`), nothing may be wider than the card that holds it; `e2e/mobile-layout.spec.ts` checks the main pages at 360px. A segmented control stretches to the full width with equal items (`flex-1 basis-0 px-4`), with its label above it, until its card is wide enough for the desktop row. Key that switch to the card's width with a container query (`@container` + `@xl:flex-none @xl:px-8`, as on the Settings page), not to the viewport: from 1024px the side menu takes 260px of the screen. The same goes for a grid of cards or figures in the content column: put `@container` on the page, tab or list root and set the columns with `@[36rem]:grid-cols-3`, not `sm:grid-cols-3`. A cell that spans the row takes the same query, because a viewport `sm:col-span-2` in a one-column grid opens an implicit second column. Viewport breakpoints stay right for dialogs and sheets, which take the screen's width. A card header with toggles or buttons uses `flex-wrap` so they drop under the title. A tab or filter strip that does not fit stays on one row inside `ScrollStrip` (`components/shared/ScrollStrip.tsx`), which fades the edge that hides more items and scrolls the active one (`aria-selected`, `aria-current` or `aria-pressed`) into view. Pass it the live selection as `activeKey` (control the `Tabs` value; a `defaultValue` never changes), and do not strip its built-in `-m-1 p-1`: that is the room the 4px focus ring needs inside the overflow. The strip re-reveals the active item when it changes width, but not after a swipe when only its content grows. Titles wrap (`line-clamp-2`) rather than `truncate` when the name is what the user came to read.

`Label` and `CardDescription` are app-wide readable primitives (`text-sm`). Do not shrink form labels or section descriptions locally unless the element is truly dense metadata rather than an input label.

Color swatches should use a stable visible size and selection ring. Avoid
`scale-*` transforms on selected or hovered swatches because cards and dialogs
often clip overflow, which makes round swatches look cut off.

Code-copy rows and settings navigation rows follow the same readable scale:
their visible value container should be at least `min-h-10`, use `rounded-xl`
and `px-4`, and the associated action button should be full-width on mobile
then at least `min-w-36` on desktop. Avoid local `p-2`, `px-2 py-1.5`, and
`text-xs` on these rows.

Transitions name the animated properties (`layer-guardrails.test.ts` refuses `transition-all`).

#### Focus styling

Keyboard focus is the central `:focus-visible` ring of `index.css`; `layout-guardrails.test.ts`
refuses one-off focus classes outside skip links. Inside Astryx components the ring is Astryx's:
`index.css` drops the global halo on their text fields and on the controls an Astryx wrapper
rings (`[data-astryx-focus-owner=""]`: a Selector's button, a list row, a clickable card), which
would otherwise draw a second box inside the first (`design-guardrails.test.ts`).

#### Page layout

Top-level app pages should start flush with the main content column, not centered inside `mx-auto` wrappers. Use `PageHeader` so every page title has the same place, size and action alignment as the dashboard; it prints no date, and a `surtitle` only when the page passes one. Sub-pages pass `back={{ to: '<logical-parent>' }}` to `PageHeader` (or render `<BackLink to="..." />` directly when mounted inside a parent section layout or standalone auth card) in every state (loading, error, not found) so the Back link stays top-left above the title and separate from right-hand actions. Cross-section callers can pass `{ state: buildBackState(location) }` from `@/lib/back-navigation`; `BackLink` validates `location.state.from` as an internal relative path before overriding the logical parent. An empty primary page state wraps its `EmptyState` in a `Card` (`design-guardrails.test.ts` refuses viewport-tall floating empty states).

No scrollbar is ever drawn: `index.css` hides them all, and `layout-guardrails.test.ts` refuses scrollbar styling, `scrollbar-gutter` and the shadcn `ScrollArea` elsewhere. Scroll with `overflow-*-auto` only. The page scrolls in AppShell's main region (`AppLayout`), never the document: content that must sit outside the flow (`absolute`, `sr-only`) stays inside the page column, and a hidden `<table>` goes in a `div.sr-only` wrapper because a table ignores the 1px size ([sidebar-navigation.md](../features/sidebar-navigation.md#scrolling)).

#### Color tokens — always semantic, never raw palette

All theme color tokens are defined in the `@theme` block of `frontend/src/index.css`. `design-guardrails.test.ts` refuses raw neutral palette classes (`text-gray-*`, `bg-slate-*`, etc.): they bypass the theme tokens and do not adapt to dark mode.

**Exception:** intentional green/red status colors are fine as semantic signals (sync status, gain/loss). Always include dark-mode variants. Amber, yellow, orange, violet and purple are refused by `design-guardrails.test.ts` outside its allowlist.

### Icons

Use icons from `@phosphor-icons/react` as direct JSX components (e.g., `<PencilSimple className="size-4" />`). No other icon libraries; `design-guardrails.test.ts` refuses `lucide-react`. `ICON_DEFAULTS` (`lib/icon-defaults.ts`, applied in `app/providers.tsx`) sets the regular weight, `aria-hidden` and Phosphor's own `1em` size (a context value replaces Phosphor's defaults, so without it a glyph with no size filled its box): an icon that carries meaning on its own passes `aria-hidden={false}` and `alt`, and an icon-only button keeps its `aria-label`.

## Internationalization

- Locales and translation files: `docs/features/i18n.md`. Key sets must be identical across files (`frontend/src/i18n/locales-parity.test.ts`).
- Supported languages live in the `SUPPORTED_LOCALES` registry (`frontend/src/i18n/locales.ts`); selectors and `Intl` formatting derive from it — never hardcode language lists in components. Normalize raw tags with `resolveLocale()`.
- All user-visible text must use `useTranslation()` — no hardcoded strings in any language.
- A label followed by a value renders through `t('common.labelColon', { label: t('…') })`, never `{t('…')}:`. French needs a space before the colon.
- Counts use i18next plurals with explicit suffixes (`_one`, `_other`, plus `_many` where the locale has it), and the caller passes `count`. Never use the base key as the singular: when a form is missing, i18next falls back to the base key, so French `count: 1000000` (category `many`) would show the singular. With `_one` and `_other` only, the missing `_many` falls back to `_other`.
- French copy uses "vous", including imperatives ("Saisissez", "Réessayez").
- Date/number formatting via `Intl.*` through the `frontend/src/lib/utils.ts` helpers (`formatDate`…), which resolve the active locale via `getLocale()`.
- **Amounts go through `<CurrencyDisplay>` or `useMoney()` (`frontend/src/hooks/use-money.ts`), never through `Intl` directly.** Privacy mode blanks every amount on screen, so a figure formatted outside that path stays legible during a demo. The raw formatter is private for that reason, and `frontend/src/lib/money-guard.test.ts` fails the build on a hand-built currency format, a `€` in JSX, or an amount-shaped value printed bare. A form field holding an amount is a `PrivateAmountField`, never a bare `NumericField`: the formatter does not reach an `<input>`. See [`docs/features/privacy-mode.md`](../features/privacy-mode.md).
- Full details: [`docs/features/i18n.md`](../features/i18n.md).

## Types

`frontend/src/types/api.ts` mirrors backend DTO records exactly. When a backend DTO changes, update this file to match.

## Charts

Recharts v3 for all data visualizations. Chart color tokens (`--chart-1` through `--chart-5`) are defined in the Tailwind theme.

Size a new or touched money Y axis with `yAxisWidth(values, money.tick)` (`lib/chart-axis.ts`), passing the same `money.tick` formatter the axis uses, rather than a fixed `width`. A fixed width clips the longer labels, such as "-250.000 €" (German). An axis fitted with `fittedYTicks` measures those ticks with `ticksWidth` instead, as `ValueChart` does.

A value-over-time chart fits its Y axis to the range on screen (#1165): `fittedYTicks(values)` pads the span by 10% on each side, rounds to nice ticks, and never lets the padding cross zero: a positive series keeps a zero floor once it comes close to it, a negative one a zero ceiling. The axis goes below zero only when a value does. Pass the ticks as `ticks`, their ends as `domain`, and size the axis with `ticksWidth(ticks, format)`, where `format = fittedTickFormatter(ticks, money)` is also the `tickFormatter` (`money-guard.test.ts` accepts it only when bound to `fittedTickFormatter(ticks, money)` in the same file): it is `money.tick` unless adjacent ticks would read the same, then full amounts. `NetWorthChart`, `BalanceHistoryChart` and `ValueChart` (the home and accounts curves, a loan's schedule, a loan to a relative's capital, its plan included in the ticks) use it. A stacked chart keeps Recharts' zero baseline: its layers are heights, and a cut axis misreports them. `ProjectionSection` uses the fixed `MONEY_AXIS_WIDTH`; `AllocationTrajectory` is a percent axis.

## Form controls

Chart axes spread `AXIS_PROPS` (`lib/chart-axis.ts`: `tickLine={false} axisLine={false} tickMargin={8}`) instead of repeating the three props; `AXIS_PROPS_FLUSH` omits the margin. Keep `XAxis`/`YAxis` as direct children of the chart.

A failed query on a tab renders `ErrorState` (`frontend/src/components/shared/ErrorState.tsx`), and a banner is an Astryx `Banner`, not hand-rolled markup.

A choice from a list is an Astryx `Selector`, with `presentation="adaptive"` so a phone gets a bottom sheet. A date is a `DateField` (`components/shared/DateField.tsx`, the Astryx `DateInput` with the week starting on the locale's day), a period an Astryx `DateRangeInput`. `NativeSelect` has no caller left; the raw-`<select>` guard still names it until that guard is revised. A range input takes the `range-input` class and sets `--range-fill` to its value's percentage.

## Scripts

The `shadcn` CLI has no make target: run it with `bunx shadcn` from `frontend/`.

Develop, test and format through `make dev`, `make test-frontend`, `make test-e2e` and `make format`
(Prettier), listed in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#commands). Vitest picks up
`src/**/*.{test,spec}.{ts,tsx}`, Playwright `e2e/*.spec.ts`.

Vitest and Playwright both claim the `.spec.ts` extension, so `vitest.config.ts`
scopes `include` to `src/` — otherwise `vitest run` would try to execute the Playwright
e2e specs (which need a browser) and fail. Keep unit tests under `src/`, e2e under `e2e/`.

## Don'ts

- **Never create API functions in components** — all API calls go in `features/*/api.ts`.
- **Never create hooks outside `features/`** — domain hooks live in `features/*/hooks.ts`. Only generic UI hooks (like `use-mobile`) go in `hooks/`.
- **Never use Redux, Context, or global state for server data** — TanStack Query only.
- **Never edit files in `components/ui/`** — these are shadcn/ui generated. Customize via theme tokens or the shadcn CLI.
- **Never use icon libraries other than `@phosphor-icons/react`.**
- **Never hardcode user-visible strings** — always use `useTranslation()`.
- Tailwind only: `style-guardrails.test.ts` refuses CSS modules, CSS-in-JS and constant style objects; `style` is for values computed at render.
- **Never silence a React Compiler rule with an undocumented `eslint-disable`** — only `ConnectionGuard`'s fetch-on-mount carries a commented one. `bun run lint` must stay at zero.
