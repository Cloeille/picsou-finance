# Feature: Privacy mode (hiding amounts)

> Last updated: 2026-12-14

## Context

Showing Picsou to someone meant showing what its owner is worth. Demo mode (`VITE_DEMO_MODE`,
`src/demo/`) does not answer that: it swaps every response for a mock at the Axios layer, it is a
build-time flag meant for the public deployment, and it therefore shows an installation that is
not yours.

Privacy mode is the opposite — the real app, the real structure, no figures. An eye button beside
the sidebar logo replaces every amount with a fixed-length mask, chart scales and the amounts an
edit form opens with included.

## How it works

`hideAmounts` lives in `app-store` (Zustand, persisted under `picsou-app`). Every displayed amount
goes through one formatter, obtained from a hook so that the component consuming it re-renders
when the flag flips.

```
useAppStore(s => s.hideAmounts) ─┐
                                 ├─→ useMoney() ─→ MoneyFormatter ─→ amount / compact / quantity / quote / tick
i18n locale ─────────────────────┘
```

`CurrencyDisplay` calls the hook, which covers 29 files without touching them. The rest — chart
axes, hand-rolled tooltips, an amount interpolated into a translated sentence — call `useMoney()`
themselves.

An edit form prefills an `<input>`, which no formatter reaches. Its amount fields are
`PrivateAmountInput` (`PrivateAmountField` under react-hook-form): masked like a displayed
amount, readable once the member clicks, tabs or types into the field, or presses its eye button. See
[Edit forms](#edit-forms).

The budget allocation donut's centre total also uses `money.compact()`, with at most one
fraction digit. The amount and its currency form one centered label, so the locale owns symbol
placement and the entire total responds immediately to the privacy toggle.

### Key files

- `frontend/src/lib/money.ts` — the masks, `makeMoneyFormatter`, and the private currency format
- `frontend/src/hooks/use-money.ts` — `useMoney()`, the only public way to format an amount
  (an amount given without a currency is formatted in the store's `referenceCurrency`)
- `frontend/src/components/shared/CurrencyDisplay.tsx` — the default path, plus the `publicQuote` opt-out
- `frontend/src/components/shared/MoneyChartTooltip.tsx` — for charts that relied on the shadcn default
- `frontend/src/components/shared/PrivateAmountInput.tsx` — the amount field of edit forms, and its react-hook-form binding
- `frontend/src/stores/app-store.ts` — `hideAmounts`, `toggleHideAmounts`, `setHideAmounts`
- `frontend/src/components/layout/AppSidebar.tsx` — the eye button
- `frontend/src/pages/settings/SettingsPage.tsx` — the second entry point, reachable on mobile

## What is masked, and what is not

| Masked | Why |
|---|---|
| Every euro amount | The point of the mode |
| Chart Y-axis scales | A curve plus its scale gives the magnitude away as surely as the number does |
| Holding quantities | A quote is public, so quantity × price reconstitutes the line |
| `principal` / `interest` in positions | They are decompositions of the quantity, not separate money |
| Amounts an edit form opens with (`PrivateAmountInput`) | Opening Edit during a demo, to show the feature, is not a request to read the figure. One click must not undo the mode |
| The live total in `AddTransactionModal` | It is quantity × price: with the quantity masked, showing the total would give it back |

| Visible | Why |
|---|---|
| Percentages, /100 scores, coverage ratios | No amount can be derived, and they are what a demo is about |
| Unit prices — current quote and average buy-in (`publicQuote`) | Published information; with the quantity masked they say nothing about the position |
| Counts, dates, tickers, account names | Not amounts |
| **The amount field being edited**, after a click, Tab or keystroke in it, or with its eye button pressed | Nobody can edit a number they cannot read |
| Rates, percentages and unit prices in forms (plain `NumericInput`) | Same rule as on display: no amount can be derived from them |

Placeholders in the goal calendar *are* masked: they are display-only, unlike a value being edited.

## Edit forms

Until 2026-12 input values were deliberately left in clear: masking what someone types makes the
form unusable. A review of the recurring-payment edit form pointed out what that cost: the stored
amount appeared as soon as Edit opened, in every edit form. `PrivateAmountInput` keeps both
properties.

- **Masked at rest.** A field holding a value shows `AMOUNT_MASK`, the same fixed-length token as
  a displayed amount. An empty field stays empty: it hides nothing.
- **Revealed by a gesture.** A click, a tap, Tab or a key that edits shows the figure; blur masks
  it again. Focus alone does not: a Radix dialog focuses its first field when it opens, so the
  envelope and month-end forms would open with their figure on screen. Escape, Enter and modifier
  keys do not reveal either, so closing or submitting never flashes the figure. The eye button
  inside the field keeps it shown, which is the only way to read a disabled field (a synced
  holding's quantity) and the way to compare two fields.
- **The mask is display only.** It replaces the input's value, so the real digits are not in the
  DOM, but the form's state keeps the real text, so a save that leaves the field untouched submits
  the stored amount. `onChange` is withheld while the mask shows: a drop or an autofill reaching
  the masked field cannot write the mask into the form.
- **react-hook-form.** `register` cannot drive it, because an uncontrolled input is its own value.
  `PrivateAmountField` binds it through `useController`: the form holds the parsed number, the
  field the text being typed ("12," parses to 12 and must survive the keystroke).

Covered: envelope limit, recurring payment amount, transaction (amount, quantity, fees, live total), account balance and
loan figures, month-end balances, holding quantity and total invested, property acquisition
figures, SCPI share count, peer loan principal, planned monthly amount and repayment, goal target,
monthly amount and allocations, goal calendar override and manual contribution, profile incomes
and savings capacity, savings ceiling, essential expenses of the allocation targets.

Create-only forms (new property, new SCPI) keep `NumericInput`: they open empty, so there is no
stored figure to hide. The recurring payment form had its own eye button from #1282 (a read-only
field until revealed); it now uses the shared component, so one click in the field is enough.

## Technical choices

| Choice | Why | Rejected alternative |
|---|---|---|
| A fixed-length mask, never per digit | `*********,** €` is visibly wider than `**,** €` — the width **is** the order of magnitude, so a per-digit mask leaks exactly what the mode hides | Masking digit by digit |
| Deleting `formatCurrency` from `lib/utils.ts` | One amount left legible defeats the feature, so forgetting one had to stop being possible. Making the raw formatter private turned all 12 call sites into compile errors | Leaving it exported and relying on discipline |
| A hook, not a store read inside the formatter | `useAppStore.getState()` returns the right string but does not re-render the component holding the closure, so chart axes would keep stale ticks | `formatDate`'s non-reactive `getState()` pattern |
| Keeping the currency symbol and the sign in the mask | `***** €` reads as "an amount, hidden"; a bare `*****` reads as a rendering fault. The sign states a direction, not a magnitude, and the visible percentages give that away anyway | Masking the whole string |
| Masked axis ticks rather than a hidden axis | Every `<YAxis>` already carries an explicit `width`, so masked ticks shift nothing, the grid keeps its lines, and the mask is the only in-frame evidence of redaction on a cropped screen-share | `<YAxis hide>` |
| A second toggle in Settings | The sidebar is `hidden md:flex`, so the eye button does not exist on mobile — where shoulder-surfing is likeliest | Sidebar only; a sixth item in the mobile bottom bar |
| The mask written into the input's value | CSS (blur, transparent text) cannot change the field's width and leaves the digits in the DOM and in a copy-paste, as on display | Styling the real value away |
| A gesture reveals (pointer down, Tab keyup, an editing key), blur masks again, the eye button pins | Editing needs the figure; leaving a field must not leave it on screen. Plain `focus` fired on every dialog open, before the member did anything. The eye covers disabled fields, which never take focus | Revealing on `focus`; a reveal that lasts until the dialog closes; an eye button as the only way in |
| `size-7` on the button | `size="icon"` is `size-10` (40 px) against a 28 px logo, and the classic sidebar aligns its nav on a hard-coded `mt-[47px]` | The default icon size |

## Gotchas / Pitfalls

- **`partialize` in `app-store` is an allowlist.** A field left out is silently not persisted — no
  type error, no runtime error, the setting just does not survive a reload. `AppSidebar.test.tsx`
  asserts the stored value for exactly this reason.
- **A masked amount still contains `€`.** Asserting `not.toContain('€')` in a test is wrong; assert
  the absence of the digits instead.
- **A formatter passed to `ChartTooltipContent` replaces the whole row**, colour indicator and
  series name included (`ui/chart.tsx:215`). That is why `MoneyChartTooltip` reproduces the row
  rather than passing a bare formatter, and why it takes the `ChartConfig` as a prop — `useChart()`
  is not exported and `components/ui/` is vendored shadcn, marked do-not-edit.
- **The hook goes above the early return** in the hand-rolled tooltips (`NetWorthTooltip`,
  `PnlTooltip`, `AmortizationTooltip`), which all start with `if (!active) return null`.
- **Tooltips subscribe for themselves** rather than receiving a formatter from their chart, so one
  that happens to be open when the toggle flips redraws with it.
- **`money.compact()` replaced two hand-rolled compact formatters** (`formatCompactEur` in the
  projection, `formatCompact` in the goal calendar). Both were invisible leaks, and both existed
  because someone needed a short axis label and reached for `Intl`. The guard rejects both
  currency-style formats and compact notation outside `money.ts`: compact decimal notation
  without `style: 'currency'` can leak a monetary total just as easily.

## Tests

- `money.test.ts` — the load-bearing case is `masked.amount(12) === masked.amount(12_345_678)`;
  plus sign and symbol survival, zero masked, the invalid-currency path still masked, and the
  unmasked output byte-identical to the old `formatCurrency` (issue #9 fallback included)
- `money-leak.test.tsx` — renders a component with **distinctive sentinel amounts**, flips the flag
  on the already-mounted tree, and asserts the digits are gone. It asserts absence rather than the
  presence of a mask, so it catches a path nobody migrated; and it toggles rather than rendering
  pre-masked, so it would fail if the toggle did not propagate
- `money-axis.test.tsx` — recharts does not lay out in jsdom, so `YAxis` is mocked by a probe that
  renders whatever formatter the chart handed it. Proves both that the scale is masked and that a
  toggle reaches it
- `money-guard.test.ts` — seven lexical rules over the source tree (raw formatter allowlist, no
  hand-built currency or compact format, no `€` in JSX, every `<YAxis>` passes `tickFormatter={money.tick}` or a `fittedTickFormatter(ticks, money)`,
  every `<ChartTooltipContent>` passes a `formatter`, no amount-shaped identifier printed bare).
  Percent charts are exempt from the `<YAxis>` and `<ChartTooltipContent>` rules:
  `AllocationTrajectory.tsx`.
  The axis and tooltip rules check each element, not the file: a file-level check let the
  cashflow axis print raw euros because it had no formatter at all. Its docstring states what it
  cannot catch
- `PrivateAmountInput.test.tsx` — masked at rest, an unchanged save submits the stored amount,
  programmatic focus keeps the mask, a click, Tab or keystroke reveals and blur masks, Escape and
  Enter keep the mask, the eye button pins (disabled field included), a toggle masks an
  open form, a change reaching the masked field is ignored; under react-hook-form, the stored
  number survives an untouched save and "12," survives typing
- `EnvelopesTab.test.tsx`, `AddTransactionModal.test.tsx`, `AccountForm.test.tsx` — the same
  untouched save through the real forms (the envelope dialog focuses the amount field on open and
  it stays masked), the transaction's live total masked with its quantity
- `AllocationTab.test.tsx` — the donut centre masks on toggle, restores when revealed, masks zero
  on initial render, and follows app language changes without relying on a locale translation key
- `AppSidebar.test.tsx` — the toggle flips, `aria-pressed` follows, and the choice is persisted

## Links

- [`docs/conventions/frontend.md`](../conventions/frontend.md) — the formatting rule
- [`docs/features/theme-persistence.md`](./theme-persistence.md) — the other persisted appearance flag
