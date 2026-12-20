# Feature: Privacy mode (hiding amounts)

> Last updated: 2026-12-20

## Context

Showing Picsou to someone meant showing what its owner is worth. Demo mode (`VITE_DEMO_MODE`,
`src/demo/`) does not answer that: it swaps every response for a mock at the Axios layer, it is a
build-time flag meant for the public deployment, and it therefore shows an installation that is
not yours.

Privacy mode is the opposite — the real app, the real structure, no figures. An eye button that
is always in the frame (beside the account row from 1024 px, in the top bar below) or
**Alt+Shift+H** replaces every amount with a fixed-length mask, chart scales and the amounts an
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
`PrivateAmountField`: see [Edit forms](#edit-forms).

### Key files

- `frontend/src/lib/money.ts` — the masks, `makeMoneyFormatter`, and the private currency format
- `frontend/src/hooks/use-money.ts` — `useMoney()`, the only public way to format an amount
  (an amount given without a currency is formatted in the store's `referenceCurrency`)
- `frontend/src/components/shared/CurrencyDisplay.tsx` — the default path, plus the `publicQuote` opt-out
- `frontend/src/components/shared/MoneyChartTooltip.tsx` — for charts that relied on the shadcn default
- `frontend/src/components/shared/PrivateAmountField.tsx` — the amount field of forms, masked until its eye reveals it
- `frontend/src/stores/app-store.ts` — `hideAmounts`, `toggleHideAmounts`, `setHideAmounts`
- `frontend/src/components/layout/PrivacyToggle.tsx` — the eye button, placed by `AppSidebar` and `AppLayout`
- `frontend/src/hooks/use-hide-amounts-shortcut.ts` — Alt+Shift+H (Option+Shift+H on a Mac), ignored while typing in a field

## What is masked, and what is not

| Masked | Why |
|---|---|
| Every euro amount | The point of the mode |
| Chart Y-axis scales | A curve plus its scale gives the magnitude away as surely as the number does |
| Holding quantities | A quote is public, so quantity × price reconstitutes the line |
| `principal` / `interest` in positions | They are decompositions of the quantity, not separate money |
| Amounts a form opens with or fills in (`PrivateAmountField`) | Opening Edit during a demo, to show the feature, is not a request to read the figure: one click must not undo the mode |
| The live total in `AddTransactionModal` | It is quantity × price: with an edited trade's quantity masked and the price public, the total would give the quantity back |

| Visible | Why |
|---|---|
| Percentages, /100 scores, coverage ratios | No amount can be derived, and they are what a demo is about |
| Unit prices — current quote and average buy-in (`publicQuote`) | Published information; with the quantity masked they say nothing about the position |
| Counts, dates, tickers, account names | Not amounts |
| **What the member types** while amounts are hidden, and a figure revealed with its eye | Nobody can edit a number they cannot read |
| Rates, percentages, counts and unit prices in forms (plain `NumericField`) | Same rule as on display: no amount can be derived from them |

Placeholders in the goal calendar *are* masked: they are display-only, unlike a value being edited.

## Edit forms

Input values were first left in clear, since masking what someone types makes a form unusable.
That left the stored figure on screen as soon as Edit opened, in every edit form.
`PrivateAmountField` keeps both properties.

- **Masked at rest.** A figure the member did not type in this opening (a saved amount, an
  estimate or a computed monthly figure filled in for them) shows the mask, read-only. An empty
  field stays empty: it hides nothing.
- **Revealed by its eye.** The button beside the field shows that figure only; the hidden flag
  stays on. The button is measured level with the box, wherever the field puts it (under a label
  and a description, beside the label in a horizontal form, at the top with the label hidden).
- **What the member types stays legible.** Typing into an empty field while amounts are hidden
  never masks it. Typing with amounts shown does not count: hiding them later masks the field
  like any figure on screen.
- **The mask is display only.** The form keeps the real text, so a save that leaves the field
  untouched sends the stored amount.
- **No layout of its own.** With amounts shown, the field sits in its form exactly as a bare
  `NumericField` would. With amounts hidden, the eye takes room beside the box; in a form whose
  labels sit beside their boxes (month-end balances), the label keeps its column and the eye
  joins the box in the second one.

Covered: envelope limit, recurring payment amount, transaction (quantity, fees, cash amount, live
total), account balance and loan figures (not the rate), month-end balances, holding quantity
and total invested, property costs, SCPI share count, peer loan principal, planned monthly
amount and repayment, goal target and monthly amount, goal allocations, a goal month's saved and
objective figures, profile incomes and savings capacity, savings ceiling, essential expenses of
the allocation targets. Unit prices (a holding's average buy-in, a trade's price, SCPI prices)
stay legible: they are public quotes.

## Technical choices

| Choice | Why | Rejected alternative |
|---|---|---|
| A fixed-length mask, never per digit | `*********,** €` is visibly wider than `**,** €` — the width **is** the order of magnitude, so a per-digit mask leaks exactly what the mode hides | Masking digit by digit |
| Deleting `formatCurrency` from `lib/utils.ts` | One amount left legible defeats the feature, so forgetting one had to stop being possible. Making the raw formatter private turned all 12 call sites into compile errors | Leaving it exported and relying on discipline |
| A hook, not a store read inside the formatter | `useAppStore.getState()` returns the right string but does not re-render the component holding the closure, so chart axes would keep stale ticks | `formatDate`'s non-reactive `getState()` pattern |
| Keeping the currency symbol and the sign in the mask | `***** €` reads as "an amount, hidden"; a bare `*****` reads as a rendering fault. The sign states a direction, not a magnitude, and the visible percentages give that away anyway | Masking the whole string |
| Masked axis ticks rather than a hidden axis | Every `<YAxis>` already carries an explicit `width`, so masked ticks shift nothing, the grid keeps its lines, and the mask is the only in-frame evidence of redaction on a cropped screen-share | `<YAxis hide>` |
| The eye in the phone's top bar | Shoulder-surfing is likeliest on a phone; the eye takes one tap from every page there (it used to be in Settings only on phones) | A slot in the tab bar, which holds the destinations |
| A label that says what a press does, no `aria-pressed` | The label changes ("Hide amounts" / "Show amounts"); a pressed state on top would announce the same fact twice, inverted | `aria-pressed` with a fixed label |
| Alt+Shift+H | A modifier keeps it from firing while someone types (WCAG 2.1.4), and Ctrl or Cmd+Shift+H opens the history in Firefox; the key is read by position (`code`), since Option changes the character a Mac types | A bare letter |
| The switch stays in Settings too | It is where someone looks for a display setting | The frame only |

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
- `PrivateAmountField.test.tsx` — a figure the field opens with or is filled with is masked and
  read-only until the eye reveals it, what the member types while amounts are hidden stays
  legible, a figure typed with amounts shown is masked once they are hidden, the eye stays on an
  emptied revealed field, a read-only field stays read-only
- `RecurringForm.test.tsx`, `EnvelopeForm.test.tsx`, `AccountForm.test.tsx`,
  `AddTransactionModal.test.tsx` — the same through real forms: an untouched save sends the
  stored amount, and a trade's live total stays masked with its quantity
- `AppSidebar.test.tsx` — the eye flips the flag and its label, the choice is persisted, and the shortcut works anywhere but in a field and only with Alt+Shift

## Links

- [`docs/conventions/frontend.md`](../conventions/frontend.md) — the formatting rule
- [`docs/features/theme-persistence.md`](./theme-persistence.md) — the other persisted appearance flag
