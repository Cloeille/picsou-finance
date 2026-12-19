import { useId, useMemo, useState } from 'react'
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
import { projectionMoneyAxis, projectionYearTicks } from './projection-axis'
import { ProjectionTooltipFrame, ProjectionTooltipLine } from './ProjectionTooltipFrame'
import { useProjection, useProjectionDateLabel } from '@/features/analysis/hooks'
import { useGoals } from '@/features/goals/hooks'
import { planStatus } from '@/pages/goals/plan-math'
import { useMoney } from '@/hooks/use-money'
import { formatDate, formatPercent, toLocalIsoDate } from '@/lib/utils'
import { AXIS_PROPS, ticksWidth } from '@/lib/chart-axis'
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
 * spread around it. The curve takes the ramp's deepest green; its range a lighter step of the same
 * ramp, as a wash with a fine edge on each side (the deepest green washed out read as grey, as the
 * payments do); the payments are a grey area under them, so the gap between the grey and the curve
 * reads as the gain. The member's own rate is drawn in ink, so it never reads as a scenario.
 */
const GREEN = 'var(--chart-1)'
const RANGE_GREEN = 'var(--chart-3)'
const CONTRIBUTED_COLOR = 'var(--muted-foreground)'
const CUSTOM_COLOR = 'var(--foreground)'
/** Room for the first year's label, centred on the plot's left edge. */
const LEFT_MARGIN = 16
/** The payments' grey wash: enough to read as ground under the curve, not as a second series. */
const CONTRIBUTED_WASH = 0.1
/** The fine line along each edge of an area, so its outline holds where the wash is faint. */
const EDGE_OPACITY = 0.5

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
  return (
    <ProjectionTooltipFrame label={dateLabel(String(label))}>
      <ProjectionTooltipLine swatch={<LineSwatch color={GREEN} />} name={t('analysis.projection.series.reference')} value={approx(row.reference)} />
      <ProjectionTooltipLine
        swatch={<AreaSwatch color={RANGE_GREEN} />}
        name={t('analysis.projection.series.range')}
        value={t('analysis.projection.rangeValue', { low: approx(row.range[0]), high: approx(row.range[1]) })}
      />
      {row.custom != null && (
        <ProjectionTooltipLine swatch={<LineSwatch color={CUSTOM_COLOR} isDashed />} name={t('analysis.projection.series.custom')} value={approx(row.custom)} />
      )}
      <ProjectionTooltipLine swatch={<AreaSwatch color={CONTRIBUTED_COLOR} wash={CONTRIBUTED_WASH} />} name={t('analysis.projection.contributed')} value={whole(row.contributed)} />
    </ProjectionTooltipFrame>
  )
}

function LineSwatch({ color, isDashed = false }: { color: string; isDashed?: boolean }) {
  return (
    <svg width="16" height="8" aria-hidden="true" className="shrink-0">
      <line x1="0" y1="4" x2="16" y2="4" stroke={color} strokeWidth="2" strokeDasharray={isDashed ? '4 3' : undefined} />
    </svg>
  )
}

/**
 * An area's mark: its wash with the edge it is drawn with, as on the chart. The range's wash is
 * the theme's area opacity, as the value charts' (lighter on the dark card, where a light green
 * at the same opacity glares).
 */
function AreaSwatch({ color, wash }: { color: string; wash?: number }) {
  return (
    <svg width="12" height="12" aria-hidden="true" className="shrink-0">
      <rect
        x="0.5"
        y="0.5"
        width="11"
        height="11"
        rx="2.5"
        fill={color}
        fillOpacity={wash}
        className={wash == null ? '[fill-opacity:var(--chart-area-opacity)]' : undefined}
        stroke={color}
        strokeOpacity={EDGE_OPACITY}
      />
    </svg>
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

  const yAxis = useMemo(
    () => projectionMoneyAxis(Math.max(0, ...rows.flatMap((row) => [row.range[1], row.custom ?? 0]))),
    [rows],
  )
  // Its own gradient id: the range's wash takes the theme's opacity through a stop, which an
  // area's fill-opacity attribute cannot read from CSS.
  const washId = `projection-wash-${useId().replace(/:/g, '')}`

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
    reference: { label: t('analysis.projection.series.reference'), color: GREEN },
    range: { label: t('analysis.projection.series.range'), color: RANGE_GREEN },
    contributed: { label: t('analysis.projection.contributed'), color: CONTRIBUTED_COLOR },
    custom: { label: t('analysis.projection.series.custom'), color: CUSTOM_COLOR },
  } satisfies ChartConfig

  const customFinal = last?.custom
  const yWidth = ticksWidth(yAxis.ticks, money.tick)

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
            {/* Named over the plot, as on the value charts: the curve, the range and the payments
                are three kinds of mark, and colour alone would not tell them apart. The rates are
                said once, in the sentence above, but for the range's, which only this names. */}
            <ul className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
              <li className="inline-flex items-center gap-1.5">
                <LineSwatch color={GREEN} />
                {t('analysis.projection.series.reference')}
              </li>
              {rates.length > 1 && (
                <li className="inline-flex items-center gap-1.5">
                  <AreaSwatch color={RANGE_GREEN} />
                  {t('analysis.projection.rangeLegend', {
                    low: rate(Math.min(...rates)),
                    high: rate(Math.max(...rates)),
                  })}
                </li>
              )}
              {customRate != null && (
                <li className="inline-flex items-center gap-1.5">
                  <LineSwatch color={CUSTOM_COLOR} isDashed />
                  {t('analysis.projection.series.custom')}
                </li>
              )}
              <li className="inline-flex items-center gap-1.5">
                <AreaSwatch color={CONTRIBUTED_COLOR} wash={CONTRIBUTED_WASH} />
                {t('analysis.projection.contributed')}
              </li>
            </ul>

            <ChartContainer config={config} className="aspect-auto h-[260px] w-full sm:h-[320px]">
              <ComposedChart data={rows} margin={{ left: LEFT_MARGIN, right: 0, top: 8, bottom: 0 }}>
                <defs>
                  <linearGradient id={washId} x1="0" y1="0" x2="0" y2="1">
                    <stop offset="0" stopColor={RANGE_GREEN} className="[stop-opacity:var(--chart-area-opacity)]" />
                    <stop offset="1" stopColor={RANGE_GREEN} className="[stop-opacity:var(--chart-area-opacity)]" />
                  </linearGradient>
                </defs>
                <CartesianGrid vertical={false} stroke="var(--border)" />
                <XAxis
                  dataKey="date"
                  {...AXIS_PROPS}
                  ticks={projectionYearTicks(rows.map((row) => row.date))}
                  interval={0}
                  tickFormatter={(value: string) => value.slice(0, 4)}
                />
                {/* On the right, where the eye ends a line, as on every value chart. */}
                <YAxis
                  orientation="right"
                  {...AXIS_PROPS}
                  width={yWidth}
                  domain={[0, yAxis.max]}
                  ticks={yAxis.ticks}
                  tickFormatter={money.tick}
                />
                <ChartTooltip cursor={{ stroke: 'var(--border)' }} content={<ProjectionTooltip />} />
                <Area
                  type="monotone"
                  dataKey="contributed"
                  stroke={CONTRIBUTED_COLOR}
                  strokeOpacity={EDGE_OPACITY}
                  strokeWidth={1}
                  fill={CONTRIBUTED_COLOR}
                  fillOpacity={CONTRIBUTED_WASH}
                  dot={false}
                  activeDot={false}
                />
                <Area
                  type="monotone"
                  dataKey="range"
                  stroke={RANGE_GREEN}
                  strokeOpacity={EDGE_OPACITY}
                  strokeWidth={1}
                  fill={`url(#${washId})`}
                  dot={false}
                  activeDot={false}
                />
                {customRate != null && (
                  <Line type="monotone" dataKey="custom" stroke={CUSTOM_COLOR} strokeWidth={2} strokeDasharray="6 4" dot={false} activeDot={{ r: 4 }} />
                )}
                <Line
                  type="monotone"
                  dataKey="reference"
                  stroke={GREEN}
                  strokeWidth={2}
                  dot={false}
                  activeDot={{ r: 4 }}
                />
              </ComposedChart>
            </ChartContainer>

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
