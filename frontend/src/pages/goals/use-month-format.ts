import { useTranslation } from 'react-i18next'
import { localeFromLanguage, toDate } from '@/lib/utils'

/**
 * "août 2027": a goal is due in a month, never on a day the member would have to remember. Takes
 * an ISO date or a `YYYY-MM` month.
 */
export function useMonthFormat(): (isoDateOrMonth: string) => string {
  const { i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const format = new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' })
  return (value) => format.format(toDate(`${value.slice(0, 7)}-01`))
}
