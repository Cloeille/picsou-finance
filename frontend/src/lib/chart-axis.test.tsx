import { describe, it, expect } from 'vitest'
import { render } from '@testing-library/react'
import { Line, LineChart, YAxis } from 'recharts'
import { AXIS_MASK, makeMoneyFormatter } from './money'
import { fittedTickFormatter, fittedYTicks, ticksWidth, yAxisWidth } from './chart-axis'

const thousandsTwoDecimals = (v: number) => `${(v / 1_000).toFixed(2)}k`
const signedThousands = (v: number) => {
  const abs = Math.abs(v)
  return `${v < 0 ? '-' : ''}${(abs / 1000).toFixed(0)}k`
}
// AccountsStackedChart's PnL formatter: one decimal under 10k, none above.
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
