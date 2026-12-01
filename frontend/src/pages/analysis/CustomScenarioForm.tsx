import { useTranslation } from 'react-i18next'
import { Label } from '@/components/ui/label'
import { NumericInput } from '@/components/shared/NumericInput'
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
  id, label, value, invalid, placeholder, onChange,
}: {
  id: string
  label: string
  value: string
  invalid: boolean
  placeholder?: string
  onChange: (value: string) => void
}) {
  return (
    <div className="space-y-1.5">
      <Label htmlFor={id} className="text-sm text-foreground">{label}</Label>
      <NumericInput
        id={id}
        value={value}
        placeholder={placeholder}
        aria-invalid={invalid || undefined}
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
  const valid = parseDraft(draft, defaults) != null

  return (
    <div className="space-y-4 rounded-xl border border-border/60 bg-muted/25 p-4">
      <div className="grid gap-3 sm:grid-cols-3 lg:grid-cols-5">
        {SHOCK_CLASSES.map((cls) => (
          <Field
            key={cls}
            id={`simulation-shock-${cls}`}
            label={t('analysis.simulation.custom.shock', { label: t(`analysis.simulation.classes.${cls}`) })}
            value={draft.shocks[cls]}
            placeholder="0"
            invalid={parseShock(draft.shocks[cls]) == null}
            onChange={(value) => onChange({ ...draft, shocks: { ...draft.shocks, [cls]: value } })}
          />
        ))}
      </div>
      <div className="grid gap-3 sm:grid-cols-3">
        <Field
          id="simulation-income-loss"
          label={t('analysis.simulation.custom.incomeLossMonths')}
          value={draft.incomeLossMonths}
          placeholder="0"
          invalid={parseWhole(draft.incomeLossMonths, MAX_INCOME_LOSS_MONTHS) == null}
          onChange={(incomeLossMonths) => onChange({ ...draft, incomeLossMonths })}
        />
        <Field
          id="simulation-savings"
          label={t('analysis.simulation.custom.monthlySavings')}
          value={draft.monthlySavings}
          placeholder={String(defaults.monthlySavingsEur)}
          invalid={parseEuros(draft.monthlySavings, 0) == null}
          onChange={(monthlySavings) => onChange({ ...draft, monthlySavings })}
        />
        <Field
          id="simulation-expenses"
          label={t('analysis.simulation.custom.monthlyExpenses')}
          value={draft.monthlyExpenses}
          placeholder={String(defaults.monthlyExpensesEur)}
          invalid={parseEuros(draft.monthlyExpenses, 0) == null}
          onChange={(monthlyExpenses) => onChange({ ...draft, monthlyExpenses })}
        />
      </div>
      <p className="text-sm text-muted-foreground" role={valid ? undefined : 'alert'}>
        {valid ? t('analysis.simulation.custom.hint') : t('analysis.simulation.custom.invalid')}
      </p>
    </div>
  )
}
