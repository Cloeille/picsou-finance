import { useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Area, AreaChart, CartesianGrid, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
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

interface ValueChartProps {
  points: readonly { t: number; total: number }[]
  /** Name of the plotted amount ("Net worth", "Total"...), read in the tooltip. */
  label: string
  /** A dashed line at `t` (epoch ms) named above the plot: "Today" on a loan's schedule. */
  marker?: { t: number; label: string }
}

// Recharts clones the tooltip content with its own props, `label` (the hovered x) among them:
// the series name takes another prop, or the hovered time stamp would replace it.
export function ValueTooltip({ active, payload, seriesName, locale }: {
  active?: boolean
  payload?: { value?: number; payload?: { t: number } }[]
  seriesName: string
  locale: string
}) {
  // Subscribes for itself, so a tooltip open when the privacy eye flips redraws masked.
  const money = useMoney()
  const point = payload?.[0]
  if (!active || point?.value == null || !point.payload) return null
  // In the member's date format, as every other date of the app.
  const day = formatDate(toLocalIsoDate(new Date(point.payload.t)), locale)
  return (
    <div className="rounded-xl bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10">
      <div className="mb-1 font-medium">{day}</div>
      <div className="flex items-center gap-3">
        <span className="text-muted-foreground">{seriesName}</span>
        <span className="ml-auto font-medium tabular-nums">{money.amount(point.value)}</span>
      </div>
    </div>
  )
}

/**
 * One amount over time, as on the home page and the accounts page: a single green area, since
 * the figure above it is one amount too. Its axes are drawn for reading rather than from the samples:
 * round amounts on the right, where the eye ends a line, and calendar labels on a time scale,
 * so two weeks take half the width of a month, as many as the chart's own width holds.
 */
export function ValueChart({ points, label, marker }: ValueChartProps) {
  const { i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // The chart's own width, not the screen's: the same screen gives it 650 px on a tablet and
  // 330 px beside the menu, and the X labels are thinned to fit.
  const [width, setWidth] = useState(0)
  // Its own gradient id: two charts on one page would otherwise share, and fight over, one.
  const fillId = `value-fill-${useId().replace(/:/g, '')}`

  const yTicks = useMemo(() => fittedYTicks(points.map((p) => p.total)), [points])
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
      xTicks: calendarTicks(t0, t1, plotWidth, unit),
      xFormat: (t: number) => calendarTickLabel(t, unit, locale),
      markerAnchor: marker ? markerAnchor(marker.t, t0, t1, plotWidth) : 'middle',
    }
  }, [points, yTicks, yFormat, width, locale, marker])

  return (
    // 220 px: the home page's placeholder for the chart takes the same height.
    <div className="h-[220px] w-full">
      <ResponsiveContainer width="100%" height="100%" onResize={(w) => setWidth(w)}>
        <AreaChart
          data={points as { t: number; total: number }[]}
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
            content={<ValueTooltip seriesName={label} locale={locale} />}
          />
          {/* A new period draws its curve afresh: Recharts would otherwise morph the old points
              into the new ones by index, and two monthly points stretched over a year read as
              a fall that never happened. A new mode on the same dates keeps the morph. */}
          <Area
            key={`${points[0]?.t ?? 0}-${points.length}`}
            type="monotone"
            dataKey="total"
            stroke="var(--chart-1)"
            strokeWidth={2}
            fill={`url(#${fillId})`}
            dot={false}
            activeDot={{ r: 4 }}
          />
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
        </AreaChart>
      </ResponsiveContainer>
    </div>
  )
}
