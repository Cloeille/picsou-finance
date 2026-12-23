import { useTranslation } from 'react-i18next'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'
import type { Account, RecurringCadence } from '@/types/api'

/** French tax law: an assurance-vie's gains are taxed more lightly from its eighth anniversary. */
const TAX_ADVANTAGE_YEARS = 8

const CADENCE_SUFFIX_KEY: Record<RecurringCadence, string> = {
  WEEKLY: 'accounts.lifeContract.perWeek',
  BIWEEKLY: 'accounts.lifeContract.perTwoWeeks',
  MONTHLY: 'accounts.lifeContract.perMonth',
  QUARTERLY: 'accounts.lifeContract.perQuarter',
  YEARLY: 'accounts.lifeContract.perYear',
}

/**
 * The same calendar day `years` later, as `yyyy-MM-dd`. Worked on the string parts so no
 * timezone can shift the day; a 29 February whose anniversary year is not a leap year lands on
 * the 28th.
 */
function anniversary(date: string, years: number): string | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date)
  if (!m) return null
  const year = Number(m[1]) + years
  const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0
  const day = m[2] === '02' && m[3] === '29' && !leap ? '28' : m[3]
  return `${year}-${m[2]}-${day}`
}

/**
 * The contract-level figures an insurer reports for an assurance-vie. The gain is not repeated
 * here: the page's portfolio performance already shows it against the same net invested amount
 * (see `docs/features/corum-life.md`). Rows the insurer does not report are left out rather than
 * shown as a dash.
 */
export function LifeContractSection({ account }: { account: Account }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const contract = account.contract
  if (!contract) return null

  const openedAt = account.openedAt ?? null
  const taxDate = openedAt ? anniversary(openedAt, TAX_ADVANTAGE_YEARS) : null
  const net = contract.netInvestedEur
  const schedule = contract.scheduledPaymentEur != null && contract.scheduledPaymentCadence != null
    ? { amount: contract.scheduledPaymentEur, cadence: contract.scheduledPaymentCadence }
    : null

  return (
    // Laid out as the other facts of an account page (a loan, an SCPI): one fact a line.
    <Card padding={5}>
      <Heading level={2}>{t('accounts.lifeContract.title')}</Heading>
      <FactTable className="mt-4">
        {openedAt && (
          <FactRow label={t('accounts.lifeContract.openedAt')} value={formatLocalDate(openedAt, locale)} />
        )}
        {taxDate && (
          <FactRow label={t('accounts.lifeContract.taxAdvantageFrom')} value={formatLocalDate(taxDate, locale)} />
        )}
        {contract.paidInEur != null && (
          <FactRow label={t('accounts.lifeContract.paidIn')} value={<CurrencyDisplay value={contract.paidInEur} />} />
        )}
        {net != null && (
          <FactRow label={t('accounts.lifeContract.netInvested')} value={<CurrencyDisplay value={net} />} />
        )}
        {schedule && (
          <FactRow label={t('accounts.lifeContract.scheduledPayment')} value={<><CurrencyDisplay value={schedule.amount} />
            {t(CADENCE_SUFFIX_KEY[schedule.cadence])}</>} />
        )}
      </FactTable>
    </Card>
  )
}
