import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Link } from '@astryxdesign/core/Link'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { ValueChart } from '@/components/shared/ValueChart'
import { useAccounts, useLoanSummary } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { formatDate, formatPercent, localeFromLanguage, toDate } from '@/lib/utils'
import type { Account, DebtInfo, LoanInstallment, LoanSummary } from '@/types/api'

interface LoanDetailSectionProps {
  account: Pick<Account, 'id' | 'debt'>
  /** The page's clock: where "Today" stands on the schedule. */
  now: Date
}

/**
 * A loan's schedule and terms, under the page's summary. What is still owed, the monthly payment,
 * the end date, what the loan still costs and the capital repaid are that summary's figures
 * (`loanFacts`), so neither card repeats them: the old page showed the remaining capital twice,
 * once in red, and nested three cards in a fourth.
 *
 * Nothing renders until the schedule loads, or when it cannot be computed: the summary holds the
 * wait, and the ownership editor below stays usable without debt details (issue #550).
 */
export function LoanDetailSection({ account, now }: LoanDetailSectionProps) {
  const { data } = useLoanSummary(account.id)
  if (!data) return null
  return (
    <>
      <LoanScheduleCard schedule={data.schedule} now={now} />
      <LoanTermsCard summary={data.summary} debt={account.debt} />
    </>
  )
}

/** The capital left to repay, installment by installment, from the first to the last: the page's one curve. */
function LoanScheduleCard({ schedule, now }: { schedule: LoanInstallment[]; now: Date }) {
  const { t } = useTranslation()
  const points = useMemo(
    () => schedule.map((installment) => ({ t: toDate(installment.date).getTime(), total: installment.remainingBalance })),
    [schedule],
  )
  const first = points[0]?.t
  const last = points.at(-1)?.t
  // Today is marked only inside the schedule: before the first installment or after the last,
  // the line would sit on the axis and say nothing the curve does not.
  const today = now.getTime()
  const marker = useMemo(
    () => (first != null && last != null && today >= first && today <= last ? { t: today, label: t('debt.today') } : undefined),
    [first, last, today, t],
  )

  if (points.length < 2) return null
  return (
    <Card padding={5}>
      <Heading level={2}>{t('debt.schedule')}</Heading>
      <div className="mt-4">
        <ValueChart points={points} label={t('debt.remainingBalance')} marker={marker} />
      </div>
    </Card>
  )
}

/**
 * A rate as the bank writes it: "3,2 %", "1,85 %", "4 %". A fixed decimal would read "3,20 %"
 * or round a 1.85 % rate to 1.9 %.
 */
function formatRate(rate: number, locale: string): string {
  const basisPoints = Math.round(rate * 10_000)
  const fractionDigits = basisPoints % 10 !== 0 ? 2 : basisPoints % 100 !== 0 ? 1 : 0
  return formatPercent(basisPoints / 100, { fractionDigits }, locale)
}

/**
 * What the loan is and what it costs in all. Amounts come from the schedule, which counts the
 * member's share as the page's summary does; the rate, the start and the account it is tied to
 * are the loan's own. A cost the loan does not carry (no insurance, no fees) is left out rather
 * than written as zero, and the cost in all only when it adds two of them up: alone, it would be
 * the interest a second time.
 */
function LoanTermsCard({ summary, debt }: { summary: LoanSummary; debt: DebtInfo | undefined }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  // The account a loan is tied to is the property it bought when the member linked one, or the
  // account its payments leave when a bank sync set it (Caisse d'Epargne): named for which it is,
  // and only once the list says so, which also keeps out a link to an account no longer shown.
  const { data: accounts } = useAccounts()
  const linked = debt?.linkedAccountId != null ? accounts?.find((a) => a.id === debt.linkedAccountId) : undefined
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Two columns on a phone, three wider, as a property's characteristics.
  const [measure, tier] = useWidthTier<HTMLDivElement>()

  const costs = [summary.totalInterestCost, summary.totalInsuranceCost, summary.fileFees].filter((cost) => cost > 0)
  // "20 ans", "6 ans et 4 mois", "8 mois": 76 months had to be divided by the reader.
  const months = summary.totalInstallments
  const years = Math.floor(months / 12)
  const duration = months % 12 === 0
    ? t('debt.durationYears', { count: years })
    : years === 0
      ? t('debt.durationMonths', { count: months })
      : t('debt.durationYearsAndMonths', {
        years: t('debt.durationYears', { count: years }),
        months: t('debt.durationMonths', { count: months % 12 }),
      })

  return (
    <Card padding={5}>
      <Heading level={2}>{t('debt.terms')}</Heading>
      <MetadataList ref={measure} columns={tier === 'narrow' ? 2 : 3} className="mt-4">
        <MetadataListItem label={t('debt.borrowedAmount')}>{money.amount(summary.totalCapitalCost)}</MetadataListItem>
        {debt?.interestRate != null && (
          <MetadataListItem label={t('debt.interestRate')}>{formatRate(debt.interestRate, locale)}</MetadataListItem>
        )}
        {debt?.startDate && (
          <MetadataListItem label={t('debt.startDate')}>{formatDate(debt.startDate, locale)}</MetadataListItem>
        )}
        {months > 0 && <MetadataListItem label={t('debt.duration')}>{duration}</MetadataListItem>}
        <MetadataListItem label={t('debt.interest')}>{money.amount(summary.totalInterestCost)}</MetadataListItem>
        {summary.totalInsuranceCost > 0 && (
          <MetadataListItem label={t('debt.insurance')}>{money.amount(summary.totalInsuranceCost)}</MetadataListItem>
        )}
        {summary.fileFees > 0 && (
          <MetadataListItem label={t('debt.fileFees')}>{money.amount(summary.fileFees)}</MetadataListItem>
        )}
        {costs.length > 1 && (
          <MetadataListItem label={t('debt.creditCost')}>
            {money.amount(costs.reduce((sum, cost) => sum + cost, 0))}
          </MetadataListItem>
        )}
        <MetadataListItem label={t('debt.paidSoFar')}>{money.amount(summary.totalRepaid)}</MetadataListItem>
        {/* A name, often long: on a row of its own rather than wrapped into a narrow column. */}
        {linked && (
          <MetadataListItem
            label={t(linked.type === 'REAL_ESTATE' ? 'debt.financedProperty' : 'debt.paidFrom')}
            className="col-span-full"
          >
            <Link href={`/accounts/${linked.id}`}>{linked.name}</Link>
          </MetadataListItem>
        )}
      </MetadataList>
    </Card>
  )
}
