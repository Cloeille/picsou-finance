/** What the member keeps of the Christmas mode: everything, the decor without the falling snow, or nothing. */
export type ChristmasMode = 'snowing' | 'still' | 'off'

/**
 * From 1 December to Epiphany (6 January), by the local calendar. The mode is on by default and an
 * instance may run for months without an update, so the date takes the decor down, not a release.
 */
export function isChristmasSeason(date: Date): boolean {
  const month = date.getMonth()
  return month === 11 || (month === 0 && date.getDate() <= 6)
}
