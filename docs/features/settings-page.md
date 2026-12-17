# Feature: Settings page (a list of sections)

> Last updated: 2026-12-17

## Context

Settings was a strip of eight tabs that wrapped onto two lines from 768 to 1024 px, and the
instance's own settings sat on a separate Administration page reached from the account menu or a
card at the bottom of one tab. Settings is now one list of sections: the member's own, then, for an
administrator, Administration's four. A section is an address, `/settings?tab=<id>`, the one the
former tabs had, so every link into Settings kept working.

## How it works

`settings-sections.ts` holds the sections in reading order (Appearance, Profile, Security,
Synchronisation, Budget, Applications, Space and system, then Members and access, Banks and
integrations, AI and categorisation, Diagnostics) and decides which this member may open:
Applications waits for advanced mode, Administration for an administrator in advanced mode. The web
app is always in advanced mode; the desktop app turns it on from Appearance.

The page measures its own width with `useWidthTier`, not the viewport's:

- **Wide** (52rem of page or more, a 1280 px window beside the sidebar): the list stands beside the
  section shown. `/settings` alone shows Appearance. The row of the section shown is selected and
  announced as the current page (`aria-current="page"`).
- **Narrower** (phones, tablets, 1024 px beside the sidebar): `/settings` is the list alone, each row
  leading to its section, which opens on a page of its own under its name. Its Back link returns to
  the page that sent the member there (the Budget, for its AI button) or to the list.

`requestedSection` sends an address that names no section the member may open to the default:
Appearance when wide, the list otherwise. A return from a sign-in provider or a re-authentication
(`?resume=`, `?sso=`, `?ssoError=`) opens Security, whose cards read those parameters, except the
return of an export (`resume=export` or `resume=archive`), which opens Space and system, where the
exports are. On the desktop app without its lock, Security holds nothing a member can use (no
password, no sessions to sign out): it is left out of the list, unless the member is an
administrator (the lock is set there) or advanced mode is on.

`/admin` is kept as an address: `AdminPage` turns advanced mode on (a link there asked for the
instance's settings), then redirects `?tab=members|integrations|ai|system` to the section each tab
became (`system` is now Diagnostics), keeping the state that carries where Back returns to.

Sections:

- **Appearance** (`AppearanceSection.tsx`): theme, language and date format, each an Astryx
  `SegmentedControl` applied as it is picked, with today's date written in the format chosen. The
  desktop app's advanced-mode switch is here. Hiding the amounts left: the eye in the frame does it
  from every page ([privacy-mode.md](./privacy-mode.md)).
- **Profile**: `AccountCard.tsx` (the photo, kept on this device and removed with Undo; the
  username, changed in a dialog that checks the server's rules first and says under the field when
  the name is taken), then the member's situation, every figure optional, with one Save that wakes
  once something differs ([member-profile.md](./member-profile.md)). Signing
  out lives in the account menu.
- **Synchronisation** (`SyncSettingsSection.tsx`): the connections page and a sync of every
  account, then, for an administrator, the daily sync times, set here only, on a 24-hour clock
  whatever the browser's habit, in the server's time zone named as a person reads it ("Paris
  (Central European Time)", not `Europe/Paris`).
- **Security** (`security/SecuritySection.tsx`): the sign-in methods when single sign-on is on
  (`SignInMethodsCard.tsx`), two-factor authentication with one primary button, « Activer la double
  authentification », and the devices kept signed in, each signed out from its own row
  (`SessionsList.tsx`; « Déconnecter les autres appareils » appears only once two or more other
  devices are listed, since one is its own row's button; dates follow the member's date format). On the desktop app, the administrator's app lock comes first
  (`DesktopLockCard.tsx`). Each card's rows (`ActionRow.tsx`) stack their button under the text
  below 34rem of card. Every dialog is an Astryx `Dialog` built from `DialogLayout`: confirmation of
  the password (or the provider) first (`ReauthPanel.tsx`), then the action. While recovery codes
  are on screen, the dialog has no close button and ignores Escape until the member ticks that they
  saved them. A question its title and subtitle ask in full (turning off password sign-in) has no
  body: `DialogLayout` leaves it out when it has no children and no error. The switches between a
  code and a recovery code, and the show-passphrase toggles, are `FieldToggle` links that start on
  the fields' left edge.
- **Applications** (`sections/AccessKeysSection.tsx`, `ConnectedAppsSection.tsx`): the access keys,
  the card that connects an assistant, then the apps approved over OAuth, each an Astryx `Card`
  whose rows are `ActionRow`s with what the key or app may do in words and a revoke button named
  after it. « Nouvelle clé » is the page's one primary button. The key's secret dialog closes only
  through « Terminé » ([mcp-server.md](./mcp-server.md), [mcp-oauth-remote.md](./mcp-oauth-remote.md)).
- **Budget**: the budget's preferences, rules and categories ([budget.md](./budget.md)).
- **Space and system** (`SystemSection.tsx`): the household's sharing page, the deleted accounts
  that can be restored ([account-restore.md](./account-restore.md)), the exports
  (`DataExportCard.tsx`: the member's data, and for an administrator outside demo mode the
  instance archive; [data-export.md](./data-export.md),
  [docker-desktop-archive.md](./docker-desktop-archive.md)), and About: the version with its update
  badges and buttons, the source code and the contributors.
- **Administration** (`pages/admin/AdminSettingsSection.tsx`, loaded apart): the blocks of the
  former Administration tabs ([admin-page.md](./admin-page.md)).

### Key files

- `frontend/src/pages/settings/settings-sections.ts` — the sections, who may open which, the
  address of each, the `/admin` redirect targets
- `frontend/src/pages/settings/SettingsPage.tsx` — the two layouts, the header and its Back link
- `frontend/src/pages/settings/SettingsNav.tsx` — the list, beside a section or as the page
- `frontend/src/pages/settings/sections/AppearanceSection.tsx`, `AccountCard.tsx`,
  `SystemSection.tsx`, `DeletedAccountsSection.tsx`, `DataExportCard.tsx`
- `frontend/src/pages/settings/security/` — Security's cards and dialogs; `settings-return.ts`
  reads and clears the return parameters; the password and code fields and `FieldToggle` live in
  `components/shared/AuthFields.tsx`, shared with the sign-in pages
- `frontend/src/demo/index.ts` and `demo/data/mfa.ts` — the demo's two-factor flow (a real QR code
  for a sample secret, ten recovery codes) and its two devices, so every Security dialog can be
  opened without a server
- `frontend/src/pages/admin/AdminSettingsSection.tsx` — Administration's sections
- `frontend/src/pages/admin/AdminPage.tsx` — the `/admin` redirect
- `frontend/src/components/shared/CardHeader.tsx` — a card's title row, shared with the Budget

### Flow

```
/settings?tab=ai ──► requestedSection(params, { isAdvancedMode, isAdmin })
                        │ visible ──► 'ai'          │ not visible ──► null
                        ▼                           ▼
            wide: list + section          wide: list + Appearance
            narrow: section page          narrow: the list alone
                    + Back (state.from or /settings)
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| A list of sections, not tabs | Eleven sections do not fit a strip of tabs at any width; a list reads the same on a phone and beside a section | A wrapping or scrolling tab strip (the former one wrapped onto two lines at 768 and 1024 px) |
| Layout from the page's width (`useWidthTier`) | The sidebar takes a different share of the window at each size; 52rem of page is where a section beside the list still has room | Viewport media queries |
| Administration inside Settings | One place for every setting; an administrator finds the instance's beside their own | A separate `/admin` page reached from the account menu |
| `/admin` kept as a redirect | Bookmarks, the account menu of older builds and links in notes keep working | Removing the route |
| Back only on a section's own page | Every app link carries where it was followed from, the sidebar's included, so a wide page would offer a Back to wherever the member happened to be | A Back link in the wide layout too |
| Administration's sections loaded apart (`lazyWithRetry`) | Most members never open them, and they bring the bank connector's, the AI's and the members' screens | Bundling them into the Settings chunk |

## Gotchas / Pitfalls

- jsdom has no layout: `useWidthTier` reads width 0 as `wide`, so unit tests see the two-column
  layout unless they mock the hook (`SettingsPage.test.tsx` does, for the phone tests).
- The Security cards and the exports card read `?resume=`, `?sso=` and `?ssoError=` and clean them:
  those addresses must keep opening the section whose card resumes them, or a re-authentication
  would land on Appearance and lose its action. `EXPORT_RESUMES` in `settings-sections.ts` and
  `parseExportResume` in `DataExportCard.tsx` must name the same actions.
- Astryx `Button` marks a disabled or loading button with `aria-disabled`, not `disabled`: tests
  check that attribute, since `toBeDisabled()` fails and `toBeEnabled()` passes whatever the state.
- Astryx fields keep live regions of their own, so a dialog holds several `role="alert"` regions:
  tests find a message by its words, then its region.
- `prettyUserAgent` tests iPhone and iPad before macOS: Safari on iOS says "like Mac OS X" in its
  user agent, and Chrome, Edge and Firefox on iOS go by `CriOS`, `EdgiOS` and `FxiOS`.
- A section the member may not open is not an error: the address falls back silently, which keeps
  old desktop links to `?tab=api` working before advanced mode is on.
- Astryx `ListItem` sets `aria-current="true"` on a selected row; the nav passes `"page"` itself,
  since the row is a link to a page.

## Tests

- `frontend/src/pages/settings/settings-sections.test.ts` — who sees which section, the fallback,
  the return from sign-in, every `/admin` redirect target.
- `frontend/src/pages/settings/SettingsPage.test.tsx` — the list beside the section, the current
  page, Administration for administrators only, the phone list and section pages with their Back
  link, installation, the links of Space and system and Synchronisation, the username dialog,
  advanced mode revealing Applications.
- `frontend/src/pages/admin/AdminPage.test.tsx` — the redirect, its state and advanced mode.
- `frontend/src/pages/admin/AdminSettingsSection.test.tsx` — each section's blocks, the desktop
  app's single member, the retry.
- `frontend/src/pages/settings/sections/AppearanceSection.test.tsx` and `AccountCard.test.tsx`.
- `frontend/src/pages/settings/sections/DataExportCard.test.tsx` — the export's proof in each case
  (password, code, provider, desktop app), the return from the provider, an empty form at each
  opening; `security/ExportArchiveDialog.test.tsx` for the archive.
- `frontend/src/pages/settings/security/*.test.tsx` — the sign-in methods, the confirmation, the
  dialogs that cannot be left while one-time codes are on screen, the returns of Security.
- `frontend/e2e/mobile-layout.spec.ts` and `narrow-cards.spec.ts` — nothing cut on the list and on
  the Appearance, Security and Space and system pages at 360 and 768 px.
- `frontend/src/components/shared/DialogForm.test.tsx` — a question without content has no body.
- `frontend/src/pages/settings/sections/AccessKeysSection.test.tsx`, `ConnectedAppsSection.test.tsx`
  and `scope-summary.test.ts` — Applications ([mcp-server.md](./mcp-server.md#tests)).

## Links

- [admin-page.md](./admin-page.md), [budget.md](./budget.md), [member-profile.md](./member-profile.md),
  [privacy-mode.md](./privacy-mode.md), [sidebar-navigation.md](./sidebar-navigation.md)
