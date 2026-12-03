import { getCachedNumberFormat, getLocale, withDrawableSpaces } from '@/lib/utils'

/**
 * A fixed-length token, never derived from the value it replaces.
 *
 * This is the whole point. Masking digit by digit — `1 234 567,89 €` → `*********,** €` against
 * `12,00 €` → `**,** €` — leaks the order of magnitude in the width of the mask, which is exactly
 * what the mode exists to hide. Same reason a CSS blur is not enough: it cannot change how wide
 * the element is, and leaves the real digits in the DOM and in a copy-paste.
 */
export const AMOUNT_MASK = '*****'

/** Shorter, because every masked axis has to fit a gutter as narrow as `width={45}`. */
export const AXIS_MASK = '***'

/**
 * The YAxis gutter for {@link MoneyFormatter.tick}. German does not compact thousands, so its
 * "-250.000 €" is the widest label (~66px at 12px in the bundled sans font). Recharts anchors
 * the label at `width − tickMargin (8) − tickSize (6)`, the tick size being reserved even with
 * `tickLine={false}`, so 80px leaves no slack and 76px cut the minus sign off. 84 keeps 4px.
 * Fixed rather than Recharts' `width="auto"`, which dropped the net-worth axis entirely in 3.8.
 */
export const MONEY_AXIS_WIDTH = 84

/**
 * Text colour for a positive signed flow or variation (Growth Green 4 in light,
 * `oklch(0.508 0.118 165.612)` — 5.37:1 on light card, 4.92:1 on light muted;
 * dark `chart-2` in dark, `oklch(0.765 0.177 163.223)` — 9.27:1 on dark card).
 */
export const POSITIVE_AMOUNT_CLASS = 'text-emerald-700 dark:text-emerald-400'

/**
 * Text colour for a negative signed flow, loss, or liability (Alert Red `--destructive`:
 * `oklch(0.577 0.245 27.325)` light — 4.76:1 on light card;
 * `oklch(0.704 0.191 22.216)` dark — 6.19:1 on dark card).
 */
export const NEGATIVE_AMOUNT_CLASS = 'text-destructive'

export interface SignedAmountClassOptions {
  /**
   * How negative values are styled:
   * - `'destructive'` (default): Alert Red (`text-destructive`) — for net balances,
   *   upcoming net totals, P&L, gains/losses, and period variations where a negative
   *   figure signals a loss or deficit.
   * - `'neutral'`: Ledger Ink (no colour class) — for transaction and recurring rows
   *   where incoming inflows are highlighted in Growth Green while ordinary outflows
   *   stay in Ledger Ink so everyday spending does not read like an error.
   */
  negative?: 'destructive' | 'neutral'
}

/**
 * Single source of truth for colouring signed financial variations and flows.
 *
 * Balances, totals, wealth headlines, targets, limits and unsigned absolute figures
 * must NOT call this helper — they stay in Ledger Ink per DESIGN.md. Zero (including
 * `-0`), `null`, `undefined`, and non-finite numbers always return `''` (neutral).
 */
export function signedAmountClass(
  value: number | null | undefined,
  opts?: SignedAmountClassOptions,
): string {
  if (value == null || !Number.isFinite(value) || value === 0) return ''
  if (value > 0) return POSITIVE_AMOUNT_CLASS
  return opts?.negative === 'neutral' ? '' : NEGATIVE_AMOUNT_CLASS
}

export interface MoneyFormatter {
  /** True when amounts are hidden — for the few places that need to branch on more than a string. */
  readonly hidden: boolean
  /** The instance's reference currency: what every converted total is in, and every default below. */
  readonly currency: string
  /**
   * A monetary amount: masked, or formatted for the current locale.
   *
   * @param maximumFractionDigits fixed precision, e.g. 0 for whole units where cents would not fit;
   *                              omitted, the currency's own precision
   * @param currency                omitted, the reference currency
   */
  amount(value: number, currency?: string, opts?: { maximumFractionDigits?: number }): string
  /**
   * A holding's quantity. Masked with the amounts: a quote is public, so quantity times price
   * reconstitutes the line, and a position anyone can price is not hidden by hiding its total.
   */
  quantity(value: number | string): string
  /**
   * A compact amount, for somewhere too narrow for the full format — an axis tick, the text
   * inside a donut. Masked like any other amount.
   *
   * @param maximumFractionDigits fixed precision; omitted, the precision follows the magnitude
   *                              (2 above a million, 0 above ten thousand, 1 above a thousand)
   *                              and anything smaller is rendered in full
   */
  compact(value: number, opts?: { currency?: string; maximumFractionDigits?: number }): string
  /**
   * A published market quote. Never masked: it discloses nothing about how much is held, and the
   * quantity beside it is masked, which is what keeps the position unreconstructible.
   */
  quote(value: number, currency?: string): string
  /**
   * An amount axis tick, in the reference currency: a compact amount, or {@link AXIS_MASK} when amounts are hidden.
   * Takes the value alone so it can be handed to Recharts as `tickFormatter` directly, which
   * passes the tick index as a second argument.
   */
  tick(value: number): string
}

/**
 * Formats a monetary amount for display. Private on purpose.
 *
 * The public path is {@link MoneyFormatter} via `useMoney()`, so that hiding amounts cannot be
 * bypassed by reaching for the raw formatter. The one audited exception is exported below.
 */
function formatCurrencyIntl(
  value: number,
  currency = 'EUR',
  locale = getLocale(),
  maximumFractionDigits?: number,
): string {
  const precision = maximumFractionDigits == null
    ? {}
    : { minimumFractionDigits: 0, maximumFractionDigits }
  const digitsKey = maximumFractionDigits == null ? 'd' : String(maximumFractionDigits)
  try {
    return withDrawableSpaces(
      getCachedNumberFormat(locale, `cur:${currency}:${digitsKey}`, { style: 'currency', currency, ...precision }).format(value),
    )
  } catch {
    // An unknown/invalid ISO 4217 code makes Intl.NumberFormat throw a RangeError.
    // Degrade to a plain decimal + the raw code instead of crashing the whole app (issue #9).
    const num = getCachedNumberFormat(locale, `curfb:${digitsKey}`, { minimumFractionDigits: 2, maximumFractionDigits: 2, ...precision }).format(value)
    return withDrawableSpaces(`${num} ${currency}`)
  }
}

/**
 * The raw formatter, ignoring privacy mode.
 *
 * Reserved for a figure the member is typing in front of them, where masking protects nothing —
 * both operands are on screen — and would only make the form unreadable. Every other caller must
 * go through `useMoney()`; `money-leak.guard.test.ts` enforces the allowlist.
 */
export const formatCurrencyUnmasked = formatCurrencyIntl

/**
 * Replaces the digits of a formatted amount, keeping everything the locale put around them.
 *
 * The symbol and its position survive (`***** €` in French, `€*****` in English) so a masked
 * figure reads as "an amount, hidden" rather than as a rendering fault, and so the currency of a
 * non-EUR account is still legible. The sign survives too: it states a direction, not a
 * magnitude, and the percentages beside it — which stay visible — already give that away.
 */
function maskAmount(value: number, currency: string, locale: string): string {
  let parts: Intl.NumberFormatPart[]
  try {
    parts = getCachedNumberFormat(locale, `cur:${currency}:d`, { style: 'currency', currency }).formatToParts(value)
  } catch {
    return `${AMOUNT_MASK} ${currency}`
  }

  let masked = ''
  let digitsSeen = false
  for (const part of parts) {
    switch (part.type) {
      case 'integer':
      case 'fraction':
      case 'group':
      case 'decimal':
        // The whole numeric run collapses to one token, however many parts it came in.
        if (!digitsSeen) masked += AMOUNT_MASK
        digitsSeen = true
        break
      case 'minusSign':
      case 'plusSign':
      case 'currency':
      case 'literal':
        masked += part.value
        break
      default:
        break
    }
  }
  return masked
}

export function makeMoneyFormatter({ hidden, locale, currency: reference = 'EUR' }: {
  hidden: boolean
  locale: string
  currency?: string
}): MoneyFormatter {
  const compact = (value: number, opts: { currency?: string; maximumFractionDigits?: number } = {}) => {
    const currency = opts.currency ?? reference
    if (hidden) return maskAmount(value, currency, locale)
    const abs = Math.abs(value)
    const digits = opts.maximumFractionDigits
      ?? (abs >= 1_000_000 ? 2 : abs >= 10_000 ? 0 : abs >= 1_000 ? 1 : null)
    if (digits == null) return formatCurrencyIntl(value, currency, locale)
    try {
      return withDrawableSpaces(getCachedNumberFormat(locale, `cmp:${currency}:${digits}`, {
        style: 'currency', currency, notation: 'compact', minimumFractionDigits: 0, maximumFractionDigits: digits,
      }).format(value))
    } catch {
      // An invalid currency or locale throws a RangeError; the full format degrades gracefully.
      return formatCurrencyIntl(value, currency, locale)
    }
  }

  return {
    hidden,
    currency: reference,
    amount(value: number, currency = reference, opts: { maximumFractionDigits?: number } = {}) {
      return hidden
        ? maskAmount(value, currency, locale)
        : formatCurrencyIntl(value, currency, locale, opts.maximumFractionDigits)
    },
    compact,
    quote(value: number, currency = reference) {
      return formatCurrencyIntl(value, currency, locale)
    },
    quantity(value: number | string) {
      return hidden ? AMOUNT_MASK : String(value)
    },
    // Two digits so a nice step such as 1,25 M stays exact; Intl drops the zeros of a round one.
    tick(value: number) {
      return hidden ? AXIS_MASK : compact(value, { maximumFractionDigits: 2 })
    },
  }
}
