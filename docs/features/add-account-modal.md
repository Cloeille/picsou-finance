# Feature: Add Account Modal

> Last updated: 2026-12-16

## Context

Creating a new account or connecting a sync provider required two separate entry points: a simple `AccountForm` dialog for manual accounts, and the `/sync` page for all provider connections. This unified both flows into a single modal accessible from the Accounts page "Add account" button.

## How it works

Adding a bank takes three steps, and a stepper over the dialog says which one the member is on:

1. **Institution** — a search over a list grouped as the Connections page groups it (banks,
   investing, crypto and wealth), then "Other ways": the property, the hand-kept account and the
   import from Finary. A connector row shows its name and logo only; a row of "Other ways" adds a
   line saying what it does, since its name alone does not. When a search of two characters or
   more is typed, the generic "Banks" row gives way to "Search for "…" among European banks",
   which opens the Enable Banking search with that text already in it. The bank search is still
   this step: the member has not picked an institution yet.
2. **Connection** — the connector's own form (credentials, API key, wallet address, PIN) or, for
   an Enable Banking bank, an "authorize" screen: where the bank leads, what Picsou will read,
   and a Continue button. Only Continue asks the backend for the bank's link; picking the bank
   in the list no longer sends the member away at once.
3. **Accounts** — the accounts this connection created, each with a switch to show or hide it,
   and Done. A hidden account keeps syncing; it only leaves the screens. A bank reached through
   Enable Banking comes back to `/sync/callback`, and `BankSyncTab` shows the same list there,
   for the accounts the bank shared, then sends the member to Accounts.

The Manual row opens the existing `AccountForm` in a separate dialog; the property row opens the
property form. Finary keeps its own three steps, so the dialog hides its stepper there rather
than stack two.

### Key files

- `frontend/src/features/sync/connector-catalog.ts` — single source of truth for connector metadata, descriptions, search keywords, and `matchesConnectorSearch` shared by `SyncPage` and `AddAccountModal`
- `frontend/src/components/shared/AddAccountModal.tsx` — dialog shell and stepper: the source search, `PANEL_STEPS` renders every Panel-only step (Back button + `<XPanel onConnected={…} />`) from one table, and `AddedAccounts` finds the accounts a connection created for the last step
- `frontend/src/components/shared/AddAccountSourceList.tsx` — the grouped source list (Astryx `List`), the European bank search row, and `SourceDisc`, the round logo holder the bank search reuses
- `frontend/src/components/shared/AddAccountWizards.tsx` — the modal-only wrappers (`BankWizard`, `ExchangeWizard`, `WalletWizard`, `TradeRepublicWizard`, `RevolutWizard`, `FinaryWizard`) plus `BackButton`. `BankWizard` takes the picked institution from the dialog (the stepper reads it) and shows `AuthorizeBank` once one is picked; the flows themselves are the shared components below
- `frontend/src/components/sync/ChooseAccounts.tsx` — the last step's list of new accounts with their switches, shared with `BankSyncTab`'s return from the bank
- `frontend/src/pages/accounts/AccountsPage.tsx` — wires `AddAccountModal` for create, keeps `AccountForm` for edit
- `frontend/src/features/sync/hooks.ts` — all sync mutation hooks reused by the wizards (built on `useInvalidatingMutation`)
- `frontend/src/components/sync/ConnectorControls.tsx` — the panels' shared pieces: field, submit, session actions, status head, waiting step
- `frontend/src/components/sync/ConnectorKeypad.tsx` — a bank's virtual keypad, drawn where the sign-in form was

### Components shared with the Sync page

The modal and the `/sync` tabs render the same components, so a fix lands on both screens. Where the two screens differ on purpose, the component takes a `variant: 'page' | 'modal'` prop (or a small explicit prop) instead of being copied.

| Shared piece | Used by the modal in | Used by the Sync page in |
|---|---|---|
| `features/sync/connector-catalog.ts` (`CONNECTOR_CATALOG`, `ADD_ACCOUNT_SOURCES`, `ADD_ACCOUNT_GROUPS`, `matchesConnectorSearch`) | grouped source list + search | grouped connector list + search |
| `components/sync/ChooseAccounts.tsx` | the Accounts step | `BankSyncTab` after `/sync/callback` |
| `components/sync/*Panel.tsx` (IBKR, SimpleFIN, Wise, Yomoni, Louve, Bourso, BNP Paribas, La Banque Postale, Caisse d'Epargne, Banque Populaire, CIC, Natixis, Bourse Direct, DEGIRO, Amundi, Fortuneo, Amex, CORUM, Sofidy) | `PANEL_STEPS` | the matching `*Tab`, in a card |
| `components/sync/InstitutionSearch.tsx` | `BankWizard` (`layout="modal"`) | `BankSyncTab` (`layout="page"`) |
| `components/sync/CryptoExchangeForm.tsx` (Astryx: exchange list, region list, secret with an eye) | `ExchangeWizard` | `CryptoExchangeTab` |
| `components/sync/CryptoWalletForm.tsx` (Astryx: network segments, address, optional label) | `WalletWizard` | `CryptoWalletTab` |
| `components/sync/TradeRepublicLogin.tsx` | `TradeRepublicWizard` | `TradeRepublicTab` |
| `features/sync/use-revolut-discovery.ts` + `components/sync/RevolutCredentialsForm.tsx` | `RevolutWizard` | `RevolutTab` |
| `features/sync/use-finary-import.ts` + `components/sync/FinaryImportSteps.tsx` | `FinaryWizard` | `FinaryTab` |

What stays per screen: the Accounts step after `onSuccess` (modal; Revolut keeps its own success screen, since it imports through `RevolutSelectionCard`), the Cancel button (tab), the error banner style, and the way a Finary session is opened and re-synced (the modal checks TOTP after login; the tab uses auto-sync and can delete the connection). Revolut also differs in what happens to a finished discovery: the tab persists everything found, the modal offers only accounts not yet imported through `RevolutSelectionCard`.

### Flow

```
AccountsPage → "Add account" button
  └─ AddAccountModal (step = "source", stepper on Institution)
       ├─ Banks, or "Search for "…" among European banks" → BankWizard (still Institution)
       │    └─ search institutions → pick → AuthorizeBank (Connection) → Continue
       │         → initiate OAuth → redirect → /sync/callback → BankSyncTab: ChooseAccounts → /accounts
       ├─ Exchanges → ExchangeWizard: pick type → API key (+ secret) → add ─┐
       ├─ Wallets → WalletWizard: pick chain → address + label → add ──────┤
       ├─ Trade Republic → TradeRepublicWizard: phone + PIN → code ─────────┤
       ├─ DEGIRO, IBKR, SimpleFIN, Wise, Amundi, Fortuneo, Amex, CORUM,     │
       │  Sofidy, Caisse d'Epargne, Banque Populaire… → <XPanel> ───────────┤
       │                                                                    └─ Accounts: ChooseAccounts → Done
       ├─ Finary → FinaryWizard (its own 3 steps, no stepper)
       ├─ Property → property form
       └─ Manual → AccountForm (separate dialog)
```

### The Accounts step

The dialog notes the ids of the accounts it can see (hidden ones included) when it opens. After a
connector reports success, `AddedAccounts` asks for the list again and keeps the ids it did not
know. A connector reports success from its own status, which can come before its accounts are
stored, so the dialog asks every 2 s until a new account shows up, for 20 s at most; after that it
says none came. A switch moves at once and moves back, with a toast, if the save fails.

### Layout

- **One height for every step** (`min(40rem, 100dvh - 2rem)`, which Astryx caps near three
  quarters of a short screen). The list, a form and the accounts step each scroll inside it, so the
  dialog does not jump between steps or while searching.
- **An Astryx `Dialog`** (576 px, `purpose="form"`) around `DialogLayout` with `fill`, and no
  footer: each step carries its own buttons. Inside Astryx's modal `<dialog>`, which sits in the
  top layer and leaves the page inert, a Radix portal into `<body>` would open behind it;
  `DialogLayout` hands its `<dialog>` to the Radix layers still left (a sidecar's remote browser
  view, the shadcn lists) through `PortalContainerContext` (`lib/portal-container.ts`), so they
  open inside it.
- **The connector panels are flat Astryx forms**: no card of their own, since the dialog is
  already one (the Sync page puts the same panel in a card). The head names an open session, or
  a sign-in the bank wants renewed, with a dot and a word; there is no "no session" badge, the
  form below already says it. Each form has one primary button.
- **A bank's keypad replaces the sign-in form** instead of opening a second dialog over this one
  (`ConnectorKeypad`: BNP Paribas, La Banque Postale, Caisse d'Epargne, Banque Populaire). It
  takes the focus on its title; Escape cancels it without closing the dialog, and the focus goes
  back to the form.
- **No search focus on a phone.** With a coarse pointer the title takes the focus, as Astryx does
  by default, instead of the search field, so the on-screen keyboard does not cover the list on
  arrival.
- **A new step takes the focus to its title**, since the row that led there is gone, unless the
  step put it in a field of its own: the bank search keeps it.
- **On a phone the stepper folds** into three bars over the current step's name; the dialog adds
  the gap between the two that Astryx leaves out.

### Error handling

Each shared form owns its error state as a local `useState<string | null>` (the wallet and exchange forms, the bank wizard, Revolut). On mutation failure, the backend `detail` field is extracted (falling back to `err.message`, then a translated i18n key). Errors show in the connector error card (`ConnectorErrorCard`: the message, its code, a way to report it and Try again, which clears it), in the modal and on the Sync page alike, and are cleared on the next attempt. The wallet form reads the mutation's own error. Finary still shows a dismissible banner.

The Trade Republic wizard follows the same state rules as the dedicated Sync
page: initiation errors keep the phone/PIN form visible and clear any stale
process id; verification-code errors keep the code form visible, clear the typed
code, and retain the current process id for retry.

Bank institution search is also handled inline. The `/sync/institutions` GET is
marked with `skipGlobalErrorRedirect` so connector failures such as Enable
Banking misconfiguration stay in the modal instead of sending the whole app to
`/error/500?code=502`.

**Previously**, a global `isPending` overlay in the parent replaced all wizard content with a spinner during mutations. This caused a React unmounting bug: when the mutation completed with an error, `setError(...)` was called on the unmounted (old) wizard instance → no-op → error silently swallowed. That mechanism was removed. Each wizard's button is now disabled via `mutation.isPending` instead.

### Currency field (validation & display resilience)

The manual `AccountForm` currency field is a **curated, searchable Astryx `Selector`** (not free text), sourced from
`SUPPORTED_CURRENCIES` in `frontend/src/lib/constants.ts`. Option labels are rendered live with
`Intl.DisplayNames` (locale-aware, e.g. "EUR — Euro"), so the list stays codes-only. When editing an
account whose code isn't in the curated list (a legacy or previously-invalid value), that code is
prepended as an extra option so opening the form never silently rewrites the currency.

Validation is layered:

- **Frontend input** — the dropdown makes an invalid code unselectable; zod requires a non-empty string.
- **Backend** — `AccountRequest.currency` carries `@ValidCurrency` (`com.picsou.validation`), which checks
  the code against `java.util.Currency.getInstance(...)`. An unknown code now returns **400** instead of
  persisting. Applies to both create and update (shared DTO).
- **Display** — `formatCurrency` (`frontend/src/lib/utils.ts`) wraps `Intl.NumberFormat` in try/catch and
  degrades to `"<amount> <code>"` on an unknown code, so a bad value can never blank the app again.

This closed issue #9: a free-text code like `AMAT` used to throw a `RangeError` from
`Intl.NumberFormat`, bubble to the root `ErrorBoundary`, and make the account unreachable/undeletable.

### Bank field (manual form)

The manual `AccountForm`'s provider field is a `BankPicker`: free text that also searches the
institution catalog as you type. Picking a bank sets the field to the institution's name and
sends its catalog id alongside, which is what lets the backend resolve a logo for an account no
connector syncs — see [bank-logos.md](./bank-logos.md#the-bank-a-manual-account-names). A loan's
lender field is the same control on the same form value: a loan's provider *is* its bank.

When the selected account type is `ASSURANCE_VIE` or `PER`, `BankPicker` also opens a curated
list of major French insurers (CNP Assurances, Suravenir, Groupama, Abeille Assurances, Generali,
Spirica, AXA, Allianz, Predica, Cardif, Sogecap, MACIF, MAIF, Apicil, SwissLife, AG2R La Mondiale)
defined in `frontend/src/lib/provider-logos.ts`, available even when Enable Banking is not
configured. Picking one saves its canonical name as `provider` without an `institutionId`, and the
account card displays the neutral color avatar fallback.

It never blocks on the search. An unconfigured or failing catalog simply shows no Enable Banking
suggestions, and the typed or picked name is saved as before.

The suggestions open under the field they complete, an Astryx `List` whose rows show the logo,
the name and the country (or "insurer"), and the list scrolls into view as it appears, since the
form scrolls inside its dialog. When the provider covers more than one country, a **Country**
field sits beside the bank field (under it on a phone). It is an Astryx `Selector` fed by
`useBankCountryOptions` (`frontend/src/features/sync/bank-countries.ts`), the hook behind
`BankCountrySelect`: a Radix select's list would open behind the Astryx dialog, out of reach.

### The form itself

`AccountForm` is an Astryx `Dialog` (640 px, `purpose="form"`) around `DialogForm`, the same
frame as the other forms of the redesign (see `docs/conventions/frontend.md`):

- **Types grouped as the Accounts page groups them**: the type `Selector` has one section per
  asset group (`ASSET_GROUP_ORDER`, titled with `accounts.filters.*`) and a search, so "Livret A"
  is found under the savings books rather than in a list of twenty-three.
- **Fields on two columns**, one under the other on a phone: currency and balance, bank and
  country, the loan's amounts and dates; the ticker takes half a row.
- **Errors on the field they concern.** Amounts are typed as text and read like every amount in
  Picsou (`parseAmount`: a comma or a point, spaces allowed); a negative amount, a rate outside
  0 to 100 %, a missing or over-long name each say so under their field, and the first field in
  error takes the focus.
- **A refused save is said in the form**, which stays open with what was typed: creation
  (`AddAccountModal`) and edit (`AccountDetailPage`) pass the formatted API error as `error`.
  Creation errors used to be silent. A loan whose account was created but whose terms were not
  saved closes anyway (saving again would create a second account) and says, in a toast, that the
  terms can be entered from the loan's page.
- **No colour field.** Accounts are drawn neutral in the redesigned screens, so the colour picker
  went; the form carries the stored colour through unchanged.
- The manual entry's dialog is titled "Add account", like the modal it comes from.

### Account type labels

`ACCOUNT_TYPES` and `accountTypeLabelKey()` (`frontend/src/lib/constants.ts`) are the only
list of account types and the only way to get one's translation key. Five call sites used to
carry their own copy — the two type dropdowns (this modal's manual form and its Finary mapping
step), `AccountTypeBadge`, a since-removed `HoldingsCard` and `PortfolioView` and `HoldingDetailModal` — and three
of them derived the key from the type name (`type.toLowerCase()`, with special cases bolted on
for `COMPTE_TITRES` and `REAL_ESTATE`).

That derivation only held while every key was the lowercased value. Adding `LIVRET_A` broke it
immediately: the badge beside the account name rendered the literal string
`accountTypes.livret_a`. `constants.test.ts` now pins every type to a key that exists in all
four locales, and the partial maps are gone.

### SyncPage integration

`SyncPage` opens the connector named by `?tab=` (`connectorPath`), and lists every connector
without one. The modal does not redirect there: all wizards are inline.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Flows live in `components/sync/` and are shared with the tabs | One copy to fix; `variant` props keep each screen's look | A modal-only copy of each flow (what this replaced) |
| One masked field for a PIN or passcode, one digit field for a code | The same Astryx field as every other connector; a passcode reads as a password | Six boxes per code (`InputOTP`, what this replaced) |
| `AccountForm` reused for manual | Already existed, handles validation; one form for create and edit | Inline form in the modal |
| Per-wizard error state (no global overlay) | Global `isPending` unmounts the wizard, losing error state (React no-op on unmounted setter) | Global `onPending` callback |
| `mutation.isPending` on buttons for loading | Keeps the wizard mounted throughout; spinner is inline on the submit button | Parent-level overlay |

## Account types

`ASSURANCE_VIE` and `SCPI` joined the picker on 2026-08-13 for the investment pyramid
(see [wealth-pyramid.md](./wealth-pyramid.md)). Both need an entry in `ACCOUNT_TYPES`,
in `AccountForm`'s zod enum, in `AccountsPage`'s `ASSET_FILTER_MAP`/`TYPE_TO_GROUP`, and
an `accountTypes.*` label in all four locales — `src/lib/constants.test.ts` fails if
`ACCOUNT_TYPES` misses one, and the locale parity test fails if a label does.

`PER` (individual retirement plan, V112) followed the same path. It is neither
`EMPLOYEE_SAVINGS`, the employer-sponsored family the Amundi sync fills, nor
`ASSURANCE_VIE`: the money is locked until retirement. It holds positions like an
assurance-vie and carries an opening date.

## Gotchas / Pitfalls

- **Never replace wizard content with a parent-level overlay during mutations.** When the wizard unmounts and remounts after an error, any `setError(...)` called on the old instance is silently ignored by React 18. Each wizard must stay mounted while its mutation is in flight.
- **Trade Republic verification code length comes from `auth/initiate`** — 4 digits by text, 6 from an authenticator app; the field's `maxLength` follows it, and Connect stays disabled until the code is complete.
- **Trade Republic initiation errors stay on credentials** — never move the
  wizard to the verification-code step unless `/tr/auth/initiate` returned a
  process id. TAN completion errors are the only errors that keep the code step
  visible for retry.
- **Bank OAuth leaves the app** — after Continue, `window.location.href = data.authLink` redirects the entire page, so the modal's Accounts step never shows for a bank: the member comes back on `/sync/callback`, where `BankSyncTab` shows the same list. Error handling (e.g. `REDIRECT_URI_NOT_ALLOWED`) surfaces as a banner on the authorize screen before the redirect happens.
- **`ENABLEBANKING_REDIRECT_URI` must match the EB portal** — see [bank-sync.md](./bank-sync.md).
- **Finary has its own steps** (login/upload → mapping → results), so the dialog hides its stepper there.
- **Group a new connector through `syncCategory`** — the dialog's groups follow the Connections page's; an import lands in "Other ways". `connector-catalog.test.ts` pins this.
- **Edit flow is unchanged** — `AccountsPage` uses `AccountForm` for editing. The modal is create-only.

## Tests

- `frontend/src/lib/utils.test.ts` — `formatCurrency` regression case: an invalid code does not throw
  and the raw code appears in the output (issue #9).
- `frontend/src/features/sync/connector-catalog.test.ts` — locale parity for all catalog keys, search parity between SyncPage and AddAccountModal, case-insensitive `"ibkr"` and alias keyword matching, the dialog's groups and the order of "Other ways".
- `frontend/src/components/shared/DialogForm.test.tsx` — a Radix list opened in an Astryx dialog is drawn inside the dialog element.
- `frontend/src/components/sync/ConnectorKeypad.test.tsx` — the keypad takes the focus, names keys by rank, cancels on Escape without the key reaching the dialog, gives the focus back to the form, and offers Validate and Clear only when they can act.
- `frontend/src/components/sync/AmexPanel.test.tsx` — a remote browser view opens inside the dialog the panel sits in.
- `frontend/src/components/shared/AddAccountModal.test.tsx` — Trade Republic, exchange, bank and Finary wizard cases; every panel connector goes to the Accounts step with only its new account, and Done closes; the switch's immediate move and its revert on failure; the wait for accounts still importing; the grouped list, descriptions on "Other ways" only, the European bank search row, the authorize screen before any link request, the stepper's step, reopening at the list, focus on open with a mouse and on a phone, kept in the bank search and on the title of a step without a field, the desktop app's unavailable rows; the manual entry keeps what was typed and says a refused creation in the form, and closes on a loan whose terms failed to save, with the toast that says where to enter them.
- `frontend/src/components/shared/AccountForm.test.tsx` — the bank picked or typed, the types grouped by asset group, a Gulf currency, a card's amount owed, the insurer list, the manual and take-over cases, a balance typed with a comma, a negative balance, a missing or too-long name and a rate above 100 % each said on their field, and the error the caller passes shown in the open form.
- `frontend/src/pages/accounts/AccountDetailPage.test.tsx` (`edit form`) — a refused edit is given to the open form, and forgotten once it closes.
- `frontend/src/components/shared/AddAccountWizards.test.tsx` — the bank link is followed only when it is `https:`, and only after Continue; Back from the authorize screen returns to the search.
- `frontend/src/demo/add-account.test.ts` — a demo connection adds its account to the list, and a hidden account leaves the list unless `includeHidden` asks for it.
- `frontend/e2e/add-account-source-list.spec.ts` — in four languages at 375, 768 and 1280 px: every row's arrow at the same place inside the dialog, no cut text, no sideways scroll, and the dialog keeps its height while the search narrows the list.
- `CurrencyValidatorTest.java` — accepts valid ISO 4217
  codes, rejects unknown ones, leaves null/blank to `@NotBlank`.

## Links

- i18n keys: `addAccount.*`, sync keys reused from `sync.*` namespace in `en.json` / `fr.json`
- Related: [Finary import](./finary-import.md), [Trade Republic](./trade-republic.md), [Bank sync](./bank-sync.md), [Crypto tracking](./crypto-tracking.md)

### Sync all modal parity

The dialog lists one row per connection, divided, not boxed: the provider's disc, its name, when it
last synced, and one action in words (« Synchroniser », « Se reconnecter », « Ouvrir », « Se
connecter ») whose accessible name says which connection and where it leads. A connection that
works wears no badge; a badge marks only what needs the member (expired session, no accounts,
pending) and is red only for a failure. On a phone the action goes under the text. Trade Republic
still signs in inside its row. A last sync more than a week old is said as a date
(`formatSince` in `lib/utils.ts`), not as "641 days ago".

`SyncAllModal` lists the same sidecar connectors as the selector, including Amex, CORUM, Sofidy, Caisse d'Epargne, Banque Populaire and La Banque Postale. A session-based row is shown when its session is live or the member still has accounts whose `provider` matches. Caisse d'Epargne matches the `provider` its sync service stamps (`Caisse d'Epargne`); Banque Populaire matches `Banque Populaire`; La Banque Postale matches `La Banque Postale`. CORUM and Sofidy match the `provider` the SCPI reconciler stamps on the accounts it creates (`CORUM`, `Sofidy`), and also any SCPI account carrying their fund code (`scpi.corumFundCode` / `scpi.sofidyFundCode`), because an adopted manual SCPI keeps the provider the user typed. An expired session therefore stays listed; an inactive one routes to its Sync-page tab (`amex`/`corum`/`sofidy`/`caisse-epargne`/`banque-populaire`/`lbp`) for re-authentication, and the batch *Sync all* skips it. Caisse d'Epargne and Banque Populaire never store the password (only the session cookies and the identifier), so their keypad and Sécur'Pass login can run only on that tab; La Banque Postale likewise stores no credentials, and its mobile-app approval step can run only on that tab.
