/**
 * A projected amount to the precision its assumptions carry: "about 475 633 €" claims a euro the
 * rate cannot know. Thousands from 100 000 €, hundreds from 10 000 €, tens below. Amounts already
 * placed or paid in are known exactly and are never passed through this.
 */
export function roundProjected(value: number): number {
  const size = Math.abs(value)
  const unit = size >= 100_000 ? 1000 : size >= 10_000 ? 100 : 10
  return Math.round(value / unit) * unit
}
