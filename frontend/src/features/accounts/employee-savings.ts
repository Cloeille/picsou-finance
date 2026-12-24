/** Groupama's internal fund identifiers carry a total EUR value without a quoted share price. */
export function isGroupamaFund(ticker?: string | null): boolean {
  return ticker != null && /^GES-[0-9A-F]{24}$/i.test(ticker.trim())
}
