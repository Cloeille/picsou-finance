import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { useAllocationTargets, useProjection } from '@/features/analysis/hooks'
import { useGoals } from '@/features/goals/hooks'
import { cn, formatPercent, localeFromLanguage, toDate, toLocalIsoDate } from '@/lib/utils'
import type { WealthPyramid } from '@/types/api'
import { PRESETS, simulate, type AccountImpact, type Assumptions } from './simulation'

function Row({ label, before, after }: { label: string; before: number; after: number }) {
  return (
    <div className="flex items-baseline justify-between gap-3 py-2 text-sm">
      <span className="min-w-0 truncate text-foreground">{label}</span>
      <span className="flex shrink-0 items-baseline gap-2 tabular-nums">
        <CurrencyDisplay value={before} className="text-xs" />
        <span aria-hidden="true">›</span>
        <CurrencyDisplay value={after} className="font-semibold text-foreground" />
      </span>
    </div>
  )
}

export function SimulationSection({ pyramid }: { pyramid: WealthPyramid }) {
  const { t, i18n } = useTranslation()
  const [presetId, setPresetId] = useState(PRESETS[0].id)
  const goals = useGoals()
  const projection = useProjection(20)
  const targets = useAllocationTargets()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)

  const assumptions = useMemo<Assumptions>(() => ({
    annualReturnPercent:
      projection.data?.scenarios.find((s) => s.key === 'REFERENCE')?.annualPercent ?? 0,
    monthlySavingsEur: projection.data?.monthlyInflowEur ?? 0,
    monthlyExpensesEur: targets.data?.monthlyEssentialExpenses ?? 0,
  }), [projection.data, targets.data])

  const scenario = (PRESETS.find((p) => p.id === presetId) ?? PRESETS[0]).scenario
  const result = useMemo(
    () => simulate(pyramid, goals.data ?? [], scenario, assumptions, toLocalIsoDate()),
    [pyramid, goals.data, scenario, assumptions],
  )

  const month = (yearMonth: string | null) =>
    yearMonth == null
      ? t('analysis.simulation.unreachable')
      : new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' }).format(toDate(`${yearMonth}-01`))

  const accountLabel = (row: AccountImpact) =>
    row.kind === 'account' ? row.name ?? '' : t(`analysis.simulation.rows.${row.kind}`)

  const delta = result.afterEur - result.beforeEur

  return (
    <div className="space-y-6">
      <Card>
        <CardHeader>
          <CardTitle>{t('analysis.simulation.title')}</CardTitle>
        </CardHeader>
        <CardContent className="space-y-5">
          <div className="flex flex-wrap gap-2" role="group" aria-label={t('analysis.simulation.presetsLabel')}>
            {PRESETS.map((preset) => (
              <button
                key={preset.id}
                type="button"
                aria-pressed={preset.id === presetId}
                onClick={() => setPresetId(preset.id)}
                className={cn(
                  'inline-flex h-8 items-center rounded-md px-3 text-xs font-medium transition-colors',
                  preset.id === presetId
                    ? 'bg-primary text-primary-foreground'
                    : 'bg-muted text-muted-foreground hover:text-foreground',
                )}
              >
                {t(`analysis.simulation.presets.${preset.id}`)}
              </button>
            ))}
          </div>

          <div className="grid gap-3 sm:grid-cols-3">
            <div className="rounded-xl bg-muted/40 px-4 py-3">
              <p className="text-xs text-muted-foreground">{t('analysis.simulation.before')}</p>
              <p className="mt-1 text-lg font-semibold tabular-nums text-foreground">
                <CurrencyDisplay value={result.beforeEur} />
              </p>
            </div>
            <div className="rounded-xl bg-muted/40 px-4 py-3">
              <p className="text-xs text-muted-foreground">{t('analysis.simulation.after')}</p>
              <p className="mt-1 text-lg font-semibold tabular-nums text-foreground">
                <CurrencyDisplay value={result.afterEur} />
              </p>
              <p className="mt-1 text-sm tabular-nums">
                <CurrencyDisplay value={delta} showSign colorBySign />
              </p>
            </div>
            <div className="rounded-xl bg-muted/40 px-4 py-3">
              <p className="text-xs text-muted-foreground">{t('analysis.simulation.recovery')}</p>
              <p className="mt-1 text-lg font-semibold tabular-nums text-foreground">
                {result.recoveryMonths == null
                  ? t('analysis.simulation.unreachable')
                  : t('analysis.simulation.months', { count: result.recoveryMonths })}
              </p>
            </div>
          </div>

          <p className="text-sm text-muted-foreground" data-testid="simulation-assumptions">
            {t('analysis.simulation.assumedReturn', { rate: formatPercent(assumptions.annualReturnPercent) })}
            {' · '}{t('analysis.simulation.assumedSavings')}{' '}
            <CurrencyDisplay value={assumptions.monthlySavingsEur} />
            {result.incomeLossEur > 0 && (
              <>
                {' · '}{t('analysis.simulation.assumedExpenses')}{' '}
                <CurrencyDisplay value={assumptions.monthlyExpensesEur} />
              </>
            )}
          </p>
        </CardContent>
      </Card>

      <div className="grid gap-6 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>{t('analysis.simulation.byClass')}</CardTitle>
          </CardHeader>
          <CardContent className="divide-y divide-border/60">
            {result.byClass.map((c) => (
              <Row key={c.cls} label={t(`analysis.simulation.classes.${c.cls}`)} before={c.beforeEur} after={c.afterEur} />
            ))}
            {result.incomeLossEur > 0 && (
              <Row label={t('analysis.simulation.rows.incomeLoss')} before={0} after={-result.incomeLossEur} />
            )}
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>{t('analysis.simulation.byAccount')}</CardTitle>
          </CardHeader>
          <CardContent className="divide-y divide-border/60">
            {result.byAccount.map((row) => (
              <Row key={`${row.kind}-${row.accountId ?? ''}`} label={accountLabel(row)} before={row.beforeEur} after={row.afterEur} />
            ))}
          </CardContent>
        </Card>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>{t('analysis.simulation.goals')}</CardTitle>
        </CardHeader>
        <CardContent>
          {result.goals.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('analysis.simulation.noGoals')}</p>
          ) : (
            <ul className="divide-y divide-border/60">
              {result.goals.map((g) => (
                <li key={g.goalId} className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 py-2 text-sm">
                  <span className="font-medium text-foreground">{g.name}</span>
                  <span className="tabular-nums text-muted-foreground">
                    {month(g.beforeMonth)} › <span className="text-foreground">{month(g.afterMonth)}</span>
                    {g.slipMonths != null && g.slipMonths > 0 && (
                      <> ({t('analysis.simulation.slip', { count: g.slipMonths })})</>
                    )}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <p className="text-xs text-muted-foreground">{t('analysis.simulation.disclaimer')}</p>
    </div>
  )
}
