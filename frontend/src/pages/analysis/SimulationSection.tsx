import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { ErrorState } from '@/components/shared/ErrorState'
import { RefreshFailed } from '@/components/shared/RefreshFailed'
import { SlowLoadingNotice } from '@/components/shared/SlowLoadingNotice'
import { useAllocationTargets, useProjection } from '@/features/analysis/hooks'
import { useDashboard } from '@/features/dashboard/hooks'
import { useGoals } from '@/features/goals/hooks'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { formatPercent, localeFromLanguage, toDate, toLocalIsoDate } from '@/lib/utils'
import type { WealthPyramid } from '@/types/api'
import {
  EMPTY_DRAFT,
  MAX_MONTHS,
  PRESETS,
  PRESET_GROUPS,
  SHOCK_CLASSES,
  parseDraft,
  simulate,
  type Assumptions,
  type CustomDraft,
  type GoalImpact,
  type Scenario,
  type SimulationResult,
} from './simulation'
import { CustomScenarioForm } from './CustomScenarioForm'

const CUSTOM = 'custom'

type DetailView = 'class' | 'account'

function round2(value: number): number {
  return Math.round(value * 100) / 100
}

/**
 * A shock as the member would say it: "−20 %", and "−12,5 %" only when the decimal says something.
 * The inflation preset's −16,04 % reads "−16 %", the precision of a 6 % assumption.
 */
function shockPercent(value: number): string {
  const tenths = Math.round(value * 10) / 10
  return formatPercent(tenths, { fractionDigits: Number.isInteger(tenths) ? 0 : 1, signed: true })
}

/** What a scenario does, in words: "actions et ETF −50 %, immobilier −15 % et crypto −70 %". */
function describeShocks(scenario: Scenario, t: TFunction, locale: string): string | null {
  const parts = [
    ...SHOCK_CLASSES.filter((cls) => (scenario.shocks[cls] ?? 0) !== 0).map((cls) =>
      t(`analysis.simulation.shockPart.${cls}`, { percent: shockPercent(scenario.shocks[cls] ?? 0) }),
    ),
    ...(scenario.incomeLossMonths > 0
      ? [t('analysis.simulation.shockPart.incomeLoss', { count: scenario.incomeLossMonths })]
      : []),
  ]
  return parts.length === 0 ? null : new Intl.ListFormat(locale, { type: 'conjunction' }).format(parts)
}

function capitalized(text: string, locale: string): string {
  return text.charAt(0).toLocaleUpperCase(locale) + text.slice(1)
}

/** "15 mois", "2 ans", "2 ans et 3 mois": past a year, a count of months is hard to picture. */
function duration(months: number, t: TFunction): string {
  if (months < 12) return t('analysis.simulation.duration.months', { count: months })
  const years = t('analysis.simulation.duration.years', { count: Math.floor(months / 12) })
  const rest = months % 12
  return rest === 0
    ? years
    : t('analysis.simulation.duration.both', {
        years,
        months: t('analysis.simulation.duration.months', { count: rest }),
      })
}

interface ImpactRow {
  key: string
  label: string
  beforeEur: number
  afterEur: number
}

/**
 * Today and after the shock, side by side. On a phone the "today" column folds under each name,
 * so the figure the scenario changes keeps its place without a sideways scroll. Only the change
 * takes a colour, through the same helper as every other gain or loss; a debt that does not move
 * stays in ink.
 */
function ImpactTable({ rows, nameHeader }: { rows: ImpactRow[]; nameHeader: string }) {
  const { t } = useTranslation()
  const money = useMoney()
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })

  return (
    <table className="w-full border-collapse">
      <thead>
        <tr>
          <th scope="col" className="pb-2 text-left font-normal">
            <Text type="supporting" color="secondary">{nameHeader}</Text>
          </th>
          <th scope="col" className="hidden whitespace-nowrap pb-2 pl-2 text-right font-normal sm:table-cell">
            <Text type="supporting" color="secondary">{t('analysis.simulation.table.today')}</Text>
          </th>
          <th scope="col" className="whitespace-nowrap pb-2 pl-2 text-right font-normal">
            <Text type="supporting" color="secondary">{t('analysis.simulation.table.after')}</Text>
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => {
          // In whole euros, as shown: a change of a few cents would print as "−0 €". A row that
          // starts at zero (the expenses paid without income) would only repeat its own value.
          const change = row.beforeEur === 0 ? 0 : Math.round(row.afterEur - row.beforeEur)
          return (
            <tr key={row.key} className="border-t border-border">
              <th scope="row" className="py-2 pr-2 text-left align-top font-normal">
                <span className="flex flex-col">
                  <Text>{row.label}</Text>
                  <Text type="supporting" color="secondary" hasTabularNumbers className="sm:hidden">
                    {t('analysis.simulation.table.todayValue', { value: whole(row.beforeEur) })}
                  </Text>
                </span>
              </th>
              <td className="hidden py-2 pl-2 text-right align-top sm:table-cell">
                <Text color="secondary" hasTabularNumbers>{whole(row.beforeEur)}</Text>
              </td>
              <td className="py-2 pl-2 text-right align-top">
                <span className="flex flex-col items-end">
                  <Text weight="medium" hasTabularNumbers>{whole(row.afterEur)}</Text>
                  {change !== 0 && (
                    <Text type="supporting" hasTabularNumbers>
                      <span className={signedAmountClass(change)}>
                        {change > 0 ? '+' : ''}
                        {whole(change)}
                      </span>
                    </Text>
                  )}
                </span>
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** One sentence per goal: when it was due, when it would be, and what that means for a reached one. */
function goalSentence(goal: GoalImpact, t: TFunction, month: (ym: string) => string): string {
  const years = MAX_MONTHS / 12
  if (goal.reached) {
    if (goal.afterMonth == null) return t('analysis.simulation.goalStatus.reachedLost', { years })
    return goal.slipMonths === 0
      ? t('analysis.simulation.goalStatus.reachedKept')
      : t('analysis.simulation.goalStatus.reachedAgain', { after: month(goal.afterMonth) })
  }
  if (goal.beforeMonth == null) return t('analysis.simulation.goalStatus.noDate')
  if (goal.afterMonth == null) {
    return t('analysis.simulation.goalStatus.lost', { before: month(goal.beforeMonth), years })
  }
  return goal.slipMonths === 0
    ? t('analysis.simulation.goalStatus.same', { month: month(goal.beforeMonth) })
    : t('analysis.simulation.goalStatus.slipped', { before: month(goal.beforeMonth), after: month(goal.afterMonth) })
}

function GoalsCard({ goals }: { goals: GoalImpact[] }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const month = (ym: string) =>
    new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' }).format(toDate(`${ym}-01`))

  return (
    <Card padding={5}>
      <CardHeader title={t('analysis.simulation.goals')} />
      {goals.length === 0 ? (
        <Text color="secondary">{t('analysis.simulation.noGoals')}</Text>
      ) : (
        <ul className="flex flex-col">
          {goals.map((goal) => (
            <li
              key={goal.goalId}
              className="flex flex-col gap-1 border-b border-border py-3 first:pt-0 last:border-b-0 last:pb-0"
            >
              <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
                <Text weight="medium" className="min-w-0">{goal.name}</Text>
                {/* A goal pushed back is a delay to watch, not a failure: the warning badge, the theme's
                    grey under the One Voice rule, never red. */}
                {goal.slipMonths != null && goal.slipMonths > 0 && (
                  <Badge variant="warning" label={t('analysis.simulation.slip', { count: goal.slipMonths })} />
                )}
              </div>
              <Text color="secondary">{goalSentence(goal, t, month)}</Text>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

/**
 * The answer as a table: the net worth today, after the shock with the change under it, then how
 * long it would take to come back. It used to be two sentences, the figures buried in them. The
 * savings and the return the duration rests on sit behind the info icon of its row, so neither is
 * hidden and neither crowds the figures.
 */
function Conclusion({
  beforeEur,
  afterEur,
  result,
  scenario,
  assumptions,
}: {
  beforeEur: number
  afterEur: number
  result: SimulationResult
  scenario: Scenario
  assumptions: Assumptions
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const change = Math.round(afterEur - beforeEur)

  if (change === 0) {
    return (
      <Text type="large" weight="semibold" className="text-balance">
        {t('analysis.simulation.unchanged', { amount: whole(beforeEur) })}
      </Text>
    )
  }

  const signedChange = `${change > 0 ? '+' : ''}${whole(change)}`
  // A share of a net worth at or below zero says nothing: the change keeps the amount alone.
  const changeText =
    beforeEur > 0 ? `${signedChange} (${formatPercent((change / beforeEur) * 100, { signed: true })})` : signedChange

  const rate = formatPercent(assumptions.annualReturnPercent)
  const monthly = whole(assumptions.monthlySavingsEur)
  const recovery =
    change > 0
      ? null
      : result.recoveryMonths == null
        ? t('analysis.simulation.recovery.never', { years: MAX_MONTHS / 12 })
        : assumptions.monthlySavingsEur <= 0
          ? t('analysis.simulation.recovery.returnOnly', { rate, duration: duration(result.recoveryMonths, t) })
          : scenario.incomeLossMonths > 0
            ? t('analysis.simulation.recovery.paused', {
                count: scenario.incomeLossMonths,
                monthly,
                rate,
                duration: duration(result.recoveryMonths, t),
              })
            : t('analysis.simulation.recovery.savings', { monthly, rate, duration: duration(result.recoveryMonths, t) })

  return (
    <FactTable label={t('analysis.simulation.facts.label')}>
      <FactRow id="before" label={t('analysis.simulation.facts.before')} value={whole(beforeEur)} />
      <FactRow
        id="after"
        label={t('analysis.simulation.table.after')}
        value={whole(afterEur)}
        detail={<span className={signedAmountClass(change)}>{changeText}</span>}
      />
      {recovery && (
        <FactRow
          id="recovery"
          label={t('analysis.simulation.facts.recovery')}
          help={{ label: t('analysis.simulation.facts.recoveryHelpLabel'), content: recovery }}
          value={
            result.recoveryMonths == null
              ? t('analysis.simulation.facts.never', { years: MAX_MONTHS / 12 })
              : duration(result.recoveryMonths, t)
          }
        />
      )}
    </FactTable>
  )
}

/**
 * Analysis → Scénarios: a shock applied to today's figures, read as one sentence on the net worth
 * the dashboard shows, then each class and account before and after, then the savings goals it
 * pushes back. Nothing is written: every figure is computed in the browser from payloads the app
 * already loads.
 */
export function SimulationSection({
  pyramid,
  onConfigureExpenses,
}: {
  pyramid: WealthPyramid
  onConfigureExpenses?: () => void
}) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [presetId, setPresetId] = useState(PRESETS[0].id)
  const [draft, setDraft] = useState<CustomDraft>(EMPTY_DRAFT)
  const [view, setView] = useState<DetailView>('class')
  const goals = useGoals()
  const projection = useProjection(20)
  const targets = useAllocationTargets()
  const dashboard = useDashboard()
  const queries = [goals, projection, targets, dashboard]
  const loading = queries.some((q) => q.isLoading)
  // A failed query must not pass for an empty answer: no goals, no return, no expenses.
  const failed = queries.filter((q) => q.isError && !q.data)
  const outdated = queries.filter((q) => q.isError && q.data)

  const defaults = useMemo<Assumptions>(() => ({
    annualReturnPercent:
      projection.data?.scenarios.find((s) => s.key === 'REFERENCE')?.annualPercent ?? 0,
    monthlySavingsEur: projection.data?.monthlyInflowEur ?? 0,
    monthlyExpensesEur: targets.data?.monthlyEssentialExpenses ?? 0,
  }), [projection.data, targets.data])

  // An invalid custom field shows no result rather than a figure computed from half the input.
  const active = useMemo(() => {
    if (presetId === CUSTOM) return parseDraft(draft, defaults)
    return { scenario: (PRESETS.find((p) => p.id === presetId) ?? PRESETS[0]).scenario, assumptions: defaults }
  }, [presetId, draft, defaults])

  const result = useMemo(
    () => active && simulate(pyramid, goals.data ?? [], active.scenario, active.assumptions, toLocalIsoDate()),
    [pyramid, goals.data, active],
  )

  // Without stated expenses a loss of income would read as "no impact": ask for them instead.
  // A custom expenses field the member filled in, zero included, states the figure: it is not missing.
  const expensesStated = presetId === CUSTOM && draft.monthlyExpenses.trim() !== ''
  const expensesMissing =
    active != null &&
    active.scenario.incomeLossMonths > 0 &&
    active.assumptions.monthlyExpensesEur <= 0 &&
    !expensesStated

  // The scenario starts from the net worth the dashboard shows, not from the pyramid's total: the
  // pyramid leaves out other loans, cards and money lent to relatives, so the tab used to open on
  // a figure the member had never seen. A market shock does not move those, so they are carried
  // over unchanged as a row of their own and both tables still add up to the sentence.
  const restEur = result && dashboard.data ? round2(dashboard.data.totalNetWorth - result.beforeEur) : 0
  const hasRest = Math.abs(restEur) >= 0.5

  const options: SelectorOptionType[] = [
    ...PRESET_GROUPS.map((group) => ({
      type: 'section' as const,
      title: t(`analysis.simulation.presetGroups.${group.id}`),
      options: group.presets.map((id) => {
        const preset = PRESETS.find((p) => p.id === id)
        const shocks = preset ? describeShocks(preset.scenario, t, locale) : null
        return {
          value: id,
          label: t(`analysis.simulation.presets.${id}`),
          description: shocks ? capitalized(shocks, locale) : undefined,
        }
      }),
    })),
    { type: 'divider' as const },
    { value: CUSTOM, label: t('analysis.simulation.presets.custom'), description: t('analysis.simulation.customDescription') },
  ]

  const applied = active ? describeShocks(active.scenario, t, locale) : null

  const rowsByClass: ImpactRow[] = result
    ? [
        ...result.byClass.map((c) => ({
          key: c.cls,
          label: t(`analysis.simulation.classes.${c.cls}`),
          beforeEur: c.beforeEur,
          afterEur: c.afterEur,
        })),
        ...(hasRest ? [{ key: 'rest', label: t('analysis.simulation.rows.rest'), beforeEur: restEur, afterEur: restEur }] : []),
        ...(result.incomeLossEur > 0
          ? [{ key: 'incomeLoss', label: t('analysis.simulation.rows.incomeLoss'), beforeEur: 0, afterEur: -result.incomeLossEur }]
          : []),
      ]
    : []
  const accountRows = result?.byAccount.filter((row) => row.kind !== 'incomeLoss') ?? []
  const rowsByAccount: ImpactRow[] = result
    ? [
        ...accountRows.map((row) => ({
          key: `${row.kind}-${row.accountId ?? ''}`,
          label: row.kind === 'account' ? row.name ?? '' : t(`analysis.simulation.rows.${row.kind}`),
          beforeEur: row.beforeEur,
          afterEur: row.afterEur,
        })),
        ...(hasRest ? [{ key: 'rest', label: t('analysis.simulation.rows.rest'), beforeEur: restEur, afterEur: restEur }] : []),
        // Last in both tables, so each one reads down to the sentence's total.
        ...(result.incomeLossEur > 0
          ? [{ key: 'incomeLoss', label: t('analysis.simulation.rows.incomeLoss'), beforeEur: 0, afterEur: -result.incomeLossEur }]
          : []),
      ]
    : []

  const showResult = !loading && failed.length === 0 && active != null && result != null && !expensesMissing

  return (
    <div className="flex flex-col gap-4">
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-2">
            <div className="w-full sm:w-80">
              <Selector
                label={t('analysis.simulation.title')}
                options={options}
                value={presetId}
                onChange={(value) => value && setPresetId(value)}
                presentation="adaptive"
                width="100%"
              />
            </div>
            {active && (
              <Text color="secondary">
                {applied
                  ? t('analysis.simulation.applied', { shocks: applied })
                  : t('analysis.simulation.appliedNone')}
              </Text>
            )}
          </div>

          {presetId === CUSTOM && (
            <div className="border-t border-border pt-4">
              <CustomScenarioForm draft={draft} defaults={defaults} onChange={setDraft} />
            </div>
          )}

          <div className="border-t border-border pt-4">
            {failed.length === 0 && outdated.length > 0 && (
              <div className="mb-4">
                <RefreshFailed onRetry={() => Promise.all(outdated.map((q) => q.refetch()))} />
              </div>
            )}
            {loading ? (
              <>
                <SlowLoadingNotice />
                <Skeleton height={56} />
              </>
            ) : failed.length > 0 ? (
              <ErrorState title={t('analysis.error')} onRetry={() => failed.forEach((q) => void q.refetch())} />
            ) : active == null ? (
              <Text color="secondary">{t('analysis.simulation.custom.invalid')}</Text>
            ) : expensesMissing ? (
              <Banner
                status="info"
                title={t('analysis.simulation.expensesMissing')}
                endContent={
                  onConfigureExpenses ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      label={t('analysis.simulation.configureExpenses')}
                      onClick={onConfigureExpenses}
                    />
                  ) : undefined
                }
              />
            ) : (
              result && (
                <Conclusion
                  beforeEur={result.beforeEur + restEur}
                  afterEur={result.afterEur + restEur}
                  result={result}
                  scenario={active.scenario}
                  assumptions={active.assumptions}
                />
              )
            )}
          </div>
        </div>
      </Card>

      {showResult && (
        <>
          <Card padding={5}>
            <CardHeader
              title={t('analysis.simulation.detailTitle')}
              actions={
                <SegmentedControl
                  label={t('analysis.simulation.detailView')}
                  value={view}
                  onChange={(value) => setView(value as DetailView)}
                  size="sm"
                >
                  <SegmentedControlItem value="class" label={t('analysis.simulation.byClass')} />
                  <SegmentedControlItem value="account" label={t('analysis.simulation.byAccount')} />
                </SegmentedControl>
              }
            />
            {view === 'class' ? (
              <ImpactTable rows={rowsByClass} nameHeader={t('analysis.simulation.table.class')} />
            ) : (
              <ImpactTable rows={rowsByAccount} nameHeader={t('analysis.simulation.table.account')} />
            )}
          </Card>
          <GoalsCard goals={result.goals} />
        </>
      )}
    </div>
  )
}
