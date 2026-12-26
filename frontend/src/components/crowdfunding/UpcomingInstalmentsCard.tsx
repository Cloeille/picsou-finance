import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { useUpcomingInstalments } from '@/features/accounts/hooks'
import { formatDate, localeFromLanguage, toDate } from '@/lib/utils'
import type { CrowdfundingLoan, UpcomingCrowdfundingInstalment } from '@/types/api'
import { lateLoans } from './late-loans'
import { isZeroInstalment, knownAmount, loanLogoUrl, platformName } from './loan-display'

/** Dozens of loans can be late at once: the late list shows five, the rest on demand. */
const FIRST_ROWS = 5
/** As the upcoming dividends: the next few, the rest on demand. */
const SHOWN_FIRST = 4

const PERIODS = [3, 6, 12] as const
type Period = typeof PERIODS[number]
const PERIOD_STORAGE_KEY = 'picsou.crowdfunding.upcomingMonths'

/** The period last chosen on this device, 3 months by default. */
function storedPeriod(): Period {
  try {
    const value = Number(localStorage.getItem(PERIOD_STORAGE_KEY))
    return (PERIODS as readonly number[]).includes(value) ? value as Period : 3
  } catch {
    return 3
  }
}

function storePeriod(period: Period) {
  try {
    localStorage.setItem(PERIOD_STORAGE_KEY, String(period))
  } catch {
    // A private window or blocked storage: the choice lasts for this page only.
  }
}

const PRODUCT_LABEL_KEY: Record<string, string> = {
  OPERATION: 'crowdfunding.product.OPERATION',
  RENTAL: 'crowdfunding.product.RENTAL',
}

interface UpcomingInstalmentsCardProps {
  accountId: number
  /** The account's running loans: the late ones head the card, whether or not anything is due. */
  loans: CrowdfundingLoan[]
  onSelectLoan: (loanId: number) => void
  /** The account's platform, named on a loan entered by hand. */
  platform?: string | null
}

/**
 * What the account's loans will pay, laid out like the upcoming dividends: a short list of the
 * instalments due within the chosen period, each with what it pays and when, the next few first and
 * the rest on demand; then the late loans, one line each. Nothing is estimated: the platform
 * publishes every date and amount. A 0 € instalment (capitalised interest) pays nothing and is
 * left out.
 */
export function UpcomingInstalmentsCard({ accountId, loans, onSelectLoan, platform }: UpcomingInstalmentsCardProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [period, setPeriod] = useState<Period>(storedPeriod)
  const [showsAll, setShowsAll] = useState(false)
  const [lateExpanded, setLateExpanded] = useState(false)
  const late = lateLoans(loans)
  // A platform that publishes no schedule (no running loan has a next instalment) and nothing late:
  // no card, and nothing to ask for.
  const hasSchedule = late.length > 0 || loans.some(loan => loan.nextDueOn != null)
  const query = useUpcomingInstalments(accountId, period, hasSchedule)
  // Demo mode answers `{}` to an endpoint it does not know.
  const rows = Array.isArray(query.data) ? query.data : []
  const byId = new Map(loans.map(loan => [loan.id, loan]))
  // Only the positions' instalments: a loan whose line the account no longer holds (repaid on the
  // platform before the import says so) is not listed above, nor counted here.
  // Overdue instalments are the late loans' arrears, listed per loan below the list.
  // A 0 € instalment pays nothing; one without any amount is still due, its sum unknown.
  const coming = rows.filter(line => byId.has(line.loanId) && !line.overdue && !isZeroInstalment(line))
  const shown = showsAll ? coming : coming.slice(0, SHOWN_FIRST)
  const hidden = coming.length - shown.length
  const shownLate = lateExpanded ? late : late.slice(0, FIRST_ROWS)
  // A total only when every amount in it is known: an unknown one never counts as 0.
  const amounts = coming.map(knownAmount)
  const total = amounts.every(amount => amount != null) ? amounts.reduce<number>((sum, amount) => sum + amount!, 0) : null
  const interest = coming.every(line => line.interestEur != null)
    ? coming.reduce((sum, line) => sum + line.interestEur!, 0)
    : null
  const monthYear = (iso: string) => toDate(iso).toLocaleDateString(locale, { month: 'long', year: 'numeric' })
  // Unpaid instalments when some carry an amount; otherwise only the extension makes it late.
  const lateLine = (loan: CrowdfundingLoan) => {
    if (loan.lateSince == null) return t('crowdfunding.upcoming.late')
    const since = monthYear(loan.lateSince)
    return (loan.overdueCount ?? 0) > 0
      ? t('crowdfunding.upcoming.unpaidSince', { count: loan.overdueCount, since })
      : t('crowdfunding.upcoming.lateSince', { since })
  }
  const choose = (next: Period) => {
    setPeriod(next)
    setShowsAll(false)
    storePeriod(next)
  }
  const wider = PERIODS.find(p => p > period)

  if (!hasSchedule) return null

  const loaded = !query.isLoading && !query.isError && coming.length > 0

  return (
    <Card padding={5}>
      <div className="flex flex-col gap-1">
        <Heading level={2}>{t('crowdfunding.upcoming.title')}</Heading>
        {loaded && (
          <>
            <Text type="supporting" color="secondary">
              {total != null ? <CurrencyDisplay value={total} className="font-medium text-foreground" /> : '\u2014'}
              {' '}
              {t('crowdfunding.upcoming.overMonths', { count: period })}
            </Text>
            {interest != null && (
              <Text type="supporting" color="secondary">
                {t('crowdfunding.upcoming.ofWhich')}
                {' '}
                <CurrencyDisplay value={interest} className="text-foreground" />
                {' '}
                {t('crowdfunding.upcoming.interestUnit')}
              </Text>
            )}
          </>
        )}
      </div>
      <div className="mt-3">
        <SegmentedControl
          label={t('crowdfunding.upcoming.period')}
          value={String(period)}
          onChange={v => choose(Number(v) as Period)}
          size="sm"
        >
          {PERIODS.map(p => (
            <SegmentedControlItem key={p} value={String(p)} label={t('crowdfunding.upcoming.months', { count: p })} />
          ))}
        </SegmentedControl>
      </div>

      {query.isLoading ? (
        <div className="mt-4 space-y-3" aria-busy>
          <Skeleton height={44} />
          <Skeleton height={44} />
        </div>
      ) : query.isError ? (
        <Text type="supporting" color="secondary" className="mt-3 block">{t('crowdfunding.upcoming.error')}</Text>
      ) : coming.length === 0 ? (
        <div className="mt-3 flex flex-col items-start gap-2">
          <Text>{t('crowdfunding.upcoming.emptyMonths', { count: period })}</Text>
          {wider && (
            <Button variant="secondary" label={t('crowdfunding.upcoming.widen', { count: wider })} onClick={() => choose(wider)} />
          )}
        </div>
      ) : (
        <>
          <div data-upcoming-list>
          <List density="compact" edge="outset" hasDividers className="mt-2">
            {shown.map((line, i) => (
              // A loan extended at one rank can list that rank twice: the index keeps keys apart.
              <InstalmentRow
                key={`${line.loanId}-${line.number}-${line.dueOn}-${i}`}
                line={line}
                loan={byId.get(line.loanId)}
                platform={platform}
                locale={locale}
                onSelect={() => onSelectLoan(line.loanId)}
              />
            ))}
          </List>
          </div>
          {hidden > 0 && (
            <div className="mt-3">
              <Button
                variant="secondary"
                label={t('crowdfunding.upcoming.showMore', { count: hidden })}
                onClick={() => setShowsAll(true)}
              />
            </div>
          )}
        </>
      )}

      {/* Below what is to come. From the loans already loaded: a failed instalments read does not hide them. */}
      {late.length > 0 && (
        <section aria-labelledby="crowdfunding-late-heading" className="mt-5">
          <Text id="crowdfunding-late-heading" weight="medium" color="inherit" className="block text-destructive">
            {t('crowdfunding.upcoming.lateLoans', { count: late.length })}
          </Text>
          <List density="compact" edge="outset" hasDividers className="mt-1">
            {shownLate.map(loan => (
              <ListItem
                key={loan.id}
                onClick={() => onSelectLoan(loan.id)}
                label={<span>{loan.name}</span>}
                description={<span className="text-destructive">{lateLine(loan)}</span>}
              />
            ))}
          </List>
          {late.length > FIRST_ROWS && (
            <div className="mt-3">
              <Button
                variant="secondary"
                label={lateExpanded ? t('crowdfunding.upcoming.showLess') : t('crowdfunding.upcoming.showAll', { total: late.length })}
                onClick={() => setLateExpanded(!lateExpanded)}
              />
            </div>
          )}
        </section>
      )}
    </Card>
  )
}

/** One instalment, as a dividend's row: who pays and when, then how much and how it splits. */
function InstalmentRow({
  line,
  loan,
  locale,
  onSelect,
  platform,
}: {
  line: UpcomingCrowdfundingInstalment
  loan: CrowdfundingLoan | undefined
  locale: string
  onSelect: () => void
  platform?: string | null
}) {
  const { t } = useTranslation()
  const productKey = PRODUCT_LABEL_KEY[line.product]
  const kind = line.extended ? t('crowdfunding.upcoming.extended') : productKey ? t(productKey) : null
  const due = `${t('crowdfunding.upcoming.dueOn')} ${formatDate(line.dueOn, locale)}`

  return (
    <ListItem
      onClick={onSelect}
      startContent={
        <HoldingLogo logoUrl={loan ? loanLogoUrl(loan) : null} ticker={loan ? platformName(loan, platform) : line.name} name={line.name} />
      }
      // A node, not a string: Astryx cuts a string label on one line, and a name wraps instead.
      label={<span>{line.name}</span>}
      description={<span>{[due, kind].filter(Boolean).join(' · ')}</span>}
      endContent={
        <span className="flex flex-col items-end gap-0.5">
          <Text weight="medium" hasTabularNumbers>
            {knownAmount(line) != null ? <CurrencyDisplay value={knownAmount(line)!} /> : '\u2014'}
          </Text>
          {line.interestEur != null && (
            <Text type="supporting" color="secondary" hasTabularNumbers>
              {t('crowdfunding.upcoming.ofWhich')}
              {' '}
              <CurrencyDisplay value={line.interestEur} />
              {' '}
              {t('crowdfunding.upcoming.interestUnit')}
            </Text>
          )}
        </span>
      }
    />
  )
}
