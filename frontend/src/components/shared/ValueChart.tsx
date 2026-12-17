import { useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Area, CartesianGrid, ComposedChart, Line, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
import { useMoney } from '@/hooks/use-money'
import {
  AXIS_PROPS,
  calendarTickLabel,
  calendarTicks,
  calendarUnit,
  fittedTickFormatter,
  fittedYTicks,
  markerAnchor,
  ticksWidth,
} from '@/lib/chart-axis'
import { formatDate, localeFromLanguage, toLocalIsoDate } from '@/lib/utils'

/** Space Recharts leaves on either side of the plot, so the end labels are not clipped. */
const SIDE_MARGIN = 4
/** Room above the plot for a marker's label, which sits over its line rather than across the curve. */
const MARKER_MARGIN = 24

/**
 * One date's amounts. `total` is null where the amount is not known yet, a loan's future, and
 * `plan` is the comparison drawn dashed, when the chart has one.
 */
export interface ValuePoint {
  t: number
  total: number | null
  plan?: number | null
}

interface ValueChartProps {
  points: readonly ValuePoint[]
  /** Name of the plotted amount ("Net worth", "Total"...), read in the tooltip. */
  label: string
  /** A dashed line at `t` (epoch ms) named above the plot: "Today" on a loan's schedule. */
  marker?: { t: number; label: string }
  /**
   * The name of a second amount, drawn as a grey dashed line: what a loan to a relative should
   * have come down to, against what it did. The two are then named in a legend over the plot.
   */
  planLabel?: string
  /** Steps from one point to the next instead of smooth lines: a balance moves on its dates only. */
  stepped?: boolean
}

type TooltipEntry = { dataKey?: unknown; value?: number | null; payload?: ValuePoint }

// Recharts clones the tooltip content with its own props, `label` (the hovered x) among them:
// the series name takes another prop, or the hovered time stamp would replace it.
export function ValueTooltip({ active, payload, seriesName, planName, locale, withTime }: {
  active?: boolean
  payload?: TooltipEntry[]
  seriesName: string
  /** The dashed amount's name; its row shows only with it. */
  planName?: string
  locale: string
  /** The hour too, for a curve over a day, where every point shares one date. */
  withTime?: boolean
}) {
  // Subscribes for itself, so a tooltip open when the privacy eye flips redraws masked.
  const money = useMoney()
  // One entry a series: the amount's, and the plan's when there is one. A date past the amount's
  // last (a loan's future) has the plan's alone.
  const amount = payload?.find((entry) => entry.dataKey !== 'plan')
  const plan = planName ? payload?.find((entry) => entry.dataKey === 'plan') : undefined
  const datum = (amount ?? plan)?.payload
  if (!active || !datum || (amount?.value == null && plan?.value == null)) return null
  // In the member's date format, as every other date of the app.
  const day = formatDate(toLocalIsoDate(new Date(datum.t)), locale)
    + (withTime ? ` ${new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(datum.t)}` : '')
  const rows = [
    amount?.value != null ? { name: seriesName, value: amount.value } : null,
    plan?.value != null ? { name: planName!, value: plan.value } : null,
  ].filter((row) => row != null)
  return (
    <div className="rounded-xl bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10">
      <div className="mb-1 font-medium">{day}</div>
      {rows.map((row) => (
        <div key={row.name} className="flex items-center gap-3">
          <span className="text-muted-foreground">{row.name}</span>
          <span className="ml-auto font-medium tabular-nums">{money.amount(row.value)}</span>
        </div>
      ))}
    </div>
  )
}

/** A series' stroke beside its name: solid for the amount, dashed for the plan. */
function LegendSwatch({ dashed }: { dashed?: boolean }) {
  return (
    <svg width="16" height="8" aria-hidden="true" className="shrink-0">
      <line
        x1="0"
        y1="4"
        x2="16"
        y2="4"
        stroke={dashed ? 'var(--muted-foreground)' : 'var(--chart-1)'}
        strokeWidth="2"
        strokeDasharray={dashed ? '4 3' : undefined}
      />
    </svg>
  )
}

/**
 * One amount over time, as on the home page and the accounts page: a single green area, since
 * the figure above it is one amount too; a plan to read it against, when there is one, is a grey
 * dashed line named with it. Its axes are drawn for reading rather than from the samples:
 * round amounts on the right, where the eye ends a line, and calendar labels on a time scale,
 * so two weeks take half the width of a month, as many as the chart's own width holds.
 */
export function ValueChart({ points, label, marker, planLabel, stepped }: ValueChartProps) {
  const { i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // The chart's own width, not the screen's: the same screen gives it 650 px on a tablet and
  // 330 px beside the menu, and the X labels are thinned to fit.
  const [width, setWidth] = useState(0)
  // Its own gradient id: two charts on one page would otherwise share, and fight over, one.
  const fillId = `value-fill-${useId().replace(/:/g, '')}`

  // Round amounts over both lines: the plan may start above what was lent and end below it.
  const yTicks = useMemo(
    () => fittedYTicks(points.flatMap((p) => [p.total, planLabel ? p.plan : null].filter((v) => v != null))),
    [points, planLabel],
  )
  // Bound on its own, from the masked formatter: privacy mode hides the axis like every figure.
  const yFormat = useMemo(() => fittedTickFormatter(yTicks, money), [yTicks, money])

  const axis = useMemo(() => {
    const yWidth = ticksWidth(yTicks, yFormat)
    const t0 = points[0]?.t ?? 0
    const t1 = points.at(-1)?.t ?? 0
    const unit = calendarUnit(t0, t1)
    const plotWidth = width > 0 ? width - yWidth - 2 * SIDE_MARGIN : 0
    return {
      yWidth,
      unit,
      // None until the chart has measured itself: every boundary at once, a day's 24 hours
      // among them, would overlap for the first frame.
      xTicks: plotWidth > 0 ? calendarTicks(t0, t1, plotWidth, unit) : [],
      xFormat: (t: number) => calendarTickLabel(t, unit, locale),
      markerAnchor: marker ? markerAnchor(marker.t, t0, t1, plotWidth) : 'middle',
    }
  }, [points, yTicks, yFormat, width, locale, marker])

  const chart = (
    // 220 px: the home page's placeholder for the chart takes the same height.
    <div className="h-[220px] w-full">
      <ResponsiveContainer width="100%" height="100%" onResize={(w) => setWidth(w)}>
        <ComposedChart
          data={points as ValuePoint[]}
          margin={{ top: marker ? MARKER_MARGIN : 8, right: SIDE_MARGIN, bottom: 0, left: SIDE_MARGIN }}
        >
          <defs>
            <linearGradient id={fillId} x1="0" y1="0" x2="0" y2="1">
              <stop offset="5%" stopColor="var(--chart-1)" className="[stop-opacity:var(--chart-area-opacity)]" />
              <stop offset="95%" stopColor="var(--chart-1)" stopOpacity={0.04} />
            </linearGradient>
          </defs>
          <CartesianGrid vertical={false} stroke="var(--border)" />
          <XAxis
            dataKey="t"
            type="number"
            scale="time"
            domain={['dataMin', 'dataMax']}
            ticks={axis.xTicks}
            interval={0}
            tickFormatter={axis.xFormat}
            {...AXIS_PROPS}
            tick={{ fill: 'var(--muted-foreground)', fontSize: 12 }}
          />
          <YAxis
            orientation="right"
            domain={[yTicks[0], yTicks[yTicks.length - 1]]}
            ticks={yTicks}
            tickFormatter={yFormat}
            width={axis.yWidth}
            {...AXIS_PROPS}
            tick={{ fill: 'var(--muted-foreground)', fontSize: 12 }}
          />
          <Tooltip
            cursor={{ stroke: 'var(--border)' }}
            content={<ValueTooltip seriesName={label} planName={planLabel} locale={locale} withTime={axis.unit === 'hour'} />}
          />
          {/* A new period draws its curve afresh: Recharts would otherwise morph the old points
              into the new ones by index, and two monthly points stretched over a year read as
              a fall that never happened. A new mode on the same dates keeps the morph. */}
          <Area
            key={`${points[0]?.t ?? 0}-${points.length}`}
            type={stepped ? 'stepAfter' : 'monotone'}
            dataKey="total"
            stroke="var(--chart-1)"
            strokeWidth={2}
            fill={`url(#${fillId})`}
            dot={false}
            activeDot={{ r: 4 }}
          />
          {planLabel && (
            // Stepped with the amount: a plan's capital drops on each instalment too, and a smooth
            // line kinked wherever a date fell between two instalments.
            <Line
              type={stepped ? 'stepAfter' : 'monotone'}
              dataKey="plan"
              stroke="var(--muted-foreground)"
              strokeWidth={2}
              strokeDasharray="5 5"
              dot={false}
              activeDot={{ r: 4 }}
            />
          )}
          {marker && (
            <ReferenceLine
              x={marker.t}
              stroke="var(--muted-foreground)"
              strokeDasharray="4 4"
              // Drawn by hand: Recharts' "top" label is centred on the line and was cut in half by
              // the card when the line stood near an end of the plot.
              label={({ viewBox }: { viewBox?: { x?: number; y?: number } }) => (
                <text
                  x={viewBox?.x ?? 0}
                  y={(viewBox?.y ?? 0) - 8}
                  textAnchor={axis.markerAnchor}
                  fill="var(--muted-foreground)"
                  fontSize={12}
                >
                  {marker.label}
                </text>
              )}
            />
          )}
        </ComposedChart>
      </ResponsiveContainer>
    </div>
  )

  if (!planLabel) return chart
  // Two lines need their names, never told apart by colour alone: a legend over the plot.
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
        <span className="inline-flex items-center gap-1.5"><LegendSwatch />{label}</span>
        <span className="inline-flex items-center gap-1.5"><LegendSwatch dashed />{planLabel}</span>
      </div>
      {chart}
    </div>
  )
}
