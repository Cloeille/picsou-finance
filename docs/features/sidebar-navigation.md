# Feature: Navigation (app frame, menu and tab bar)

> Last updated: 2026-12-23

## Context

The frame is Astryx's `AppShell` (`AppLayout.tsx`). From 1024 px a menu sits at the side; below
that, phones and tablets get a top bar, a tab bar with the four daily destinations, and the same
menu as a drawer behind the tab bar's **More** button. The redesign audit (2026-12) found the old
frame named seven destinations at once on a phone, with icons only, and put the privacy eye out
of reach there; the tab bar and the top bar answer both.

## How it works

### The menu (1024 px and wider)

`AppSidebar.tsx` renders an Astryx `SideNav`:

- **Header**: the Picsou coin wordmark, a link home (`PicsouWordmark`, inline SVG whose letters
  follow `text-foreground` while the coin keeps its emerald fills in both themes). From 1024 px its
  spacing sets it on the page title's line and the first destination level with the top of the
  page's first card; `PageHeader` keeps one 24 px gap under every title for that (stack it with
  `space-y-*`, never a flex `gap-*`, which adds to its margin).
- **Destinations**: `NAV_ITEMS` (Home, Accounts, Budget, Goals, Analysis) in a section whose
  heading is hidden, then the **Household** group (`HOUSEHOLD_NAV_ITEMS`: Family, Settings).
  Both lists live in `sidebar-nav-items.ts`, the one registry the tab bar also reads. A row is
  current on its path and every sub-path (`isNavActive`: `/accounts/12` lights Accounts; `/`
  only lights on itself). The current row gets Astryx's selected fill and Phosphor's drawn
  `fill` weight of its glyph (`selectedIcon`).
- **Footer**: the release card, then the account row and the privacy eye.

Astryx links render through `RouterLink` (`LinkProvider` in `AppLayout`): an app path goes
through React Router, so a row changes page without reloading the app, and hovering, focusing or
touching it starts loading that page's code (`prefetchRoute`). Any other address stays a plain
anchor.

### Phones and tablets (below 1024 px)

- **Top bar** (Astryx `TopNav`, landmark "Quick access"): the wordmark and the privacy eye, on
  every page. It only exists below 1024 px (`useMediaQuery('(width < 1024px)')`, AppShell's
  own switch point), since the menu carries both above. The logo and the privacy button
  align with the page gutters, 16 px on phones and 24 px from 768 px to 1023 px, both plus the side safe
  areas of a phone held sideways (#1444): AppShell adds them around the top bar, `AppLayout` to the page
  column. The tab bar and the notices (`Toaster.tsx`) add them too.
- **Tab bar** (`MobileBottomNav.tsx`, landmark "Main navigation", fixed, `z-40`): Home,
  Accounts, Budget, Goals (`TAB_BAR_ITEMS`, the first four `NAV_ITEMS`), each with its icon
  and its visible name, then **More**. A tab is at least 56 px tall; on a tablet the five sit
  in a centred `max-w-xl` row. The current tab is drawn in the accent colour with the filled
  glyph and carries `aria-current="page"`. More is lit while its menu is open and on a page
  its menu leads to (`MORE_MENU_ITEMS`: Analysis, Family, Settings, Admin), so the bar always
  says where you are; an address none of them holds, such as an error page, lights nothing. A destination also covers the pages listed in its `nested` paths: Accounts
  stays current on the connections page, which keeps its `/sync` address for the providers'
  OAuth callbacks. The tabs are plain links with their own `aria-current`, since a `NavLink`
  only knows its own path. The bar pads itself by `env(safe-area-inset-bottom)` for the home indicator.
  `frontend/index.html` opts the page into the full screen with `viewport-fit=cover`; without it
  iOS reports every `env(safe-area-inset-*)` as 0 and the bar sits under the home indicator.
- **Drawer**: More opens AppShell's mobile navigation (`mobileNav={ breakpoint: 'lg',
  hasToggle: false, isOpen, onOpenChange }`), a modal dialog from the right that holds the same
  `AppSidebar`. It closes on Escape, on its close button, and when a row navigates; focus
  returns to More. The eye is hidden in the drawer's footer (`max-lg:hidden`), since the top bar
  carries it.

Tablets take the phone's frame on purpose: a 260 px menu at 768 px would leave pages 508 px, less
than the phone layouts they were drawn for.

### Account menu

`AccountMenu` in `AppSidebar.tsx` is an Astryx `DropdownMenu` that opens above its row (the row
is pinned to the bottom of the menu). The row shows the avatar, the name of the profile on screen
and what it is (a managed profile, Administrator, or "My account"). The menu holds:

1. For admins, the profile switcher (radio group: their own account, then
   `selectSwitchableMembers()`), then a divider.
2. **Profile & Account** (`/settings?tab=profile`), always: the menu is never empty, even in an
   unlocked desktop app for a member, which has no switcher, administration or sign-out.
3. **Administration**, for admins (in the desktop app, only in advanced mode).
4. **Sign out**, except in an unlocked desktop app (`!desktopMode || desktopLockEnabled`).

Settings left this menu: it is a destination now, in the Household group. So did Sync: the
connections are part of Accounts, opened from its "More actions" menu
([accounts-overview.md](./accounts-overview.md#connections)).

### Admin profile switching

The admin switcher is backed by `profile-store.activeMemberId`. Selecting a managed profile calls `setActiveMember(member.id)` and drops what TanStack Query holds for the previous profile (`readAsNewProfile`), so the current page starts over under the new `?memberId=` scope. Selecting the admin's own account clears the override with `setActiveMember(null)`.

The switcher loads family members through `useFamilyMembers({ enabled: canSwitchProfile })`, where `canSwitchProfile = !demoMode && user?.role === 'ADMIN'`. It must stay disabled for non-admin and demo sessions because `/family/members` is admin-only and a regular member would otherwise be redirected to the global 403 page.

### Privacy eye

`PrivacyToggle.tsx` is an Astryx icon button, at the right of the account row from 1024 px and in
the top bar below. Its label says what a press does ("Hide amounts" / "Show amounts") and its
tooltip adds the shortcut. **Alt+Shift+H** (Option+Shift+H on a Mac) toggles from anywhere but a
text field (`use-hide-amounts-shortcut.ts`, mounted once in `AppLayout`); the button declares it
in `aria-keyshortcuts`. See [privacy-mode.md](privacy-mode.md) for what the mode masks.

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

### First visit to a page

The dashboard and Budget routes share their JavaScript loaders with the sidebar, mobile bar
and Budget tabs. Hover, focus or touch can prepare a page without mounting it or querying
financial data. Save-Data skips these preloads. The dashboard keeps its existing boot preload.
Other top-level routes keep their normal React.lazy transitions.

The sign-in page uses the same loader: React.lazy kept the fallback on screen for 300 ms after the
code had arrived. A visitor without a session gets there from any page that needs one, once the
server has refused the session. The boot prefetch (`app/boot-prefetch.ts`) therefore requests the
page's code while the session is being checked, on every address where it checks one. A signed-in
member who opens a new tab downloads it for nothing, about 30 kB once per release.

`app/preloadable.tsx` shares one import per page. A prepared page renders on its first commit.
On a direct visit, the page displays the delayed `RouteFallback` while the import resolves.
This keeps a fast import from waiting for a Suspense retry before the page can request data.
Budget can preload its layout and the selected tab together. The session, setup and admin
guards still control mounting. Leaving a route while it loads allows its code to finish loading
without mounting the abandoned page. A failed preload can be retried on the next visit.

### Scrolling

The app shell scrolls one element: AppShell's main region (`role="main"`,
`#astryx-app-shell-main`). The document never scrolls, so the frame cannot slide under the menu.

- **No scrollbar is drawn.** `frontend/src/index.css` sets `scrollbar-width: none` on every
  element and hides `::-webkit-scrollbar` for older WebKit and WebView2. `overflow` is untouched,
  so every area still scrolls with the wheel, the trackpad, the keyboard and touch, and nothing
  reserves room for a bar: a page that scrolls has the same width as one that does not.
- **The page column is the containing block of its content** (`relative`). An absolutely
  positioned element with no positioned ancestor (an `sr-only` label or table) is otherwise
  placed against the window: below the fold it stretched the document, which grew a second
  scrollbar (Budget > Cashflow in the desktop app). A table also ignores `sr-only`'s 1px size, so
  `CashflowSankey` wraps its screen-reader table in a `div.sr-only`.
- **The menu scrolls on its own**: in a short window its destinations scroll between the pinned
  header and footer, so the account row stays reachable.
- **Keyboard.** AppShell makes the main region focusable when it overflows and gives the skip
  link ("Skip to content", translated) as the first tab stop. With no bar to drag, the arrow,
  Page and space keys are the keyboard's way down a page.
- **Room for the tab bar.** Below 1024 px the page column's bottom padding is
  `calc(5rem + env(safe-area-inset-bottom))`: the 57 px bar, at least 16 px of air, and the same
  safe area the bar pads itself by.

### Key files

- `frontend/src/components/layout/AppLayout.tsx` — the frame: AppShell, top bar, drawer state, tab bar
- `frontend/src/components/layout/AppSidebar.tsx` — the menu, its account row and account menu
- `frontend/src/components/layout/MobileBottomNav.tsx` — the tab bar
- `frontend/src/components/layout/sidebar-nav-items.ts` — the destination registry and `isNavActive`
- `frontend/src/components/layout/RouterLink.tsx` — Astryx links through React Router
- `frontend/src/components/layout/PrivacyToggle.tsx` + `frontend/src/hooks/use-hide-amounts-shortcut.ts` — the eye and its shortcut
- `frontend/src/components/layout/SidebarWhatsNewCard.tsx` + `frontend/src/components/shared/WhatsNewDialog.tsx` — release card and its dialog
- `frontend/src/i18n/locales/{fr,en,de,es}.json` — `nav.*` labels

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Four labelled tabs plus More | Labels are what an occasional user reads; five slots is what a 360 px screen holds with names at 12 px. Home, Accounts, Budget and Goals are the daily pages | Seven icon-only items (the old bar); a scrolling tab bar |
| One menu component for the side and the drawer | AppShell moves `AppSidebar` into the drawer, so a destination cannot be on one and missing from the other | A separate list for phones |
| The phone frame up to 1023 px | Tablet pages keep the width their layouts were drawn for | The side menu from 768 px, as before |
| The eye in the top bar on phones | Hiding amounts is for the train and the shared screen, where a phone is likeliest; it takes one tap from every page | The eye in Settings only, on phones |
| Phosphor `fill` weight for the current page | Each glyph has a drawn filled variant, so the current page reads at a glance | `fill="currentColor"` on an outline icon, which fills its inner shapes into blobs |
| Hide every scrollbar in one unlayered rule in `index.css` | One place, and no utility class can bring a bar back; `layout-guardrails.test.ts` refuses scrollbar styling, `scrollbar-gutter` and the shadcn `ScrollArea` anywhere else | Thin themed bars, which macOS WebKit always draws once styled; `scrollbar-gutter: stable` |

## Gotchas / Pitfalls

- **Add a destination to `sidebar-nav-items.ts`, nowhere else.** The menu and the tab bar read
  it; the tab bar takes the first four `NAV_ITEMS`, so the order there is the order of the tabs.
- **The tab bar's room is the page column's bottom padding.** If the bar's height changes,
  change `pb-[calc(5rem+env(safe-area-inset-bottom))]` in `AppLayout`; `e2e/mobile-layout.spec.ts`
  fails when they drift, safe area included.
- **Admin-only members query**: keep `useFamilyMembers({ enabled: canSwitchProfile })`. Calling
  `/family/members` for a non-admin causes a 403 redirect.
- **Astryx links need `LinkProvider`.** A `SideNavItem` or menu row rendered outside
  `AppLayout` (a test, a new layout) falls back to a plain anchor and reloads the app; wrap it in
  `<LinkProvider component={RouterLink}>`.
- **The drawer is a modal `<dialog>`** in the top layer: it covers the tab bar, whatever its
  z-index, and the page behind it is inert while it is open.
- **Brand logo regression history**: commit `716228e` (PR #29) silently dropped the sidebar logo
  while restructuring the `<nav>`. Keep the wordmark as the menu's header.

## Tests

- `frontend/src/components/layout/AppSidebar.test.tsx` — the wordmark link, the destinations in
  order and the Household group, the current row on sub-paths, client-side navigation, the admin
  switcher (non-admins load no members and see no switcher, managed-profile filtering, Query
  invalidation, the reset when the impersonated member disappears), the Profile row and no
  Sync row, Accounts current on `/sync`, the eye (toggle, persistence) and the shortcut (ignored in a field
  and with other modifiers).
- `frontend/src/components/layout/MobileBottomNav.test.tsx` — the four tabs and More, the current
  tab on sub-paths and Accounts on the connections page, More lit on a page the tabs do not hold and while the menu is open, nothing lit on an
  error page or an unknown address, More opening the menu.
- `frontend/src/features/desktop/desktop-mode.test.tsx` — Administration and Sign out in the
  account menu by desktop mode, lock and advanced mode.
- `frontend/src/components/layout/SidebarWhatsNewCard.test.tsx` covers opening the dialog, closing the card for this version only, its return with the next one, and the reduced-motion path. `src/test/setup.ts` stands in for the `<dialog>` methods jsdom lacks; the top layer and focus trap are the browser's and are left to e2e.
- `frontend/e2e/release-card.spec.ts` checks in Chromium that the close button is hidden on a resting
  card, shown on hover and while keyboard focus is in the card, always shown on a touch screen
  (`hover: none`), and that a closed card stays closed on the next visit.
- `frontend/src/app/lazy-pages.test.tsx` covers the first render after prefetch, cold navigation,
  returning to a page, cancellation, shared imports and recovery after a failed preload.
- `frontend/e2e/navigation.spec.ts` — moving between pages from the menu, and every menu row and
  tab label whole in fr, en, de and es (1440×900 and 360×800).
- `frontend/e2e/mobile-layout.spec.ts` — at 390×844, the end of a page clears the tab bar (also
  with a 34 px safe area, set through Chromium's `Emulation.setSafeAreaInsetsOverride`), the bar
  spans the screen while content keeps its 16 px gutter, More reaches Family and the drawer
  closes on the way, and the eye is on screen on every page.
- `frontend/e2e/app-shell-scroll.spec.ts` checks, with Chromium drawing scrollbars, that the
  document never scrolls and no element reserves room for a bar on four long pages at 1480×900,
  in a 1280×600 window (the menu scrolls and the account menu stays reachable) and on a phone;
  that the main region still scrolls with the wheel and with Page Down after a click; and that a
  tab strip still scrolls sideways. `frontend/src/layout-guardrails.test.ts` checks the
  `index.css` rule and refuses scrollbar styling elsewhere.
- `frontend/e2e/install-picsou.spec.ts` checks the device guides, HTTPS requirement, and browser
  events. `SettingsPage.test.tsx` checks that the desktop app omits the action.

## Links

- Related: `docs/features/demo-mode.md` — the account row shows "Demo" in demo mode
- Related: `docs/features/privacy-mode.md` — what the eye masks
- Related: `docs/features/christmas-mode.md` — the tree above the release card, in season
- Decision: [2026-12-16-astryx-redesign.md](../decisions/2026-12-16-astryx-redesign.md) — Astryx, the fonts and the redesign's lots
