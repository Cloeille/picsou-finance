/** Room left above the highest curve, as a share of it: the curve's tip never touches the frame. */
const HEADROOM = 0.06

/**
 * The money axis of the projection: ticks on a round step (1, 2, 2.5 or 5 times a power of ten),
 * at most five intervals under the highest curve, and a domain a little above that curve.
 *
 * The top tick no longer has to clear the curve. Required to, it jumped to the next round step:
 * a range ending at 641 k drew 0 to 800 k and left a fifth of the chart empty above it. Now the
 * last gridline is 600 k and the curve rises past it into the headroom.
 *
 * Anchored at zero, unlike the value charts that fit `fittedYTicks`: the height between the
 * payments and the curve is the gain, and a cut axis would inflate it.
 */
export function projectionMoneyAxis(top: number): { ticks: number[]; max: number } {
  if (!(top > 0)) return { ticks: [0], max: 1 }
  const magnitude = 10 ** Math.floor(Math.log10(top / 5))
  const step = [1, 2, 2.5, 5, 10].map((m) => m * magnitude).find((candidate) => top / candidate <= 5) ?? 10 * magnitude
  const count = Math.floor(top / step)
  return {
    ticks: Array.from({ length: count + 1 }, (_, i) => i * step),
    max: top * (1 + HEADROOM),
  }
}

/**
 * The years labelled under the projection, one point a year: every second year over ten, every
 * fifth beyond, so the axis reads 2026, 2031, 2036 rather than twenty crowded labels. The three
 * horizons (10, 20 and 30 years) are multiples of their step, so the horizon is always labelled.
 */
export function projectionYearTicks(dates: readonly string[]): string[] {
  const step = dates.length - 1 <= 10 ? 2 : 5
  return dates.filter((_, i) => i % step === 0)
}
