import { useId, type HTMLAttributes } from 'react'
import { useTranslation } from 'react-i18next'
import { Label } from '@/components/ui/label'
import { NumericInput } from '@/components/shared/NumericInput'
import { useMoney } from '@/hooks/use-money'
import {
  MAX_INCOME_LOSS_MONTHS,
  SHOCK_CLASSES,
  parseEuros,
  parseDraft,
  parseShock,
  parseWhole,
  type Assumptions,
  type CustomDraft,
} from './simulation'

function Field({
  id, label, value, invalid, errorId, placeholder, inputMode, onChange,
}: {
  id: string
  label: string
  value: string
  invalid: boolean
  errorId: string
  placeholder?: string
  inputMode?: HTMLAttributes<HTMLInputElement>['inputMode']
  onChange: (value: string) => void
}) {
  return (
    <div className="flex flex-col justify-end gap-1.5">
      <Label htmlFor={id} className="text-sm leading-snug text-foreground">{label}</Label>
      <NumericInput
        id={id}
        value={value}
        placeholder={placeholder}
        inputMode={inputMode}
        aria-invalid={invalid || undefined}
        aria-describedby={invalid ? errorId : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
    </div>
  )
}

export function CustomScenarioForm({
  draft, defaults, onChange,
}: {
  draft: CustomDraft
  defaults: Assumptions
  onChange: (draft: CustomDraft) => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const valid = parseDraft(draft, defaults) != null
  const errorId = useId()

  return (
    <div className="space-y-4 rounded-xl border border-border/60 bg-muted/25 p-4">
      <div className="grid grid-cols-2 items-end gap-3 sm:grid-cols-3 2xl:grid-cols-5">
        {SHOCK_CLASSES.map((cls) => (
          <Field
            key={cls}
            id={`simulation-shock-${cls}`}
            label={t('analysis.simulation.custom.shock', { label: t(`analysis.simulation.classes.${cls}`) })}
            value={draft.shocks[cls]}
            placeholder="0"
            inputMode="text"
            invalid={parseShock(draft.shocks[cls]) == null}
            errorId={errorId}
            onChange={(value) => onChange({ ...draft, shocks: { ...draft.shocks, [cls]: value } })}
          />
        ))}
      </div>
      <div className="grid items-end gap-3 sm:grid-cols-3">
        <Field
          id="simulation-income-loss"
          label={t('analysis.simulation.custom.incomeLossMonths')}
          value={draft.incomeLossMonths}
          placeholder="0"
          inputMode="numeric"
          invalid={parseWhole(draft.incomeLossMonths, MAX_INCOME_LOSS_MONTHS) == null}
          errorId={errorId}
          onChange={(incomeLossMonths) => onChange({ ...draft, incomeLossMonths })}
        />
        <Field
          id="simulation-savings"
          label={t('analysis.simulation.custom.monthlySavings')}
          value={draft.monthlySavings}
          placeholder={money.quantity(defaults.monthlySavingsEur)}
          invalid={parseEuros(draft.monthlySavings, 0) == null}
          errorId={errorId}
          onChange={(monthlySavings) => onChange({ ...draft, monthlySavings })}
        />
        <Field
          id="simulation-expenses"
          label={t('analysis.simulation.custom.monthlyExpenses')}
          value={draft.monthlyExpenses}
          placeholder={money.quantity(defaults.monthlyExpensesEur)}
          invalid={parseEuros(draft.monthlyExpenses, 0) == null}
          errorId={errorId}
          onChange={(monthlyExpenses) => onChange({ ...draft, monthlyExpenses })}
        />
      </div>
      <p
        id={errorId}
        className={valid ? 'text-sm text-muted-foreground' : 'text-sm text-destructive'}
        role={valid ? undefined : 'alert'}
      >
        {valid ? t('analysis.simulation.custom.hint') : t('analysis.simulation.custom.invalid')}
      </p>
    </div>
  )
}
