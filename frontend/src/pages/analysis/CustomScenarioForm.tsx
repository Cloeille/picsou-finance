import { useTranslation } from 'react-i18next'
import { Text } from '@astryxdesign/core/Text'
import { NumericField } from '@/components/shared/NumericInput'
import { useMoney } from '@/hooks/use-money'
import {
  MAX_INCOME_LOSS_MONTHS,
  SHOCK_CLASSES,
  parseEuros,
  parseShock,
  parseWhole,
  type Assumptions,
  type CustomDraft,
} from './simulation'

/**
 * The custom scenario: one change per asset class, then the months without income and the two
 * monthly figures, empty by default so the detected ones apply. Each field says what is wrong
 * with it under itself, with its own bounds, rather than one message for the whole form.
 */
export function CustomScenarioForm({
  draft,
  defaults,
  onChange,
}: {
  draft: CustomDraft
  defaults: Assumptions
  onChange: (draft: CustomDraft) => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const error = (invalid: boolean, message: string) => (invalid ? { type: 'error' as const, message } : undefined)
  // What an empty field stands for, in words. No placeholder: Astryx draws one nearly as dark as
  // a typed value, so "300" in an empty field read as an amount already entered.
  const keepHint = (amount: number) =>
    t('analysis.simulation.custom.keepHint', {
      amount: money.amount(amount, undefined, { maximumFractionDigits: 0 }),
    })

  return (
    <div className="@container flex flex-col gap-5">
      <fieldset className="flex flex-col gap-3">
        <legend className="mb-3 flex flex-col gap-0.5">
          <Text weight="medium">{t('analysis.simulation.custom.shocksTitle')}</Text>
          <Text type="supporting" color="secondary">{t('analysis.simulation.custom.shocksHint')}</Text>
        </legend>
        {/* Columns only as wide as keeps every label on one line, in every language: fields
            then line up by their tops, and an error under one pushes nothing beside it. */}
        <div className="grid items-start gap-3 @sm:grid-cols-2 @xl:grid-cols-3 @4xl:grid-cols-5">
          {SHOCK_CLASSES.map((cls) => (
            <NumericField
              key={cls}
              label={t('analysis.simulation.custom.shock', { label: t(`analysis.simulation.shortClasses.${cls}`) })}
              value={draft.shocks[cls]}
              // Signed: iOS's decimal keypad has no minus key.
              inputMode="text"
              width="100%"
              status={error(parseShock(draft.shocks[cls]) == null, t('analysis.simulation.custom.shockInvalid'))}
              onChange={(value) => onChange({ ...draft, shocks: { ...draft.shocks, [cls]: value } })}
            />
          ))}
        </div>
      </fieldset>
      {/* Side by side only once each column holds its hint on one line ("Leer lassen, um
          1 850 € zu behalten." is the longest); stacked, the fields keep a readable width. */}
      <div className="grid max-w-sm items-start gap-3 @4xl:max-w-none @4xl:grid-cols-3">
        <NumericField
          label={t('analysis.simulation.custom.incomeLossMonths')}
          description={t('analysis.simulation.custom.monthsHint')}
          value={draft.incomeLossMonths}
          inputMode="numeric"
          width="100%"
          status={error(
            parseWhole(draft.incomeLossMonths, MAX_INCOME_LOSS_MONTHS) == null,
            t('analysis.simulation.custom.monthsInvalid'),
          )}
          onChange={(incomeLossMonths) => onChange({ ...draft, incomeLossMonths })}
        />
        <NumericField
          label={t('analysis.simulation.custom.monthlySavings')}
          description={keepHint(defaults.monthlySavingsEur)}
          value={draft.monthlySavings}
          width="100%"
          status={error(parseEuros(draft.monthlySavings, 0) == null, t('analysis.simulation.custom.amountInvalid'))}
          onChange={(monthlySavings) => onChange({ ...draft, monthlySavings })}
        />
        <NumericField
          label={t('analysis.simulation.custom.monthlyExpenses')}
          description={keepHint(defaults.monthlyExpensesEur)}
          value={draft.monthlyExpenses}
          width="100%"
          status={error(parseEuros(draft.monthlyExpenses, 0) == null, t('analysis.simulation.custom.amountInvalid'))}
          onChange={(monthlyExpenses) => onChange({ ...draft, monthlyExpenses })}
        />
      </div>
    </div>
  )
}
