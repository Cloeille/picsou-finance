/** Groupama's internal fund identifiers carry a total EUR value without a quoted share price. */
export function isGroupamaFund(ticker?: string | null): boolean {
  return ticker?.toUpperCase().startsWith('GES-') ?? false
}
