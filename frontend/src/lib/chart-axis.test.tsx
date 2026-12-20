import { describe, it, expect } from 'vitest'
import { render } from '@testing-library/react'
import { Line, LineChart, YAxis } from 'recharts'
import { AXIS_MASK, makeMoneyFormatter } from './money'
import {
  calendarAxis,
  calendarTickLabel,
  calendarTicks,
  calendarUnit,
  fittedTickFormatter,
  fittedYTicks,
  markerAnchor,
  ticksWidth,
  yAxisWidth,
} from './chart-axis'

const thousandsTwoDecimals = (v: number) => `${(v / 1_000).toFixed(2)}k`
const signedThousands = (v: number) => {
  const abs = Math.abs(v)
  return `${v < 0 ? '-' : ''}${(abs / 1000).toFixed(0)}k`
}
// A PnL formatter of the kind the old accounts chart used: one decimal under 10k, none above.
const pnlTick = (v: number) => {
  const abs = Math.abs(v)
  const formatted = abs >= 1000 ? `${(abs / 1000).toFixed(abs >= 10000 ? 0 : 1)}k` : abs.toFixed(0)
  return `${v < 0 ? '-' : ''}${formatted}`
}

// What Recharts leaves the tick text: the axis width minus `tickMargin` (8) and the default
// `tickSize` (6), which offsets the text even when `tickLine={false}`.
const textRoom = (width: number) => width - 8 - 6
// Widest Picsou Text figure at 12px (Libre Franklin's, 8.3px at weight 500), rounded up: a label
// of figures only is the worst case.
const labelPx = (label: string) => label.length * 8.5

/** The Y tick labels Recharts actually draws for a series, through a default axis. */
function renderedTicks(values: number[], format: (value: number) => string): string[] {
  const { container, unmount } = render(
    <LineChart width={400} height={250} data={values.map((v) => ({ v }))}>
      <YAxis tickLine={false} axisLine={false} tickMargin={8} tickFormatter={format} />
      <Line dataKey="v" isAnimationActive={false} />
    </LineChart>,
  )
  const labels = [...container.querySelectorAll('.recharts-cartesian-axis-tick-value')].map((n) => n.textContent ?? '')
  unmount()
  return labels
}

describe('fittedYTicks', () => {
  it('fits a portfolio moving between 56 500 and 57 500 with room above and below the curve', () => {
    const ticks = fittedYTicks([56_500, 57_500, 57_100])
    expect(ticks).toEqual([56_400, 56_700, 57_000, 57_300, 57_600])
  })

  it('keeps a zero floor when the padding would cross it for a series that is never negative', () => {
    expect(fittedYTicks([1_000, 57_000])[0]).toBe(0)
  })

  it('goes below zero only when a value does', () => {
    const ticks = fittedYTicks([-500, 2_000])
    expect(ticks[0]).toBeLessThan(-500)
    expect(ticks[ticks.length - 1]).toBeGreaterThan(2_000)
  })

  it('keeps a zero ceiling for a series that is never positive', () => {
    const ticks = fittedYTicks([-480, -120])
    expect(ticks[0]).toBeLessThan(-480)
    expect(ticks[ticks.length - 1]).toBeLessThanOrEqual(0)
    expect(ticks[ticks.length - 1]).toBeGreaterThan(-120)
  })

  it('gives a flat series a band around its value', () => {
    const ticks = fittedYTicks([57_000, 57_000])
    expect(ticks[0]).toBeGreaterThan(50_000)
    expect(ticks[0]).toBeLessThan(57_000)
    expect(ticks[ticks.length - 1]).toBeGreaterThan(57_000)
  })

  it('stays usable with no data', () => {
    expect(fittedYTicks([]).length).toBeGreaterThan(0)
  })
})

describe('ticksWidth', () => {
  it('fits the longest tick label it is given', () => {
    expect(textRoom(ticksWidth([56_250, 58_050], thousandsTwoDecimals))).toBeGreaterThanOrEqual(labelPx('58.05k'))
  })
})

describe('yAxisWidth', () => {
  it.each([
    ['PnL barely below zero', [-1, 10_000], pnlTick],
    ['an all-negative PnL', [-480, -120], pnlTick],
    ['an account peaking at 9 600', [2_000, 9_600], thousandsTwoDecimals],
    ['a net worth peaking at 999', [0, 999], (v: number) => v.toFixed(0)],
    ['a deep loss', [-180_000, 40_000], signedThousands],
  ])('fits every tick Recharts draws for %s', (_, values, format) => {
    const ticks = renderedTicks(values, format)
    expect(ticks.length).toBeGreaterThan(0)
    const room = textRoom(yAxisWidth(values, format))
    for (const tick of ticks) expect(room, tick).toBeGreaterThanOrEqual(labelPx(tick))
  })

  it('sizes a masked axis for the mask', () => {
    expect(yAxisWidth([9_600], () => '***')).toBeLessThan(yAxisWidth([9_600], thousandsTwoDecimals))
  })

  it('stays usable with no data', () => {
    expect(textRoom(yAxisWidth([], (v) => v.toFixed(0)))).toBeGreaterThanOrEqual(labelPx('0'))
  })
})

describe('fittedTickFormatter', () => {
  const adjacentLabels = (ticks: number[], locale: string, hidden = false) => {
    const money = makeMoneyFormatter({ hidden, locale })
    return ticks.map(fittedTickFormatter(ticks, money))
  }

  it.each([
    ['fr-FR', [56_500, 56_501]],
    ['fr-FR', [56_500, 56_505, 56_510, 56_515, 56_520]],
    ['fr-FR', [10_000, 10_002, 10_004, 10_006, 10_008, 10_010]],
    ['fr-FR', [1_200, 1_200.5, 1_201]],
    ['en-US', [56_500, 56_501]],
  ])('keeps adjacent unequal ticks apart in %s: %j', (locale, ticks) => {
    const labels = adjacentLabels(ticks, locale)
    labels.slice(1).forEach((label, i) => expect(label).not.toBe(labels[i]))
  })

  // The ticks the charts really hand the formatter, not hand-written ones. The last two are
  // sums of floats that differ by noise far below a cent, as a flat history can.
  it.each([
    ['fr-FR', [56_500, 56_501]],
    ['en-US', [56_500, 56_501]],
    ['en-US', [100, 100 + 1e-9]],
    ['fr-FR', [0, 1e-9]],
  ])('keeps the labels of fittedYTicks(%s, %j) apart', (locale, values) => {
    const ticks = fittedYTicks(values)
    const labels = adjacentLabels(ticks, locale)
    expect(new Set(ticks).size).toBe(ticks.length)
    labels.slice(1).forEach((label, i) => expect(label, `${labels[i]} -> ${label}`).not.toBe(labels[i]))
  })

  it('keeps the compact labels while they are distinct', () => {
    const money = makeMoneyFormatter({ hidden: false, locale: 'fr-FR' })
    const ticks = [56_400, 56_700, 57_000, 57_300, 57_600]
    expect(ticks.map(fittedTickFormatter(ticks, money))).toEqual(ticks.map(money.tick))
  })

  it('keeps the mask when amounts are hidden', () => {
    expect(adjacentLabels([56_500, 56_501], 'fr-FR', true)).toEqual([AXIS_MASK, AXIS_MASK])
  })

  it('sizes the axis for the labels it falls back to', () => {
    const money = makeMoneyFormatter({ hidden: false, locale: 'fr-FR' })
    const ticks = [56_500, 56_501]
    const format = fittedTickFormatter(ticks, money)
    const longest = Math.max(...ticks.map((v) => format(v).length))
    expect(textRoom(ticksWidth(ticks, format))).toBeGreaterThanOrEqual(labelPx('x'.repeat(longest)))
  })
})

describe('calendar time axis', () => {
  const at = (y: number, m: number, d: number) => new Date(y, m - 1, d).getTime()

  it('labels hours over a day, days over a week, weeks up to a month and a half, months up to eighteen, years beyond', () => {
    expect(calendarUnit(at(2026, 12, 15), at(2026, 12, 16))).toBe('hour')
    expect(calendarUnit(at(2026, 12, 9), at(2026, 12, 16))).toBe('day')
    expect(calendarUnit(at(2026, 11, 16), at(2026, 12, 16))).toBe('week')
    expect(calendarUnit(at(2026, 9, 16), at(2026, 12, 16))).toBe('month')
    expect(calendarUnit(at(2025, 12, 16), at(2026, 12, 16))).toBe('month')
    expect(calendarUnit(at(2023, 1, 1), at(2026, 12, 16))).toBe('year')
  })

  it('puts month ticks on the first day of each month, not on the samples', () => {
    const ticks = calendarTicks(at(2026, 9, 16), at(2026, 12, 16), 0)
    expect(ticks).toEqual([at(2026, 10, 1), at(2026, 11, 1), at(2026, 12, 1)])
  })

  it('puts week ticks on Mondays', () => {
    // 16 November 2026 is a Monday, 16 December a Wednesday.
    const ticks = calendarTicks(at(2026, 11, 16), at(2026, 12, 16), 0, 'week')
    expect(ticks.map((t) => new Date(t).getDay())).toEqual([1, 1, 1, 1, 1])
    expect(ticks[0]).toBe(at(2026, 11, 16))
  })

  it('puts day ticks on midnights and hour ticks on whole hours, by the local clock', () => {
    const days = calendarTicks(at(2026, 12, 9) + 9 * 3_600_000, at(2026, 12, 16) + 9 * 3_600_000, 0, 'day')
    expect(days).toEqual([10, 11, 12, 13, 14, 15, 16].map((d) => at(2026, 12, d)))
    const t0 = at(2026, 12, 15) + 14.5 * 3_600_000
    const hours = calendarTicks(t0, t0 + 3 * 3_600_000, 0, 'hour')
    expect(hours.map((t) => new Date(t).getHours())).toEqual([15, 16, 17])
    expect(hours.every((t) => new Date(t).getMinutes() === 0)).toBe(true)
  })

  it('drops a boundary too close to either end for its label to stay inside the plot', () => {
    // A year of months over 600 px: 1 January 2026 sits 0.4 px from the left end.
    const ticks = calendarTicks(at(2026, 1, 1) - 3_600_000, at(2026, 12, 31), 600, 'month')
    expect(ticks).not.toContain(at(2026, 1, 1))
    expect(ticks.at(-1)).toBe(at(2026, 12, 1))
  })

  it('thins the labels to the width and keeps the latest one that fits', () => {
    const t0 = at(2025, 12, 16)
    const t1 = at(2026, 12, 16)
    const wide = calendarTicks(t0, t1, 700)
    expect(wide).toHaveLength(12)
    expect(wide.at(-1)).toBe(at(2026, 12, 1))
    const narrow = calendarTicks(t0, t1, 260)
    expect(narrow.length).toBeLessThanOrEqual(Math.floor(260 / 48))
    // On 260 px, 1 December sits 11 px from the right end, too close for its label: thinning
    // counts back from 1 November.
    expect(narrow.at(-1)).toBe(at(2026, 11, 1))
  })

  it('returns nothing for an empty or single-instant span', () => {
    expect(calendarTicks(at(2026, 12, 16), at(2026, 12, 16), 600)).toEqual([])
  })

  // The bug: a goal's nineteen months were labelled « 2027 » alone, the year axis's one boundary.
  it('labels months rather than one or two years just past eighteen months', () => {
    const goal = calendarAxis(at(2026, 3, 1), at(2027, 9, 30), 540)
    expect(goal.unit).toBe('month')
    expect(goal.ticks.length).toBeGreaterThanOrEqual(5)
    expect(goal.ticks.length).toBeLessThanOrEqual(Math.floor(540 / 48))

    // Every other month from January, which reads its year.
    expect(goal.ticks).toContain(at(2027, 1, 1))
    expect(goal.ticks.map((t) => new Date(t).getMonth() % 2)).toEqual(goal.ticks.map(() => 0))

    const history = calendarAxis(at(2021, 1, 1), at(2026, 12, 16), 540)
    expect(history.unit).toBe('year')
    expect(history.ticks).toHaveLength(5)
  })

  it('writes short months, a day with its month, and years', () => {
    expect(calendarTickLabel(at(2026, 9, 1), 'month', 'fr-FR')).toBe('sept.')
    // January stands for its year, so an axis across one says which side is which.
    expect(calendarTickLabel(at(2027, 1, 1), 'month', 'fr-FR')).toBe('2027')
    expect(calendarTickLabel(at(2026, 12, 28), 'week', 'fr-FR')).toBe('28\u00a0déc.')
    expect(calendarTickLabel(at(2026, 1, 1), 'year', 'fr-FR')).toBe('2026')
    expect(calendarTickLabel(at(2026, 12, 14), 'day', 'fr-FR')).toBe('14\u00a0déc.')
    expect(calendarTickLabel(at(2026, 12, 14) + 14 * 3_600_000, 'hour', 'fr-FR')).toBe('14:00')
  })
})

describe('markerAnchor', () => {
  const t0 = 0
  const t1 = 1000

  it('centres the label on a line away from the ends', () => {
    expect(markerAnchor(500, t0, t1, 400)).toBe('middle')
  })

  it('starts the label at a line near the left end, ends it at one near the right', () => {
    // 20 px and 390 px into a 400 px plot: half an 80 px label would leave the card.
    expect(markerAnchor(50, t0, t1, 400)).toBe('start')
    expect(markerAnchor(975, t0, t1, 400)).toBe('end')
  })

  it('centres it before the chart has measured itself', () => {
    expect(markerAnchor(0, t0, t1, 0)).toBe('middle')
  })
})
