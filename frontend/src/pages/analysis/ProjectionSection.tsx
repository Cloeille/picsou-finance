import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Area, CartesianGrid, ComposedChart, Line, XAxis, YAxis } from 'recharts'
import { Banner } from '@astryxdesign/core/Banner'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Link } from '@astryxdesign/core/Link'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { CardHeader } from '@/components/shared/CardHeader'
import { ChartContainer, ChartTooltip, type ChartConfig } from '@/components/ui/chart'
import { AllocationTrajectory } from './AllocationTrajectory'
import { useProjection, useProjectionDateLabel } from '@/features/analysis/hooks'
import { useGoals } from '@/features/goals/hooks'
import { planStatus } from '@/pages/goals/plan-math'
import { useMoney } from '@/hooks/use-money'
import { cn, formatDate, formatPercent, toLocalIsoDate } from '@/lib/utils'
import { AXIS_PROPS, AXIS_PROPS_FLUSH, ticksWidth } from '@/lib/chart-axis'
import type { Projection, ProjectionScenario } from '@/types/api'
import { parseCustomRate, projectCustomRate } from './custom-projection'
import { roundProjected } from './projection-rounding'
import {
  buildGoalEditUrl,
  buildRecurringGoalUrl,
  shouldSuggestDetectedInflow,
} from './projection-inflow'

const HORIZONS = [10, 20, 30] as const
const WHOLE = { maximumFractionDigits: 0 }

/**
 * One curve and one range rather than four lines: four greens a few points apart read as one
 * thick stroke, and the question a member brings ("how much, roughly?") has one answer and a
 * spread around it. The reference takes the chart's deepest green, the spread a wash of the same
 * family; contributions and the member's own rate are drawn in ink, so neither reads as a
 * scenario.
 */
const REFERENCE_COLOR = 'var(--chart-1)'
const RANGE_COLOR = 'var(--chart-3)'
const CONTRIBUTED_COLOR = 'var(--muted-foreground)'
const CUSTOM_COLOR = 'var(--foreground)'

interface Row {
  date: string
  reference: number
  /** Lowest and highest scenario at that date: a range area takes the pair as its value. */
  range: [number, number]
  contributed: number
  custom?: number
}

/** The scenario the sentence and the curve follow; the payload always carries it. */
function referenceOf(scenarios: ProjectionScenario[]): ProjectionScenario | undefined {
  return scenarios.find((s) => s.key === 'REFERENCE') ?? scenarios[Math.floor(scenarios.length / 2)]
}

function rowsOf(projection: Projection, customRate: number | null): Row[] {
  const { scenarios } = projection
  const reference = referenceOf(scenarios)
  if (!reference) return []
  const custom = customRate == null ? null : projectCustomRate(reference.points, customRate)
  return reference.points.map((point, i) => {
    const values = scenarios.map((s) => s.points[i]?.valueEur ?? point.valueEur)
    return {
      date: point.date,
      reference: point.valueEur,
      range: [Math.min(...values), Math.max(...values)],
      contributed: point.contributedEur,
      ...(custom ? { custom: custom[i]?.valueEur ?? 0 } : {}),
    }
  })
}

/**
 * Ticks on a round step (1, 2, 2.5 or 5 times a power of ten) that fits the top in at most four
 * intervals, with 5 % of headroom so the highest curve never touches the frame. The old ceiling
 * jumped from 640 k to 1 M and left a third of the chart empty; Recharts' adaptive ticks read
 * 350 k, 700 k, 1,05 M.
 *
 * Anchored at zero, unlike the value charts that fit `fittedYTicks`: the height between the
 * contributions line and the curve is the gain, and a cut axis would inflate it.
 */
function moneyTicks(top: number): number[] {
  if (top <= 0) return [0, 1]
  const magnitude = 10 ** Math.floor(Math.log10(top / 4))
  const step = [1, 2, 2.5, 5, 10].map((m) => m * magnitude).find((candidate) => candidate * 4 >= top) ?? 10 * magnitude
  const count = Math.ceil((top * 1.05) / step)
  return Array.from({ length: count + 1 }, (_, i) => i * step)
}

/** Every few years, so the axis reads 2026, 2031, 2036 rather than twenty crowded labels. */
function yearTicks(rows: Row[], years: number): string[] {
  const step = years <= 10 ? 2 : 5
  return rows.filter((_, i) => i % step === 0).map((row) => row.date)
}

interface TooltipProps {
  active?: boolean
  payload?: Array<{ payload: Row }>
  label?: string | number
}

/**
 * The shadcn tooltip prints one row per series, and the range is one series holding two values.
 * This one names each line in words, the range as "from … to …".
 */
function ProjectionTooltip({ active, payload, label }: TooltipProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const dateLabel = useProjectionDateLabel()
  const row = payload?.[0]?.payload
  if (!active || !row) return null
  const whole = (value: number) => money.amount(value, undefined, WHOLE)
  const approx = (value: number) => whole(roundProjected(value))
  const lines: Array<{ key: string; name: string; value: string; swatch: React.ReactNode }> = [
    {
      key: 'reference',
      name: t('analysis.projection.series.reference'),
      value: approx(row.reference),
      swatch: <LineSwatch color={REFERENCE_COLOR} />,
    },
    {
      key: 'range',
      name: t('analysis.projection.series.range'),
      value: t('analysis.projection.rangeValue', { low: approx(row.range[0]), high: approx(row.range[1]) }),
      swatch: <RangeSwatch />,
    },
    ...(row.custom != null
      ? [{
          key: 'custom',
          name: t('analysis.projection.series.custom'),
          value: approx(row.custom),
          swatch: <LineSwatch color={CUSTOM_COLOR} isDashed />,
        }]
      : []),
    {
      key: 'contributed',
      name: t('analysis.projection.contributed'),
      value: whole(row.contributed),
      swatch: <LineSwatch color={CONTRIBUTED_COLOR} isDashed />,
    },
  ]
  return (
    <div className="grid min-w-56 gap-1.5 rounded-lg border border-border/50 bg-background px-2.5 py-1.5 text-xs/relaxed shadow-xl">
      <span className="font-medium text-foreground">{dateLabel(String(label))}</span>
      {lines.map((line) => (
        <div key={line.key} className="flex items-center gap-2">
          {line.swatch}
          <span className="flex-1 text-muted-foreground">{line.name}</span>
          <span className="font-medium text-foreground tabular-nums">{line.value}</span>
        </div>
      ))}
    </div>
  )
}

function LineSwatch({ color, isDashed = false }: { color: string; isDashed?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={cn('inline-block w-4 shrink-0 border-t-2', isDashed && 'border-dashed')}
      style={{ borderTopColor: color }}
    />
  )
}

function RangeSwatch() {
  return (
    <span
      aria-hidden="true"
      className="inline-block size-3 shrink-0 rounded-[3px] opacity-35"
      style={{ backgroundColor: RANGE_COLOR }}
    />
  )
}

export function ProjectionSection() {
  const { t } = useTranslation()
  const money = useMoney()
  const [years, setYears] = useState<number>(20)
  const [view, setView] = useState<'wealth' | 'allocation'>('wealth')
  const [customRateRaw, setCustomRateRaw] = useState('')
  const projection = useProjection(years)
  const goals = useGoals()
  // Lazy, like the goals page: the React Compiler forbids reading the clock while rendering.
  const [today] = useState(() => toLocalIsoDate())

  const whole = (value: number) => money.amount(value, undefined, WHOLE)
  const approx = (value: number) => whole(roundProjected(value))
  const rate = (value: number) =>
    formatPercent(value, { fractionDigits: Number.isInteger(value) ? 0 : 1 })

  // Typed and applied as it is typed: the curve answering each keystroke is the point of the field.
  const customRate = parseCustomRate(customRateRaw)
  const data = projection.data
  const rows = useMemo(() => (data ? rowsOf(data, customRate) : []), [data, customRate])
  const last = rows[rows.length - 1]
  const reference = data ? referenceOf(data.scenarios) : undefined
  const rates = (data?.scenarios ?? []).map((s) => s.annualPercent)

  const yTicks = useMemo(
    () => moneyTicks(Math.max(0, ...rows.flatMap((row) => [row.range[1], row.custom ?? 0]))),
    [rows],
  )

  // A plan that exists but pays nothing this month: name it, and point at it instead of
  // inviting a second plan for the same money. Only when no plan is running: beside a running
  // one, an old plan is a record, not the reason the projection is empty.
  const plans = (goals.data ?? [])
    .filter((g) => g.type === 'RECURRING_INVESTMENT')
    .map((goal) => ({ goal, status: planStatus(goal, today) }))
  const idlePlan = plans.some(({ status }) => status === 'active')
    ? undefined
    : plans.sort((a, b) => (a.status === b.status ? 0 : a.status === 'ended' ? -1 : 1))[0]
  const idlePlanNote = idlePlan ? (
    <Text>
      {idlePlan.status === 'ended' && idlePlan.goal.endDate
        ? t('analysis.projection.planEnded', {
            name: idlePlan.goal.name,
            date: formatDate(idlePlan.goal.endDate),
          })
        : t('analysis.projection.planUpcoming', {
            name: idlePlan.goal.name,
            date: formatDate(idlePlan.goal.startDate ?? ''),
          })}{' '}
      <Link href={buildGoalEditUrl(idlePlan.goal.id)}>{t('analysis.projection.editPlanLink')}</Link>
    </Text>
  ) : null

  if (!data) return null

  const detectedAmount = data.detectedMonthlyInflowEur ?? null
  const detectedActiveMonths = data.detectedInflowActiveMonths ?? null
  const showDetected =
    detectedAmount != null &&
    detectedActiveMonths != null &&
    shouldSuggestDetectedInflow(data.monthlyInflowEur, detectedAmount, detectedActiveMonths)
  const detectedBanner = showDetected ? (
    <Banner
      status="info"
      role="note"
      title={t('analysis.projection.detected', { amount: whole(detectedAmount) })}
      endContent={
        <Link
          href={
            idlePlan
              ? buildGoalEditUrl(idlePlan.goal.id)
              : buildRecurringGoalUrl({
                  amount: data.detectedInflowPrefillAmountEur ?? detectedAmount,
                  accountId: data.detectedInflowAccountId ?? null,
                })
          }
        >
          {idlePlan ? t('analysis.projection.editPlanLink') : t('analysis.projection.createRecurringLink')}
        </Link>
      }
    />
  ) : null
  // With a detected amount on screen, its prefilled link is the better offer: a second, empty
  // "create" link beside it would read as a different action.
  const createPlanLink = showDetected ? null : (
    <Link href={buildRecurringGoalUrl()}>{t('analysis.projection.createRecurringLink')}</Link>
  )

  if (data.baseValueEur <= 0 && data.monthlyInflowEur <= 0) {
    return (
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          {idlePlanNote ?? (
            <Text>
              {t('analysis.projection.nothingToProject')} {createPlanLink}
            </Text>
          )}
          {detectedBanner}
        </div>
      </Card>
    )
  }

  const horizon = (
    <SegmentedControl
      label={t('analysis.projection.horizonLabel')}
      value={String(years)}
      onChange={(value) => setYears(Number(value))}
      size="sm"
    >
      {HORIZONS.map((h) => (
        <SegmentedControlItem key={h} value={String(h)} label={t('analysis.projection.years', { count: h })} />
      ))}
    </SegmentedControl>
  )

  const config = {
    reference: { label: t('analysis.projection.series.reference'), color: REFERENCE_COLOR },
    range: { label: t('analysis.projection.series.range'), color: RANGE_COLOR },
    contributed: { label: t('analysis.projection.contributed'), color: CONTRIBUTED_COLOR },
    custom: { label: t('analysis.projection.series.custom'), color: CUSTOM_COLOR },
  } satisfies ChartConfig

  const customFinal = last?.custom
  const yWidth = ticksWidth(yTicks, money.tick)

  return (
    <div className="flex flex-col gap-4">
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          {/* The horizon first on a phone: it is what the sentence below depends on. */}
          <div className="flex flex-col-reverse gap-3 sm:flex-row sm:items-start sm:justify-between">
            {last && (
              <Text type="large" weight="semibold" className="text-balance">
                {t('analysis.projection.conclusion', { years, amount: approx(last.reference) })}
              </Text>
            )}
            <div className="shrink-0">{horizon}</div>
          </div>
          {last && reference && (
            <Text color="secondary">
              {t('analysis.projection.reference', {
                rate: rate(reference.annualPercent),
                contributed: whole(last.contributed),
                low: approx(last.range[0]),
                high: approx(last.range[1]),
              })}
            </Text>
          )}

          <div className="flex flex-col gap-1 border-t border-border pt-4">
            <Text>
              {data.monthlyInflowEur > 0
                ? t('analysis.projection.basis', {
                    base: whole(data.baseValueEur),
                    monthly: whole(data.monthlyInflowEur),
                  })
                : t('analysis.projection.basisNoMonthly', { base: whole(data.baseValueEur) })}{' '}
              {data.monthlyInflowEur <= 0 && !idlePlan && createPlanLink}
            </Text>
            {data.monthlyInflowEur <= 0 && idlePlanNote}
            <Text type="supporting" color="secondary">{t('analysis.projection.scope')}</Text>
          </div>

          {detectedBanner}

          <Collapsible
            defaultIsOpen={false}
            trigger={<Text weight="medium">{t('analysis.projection.howTitle')}</Text>}
          >
            <div className="flex flex-col gap-4 pb-1">
              <Text color="secondary">{t('analysis.projection.howBody')}</Text>
              <MetadataList columns={2}>
                {data.scenarios.map((scenario) => (
                  <MetadataListItem key={scenario.key} label={t(`analysis.projection.scenarios.${scenario.key}`)}>
                    {t('analysis.projection.scenarioValue', {
                      amount: approx(scenario.points[scenario.points.length - 1]?.valueEur ?? 0),
                      rate: rate(scenario.annualPercent),
                    })}
                  </MetadataListItem>
                ))}
              </MetadataList>
            </div>
          </Collapsible>
        </div>
      </Card>

      <Card padding={5}>
        <CardHeader
          title={t('analysis.projection.chartTitle')}
          hint={view === 'allocation' ? t('analysis.projection.allocationHint') : undefined}
          actions={
            <SegmentedControl
              label={t('analysis.projection.viewLabel')}
              value={view}
              onChange={(value) => setView(value as 'wealth' | 'allocation')}
              size="sm"
            >
              <SegmentedControlItem value="wealth" label={t('analysis.projection.views.wealth')} />
              <SegmentedControlItem value="allocation" label={t('analysis.projection.views.allocation')} />
            </SegmentedControl>
          }
        />

        {view === 'allocation' ? (
          <AllocationTrajectory allocation={data.allocation} />
        ) : (
          <div className="flex flex-col gap-4">
            <ChartContainer config={config} className="aspect-auto h-[260px] w-full sm:h-[320px]">
              {/* 20 px on the right: the last year's label is centred on the chart's edge. */}
              <ComposedChart data={rows} margin={{ left: 0, right: 20, top: 8, bottom: 0 }}>
                <CartesianGrid vertical={false} strokeDasharray="3 3" />
                <XAxis
                  dataKey="date"
                  {...AXIS_PROPS}
                  ticks={yearTicks(rows, years)}
                  interval={0}
                  tickFormatter={(value: string) => value.slice(0, 4)}
                />
                <YAxis
                  {...AXIS_PROPS_FLUSH}
                  width={yWidth}
                  domain={[0, yTicks[yTicks.length - 1]]}
                  ticks={yTicks}
                  tickFormatter={money.tick}
                />
                <ChartTooltip content={<ProjectionTooltip />} />
                <Area dataKey="range" stroke="none" fill={RANGE_COLOR} fillOpacity={0.35} dot={false} />
                <Line
                  dataKey="contributed"
                  stroke={CONTRIBUTED_COLOR}
                  strokeWidth={1.5}
                  strokeDasharray="4 4"
                  dot={false}
                />
                {customRate != null && (
                  <Line dataKey="custom" stroke={CUSTOM_COLOR} strokeWidth={2} strokeDasharray="6 3" dot={false} />
                )}
                <Line dataKey="reference" stroke={REFERENCE_COLOR} strokeWidth={2} dot={false} />
              </ComposedChart>
            </ChartContainer>

            {/* Named in words beside each mark: the curve, the spread and the floor are three
                different kinds of line, and colour alone would not tell them apart. */}
            <ul className="flex flex-wrap gap-x-5 gap-y-1.5">
              {reference && (
                <li className="flex items-center gap-2">
                  <LineSwatch color={REFERENCE_COLOR} />
                  <Text type="supporting">
                    {t('analysis.projection.referenceLegend', { rate: rate(reference.annualPercent) })}
                  </Text>
                </li>
              )}
              {rates.length > 1 && (
                <li className="flex items-center gap-2">
                  <RangeSwatch />
                  <Text type="supporting">
                    {t('analysis.projection.rangeLegend', {
                      low: rate(Math.min(...rates)),
                      high: rate(Math.max(...rates)),
                    })}
                  </Text>
                </li>
              )}
              {customRate != null && (
                <li className="flex items-center gap-2">
                  <LineSwatch color={CUSTOM_COLOR} isDashed />
                  <Text type="supporting">{t('analysis.projection.customLegend', { rate: rate(customRate) })}</Text>
                </li>
              )}
              <li className="flex items-center gap-2">
                <LineSwatch color={CONTRIBUTED_COLOR} isDashed />
                <Text type="supporting">{t('analysis.projection.contributed')}</Text>
              </li>
            </ul>

            <div className="flex flex-col gap-3 border-t border-border pt-4 sm:flex-row sm:items-end sm:gap-4">
              {/* The whole width on a phone, where an 11rem field would fold its own label. */}
              <div className="w-full sm:w-52 sm:shrink-0">
                <TextInput
                  label={t('analysis.projection.customRateLabel')}
                  description={t('analysis.projection.customRateUnit')}
                  value={customRateRaw}
                  onChange={setCustomRateRaw}
                  inputMode="decimal"
                  hasClear
                  width="100%"
                  status={
                    customRateRaw.trim() !== '' && customRate == null
                      ? { type: 'error', message: t('analysis.projection.customRateInvalid') }
                      : undefined
                  }
                />
              </div>
              {/* Nothing beside an unreadable entry: the field's own message says what is wrong. */}
              {customRate != null && customFinal != null && last ? (
                <Text color="secondary" className="sm:pb-1.5">
                  {t('analysis.projection.customRateResult', {
                    years,
                    amount: approx(customFinal),
                    gains: approx(Math.max(0, customFinal - last.contributed)),
                  })}
                </Text>
              ) : customRateRaw.trim() === '' ? (
                <Text color="secondary" className="sm:pb-1.5">{t('analysis.projection.customRateHint')}</Text>
              ) : null}
            </div>
          </div>
        )}
      </Card>
    </div>
  )
}
