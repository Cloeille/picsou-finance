import { clsx, type ClassValue } from "clsx"
import { twMerge } from "tailwind-merge"
import type { TFunction } from "i18next"
import { useAppStore, type DateFormat } from "@/stores/app-store"
import { DEFAULT_LOCALE, resolveLocale } from "@/i18n/locales"

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

/**
 * Whole digits grouped by thousands with a single separator kind: "1.000", "-1,234,567".
 * A first group made of zeros does not count, so "0.125" stays a decimal.
 */
const THOUSANDS = /^-?(?!0+[.,])\d{1,3}([.,])\d{3}(?:\1\d{3})*$/

/**
 * Normalise a typed amount to a "." decimal string. A lone "." or "," is the
 * decimal separator ("12,50" gives "12.50"). Thousands are read only when they
 * are well formed: one separator repeated between groups of three digits
 * ("1.000.000"), or one kind grouping the digits before the other ("12.500,50"
 * and "12,500.50" give "12500.50"). Anything else keeps the first separator as
 * the decimal one and drops the rest, so a slip like "12..50" still reads 12.50.
 */
export function normalizeDecimal(value: string | null | undefined): string {
  const text = value ?? ''
  const last = Math.max(text.lastIndexOf('.'), text.lastIndexOf(','))
  if (last === -1) return text
  const sep = text[last]
  if (text.indexOf(sep) !== last && THOUSANDS.test(text)) return text.replace(/[.,]/g, '')
  const head = text.slice(0, last)
  if (!head.includes(sep) && THOUSANDS.test(head)) return head.replace(/[.,]/g, '') + '.' + text.slice(last + 1)
  const first = text.search(/[.,]/)
  return text.slice(0, first) + '.' + text.slice(first + 1).replace(/[.,]/g, '')
}

/** Parse a user-entered amount tolerating both "." and "," separators. */
export function parseAmount(value: string | null | undefined): number {
  return parseFloat(normalizeDecimal(value))
}

/**
 * A stored number as a field shows it for editing: the locale's decimal separator, no grouping
 * (a typed space is dropped as it comes), up to 8 decimals (a small crypto price) and never an
 * exponent, so that `parseAmount` reads it back as the same number. The minus is a plain hyphen:
 * some locales write U+2212, which the numeric fields drop.
 */
export function editableAmount(value: number | null | undefined, locale: string): string {
  if (value == null || !Number.isFinite(value)) return ''
  const digits = getCachedNumberFormat(locale, 'editable', { useGrouping: false, maximumFractionDigits: 8 })
    .format(Math.abs(value))
  return value < 0 && digits !== '0' ? `-${digits}` : digits
}

export function getLocale(): string {
  try {
    // <html lang> is kept in sync with the active i18next language (see i18n/index.ts).
    return localeFromLanguage(document.documentElement.lang || navigator.language)
  } catch {
    return DEFAULT_LOCALE.intlLocale
  }
}

/** Intl locale for a raw language tag, resolved through the SUPPORTED_LOCALES registry. */
export function localeFromLanguage(language: string | null | undefined): string {
  return resolveLocale(language).intlLocale
}

const MAX_INTL_CACHE_SIZE = 64

function getCached<T>(cache: Map<string, T>, key: string, create: () => T): T {
  const hit = cache.get(key)
  if (hit !== undefined) return hit
  const value = create()
  if (cache.size >= MAX_INTL_CACHE_SIZE) {
    const oldest = cache.keys().next().value
    if (oldest !== undefined) cache.delete(oldest)
  }
  cache.set(key, value)
  return value
}

const normalizedLocaleCache = new Map<string, string>()
const numberFormatCache = new Map<string, Intl.NumberFormat>()
const dateTimeFormatCache = new Map<string, Intl.DateTimeFormat>()
const regionDisplayNamesCache = new Map<string, Intl.DisplayNames>()

/** Exported for `lib/money.ts`, the only other place allowed to build an Intl currency format. */
export function normalizeIntlLocale(locale: string): string {
  return getCached(normalizedLocaleCache, locale, () => {
    try {
      return Intl.NumberFormat.supportedLocalesOf(locale).length > 0 ? locale : DEFAULT_LOCALE.intlLocale
    } catch {
      return DEFAULT_LOCALE.intlLocale
    }
  })
}

/** Bounded cache of `Intl.NumberFormat` instances keyed by caller-defined shape + normalized locale. */
export function getCachedNumberFormat(
  locale: string,
  shapeKey: string,
  options?: Intl.NumberFormatOptions,
): Intl.NumberFormat {
  const safeLocale = normalizeIntlLocale(locale)
  return getCached(numberFormatCache, `${safeLocale}|${shapeKey}`, () => new Intl.NumberFormat(safeLocale, options))
}

/**
 * Bounded cache of `Intl.DateTimeFormat` instances keyed by locale, active timezone signature,
 * and caller-defined shape. Including the Jan/Jul offset pair avoids freezing the host timezone
 * across OS timezone changes or `TZ` env switches while staying immune to fake system clocks.
 */
export function getCachedDateTimeFormat(
  locale: string,
  shapeKey: string,
  options: Intl.DateTimeFormatOptions,
): Intl.DateTimeFormat {
  const safeLocale = normalizeIntlLocale(locale)
  const tzKey = options.timeZone
    ?? `${new Date(2026, 0, 1).getTimezoneOffset()}:${new Date(2026, 6, 1).getTimezoneOffset()}`
  return getCached(
    dateTimeFormatCache,
    `${safeLocale}|${tzKey}|${shapeKey}`,
    () => new Intl.DateTimeFormat(safeLocale, options),
  )
}

/**
 * Swaps ICU's narrow no-break space (U+202F, the French digit-group and percent separator) for a
 * plain non-breaking space. Fonts without a U+202F glyph fall back to a system sliver so
 * "51 646,95 €" can read as "51646,95 €". U+00A0 is in the bundled font and does not break lines.
 */
export function withDrawableSpaces(formatted: string): string {
  return formatted.replace(/\u202f/g, '\u00a0')
}

// formatCurrency used to live here. It moved to `lib/money.ts` and became private, so that every
// amount on screen goes through the formatter that knows whether amounts are hidden. Reaching for
// a raw currency format is now a compile error rather than a silent leak during a demo.

const ISO_COUNTRY_CODE = /^[A-Z]{2}$/

/** ISO 3166-1 alpha-2 code → localized country name (e.g. "EE" → "Estonia"). Falls back to the raw code for an unknown/invalid one. */
export function formatCountryName(code: string, locale = getLocale()): string {
  try {
    const safeLocale = normalizeIntlLocale(locale)
    const displayNames = getCached(
      regionDisplayNamesCache,
      safeLocale,
      () => new Intl.DisplayNames([safeLocale], { type: 'region' }),
    )
    const name = displayNames.of(code)
    return name && name !== code ? name : code
  } catch {
    return code
  }
}

/**
 * Translates a country slice key using `holdings.insight.countryNames.<code>` first (preserving
 * custom entries such as `other` and `XU`), then falling back to `Intl.DisplayNames` in the
 * user's language for any ISO 3166-1 alpha-2 code missing from the static locale table.
 */
export function translateCountryName(
  t: TFunction,
  code: string,
  language?: string,
): string {
  const key = `holdings.insight.countryNames.${code}`
  const translated = t(key, code)
  if (translated !== code && translated !== key) {
    return translated
  }
  if (ISO_COUNTRY_CODE.test(code)) {
    return formatCountryName(code, language ? localeFromLanguage(language) : getLocale())
  }
  return code
}

/** Translates a sector or country slice key, with `Intl.DisplayNames` fallback for countries. */
export function translateInsightLabel(
  t: TFunction,
  labelNs: string,
  raw: string,
  language?: string,
): string {
  if (labelNs === 'holdings.insight.countryNames') {
    return translateCountryName(t, raw, language)
  }
  return t(`${labelNs}.${raw}`, raw)
}

/**
 * Parses an API date, anchoring a date-only value at *local* midnight.
 *
 * `new Date('2026-07-31')` is specified to parse as UTC midnight, so anywhere west of UTC the
 * rendered day is the one before. A date-only string carries no zone because it denotes a calendar
 * day rather than an instant — which is exactly why the backend sends `LocalDate` for `priceAsOf`,
 * transaction dates and goal deadlines. Values that do carry a time are left to `Date` untouched:
 * there the offset is real information.
 */
export function toDate(dateStr: string): Date {
  return /^\d{4}-\d{2}-\d{2}$/.test(dateStr) ? new Date(`${dateStr}T00:00:00`) : new Date(dateStr)
}

/**
 * Formats a `Date` as a local calendar `yyyy-MM-dd` string.
 *
 * Counterpart to {@link toDate}: `date.toISOString().slice(0, 10)` converts to UTC first, so
 * local-midnight dates and timestamps just after local midnight shift to the previous day east of
 * UTC (and late-evening timestamps shift to the next day west of UTC).
 */
export function toLocalIsoDate(date: Date = new Date()): string {
  const year = String(date.getFullYear()).padStart(4, '0')
  const month = String(date.getMonth() + 1).padStart(2, '0')
  const day = String(date.getDate()).padStart(2, '0')
  return `${year}-${month}-${day}`
}

export function formatDate(dateStr: string | null | undefined, locale = getLocale(), format?: DateFormat): string {
  if (!dateStr) return '—'
  const resolvedFormat = format ?? useAppStore.getState().dateFormat
  if (resolvedFormat === 'iso') {
    const d = toDate(dateStr)
    const day = String(d.getDate()).padStart(2, '0')
    const month = String(d.getMonth() + 1).padStart(2, '0')
    const year = d.getFullYear()
    return `${day}-${month}-${year}`
  }
  return getCachedDateTimeFormat(locale, 'dmy', { day: '2-digit', month: '2-digit', year: 'numeric' }).format(toDate(dateStr))
}

/**
 * Inverse of {@link formatDate}: parses a user-typed date string back into an
 * ISO `yyyy-MM-dd` string, honoring the active format/locale, or returns `null`
 * when the input can't be parsed into a real calendar date.
 *
 * Accepts `/`, `-` and `.` as separators regardless of the active format (people
 * mix them), and tolerates 2-digit years. The year is always the last token in
 * every shape we render (`dd-mm-yyyy`, `dd/mm/yyyy`, `mm/dd/yyyy`); only the
 * day/month order varies — `mm/dd` for en-US locale (non-iso), `dd/mm` otherwise.
 */
export function parseDate(
  input: string | null | undefined,
  locale = getLocale(),
  format: DateFormat = useAppStore.getState().dateFormat,
): string | null {
  if (!input) return null
  const parts = input.trim().split(/[/.-]/).map((p) => p.trim())
  if (parts.length !== 3 || parts.some((p) => !/^\d+$/.test(p))) return null

  const monthFirst = format !== 'iso' && locale.startsWith('en')
  const [first, second, yearStr] = parts
  const day = Number(monthFirst ? second : first)
  const month = Number(monthFirst ? first : second)
  let year = Number(yearStr)
  if (yearStr.length === 2) year += 2000

  if (year < 1000 || year > 9999 || month < 1 || month > 12 || day < 1 || day > 31) return null

  const iso = `${year}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`
  // Reject impossible dates (e.g. 31/02) by round-tripping through Date.
  const d = new Date(`${iso}T00:00:00`)
  if (d.getFullYear() !== year || d.getMonth() + 1 !== month || d.getDate() !== day) return null
  return iso
}

export function formatDateTime(dateStr: string | null | undefined, locale = getLocale(), format?: DateFormat): string {
  if (!dateStr) return '—'
  const d = toDate(dateStr)
  const resolvedFormat = format ?? useAppStore.getState().dateFormat
  if (resolvedFormat === 'iso') {
    const day = String(d.getDate()).padStart(2, '0')
    const month = String(d.getMonth() + 1).padStart(2, '0')
    const year = d.getFullYear()
    const hours = String(d.getHours()).padStart(2, '0')
    const minutes = String(d.getMinutes()).padStart(2, '0')
    return `${day}-${month}-${year} ${hours}:${minutes}`
  }
  return getCachedDateTimeFormat(locale, 'dmyhm', {
    day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit',
  }).format(d)
}

/**
 * A percentage given in points (`8.3` → "8,3 %" in French, "8.3%" in English). Every percentage on
 * screen goes through here: the locale, not a `toFixed(1) + '%'`, owns the separator and the space.
 */
export function formatPercent(
  points: number,
  { fractionDigits = 1, signed = false }: { fractionDigits?: number; signed?: boolean } = {},
  locale = getLocale(),
): string {
  return withDrawableSpaces(getCachedNumberFormat(locale, `pct:${fractionDigits}:${signed ? 1 : 0}`, {
    style: 'percent',
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
    signDisplay: signed ? 'exceptZero' : 'auto',
  }).format(points / 100))
}

/**
 * An ownership share: "50 %", "33,3 %". Shares are mostly whole, and "100,0 %" read as a measured
 * figure rather than as "all of it": the decimal is written only when there is one.
 */
export function formatShare(points: number, locale = getLocale()): string {
  return formatPercent(points, { fractionDigits: Number.isInteger(points) ? 0 : 1 }, locale)
}

/** A plain decimal at a fixed precision, with the locale's separator. */
export function formatDecimal(value: number, fractionDigits: number, locale = getLocale()): string {
  return withDrawableSpaces(getCachedNumberFormat(locale, `dec:${fractionDigits}`, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(value))
}

/** A count or a quantity at Intl's default precision (up to three decimals), grouped by the locale. */
export function formatNumber(value: number, locale = getLocale()): string {
  return withDrawableSpaces(getCachedNumberFormat(locale, 'num').format(value))
}

/** A holding quantity, up to eight decimals so a small crypto position such as 0.0001 does not show as 0. */
export function formatQuantity(value: number, locale = getLocale()): string {
  return withDrawableSpaces(getCachedNumberFormat(locale, 'qty:8', { maximumFractionDigits: 8 }).format(value))
}

export function capitalizeFirst(value: string, locale = getLocale()): string {
  const [first = '', ...rest] = Array.from(value)
  return first.toLocaleUpperCase(normalizeIntlLocale(locale)) + rest.join('')
}

const graphemeSegmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter(undefined, { granularity: 'grapheme' }) : null

/**
 * First `count` user-perceived characters of `value`. Never splits a surrogate pair. Where Intl.Segmenter
 * is available, also keeps ZWJ emojis, flags and combining accents whole; otherwise falls back to code points.
 */
export function firstGraphemes(value: string, count: number): string {
  const parts = graphemeSegmenter
    ? Array.from(graphemeSegmenter.segment(value), (s) => s.segment)
    : Array.from(value)
  return parts.slice(0, count).join('')
}

const EDGE_PUNCT = /^[\p{P}|<>~=`^]+|[\p{P}|<>~=`^]+$/gu

/** First character of up to two words (ignoring surrounding punctuation), else the first two characters (user-perceived, not UTF-16 units). Always uppercase. At most two characters. */
export function deriveMonogram(label: string | null | undefined): string {
  const clean = (label ?? '').trim()
  if (!clean) return '•'
  const rawWords = clean.split(/\s+/).filter(Boolean)
  const strippedWords = rawWords
    .map((word) => word.replace(EDGE_PUNCT, ''))
    .filter(Boolean)
  const words = strippedWords.length > 0 ? strippedWords : rawWords
  return words.length >= 2
    ? firstGraphemes(words[0]!.toUpperCase(), 1) + firstGraphemes(words[1]!.toUpperCase(), 1)
    : firstGraphemes(words[0]!.toUpperCase(), 2)
}

export function formatLocalDate(
  dateStr: string | null | undefined,
  locale = getLocale(),
  options: Pick<Intl.DateTimeFormatOptions, 'weekday'> = {},
): string {
  if (!dateStr) return '—'
  const d = toDate(dateStr)
  const parts = new Intl.DateTimeFormat(locale, {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
    ...options,
  }).formatToParts(d)
  // French writes the first of the month as an ordinal ("1er octobre"); Intl has no option for it.
  const firstOrdinal = d.getDate() === 1 && locale.toLowerCase().startsWith('fr')
  const formatted = parts.map((p) => (p.type === 'day' && firstOrdinal ? '1er' : p.value)).join('')
  return options.weekday ? capitalizeFirst(formatted, locale) : formatted
}

/**
 * Completed years between two `yyyy-MM-dd` dates — someone's age on a given day.
 *
 * Computed on the string parts rather than through `Date`: the projection asks this about dates
 * twenty years out, and building two `Date` objects to subtract them would reintroduce exactly
 * the local-midnight problem `toDate` exists to avoid, for no gain.
 *
 * Returns null if either date is malformed, and a negative number is possible (a date before the
 * birth) — callers decide whether that is meaningful.
 */
export function ageAt(birthDate: string, at: string): number | null {
  const born = birthDate.split('-').map(Number)
  const on = at.split('-').map(Number)
  if (born.length !== 3 || on.length !== 3) return null
  if ([...born, ...on].some((part) => !Number.isFinite(part))) return null

  const [bornYear, bornMonth, bornDay] = born
  const [year, month, day] = on
  const hadBirthday = month > bornMonth || (month === bornMonth && day >= bornDay)
  return year - bornYear - (hadBirthday ? 0 : 1)
}

/**
 * When something last happened, to follow a verb: "il y a 3 heures", "hier", then past a week the
 * date itself, "le 15 mars" ("le 15 mars 2025" in another year). A count of days stops being read
 * past a week: "il y a 641 jours" said nothing a member could place. `t` supplies the word before
 * the date (`common.onDate`), which each language puts differently.
 */
export function formatSince(
  dateStr: string | null | undefined,
  t: TFunction,
  locale = getLocale(),
  now = Date.now(),
): string {
  if (!dateStr) return '—'
  const date = new Date(dateStr)
  const relative = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' })
  const minutes = Math.floor((now - date.getTime()) / 60_000)
  if (minutes < 1) return relative.format(0, 'minute')
  if (minutes < 60) return relative.format(-minutes, 'minute')
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return relative.format(-hours, 'hour')
  const days = Math.floor(hours / 24)
  if (days <= 7) return relative.format(-days, 'day')
  const sameYear = date.getFullYear() === new Date(now).getFullYear()
  const formatted = new Intl.DateTimeFormat(locale, {
    day: 'numeric',
    month: 'long',
    year: sameYear ? undefined : 'numeric',
  }).format(date)
  // "15 mars 2025" stays on one line: a date cut between its month and its year reads as two.
  return t('common.onDate', { date: formatted.replace(/ /g, '\u00a0') })
}

export type FreshnessLevel = 'fresh' | 'recent' | 'stale' | 'old' | 'unknown'

/** Upper bound of each level, in ms. See the two scales in `lib/constants.ts`. */
export interface FreshnessBounds {
  fresh: number
  recent: number
  stale: number
}

/**
 * How old a date is, bucketed. `unknown` covers a missing date — never synced, never valued —
 * which is not the same as "very old" and must not read as an alarm.
 *
 * `now` is a parameter rather than a `Date.now()` call so callers stay pure and testable; the
 * card that uses this re-renders on a timer to cross a boundary without a remount.
 */
export function freshnessLevel(
  dateStr: string | null | undefined,
  bounds: FreshnessBounds,
  now: number = Date.now(),
): FreshnessLevel {
  if (!dateStr) return 'unknown'
  const age = now - toDate(dateStr).getTime()
  // A date in the future (clock skew between the server and this browser) is as fresh as it gets.
  if (age < bounds.fresh) return 'fresh'
  if (age < bounds.recent) return 'recent'
  if (age < bounds.stale) return 'stale'
  return 'old'
}

/**
 * Text colour per level. Uses AA-compliant semantic/emerald tones with no yellow or orange chrome.
 */
export const FRESHNESS_TEXT_CLASS: Record<FreshnessLevel, string> = {
  fresh: 'text-emerald-700 dark:text-emerald-400',
  recent: 'text-muted-foreground',
  stale: 'text-foreground',
  old: 'text-destructive',
  unknown: 'text-muted-foreground',
}

export function safeRedirect(redirect: string | null, fallback = '/'): string {
  if (!redirect || !redirect.startsWith('/')) return fallback
  // S10: `//host` is protocol-relative (open redirect), `/\host` is the same through
  // backslash-tolerant parsers, and control characters smuggle header/script bytes.
  if (redirect.startsWith('//') || redirect.startsWith('/\\')) return fallback
  if (/\p{Cc}/u.test(redirect)) return fallback
  return redirect
}

/**
 * True when a post-login redirect target is the backend OAuth2 authorize endpoint, which is
 * server-handled (not a client-side SPA route) and must be reached via a full-page navigation so
 * the native app's Authorization Code + PKCE flow can resume. A `/oauth2/` prefix is inherently a
 * same-origin absolute path — it cannot be a protocol-relative (`//host`) or absolute-URL open
 * redirect — so this doubles as the open-redirect guard for the full-navigation path.
 */
export function isOAuthAuthorizeRedirect(redirect: string): boolean {
  return redirect.startsWith('/oauth2/')
}

/**
 * True when `value` parses as an absolute `http:` or `https:` URL. Guards external navigations
 * (IdP end-session, bank/OAuth consent links) so a non-HTTP scheme such as `javascript:` or
 * `data:` can never run in the page.
 */
export function isHttpUrl(value: string): boolean {
  try {
    const { protocol } = new URL(value)
    return protocol === 'https:' || protocol === 'http:'
  } catch {
    return false
  }
}
