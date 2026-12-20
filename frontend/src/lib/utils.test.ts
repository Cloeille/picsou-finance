import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import {
  formatShare,
  ageAt,
  cn,
  deriveMonogram,
  editableAmount,
  formatDate,
  formatDecimal,
  formatLocalDate,
  formatNumber,
  formatPercent,
  formatQuantity,
  formatSince,
  freshnessLevel,
  getCachedDateTimeFormat,
  getCachedNumberFormat,
  isHttpUrl,
  isOAuthAuthorizeRedirect,
  localeFromLanguage,
  normalizeIntlLocale,
  parseAmount,
  parseDate,
  toLocalIsoDate,
} from './utils'

describe('cn', () => {
  it('merges class names', () => {
    expect(cn('foo', 'bar')).toBe('foo bar')
  })

  it('handles conditional classes', () => {
    const enabled = false
    expect(cn('foo', enabled && 'bar', 'baz')).toBe('foo baz')
  })

  it('merges tailwind conflicts', () => {
    expect(cn('px-2', 'px-4')).toBe('px-4')
  })
})

describe('formatDate', () => {
  it('formats ISO date string', () => {
    const result = formatDate('2025-03-15', 'fr-FR')
    expect(result).toBeTruthy()
    expect(typeof result).toBe('string')
  })

  describe('west of UTC', () => {
    // A date-only value denotes a calendar day, not an instant: `new Date('2026-07-31')` is
    // specified to parse as UTC midnight, so behind UTC every LocalDate the backend sends —
    // priceAsOf, transaction dates, goal deadlines — used to render as the day before. The
    // runner's own zone is UTC, where the bug is invisible, hence forcing one here.
    // stubEnv rather than touching process.env: it is typed by vitest, so the app tsconfig keeps
    // its node-free `types: ["vite/client"]`, and the restore is handled for us.
    beforeEach(() => { vi.stubEnv('TZ', 'America/New_York') })
    afterEach(() => { vi.unstubAllEnvs() })

    it('keeps a date-only value on its own day', () => {
      expect(formatDate('2026-07-31', 'fr-FR', 'iso')).toBe('31-07-2026')
      expect(formatDate('2026-07-31', 'fr-FR', 'locale')).toBe('31/07/2026')
    })

    it('still honours the offset of a value that carries a time', () => {
      // 02:00 UTC is the previous day at 22:00 in New York, and that shift is real information
      // rather than a parsing artefact — the date-only rule must not swallow it.
      expect(formatDate('2026-07-31T02:00:00Z', 'fr-FR', 'iso')).toBe('30-07-2026')
    })
  })
})

describe('formatShare', () => {
  it('writes a whole share without a decimal and keeps one that has it', () => {
    expect(formatShare(100, 'fr-FR')).toBe('100\u00a0%')
    expect(formatShare(33.3, 'fr-FR')).toBe('33,3\u00a0%')
  })
})

describe('formatPercent', () => {
  it.each([
    ['fr-FR', '+8,3\u00a0%'],
    ['de-DE', '+8,3\u00a0%'],
    ['es-ES', '+8,3\u00a0%'],
    ['en-US', '+8.3%'],
  ])('lets %s place the decimal separator and the space', (locale, expected) => {
    expect(formatPercent(8.3, { signed: true }, locale)).toBe(expected)
  })

  it('takes points, not a fraction', () => {
    expect(formatPercent(50, {}, 'en-US')).toBe('50.0%')
  })

  it('signs only when asked, and never signs zero', () => {
    expect(formatPercent(8.3, {}, 'en-US')).toBe('8.3%')
    expect(formatPercent(-88.9, {}, 'en-US')).toBe('-88.9%')
    expect(formatPercent(0, { signed: true }, 'en-US')).toBe('0.0%')
  })

  it('honours the precision it is given', () => {
    expect(formatPercent(13.46, { fractionDigits: 0 }, 'fr-FR')).toBe('13\u00a0%')
  })
})

describe('formatDecimal', () => {
  it('uses the locale decimal separator', () => {
    expect(formatDecimal(4.7, 1, 'fr-FR')).toBe('4,7')
    expect(formatDecimal(4.7, 1, 'en-US')).toBe('4.7')
    expect(formatDecimal(12_345.6, 1, 'fr-FR')).toBe('12\u00a0345,6')
  })
})

describe('formatNumber', () => {
  it('groups and separates by the locale, with a space the bundled font can draw', () => {
    expect(formatNumber(12_345, 'fr-FR')).toBe('12\u00a0345')
    expect(formatNumber(1_234.5, 'fr-FR')).toBe('1\u00a0234,5')
    expect(formatNumber(1_234.5, 'de-DE')).toBe('1.234,5')
    expect(formatNumber(1_234.5, 'en-US')).toBe('1,234.5')
  })
})

describe('formatQuantity', () => {
  it('keeps a small holding quantity precise instead of rounding it to 0', () => {
    expect(formatQuantity(0.0001, 'fr-FR')).toBe('0,0001')
    expect(formatQuantity(1_234.5, 'en-US')).toBe('1,234.5')
  })
})

describe('localeFromLanguage', () => {
  it('maps supported app languages to browser locales', () => {
    expect(localeFromLanguage('fr')).toBe('fr-FR')
    expect(localeFromLanguage('fr-CA')).toBe('fr-FR')
    expect(localeFromLanguage('en')).toBe('en-US')
    expect(localeFromLanguage('de')).toBe('de-DE')
    expect(localeFromLanguage('de-AT')).toBe('de-DE')
    expect(localeFromLanguage('es')).toBe('es-ES')
  })

  it('falls back to the app default locale for unknown or missing tags', () => {
    // The app's fallback language is French (i18n fallbackLng: 'fr'),
    // so unresolvable tags map to fr-FR — not en-US.
    expect(localeFromLanguage(undefined)).toBe('fr-FR')
    expect(localeFromLanguage('it')).toBe('fr-FR')
  })
})

describe('formatLocalDate', () => {
  it('writes the first of the month as an ordinal in French', () => {
    expect(formatLocalDate('2026-10-01', 'fr-FR')).toBe('1er octobre 2026')
  })

  it('optionally includes the weekday without losing the French ordinal', () => {
    expect(formatLocalDate('2026-10-01', 'fr-FR', { weekday: 'long' }))
      .toBe('Jeudi 1er octobre 2026')
  })

  it('drops the leading zero on other days', () => {
    expect(formatLocalDate('2026-09-05', 'fr-FR')).toBe('5 septembre 2026')
  })

  it('keeps other languages on their own convention', () => {
    expect(formatLocalDate('2026-10-01', 'en-US')).toBe('October 1, 2026')
  })

  it('keeps a date-only value on its own day west of UTC', () => {
    vi.stubEnv('TZ', 'America/New_York')
    try {
      expect(formatLocalDate('2026-07-31', 'fr-FR', { weekday: 'long' }))
        .toBe('Vendredi 31 juillet 2026')
    } finally {
      vi.unstubAllEnvs()
    }
  })
})

describe('parseDate', () => {
  it('parses dd/mm/yyyy in fr-FR locale mode', () => {
    expect(parseDate('15/03/2025', 'fr-FR', 'locale')).toBe('2025-03-15')
  })

  it('parses mm/dd/yyyy in en-US locale mode (day/month swapped)', () => {
    // 03/15 must be read month-first → March 15th, not "day 15 month 3".
    expect(parseDate('03/15/2025', 'en-US', 'locale')).toBe('2025-03-15')
  })

  it('parses dd-mm-yyyy in iso mode regardless of locale', () => {
    expect(parseDate('15-03-2025', 'en-US', 'iso')).toBe('2025-03-15')
    expect(parseDate('15-03-2025', 'fr-FR', 'iso')).toBe('2025-03-15')
  })

  it('accepts mixed separators (/, -, .)', () => {
    expect(parseDate('15.03.2025', 'fr-FR', 'locale')).toBe('2025-03-15')
    expect(parseDate('15-03-2025', 'fr-FR', 'locale')).toBe('2025-03-15')
  })

  it('expands 2-digit years into the 2000s', () => {
    expect(parseDate('15/03/25', 'fr-FR', 'locale')).toBe('2025-03-15')
  })

  it('rejects impossible calendar dates', () => {
    expect(parseDate('31/02/2025', 'fr-FR', 'locale')).toBeNull() // no Feb 31
    expect(parseDate('00/01/2025', 'fr-FR', 'locale')).toBeNull()
    expect(parseDate('15/13/2025', 'fr-FR', 'locale')).toBeNull() // month 13
  })

  it('rejects malformed input', () => {
    expect(parseDate('', 'fr-FR', 'locale')).toBeNull()
    expect(parseDate('not a date', 'fr-FR', 'locale')).toBeNull()
    expect(parseDate('15/03', 'fr-FR', 'locale')).toBeNull() // too few parts
    expect(parseDate(null, 'fr-FR', 'locale')).toBeNull()
  })

  // The contract that matters: parseDate is the exact inverse of formatDate, so a
  // value rendered in the input can always be read back to the same ISO string.
  it('round-trips formatDate → parseDate across formats and locales', () => {
    const iso = '2025-03-15'
    const cases: Array<{ locale: string; format: 'iso' | 'locale' }> = [
      { locale: 'fr-FR', format: 'locale' },
      { locale: 'en-US', format: 'locale' },
      { locale: 'fr-FR', format: 'iso' },
      { locale: 'en-US', format: 'iso' },
    ]
    for (const { locale, format } of cases) {
      const displayed = formatDate(iso, locale, format)
      expect(parseDate(displayed, locale, format), `${locale}/${format} → ${displayed}`).toBe(iso)
    }
  })
})

describe('editableAmount', () => {
  it.each([
    [1234.5, 'fr-FR', '1234,5'],
    [1234.5, 'en-US', '1234.5'],
    [0.00000012, 'fr-FR', '0,00000012'],
    [-800, 'sv-SE', '-800'],
    [-0.000000001, 'fr-FR', '0'],
  ])('writes %s for %s as %s, which parseAmount reads back', (value, locale, shown) => {
    expect(editableAmount(value, locale)).toBe(shown)
    expect(parseAmount(shown)).toBeCloseTo(value, 8)
  })

  it('leaves the field empty for no value', () => {
    expect(editableAmount(null, 'fr-FR')).toBe('')
    expect(editableAmount(Number.NaN, 'fr-FR')).toBe('')
  })
})

describe('parseAmount', () => {
  it('reads a lone "." or "," as the decimal separator', () => {
    expect(parseAmount('12,50')).toBe(12.5)
    expect(parseAmount('12.50')).toBe(12.5)
    expect(parseAmount('-0,5')).toBe(-0.5)
  })

  it('reads the last separator as the decimal one when the digits before it are grouped by three', () => {
    expect(parseAmount('12.500,50')).toBe(12500.5)
    expect(parseAmount('12,500.50')).toBe(12500.5)
    expect(parseAmount('-1.234.567,89')).toBe(-1234567.89)
    expect(parseAmount('1.000,')).toBe(1000)
  })

  it('reads a separator repeated between groups of three digits as a thousands separator', () => {
    expect(parseAmount('1.000.000')).toBe(1000000)
    expect(parseAmount('1,000,000')).toBe(1000000)
  })

  it('keeps a lone separator followed by three digits as the decimal one', () => {
    expect(parseAmount('1.000')).toBe(1)
    expect(parseAmount('1,234')).toBe(1.234)
  })

  it('reads a doubled or stray separator as a slip, not as thousands', () => {
    expect(parseAmount('12..50')).toBe(12.5)
    expect(parseAmount('12,,50')).toBe(12.5)
    expect(parseAmount('0.5.')).toBe(0.5)
    expect(parseAmount('0.125,')).toBe(0.125)
  })

  it('returns NaN for an empty value', () => {
    expect(parseAmount('')).toBeNaN()
    expect(parseAmount(null)).toBeNaN()
  })
})

describe('isOAuthAuthorizeRedirect', () => {
  it('recognises backend OAuth2 authorize targets (full-page navigation, not SPA routing)', () => {
    expect(isOAuthAuthorizeRedirect('/oauth2/authorize')).toBe(true)
    expect(isOAuthAuthorizeRedirect('/oauth2/authorize?response_type=code&client_id=picsou-ios')).toBe(true)
    expect(isOAuthAuthorizeRedirect('/oauth2/token')).toBe(true)
    expect(isOAuthAuthorizeRedirect('/oauth2/')).toBe(true)
  })

  it('treats ordinary in-app SPA routes as client-side navigation', () => {
    expect(isOAuthAuthorizeRedirect('/')).toBe(false)
    expect(isOAuthAuthorizeRedirect('/dashboard')).toBe(false)
    expect(isOAuthAuthorizeRedirect('/login')).toBe(false)
    expect(isOAuthAuthorizeRedirect('')).toBe(false)
  })

  // The guard doubles as an open-redirect guard: only a literal same-origin `/oauth2/`
  // prefix triggers the full-page navigation, so protocol-relative and absolute-URL
  // targets — the classic open-redirect vectors — never qualify.
  it('rejects open-redirect vectors and lookalikes that are not a same-origin /oauth2/ path', () => {
    expect(isOAuthAuthorizeRedirect('//evil.com/oauth2/authorize')).toBe(false) // protocol-relative
    expect(isOAuthAuthorizeRedirect('https://evil.com/oauth2/authorize')).toBe(false) // absolute URL
    expect(isOAuthAuthorizeRedirect('/evil/oauth2/authorize')).toBe(false) // nested, wrong prefix
    expect(isOAuthAuthorizeRedirect('/oauth2')).toBe(false) // no trailing slash
    expect(isOAuthAuthorizeRedirect('/oauth2evil/authorize')).toBe(false) // prefix without the slash boundary
  })
})

describe('freshnessLevel', () => {
  const NOW = new Date('2026-08-11T12:00:00Z').getTime()
  const DAY = 24 * 60 * 60 * 1000
  const bounds = { fresh: DAY, recent: 2 * DAY, stale: 7 * DAY }
  const ago = (ms: number) => new Date(NOW - ms).toISOString()

  it('buckets an age against the bounds it is given', () => {
    expect(freshnessLevel(ago(60 * 60 * 1000), bounds, NOW)).toBe('fresh')
    expect(freshnessLevel(ago(1.5 * DAY), bounds, NOW)).toBe('recent')
    expect(freshnessLevel(ago(3 * DAY), bounds, NOW)).toBe('stale')
    expect(freshnessLevel(ago(30 * DAY), bounds, NOW)).toBe('old')
  })

  it('treats each bound as exclusive, so a level ends exactly where the next begins', () => {
    expect(freshnessLevel(ago(DAY - 1), bounds, NOW)).toBe('fresh')
    expect(freshnessLevel(ago(DAY), bounds, NOW)).toBe('recent')
  })

  /** Never synced is not "very old": it must not read as an alarm about ageing data. */
  it('reports a missing date as unknown rather than old', () => {
    expect(freshnessLevel(null, bounds, NOW)).toBe('unknown')
    expect(freshnessLevel(undefined, bounds, NOW)).toBe('unknown')
  })

  /** A date-only string is local midnight, not UTC -- the property valuation date's shape. */
  it('reads a date-only value without a timezone shift', () => {
    const today = new Date(NOW)
    const iso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`
    expect(freshnessLevel(iso, bounds, NOW)).toBe('fresh')
  })

  /** Server clock ahead of the browser: an age below zero is as fresh as it gets, not old. */
  it('treats a future date as fresh', () => {
    expect(freshnessLevel(ago(-DAY), bounds, NOW)).toBe('fresh')
  })
})

describe('ageAt', () => {
  it('counts completed years, not calendar years', () => {
    // The projection asks this about points twenty years out, where the difference between
    // "turns 44 this year" and "is 44 on that date" is a whole year of the answer.
    expect(ageAt('1998-09-20', '2042-09-20')).toBe(44)
    expect(ageAt('1998-09-20', '2042-09-19')).toBe(43)
    expect(ageAt('1998-09-20', '2042-08-31')).toBe(43)
  })

  it('turns over on the birthday itself', () => {
    expect(ageAt('1990-06-14', '2026-06-13')).toBe(35)
    expect(ageAt('1990-06-14', '2026-06-14')).toBe(36)
  })

  it('is unaffected by the timezone', () => {
    // It computes on the string parts and never builds a Date, which is what keeps a browser
    // west of UTC from reading every date-only value as the day before -- the same class of bug
    // the toDate helper guards against for formatDate.
    vi.stubEnv('TZ', 'America/Los_Angeles')
    try {
      expect(ageAt('1998-09-20', '2042-09-20')).toBe(44)
      expect(ageAt('1998-09-20', '2042-09-19')).toBe(43)
    } finally {
      vi.unstubAllEnvs()
    }
  })

  it('returns null for a malformed date rather than NaN', () => {
    expect(ageAt('', '2042-08-31')).toBeNull()
    expect(ageAt('1998-09-20', 'not-a-date')).toBeNull()
    expect(ageAt('1998/09/20', '2042-08-31')).toBeNull()
  })

  it('reports a negative age before the birth', () => {
    // Possible if a member states a birth date after a projected point; callers decide what it
    // means rather than the helper pretending it cannot happen. It stays the same count of
    // completed years, signed: exactly four years before the birth is -4, a few months more
    // than four is -5.
    expect(ageAt('2030-01-01', '2026-01-01')).toBe(-4)
    expect(ageAt('2030-06-01', '2026-01-01')).toBe(-5)
  })
})

describe('deriveMonogram', () => {
  const LONE_SURROGATE = /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/

  it('uses the first letter of the first two words, uppercased', () => {
    expect(deriveMonogram('credit agricole')).toBe('CA')
  })

  it('uses the first two characters of a single word, uppercased', () => {
    expect(deriveMonogram('Carrefour')).toBe('CA')
  })

  it.each([null, undefined, '', '   '])('falls back to a neutral glyph for %j', (label) => {
    expect(deriveMonogram(label)).toBe('•')
  })

  it('keeps a leading emoji whole in a multi-word label', () => {
    expect(deriveMonogram('🚀 Rocket')).toBe('🚀R')
  })

  it('keeps a leading emoji whole in a single-word label', () => {
    expect(deriveMonogram('🚀Rocket')).toBe('🚀R')
  })

  it('keeps a ZWJ emoji sequence as one character', () => {
    expect(deriveMonogram('👩\u200D👩\u200D👧 Fund')).toBe('👩\u200D👩\u200D👧F')
  })

  it('keeps both regional indicators of a flag together', () => {
    expect(deriveMonogram('🇫🇷 Bourse')).toBe('🇫🇷B')
  })

  it('keeps a combining accent attached to its base letter', () => {
    expect(deriveMonogram('e\u0301cole')).toBe('E\u0301C')
  })

  it.each(['🚀 Rocket', '🚀Rocket', '🍕🍔🍟', '👩\u200D👩\u200D👧 Fund', '🇫🇷 Bourse'])(
    'never emits a lone surrogate for %s',
    (label) => {
      expect(deriveMonogram(label)).not.toMatch(LONE_SURROGATE)
    },
  )

  it('stays at two characters when uppercasing expands one', () => {
    expect(deriveMonogram('ß Bank')).toBe('SB')
    expect(deriveMonogram('ßx')).toBe('SS')
  })

  it('ignores surrounding punctuation and standalone punctuation separators', () => {
    expect(deriveMonogram('Free (mobile)')).toBe('FM')
    expect(deriveMonogram('(Spotify)')).toBe('SP')
    expect(deriveMonogram('Café - Boulangerie')).toBe('CB')
    expect(deriveMonogram('Café | Boulangerie')).toBe('CB')
    expect(deriveMonogram('<SEPA> Loyer')).toBe('SL')
    expect(deriveMonogram('[SEPA] Loyer')).toBe('SL')
    expect(deriveMonogram('---')).toBe('--')
  })

  it('never splits a surrogate pair even when Intl.Segmenter is missing', async () => {
    const savedSegmenter = Intl.Segmenter
    try {
      Object.defineProperty(Intl, 'Segmenter', { value: undefined, configurable: true })
      vi.resetModules()
      const { firstGraphemes } = await import('./utils')
      expect(firstGraphemes('🚀Rocket', 2)).toBe('🚀R')
    } finally {
      Object.defineProperty(Intl, 'Segmenter', { value: savedSegmenter, configurable: true })
      vi.resetModules()
    }
  })
})

describe('toLocalIsoDate', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllEnvs()
  })

  it.each([
    // 00:30 local in Paris (UTC+2): UTC is still 2026-06-14, local day is 2026-06-15.
    ['Europe/Paris', '2026-06-14T22:30:00Z', '2026-06-15'],
    // 22:30 local in New York (UTC-4): UTC is already 2026-06-15, local day is 2026-06-14.
    ['America/New_York', '2026-06-15T02:30:00Z', '2026-06-14'],
  ])('formats the local calendar day in %s without UTC day shift', (tz, instant, expected) => {
    vi.stubEnv('TZ', tz)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(instant))

    expect(toLocalIsoDate()).toBe(expected)
    expect(toLocalIsoDate(new Date(2026, 0, 1))).toBe('2026-01-01')
    expect(toLocalIsoDate(new Date(2026, 5, 30))).toBe('2026-06-30')
  })
})

describe('isHttpUrl', () => {
  it.each(['https://bank.example/auth?x=1', 'http://localhost:8080/oauth'])('accepts %s', (url) => {
    expect(isHttpUrl(url)).toBe(true)
  })
  it.each(['javascript:alert(1)', 'data:text/html,<p>x</p>', 'vbscript:msg', '//evil.example', '/relative', ''])('rejects %s', (url) => {
    expect(isHttpUrl(url)).toBe(false)
  })
})

describe('Intl formatter & locale caches', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('reuses cached Intl.NumberFormat and Intl.DateTimeFormat instances for identical shapes', () => {
    const nf1 = getCachedNumberFormat('fr-FR', 'test-nf-cache', { maximumFractionDigits: 2 })
    const nf2 = getCachedNumberFormat('fr-FR', 'test-nf-cache', { maximumFractionDigits: 2 })
    expect(nf2).toBe(nf1)

    const dtf1 = getCachedDateTimeFormat('fr-FR', 'test-dtf-cache', { day: '2-digit', month: '2-digit' })
    const dtf2 = getCachedDateTimeFormat('fr-FR', 'test-dtf-cache', { day: '2-digit', month: '2-digit' })
    expect(dtf2).toBe(dtf1)
  })

  it('caches normalizeIntlLocale lookups so supportedLocalesOf runs once per locale', () => {
    const spy = vi.spyOn(Intl.NumberFormat, 'supportedLocalesOf')
    const first = normalizeIntlLocale('it-IT')
    const second = normalizeIntlLocale('it-IT')
    const third = normalizeIntlLocale('it-IT')
    expect(first).toBe('it-IT')
    expect(second).toBe('it-IT')
    expect(third).toBe('it-IT')
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('invalidates cached Intl.DateTimeFormat instances when the active timezone changes', () => {
    try {
      vi.stubEnv('TZ', 'UTC')
      expect(formatDate('2026-07-31T02:00:00Z', 'fr-FR', 'locale')).toBe('31/07/2026')

      vi.stubEnv('TZ', 'America/New_York')
      expect(formatDate('2026-07-31T02:00:00Z', 'fr-FR', 'locale')).toBe('30/07/2026')
    } finally {
      vi.unstubAllEnvs()
    }
  })

  it('normalizes malformed locales in getCachedDateTimeFormat without throwing RangeError', () => {
    const formatter = getCachedDateTimeFormat('not_a_locale', 'test-dtf-fallback', {
      day: '2-digit',
      month: '2-digit',
      year: 'numeric',
      timeZone: 'UTC',
    })
    expect(formatter.format(new Date('2026-07-31T00:00:00Z'))).toBe('31/07/2026')
  })
})

describe('formatSince', () => {
  // The word before a date is the translation's: a stub shows where it goes.
  const t = ((key: string, opts?: { date?: string }) => `${key}(${opts?.date})`) as unknown as Parameters<typeof formatSince>[1]
  const now = new Date(2026, 11, 16, 12, 0).getTime()
  const ago = (ms: number) => new Date(now - ms).toISOString()

  it('counts minutes, hours and days for a week', () => {
    expect(formatSince(ago(5 * 60_000), t, 'fr-FR', now)).toBe('il y a 5 minutes')
    expect(formatSince(ago(3 * 3_600_000), t, 'fr-FR', now)).toBe('il y a 3 heures')
    expect(formatSince(ago(7 * 86_400_000), t, 'fr-FR', now)).toBe('il y a 7 jours')
  })

  it('gives the date past a week, with the year only when it is another one', () => {
    expect(formatSince(new Date(2026, 2, 15, 12).toISOString(), t, 'fr-FR', now)).toBe('common.onDate(15\u00a0mars)')
    expect(formatSince(new Date(2025, 2, 15, 12).toISOString(), t, 'fr-FR', now)).toBe('common.onDate(15\u00a0mars\u00a02025)')
  })

  it('says a dash for a date that never was', () => {
    expect(formatSince(null, t, 'fr-FR', now)).toBe('—')
  })
})
