# Feature: Navigation (Sidebar + Mobile Bottom Nav)

> Last updated: 2026-12-16

## Context

Navigation adapts to screen size: a vertical sidebar on desktop (>=768px) and a horizontal bottom navbar on mobile (<768px). Desktop shows the primary app navigation, including Family, and exposes settings through the bottom account area. Admin users also get a visible profile switcher there so a managed-member override can never stay hidden. Mobile keeps the compact bottom bar, with the same routes as the sidebar plus Settings, and the same active state logic.

## How it works

### Desktop: `AppSidebar` (hidden on mobile via `hidden md:flex`)

The sidebar lives in `AppSidebar.tsx` with two visual sections:

1. **Primary nav items** — rendered by the `NavItem` internal component, one per route. Uses `react-router`'s `NavLink` with `useLocation` for active detection. Desktop intentionally does not render a separate Settings item because the bottom account link already targets `/settings`.
2. **Bottom account area** — a `DropdownMenu` trigger showing the currently scoped profile. For admins the menu also switches back to their own account or into managed profiles from `selectSwitchableMembers()`. Every session gets the shared `AccountMenuFooterItems`: **Sync** (`/sync`, `RefreshCw` icon, `nav.sync` label, `bg-muted` plus `aria-current="page"` while on that route), **Administration** (admins only), and **Sign out**. The default style keeps a separate icon `NavLink` to `/settings` next to the trigger; the classic style lists Settings among its nav items instead.

The menu opens **above** the trigger in the default style (`side="top"`), because the profile is pinned to the bottom of a full-height sidebar. The classic sidebar is `h-fit`, so its profile row can have free space underneath and the menu asks to open **below** it (`side="bottom"`). Radix collision handling flips either one when the viewport is too short. In the classic style that flip is common: the trigger ends about 770 px from the top and the demo menu is about 170 px tall, so the menu only opens below on viewports roughly 945 px tall or more (measured with Playwright at 1440×900, where it flips up, and 1440×1080, where it opens below).

The other permanent entry point is **Settings → Sync** (#910), on desktop and mobile alike: a link card to `/sync` (with a back state, so its Back link returns to the tab), a Sync all card and, for admins, the daily sync times. The dashboard `SyncAllModal` also links to `/sync?tab=…` for providers whose flow lives in the dedicated tab: a provider that needs re-authentication, Revolut, and Finary. Those links are contextual.

Desktop navigation opens with the inline `<PicsouWordmark />` coin wordmark (`frontend/src/components/shared/PicsouWordmark.tsx`, rendering `picsou-wordmark.svg` inline so the letter paths use `fill="currentColor"` via `text-foreground` while the emerald coin keeps its native fills in both themes), then the route list. On desktop, the wordmark header block uses shared CSS layout tokens (`--page-header-height`, `--page-header-gap`, `--main-content-pad-y`, and the sidebar's `--sidebar-pad-y`) so the top edge of the first sidebar tab aligns flush with the first card below `PageHeader`.

Nav item subtitles (`ItemDescription`) use `line-clamp-2`. The classic card is `w-60`, too narrow for "Répartition & diversification" (fr) or "Aufteilung & Diversifikation" (de) on one line, so those wrap to a second line instead of ending in an ellipsis. At 1440×900 the classic card grows from 767 px to 777 px and still fits its `max-h`.

### Sidebar style prompt

`SidebarStylePromptModal` asks once which style to use and draws one miniature per style (`SidebarPreview`). Each miniature sketches its `AppSidebar` variant. Both show the logo on the left with the privacy eye on the right, and two-line nav rows built from `NAV_ITEMS` plus Family. The current sketch is a full-height column (`h-full`) whose member row (avatar, name, chevron, settings gear) is pinned to the bottom with `mt-auto`. The classic sketch is an `h-fit` card. It lists Settings between the routes and Family, and it ends on the member row (avatar, name, chevron, no gear) right under the list. When you change either variant in `AppSidebar`, update the sketch too. `SidebarStylePromptModal.test.tsx` pins this structure.

### Admin profile switching

The admin switcher is backed by `profile-store.activeMemberId`. Selecting a managed profile calls `setActiveMember(member.id)` and invalidates TanStack Query so the current page refetches under the new `?memberId=` scope. Selecting the admin's own account clears the override with `setActiveMember(null)`.

The switcher loads family members through `useFamilyMembers({ enabled: canSwitchProfile })`, where `canSwitchProfile = !demoMode && user?.role === 'ADMIN'`. It must stay disabled for non-admin and demo sessions because `/family/members` is admin-only and a regular member would otherwise be redirected to the global 403 page.

### Mobile: `MobileBottomNav` (hidden on desktop via `md:hidden`)

A fixed bottom bar with seven evenly spaced nav items:

```text
[Dashboard] [Accounts] [Analysis] [Goals] [Budget] [Family] [Settings]
```

It used to centre the Picsou logo between two pairs of items and keep its **own** hardcoded copy
of the route list. Adding Analysis (2026-08-13) left no honest way to keep that symmetry, and a
private copy was one more place to forget a route, so both went: the bar now maps
`[...NAV_ITEMS, FAMILY_NAV_ITEM, CLASSIC_SETTINGS_NAV_ITEM]` from the shared registry. Settings
stays in the list because mobile has no other way to reach it — the desktop sidebar uses its
bottom account row. `FAMILY_NAV_ITEM` is the same entry the sidebar renders after its nav items.

The FR/EN `LanguageToggle` left the bar when Family joined (2026-10-31, #272). Seven 40 px items
plus the 79 px toggle need 383 px, more than the 358 px a 390 px screen leaves inside the bar, so
flexbox squeezed every icon to 36 px (32 px at 360 px wide). Settings already offers all four
languages, and the setup wizard has its own picker, so the component was deleted.

`AppLayout` reserves the bar's footprint on `<main>`: `pb-[calc(5rem+env(safe-area-inset-bottom))]`
(`size-10` items + `py-3` + `bottom-4` = 80 px, plus the same safe-area inset as the bar's spacer),
reset by `md:pb-0`. The scroll container inside it has `p-4` on mobile, so page content lines up
with the bar's `inset-x-4` and the last card ends 16 px above it; desktop keeps `md:px-1 md:pt-0
md:pb-1`. `frontend/e2e/mobile-layout.spec.ts` checks both at 390×844, once without a safe
area and once with a 34 px bottom inset set through Chromium's `Emulation.setSafeAreaInsetsOverride`
(Playwright's viewport cannot set one).

- Same icon styling as the sidebar: `size-10 rounded-lg bg-muted text-muted-foreground`
- Active state: `ring-1 ring-border` + foreground icon color
- Safe area padding for iOS notch: `env(safe-area-inset-bottom)`

### Release card

`SidebarWhatsNewCard` sits above the account row: "What's new · 1.3.13", the release summary
(three lines at most) and "Read more", which opens `WhatsNewDialog` with every release's
highlights, the update command when an update is out (not in Desktop, which updates itself) and
a link to the full changelog. Both are Astryx: the dialog is a `Dialog` whose `DialogHeader` sits
in a `Layout` with the body and the actions, so all three share one inset.

- **Closing.** A close button in the card's corner hides it until the next release: the store
  keeps `dismissedWhatsNewVersion`, and a new version brings the card back. The button appears on
  hover so a resting card stays quiet, and also on keyboard focus and on touch screens
  (`@media (hover: none)`), where there is no hover. Its 32 px button takes a 44 px hit area under
  a coarse pointer (`picsou-touch-hit` in `index.css`).
- **Leaving.** The card collapses its row (grid `1fr` to `0fr`, 200 ms) so the account row slides
  up instead of jumping; it is clipped only while collapsing, since at rest clipping would cut its
  focus ring. The store holds the dismissal before the transition starts, so a transition that
  never ends leaves the card gone after a reload. With reduced motion it leaves at once.
- **Opening the dialog no longer marks anything as read**: the earlier unread dot and
  `lastSeenWhatsNewVersion` are gone. The old key may linger in a browser's stored state and is
  ignored.

### Install Picsou from Settings

The web version shows **Install Picsou** in the Settings header on every tab. The action
stays out of the desktop app and standalone web app. It disappears when the browser reports
a successful installation. A separate browser tab may still show it after a reload.

`main.tsx` starts listening before the first render because the browser may offer installation
before the user visits Settings. `web-install-store.ts` holds the single-use prompt in memory
until the user clicks. After dismissal, another click opens the guide even if the browser offers
a fresh prompt. Reloading the page allows a new prompt.
If the prompt expires or the browser offers none, `InstallPicsouButton.tsx` shows instructions
for Safari, Edge, or Chrome. An insecure context shows the HTTPS requirement instead.

The [installation guide](../../README.md#install-the-web-app-on-iphone-or-windows) covers server
access. The installed web app still connects to that server.

### Active state (shared pattern)

On desktop (`AppSidebar`), the active nav item uses `border-border bg-muted` (with `Item` `variant="muted"`); on mobile (`MobileBottomNav`), it uses `ring-1 ring-border bg-muted`. In both, the icon switches from `text-muted-foreground` to `text-foreground`, and the Phosphor icon goes from `weight="regular"` to `weight="fill"`. Phosphor ships a drawn fill variant per glyph, so this is not the SVG `fill` that made Lucide icons look like blobs.

### First visit to a page

The dashboard and Budget routes share their JavaScript loaders with the sidebar, mobile bar
and Budget tabs. Hover, focus or touch can prepare a page without mounting it or querying
financial data. Save-Data skips these preloads. The dashboard keeps its existing boot preload.
Other top-level routes keep their normal React.lazy transitions.

`app/preloadable.tsx` shares one import per page. A prepared page renders on its first commit.
On a direct visit, the page displays the delayed `RouteFallback` while the import resolves.
This keeps a fast import from waiting for a Suspense retry before the page can request data.
Budget can preload its layout and the selected tab together. The session, setup and admin
guards still control mounting. Leaving a route while it loads allows its code to finish loading
without mounting the abandoned page. A failed preload can be retried on the next visit.

### Scrolling

The app shell scrolls one element: the content column inside `<main>` (`AppLayout`). The document
never scrolls, so the layout cannot slide under the sidebar. Three rules keep it that way:

- **No scrollbar is drawn.** `frontend/src/index.css` sets `scrollbar-width: none` on every
  element and hides `::-webkit-scrollbar` for older WebKit and WebView2. `overflow` is untouched,
  so every area still scrolls with the wheel, the trackpad, the keyboard and touch, and nothing
  reserves room for a bar: a page that scrolls has the same width as one that does not.
- **The column is the containing block of its content** (`relative`). An absolutely positioned
  element with no positioned ancestor (an `sr-only` label or table) is otherwise placed against the
  window: below the fold it stretched the document, which grew a second scrollbar next to the
  column's (Budget > Cashflow in the desktop app). A table also ignores `sr-only`'s 1px size, so
  `CashflowSankey` wraps its screen-reader table in a `div.sr-only` (the table alone was 364px tall
  in demo data).
- **The sidebar scrolls on its own** (`overflow-y-auto`) when the window is shorter than its
  items (about 680px), instead of spilling out and pushing the account menu off-screen.

The column has `tabIndex={-1}`, so a click on the page focuses it rather than `<main>` (which
does not scroll) and the arrow, Page and space keys scroll the page. With no bar to drag, they are
the keyboard's way down a page.

### Key files

- `frontend/src/components/layout/AppSidebar.tsx` — desktop sidebar with `NavItem`, admin profile switcher, and bottom-pinned account/settings access
- `frontend/src/components/layout/MobileBottomNav.tsx` — mobile bottom navbar
- `frontend/src/components/layout/AppLayout.tsx` — renders sidebar (desktop) + bottom nav (mobile)
- `frontend/src/components/ui/item.tsx` — `Item` / `ItemMedia` / `ItemContent` primitives (do not edit)
- `frontend/src/i18n/locales/{fr,en,de,es}.json` — `nav.*` keys for labels
- `frontend/src/components/shared/PicsouWordmark.tsx` + `frontend/src/assets/picsou-wordmark.svg` — inline SVG coin wordmark rendered at the top of the desktop sidebar
- `frontend/src/components/layout/SidebarWhatsNewCard.tsx` + `frontend/src/components/shared/WhatsNewDialog.tsx` — release card and its dialog

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Phosphor `fill` weight for the active state | Each glyph has a designed filled variant, so the active item reads at a glance | `fill="currentColor"` on an outline icon — fills internal shapes and creates blob-like icons |
| Standalone `Avatar` instead of `ItemMedia` wrapper | Avoids nested box-in-box (avatar inside icon container) | Wrapping avatar in `ItemMedia` adds redundant sizing layer |
| Separate `MobileBottomNav` component | Keeps mobile/desktop nav logic isolated; each can evolve independently | One component with responsive internals — harder to read and maintain |
| 768px breakpoint (`md:`) | Consistent with existing `useIsMobile` hook and shadcn UI sidebar pattern | Custom breakpoint — would diverge from the rest of the codebase |
| Hide every scrollbar in one unlayered rule in `index.css` | One place, and no utility class can bring a bar back; `layout-guardrails.test.ts` refuses scrollbar styling, `scrollbar-gutter` and the shadcn `ScrollArea` anywhere else | Thin themed bars (the previous 6px thumb), which macOS WebKit always draws once styled; `scrollbar-gutter: stable`, which keeps the room for a bar the user asked never to see |

## Gotchas / Pitfalls

- **Babel spread in JSX props**: `{...(condition && { prop: value })}` causes a Vite/Babel parse error (500) in this project's config. Use a ternary `prop={condition ? value : fallback}` instead.
- **Use `weight`, never `fill`, for the active state**: `fill="currentColor"` on a Phosphor icon colours its geometry instead of selecting the filled variant.
- **File encoding**: Editing `AppSidebar.tsx` with the Edit tool introduced invisible characters that broke Babel parsing. If the file breaks after edits, rewrite it entirely with the Write tool.
- **`ItemMedia` import**: The component is imported even though the user dropdown no longer uses it — it's still used by `NavItem`. Don't remove the import.
- **Mobile bottom nav padding**: `AppLayout`'s `<main>` reserves `5rem` plus the safe-area inset on mobile so content never sits behind the fixed bottom nav. If the bottom nav height changes, update this value; `e2e/mobile-layout.spec.ts` fails when they drift, including when the
  safe-area term is dropped from `<main>` or from the bar's spacer.
- **Account menu scope**: the sidebar dropdown carries profile scope (admins), Sync, Administration (admins), and Sign out. Sync is also reachable from Settings → Sync (#910), the logical parent its Back link returns to. Language and account controls stay in Settings. Add new entries to `AccountMenuFooterItems` so both sidebar styles get them.
- **Admin-only members query**: keep `useFamilyMembers({ enabled: isAdmin })` on the sidebar. Calling `/family/members` for non-admins causes a 403 redirect.
- **No duplicate desktop Settings item**: desktop settings access is the bottom-pinned account row. Do not add `/settings` back to `NAV_ITEMS`, or the sidebar will show two entries for the same page.
- **`hidden md:flex` on sidebar**: The sidebar nav element uses `hidden md:flex` — not `md:block` — because it needs flexbox for its internal layout. Changing to `md:block` will break the sidebar layout.
- **Brand logo regression history**: commit `716228e` (PR #29) silently dropped the sidebar logo while restructuring the `<nav>`. Restored on 2026-07-12, and later migrated to the inline `<PicsouWordmark />` component (`picsou-wordmark.svg`). If you refactor the sidebar container, keep the `<PicsouWordmark />` header block as the first child of `<nav>` and preserve the `--page-header-height` / `--page-header-gap` / `--main-content-pad-y` / `--sidebar-pad-y` alignment.

## Tests

- `frontend/e2e/install-picsou.spec.ts` checks the device guides, HTTPS requirement, and browser
  events. `SettingsPage.test.tsx` checks that the desktop app omits the action.
- `frontend/src/app/lazy-pages.test.tsx` covers the first render after prefetch, cold navigation,
  returning to a page, cancellation, shared imports and recovery after a failed preload.
- `frontend/src/components/layout/AppSidebar.test.tsx` covers the admin switcher, query disabling for non-admins, managed-profile filtering, Query invalidation on profile switch, and, for both sidebar styles, the Sync entry (navigates to `/sync`, `aria-current` on that route) and the menu's opening side.
- `frontend/src/components/layout/SidebarWhatsNewCard.test.tsx` covers opening the dialog, closing the card for this version only, its return with the next one, and the reduced-motion path. `src/test/setup.ts` stands in for the `<dialog>` methods jsdom lacks; the top layer and focus trap are the browser's and are left to e2e.
- `frontend/e2e/release-card.spec.ts` checks in Chromium that the close button is hidden on a resting
  card, shown on hover and while keyboard focus is in the card, always shown on a touch screen
  (`hover: none`), and that a closed card stays closed on the next visit.
- `frontend/src/components/layout/SidebarStylePromptModal.test.tsx` pins each style miniature to its variant: card height, member row placement, gear, Settings position, logo and privacy toggle, two-line rows.
- `frontend/e2e/app-shell-scroll.spec.ts` checks, with Chromium drawing scrollbars (`--hide-scrollbars` dropped), that the document never scrolls and no element reserves room for a bar on four long pages at 1480×900, in a 1280×600 window (the sidebar scrolls and the account menu stays reachable) and on a phone; that the column still scrolls with the wheel and with Page Down after a click; and that a tab strip still scrolls sideways. `frontend/src/layout-guardrails.test.ts` checks the `index.css` rule and refuses scrollbar styling elsewhere.
- Sidebar is also covered by E2E via Playwright (`make test-e2e`). `navigation.spec.ts` checks at 1440×900 that no nav subtitle is clipped in either style, in fr, en, de and es.

## Links

- Related: `docs/features/demo-mode.md` — the dropdown shows "Demo" in demo mode
