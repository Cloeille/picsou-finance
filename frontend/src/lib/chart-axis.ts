import { getNiceTickValues } from 'recharts'
import type { MoneyFormatter } from '@/lib/money'

/** Spread into every `<XAxis>`/`<YAxis>`: no tick line, no axis line, 8px between ticks and labels. */
export const AXIS_PROPS = { tickLine: false, axisLine: false, tickMargin: 8 } as const

/** `AXIS_PROPS` without the tick margin, for the few axes that keep Recharts' default. */
export const AXIS_PROPS_FLUSH = { tickLine: false, axisLine: false } as const

/**
 * Upper bound of one tick glyph's advance at the charts' `text-xs` (12px Picsou Text). Its
 * figures are Libre Franklin's, up to 8.3px wide at weight 500; letters, spaces and separators
 * are narrower, so a label never outgrows its length times this.
 */
const TICK_CHAR_PX = 8.5

/** Share of the plotted span left empty above and below the curve on a fitted axis. */
const FIT_PADDING = 0.1

/**
 * Below this a spread, or a flat value, is float noise rather than money: half a cent. Fitting
 * to it would draw ticks closer than any label can tell apart.
 */
const MIN_SPAN = 0.005

/** Smallest and largest finite value, or `[0, 0]` when there is none. */
function extent(values: Iterable<number>): [number, number] {
  let min = Infinity
  let max = -Infinity
  for (const v of values) {
    if (!Number.isFinite(v)) continue
    if (v < min) min = v
    if (v > max) max = v
  }
  return min > max ? [0, 0] : [min, max]
}

/**
 * Ticks of a Y axis fitted to the plotted values rather than anchored at zero, so a portfolio
 * moving between 56 500 and 57 500 fills the chart instead of drawing a flat line at the top.
 *
 * The span is padded by {@link FIT_PADDING} on each side (a flat series by 1% of its value, and
 * a spread under {@link MIN_SPAN} counts as flat; a value under a cent as zero), then widened to Recharts' nice ticks (5 ticks, adaptive steps), so the first and last ticks
 * are the axis bounds. The padding never crosses zero: a series that is never negative keeps a
 * zero floor once it comes close to it, and one that is never positive a zero ceiling.
 *
 * Pass the result as `ticks`, and its first and last entries as `domain`.
 */
export function fittedYTicks(values: Iterable<number>): number[] {
  const [min, max] = extent(values)
  const pad = max - min >= MIN_SPAN
    ? (max - min) * FIT_PADDING
    : Math.abs(max) >= MIN_SPAN * 2 ? Math.abs(max) * 0.01 : 1
  const low = min >= 0 ? Math.max(0, min - pad) : min - pad
  const high = max <= 0 ? Math.min(0, max + pad) : max + pad
  return getNiceTickValues([low, high], 5, true, 'adaptive')
}

/**
 * The Y tick formatter of an axis drawing `ticks`: `money.tick`, unless two adjacent ticks would
 * read the same, as 56 500 and 56 501 do in `56,5 k €`. It then spells the amounts out in full,
 * with as many fraction digits as the smallest step needs.
 *
 * Hand the result to both `tickFormatter` and {@link ticksWidth}, so the width is measured on the
 * labels the axis draws. A masked axis keeps `money.tick`'s mask.
 */
export function fittedTickFormatter(
  ticks: readonly number[],
  money: Pick<MoneyFormatter, 'hidden' | 'tick' | 'amount'>,
): (value: number) => string {
  if (money.hidden) return money.tick
  let step = Infinity
  let collides = false
  for (let i = 1; i < ticks.length; i++) {
    const gap = Math.abs(ticks[i] - ticks[i - 1])
    if (gap === 0) continue
    step = Math.min(step, gap)
    if (money.tick(ticks[i]) === money.tick(ticks[i - 1])) collides = true
  }
  if (!collides) return money.tick
  const digits = Math.min(6, Math.max(0, Math.ceil(-Math.log10(step) - 1e-9)))
  return (value) => money.amount(value, undefined, { maximumFractionDigits: digits })
}

/**
 * Width of a Y axis drawing `ticks`, sized for the longest label.
 *
 * `format` must be the formatter handed to the axis (see {@link fittedTickFormatter}), so a
 * masked axis is sized for the mask.
 *
 * `tickSize` is reserved even under `tickLine={false}`: Recharts still offsets the tick text by
 * it (6px by default), so leaving it out clips the label's first glyph.
 */
export function ticksWidth(
  ticks: readonly number[],
  format: (value: number) => string,
  tickMargin: number = AXIS_PROPS.tickMargin,
  tickSize = 6,
): number {
  const longest = Math.max(...ticks.map((v) => format(v).length))
  return Math.ceil(longest * TICK_CHAR_PX) + tickMargin + tickSize
}

/**
 * Width of a default `<YAxis>` (no `domain`, no `ticks`) that fits its longest tick label.
 *
 * Recharts picks "nice" ticks that need not match any plotted value: PnL spanning -1 to 10 000
 * gets -3 500 and 10 500 ticks. The ticks are therefore generated the way a default `<YAxis>`
 * does (domain `[0, 'auto']` widened to the data, 5 ticks, adaptive steps) and each is measured.
 * An axis fitted with {@link fittedYTicks} measures its own ticks with {@link ticksWidth}.
 */
export function yAxisWidth(
  values: Iterable<number>,
  format: (value: number) => string,
  tickMargin: number = AXIS_PROPS.tickMargin,
  tickSize = 6,
): number {
  const [min, max] = extent(values)
  const domain: [number, number] = max < 0 ? [min, max] : [Math.min(0, min), max]
  return ticksWidth(getNiceTickValues(domain, 5, true, 'adaptive'), format, tickMargin, tickSize)
}

/**
 * Calendar step of a time axis: whole hours, midnights, Mondays, first days of months, or New
 * Year's Days. Hours and days serve a security's quote over a day or a week; an account's
 * history spans a month at least.
 */
export type CalendarUnit = 'hour' | 'day' | 'week' | 'month' | 'year'

/**
 * Width a label of each unit takes at the charts' `text-xs`, gap to its neighbour included. A
 * month is at most five glyphs ("févr.", "sept.", "März"), a year four figures, a week or a day
 * a day and a short month ("28 déc.", "Dec 28"), an hour five ("14:00", "02 PM" in English).
 */
const CALENDAR_LABEL_SLOT: Record<CalendarUnit, number> = { hour: 52, day: 60, week: 60, month: 48, year: 48 }

/** The unit that labels a span of `t0`..`t1` (epoch ms) without crowding or emptying the axis. */
export function calendarUnit(t0: number, t1: number): CalendarUnit {
  const days = (t1 - t0) / 86_400_000
  // A day's quotes: a Monday or a midnight would leave a single label, or none.
  if (days <= 2) return 'hour'
  // A week: one label a day, where Mondays would give one.
  if (days <= 10) return 'day'
  if (days <= 45) return 'week'
  // Past about eighteen months, a label per month no longer fits beside the menu.
  return days > 540 ? 'year' : 'month'
}

/** Every boundary of `unit` between `t0` and `t1` inclusive, in local time. */
function calendarBoundaries(t0: number, t1: number, unit: CalendarUnit): number[] {
  const start = new Date(t0)
  const next = (d: Date) =>
    unit === 'year' ? new Date(d.getFullYear() + 1, 0, 1)
      : unit === 'month' ? new Date(d.getFullYear(), d.getMonth() + 1, 1)
        : unit === 'week' ? new Date(d.getFullYear(), d.getMonth(), d.getDate() + 7)
          : unit === 'day' ? new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1)
            // By the clock, not by adding an hour of milliseconds: the local hours stay whole
            // across a change of summer time.
            : new Date(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours() + 1)
  let cur =
    unit === 'year' ? new Date(start.getFullYear(), 0, 1)
      : unit === 'month' ? new Date(start.getFullYear(), start.getMonth(), 1)
        // The first Monday on or after t0: getDay() is 0 on Sunday.
        : unit === 'week' ? new Date(start.getFullYear(), start.getMonth(), start.getDate() + ((8 - start.getDay()) % 7))
          : unit === 'day' ? new Date(start.getFullYear(), start.getMonth(), start.getDate())
            : new Date(start.getFullYear(), start.getMonth(), start.getDate(), start.getHours())
  const ticks: number[] = []
  for (; cur.getTime() <= t1; cur = next(cur)) {
    if (cur.getTime() >= t0) ticks.push(cur.getTime())
  }
  return ticks
}

/**
 * X ticks of a time axis drawn `plotWidth` pixels wide over `t0`..`t1`: calendar boundaries
 * rather than samples, since snapshots are irregular (monthly, then daily) and a label on the
 * first sample of a month drifts by however late it was taken.
 *
 * A label is centred on its tick, so a boundary closer than half a label to either end of the
 * plot is dropped: it would spill out of the card or into the Y labels. What is left is thinned
 * to what the width holds, keeping the latest boundary, which matters most; months keep January
 * instead when there is one, so they fall on the quarters or every other month from it and the
 * year its label names (« 2027 ») stays on the axis.
 */
export function calendarTicks(
  t0: number,
  t1: number,
  plotWidth: number,
  unit: CalendarUnit = calendarUnit(t0, t1),
): number[] {
  if (!(t1 > t0)) return []
  const slot = CALENDAR_LABEL_SLOT[unit]
  // Before the chart has measured itself, keep every boundary rather than guess.
  const fits = (t: number) => {
    if (plotWidth <= 0) return true
    const x = ((t - t0) / (t1 - t0)) * plotWidth
    return x >= slot / 2 - 8 && x <= plotWidth - slot / 2 + 8
  }
  const ticks = calendarBoundaries(t0, t1, unit).filter(fits)
  const max = plotWidth > 0 ? Math.max(2, Math.floor(plotWidth / slot)) : ticks.length
  const every = Math.ceil(ticks.length / max)
  if (every <= 1) return ticks
  const january = unit === 'month' ? ticks.map((t) => new Date(t).getMonth()).lastIndexOf(0) : -1
  const anchor = january >= 0 ? january : ticks.length - 1
  return ticks.filter((_, i) => Math.abs(anchor - i) % every === 0)
}

/**
 * The unit and ticks of a time axis `plotWidth` pixels wide: {@link calendarUnit}'s, unless a span
 * just past eighteen months leaves its year labels at one or two. A goal's nineteen months were
 * labelled « 2027 » alone; months, thinned to the width, label them every other month, January
 * reading its year ({@link calendarTickLabel}).
 */
export function calendarAxis(t0: number, t1: number, plotWidth: number): { unit: CalendarUnit; ticks: number[] } {
  const unit = calendarUnit(t0, t1)
  const ticks = calendarTicks(t0, t1, plotWidth, unit)
  if (unit !== 'year' || ticks.length >= 3) return { unit, ticks }
  return { unit: 'month', ticks: calendarTicks(t0, t1, plotWidth, 'month') }
}

/**
 * Label of a tick from {@link calendarTicks}, in `locale`. A month tick on January reads its year,
 * so an axis that crosses one says which year each side is in.
 */
export function calendarTickLabel(t: number, unit: CalendarUnit, locale: string): string {
  const d = new Date(t)
  if (unit === 'year' || (unit === 'month' && d.getMonth() === 0)) return String(d.getFullYear())
  const opts: Intl.DateTimeFormatOptions =
    unit === 'hour' ? { hour: '2-digit', minute: '2-digit' }
      : unit === 'month' ? { month: 'short' }
        : { day: 'numeric', month: 'short' }
  // The day and its month must not break apart in a narrow label.
  return new Intl.DateTimeFormat(locale, opts).format(d).replace(' ', ' ')
}

/**
 * Where a vertical marker's label sits against its line, `t` on a plot `plotWidth` pixels wide
 * over `t0`..`t1`: centred, unless half a label would run past either end of the plot. "Today"
 * on a loan's first or last month was cut in half by the card's edge.
 */
export function markerAnchor(
  t: number,
  t0: number,
  t1: number,
  plotWidth: number,
  labelWidth = 80,
): 'start' | 'middle' | 'end' {
  if (!(t1 > t0) || plotWidth <= 0) return 'middle'
  const x = ((t - t0) / (t1 - t0)) * plotWidth
  if (x < labelWidth / 2) return 'start'
  if (x > plotWidth - labelWidth / 2) return 'end'
  return 'middle'
}
