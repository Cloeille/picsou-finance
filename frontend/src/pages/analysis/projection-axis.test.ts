import { describe, expect, it } from 'vitest'
import { projectionMoneyAxis, projectionYearTicks } from './projection-axis'

describe('projectionMoneyAxis', () => {
  // The bug: the top tick had to clear the curve, so a range ending at 641 k drew 0 to 800 k and
  // left a fifth of the chart empty above it.
  it('stops the gridlines under the highest curve and keeps a little room above it', () => {
    const axis = projectionMoneyAxis(641_000)
    expect(axis.ticks).toEqual([0, 200_000, 400_000, 600_000])
    expect(axis.max).toBeGreaterThan(641_000)
    expect(641_000 / axis.max).toBeGreaterThan(0.9)
  })

  it('keeps a round step and at most five intervals at every horizon', () => {
    for (const top of [120_000, 250_000, 251_000, 1_480_000, 3_900_000]) {
      const { ticks } = projectionMoneyAxis(top)
      const step = ticks[1]
      expect(ticks.length - 1).toBeLessThanOrEqual(5)
      expect(ticks.length - 1).toBeGreaterThanOrEqual(2)
      expect(ticks.at(-1)).toBeLessThanOrEqual(top)
      expect(step / 10 ** Math.floor(Math.log10(step))).toSatisfy((m: number) => [1, 2, 2.5, 5].includes(m))
    }
  })

  it('draws a single zero line when there is nothing to project', () => {
    expect(projectionMoneyAxis(0)).toEqual({ ticks: [0], max: 1 })
  })
})

describe('projectionYearTicks', () => {
  const years = (count: number) => Array.from({ length: count + 1 }, (_, i) => `${2026 + i}-12-31`)

  it('labels every fifth year over twenty years, the horizon included', () => {
    expect(projectionYearTicks(years(20)).map((d) => d.slice(0, 4))).toEqual(['2026', '2031', '2036', '2041', '2046'])
  })

  it('labels every second year over ten', () => {
    expect(projectionYearTicks(years(10))).toHaveLength(6)
  })
})
