/**
 * A time zone as a person reads it: "Paris (heure d'Europe centrale)" rather than
 * "Europe/Paris". A zone with no city (UTC, Etc/GMT+2) keeps its short name. An id the browser
 * does not know is shown as it came.
 */
export function readableTimeZone(timeZone: string, locale: string): { city: string | null; zone: string } {
  const named = (style: 'longGeneric' | 'short') => {
    try {
      return new Intl.DateTimeFormat(locale, { timeZone, timeZoneName: style })
        .formatToParts(new Date())
        .find((part) => part.type === 'timeZoneName')?.value
    } catch {
      return undefined
    }
  }
  const slash = timeZone.lastIndexOf('/')
  const hasCity = slash > 0 && !timeZone.startsWith('Etc/')
  if (!hasCity) return { city: null, zone: named('short') ?? timeZone }
  return { city: timeZone.slice(slash + 1).replaceAll('_', ' '), zone: named('longGeneric') ?? timeZone }
}
