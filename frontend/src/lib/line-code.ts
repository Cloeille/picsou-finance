/**
 * The prefix of a line no market quotes (`providers::UNLISTED_LINE_PREFIX` in the backend). What
 * follows it is Picsou's own key for the line: it tells one line of an account from another, and
 * says nothing to a reader. It stays the line's key everywhere (routes, list keys, requests): only
 * what is printed changes. An ISIN or a ticker a source gave is printed as before.
 */
const INTERNAL_LINE_PREFIX = 'UNLISTED-'

/** Groupama's internal fund identifiers carry a total EUR value without a quoted share price. */
export function isGroupamaFund(ticker?: string | null): boolean {
  return ticker != null && /^GES-[0-9A-F]{24}$/i.test(ticker.trim())
}

/** Groupama sends zero when no units are reported. Members can supply a count after taking over. */
export function hasUnknownFundQuantity(ticker: string | null | undefined, quantity: number): boolean {
  return quantity === 0 && isGroupamaFund(ticker)
}

/** Whether a ticker is an internal key for an unlisted line or a private fund. */
export function isInternalLineCode(ticker: string | null | undefined): boolean {
  return isGroupamaFund(ticker) || (ticker?.trim().toUpperCase().startsWith(INTERNAL_LINE_PREFIX) ?? false)
}

/** The ticker to print beside a line's name: none when it is an internal key. */
export function shownTicker(ticker: string | null | undefined): string | null {
  return ticker && !isInternalLineCode(ticker) ? ticker : null
}

/**
 * What a line is called where its ticker is the usual word for it (a title, a checkbox, an
 * accessible name): the ticker, unless it is an internal key, then the name. A line an
 * account holds always has a name; where it may be gone (a goal), the caller gives a word for it. The
 * ticker is the last resort so that nothing is ever left blank.
 */
export function lineCodeOrName(ticker: string, name: string | null | undefined): string {
  return shownTicker(ticker) ?? (name?.trim() || ticker)
}
