import type { TFunction } from 'i18next'

/**
 * A term in months as people say it: "20 ans", "6 ans et 4 mois", "8 mois". A bank's 76 months
 * and a relative's 13 had to be divided by the reader.
 */
export function loanDuration(months: number, t: TFunction): string {
  const years = Math.floor(months / 12)
  if (months % 12 === 0) return t('debt.durationYears', { count: years })
  if (years === 0) return t('debt.durationMonths', { count: months })
  return t('debt.durationYearsAndMonths', {
    years: t('debt.durationYears', { count: years }),
    months: t('debt.durationMonths', { count: months % 12 }),
  })
}
