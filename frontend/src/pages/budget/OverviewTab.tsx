import type { CSSProperties, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Tag } from '@phosphor-icons/react'
import { CardLink, CardTitleRow } from '@/components/shared/CardTitleRow'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { useMoney } from '@/hooks/use-money'
import { useBudgets, useUncategorized } from '@/features/budget/hooks'
import { useUpcomingDividends } from '@/features/dividends/hooks'
import { NEGATIVE_AMOUNT_CLASS } from '@/lib/money'
import { cn, formatLocalDate, toLocalIsoDate } from '@/lib/utils'
import type { Budget, RecurringOccurrence } from '@/types/api'
import { TO_REVIEW_PATH, budgetPath } from './budget-nav'
import { useMonthOutlook, type MonthOutlook } from './month-outlook'
import { PeriodNavigator } from './PeriodNavigator'
import { useBudgetPeriod } from './BudgetPeriodContext'

/** Envelopes shown on the month: the most used ones, the rest are one tab away. */
const TOP_ENVELOPES = 4
/** Dues listed before "and N more": a month of rent, bills and subscriptions fits. */
const LISTED_DUES = 6
/** The dividend forecast's horizon; the line keeps only what falls inside the cycle. */
const DIVIDEND_HORIZON_DAYS = 60

interface Fact {
  id: string
  label: string
  /** Signed: what the part adds to or takes from the amount left. */
  value: number
}

/**
 * The columns, out of six, a part's block takes before the parts share one row: five parts make
 * a row of three and a row of two, four make two rows of two, so every row fills the card.
 * Spelled out in full for Tailwind to find the classes.
 */
function blockSpan(count: number, index: number): string {
  if (count === 5) return index < 3 ? '@[40rem]:col-span-2' : '@[40rem]:col-span-3'
  if (count === 3) return '@[40rem]:col-span-2'
  return '@[40rem]:col-span-3'
}

/**
 * The amount left, and the parts it is the sum of. It replaces four tiles: a net with no word
 * on savings, a savings stock among the month's flows, and an "upcoming (30 d)" whose total mixed
 * the pay coming in with the bills going out.
 */
function OutlookCard({ outlook }: { outlook: MonthOutlook }) {
  const { t } = useTranslation()
  const money = useMoney()
  const date = formatLocalDate(outlook.to)
  const short = outlook.leftAtEnd < 0
  const facts: Fact[] = [
    { id: 'income', label: t('budget.outlook.income'), value: outlook.income },
    { id: 'expense', label: t('budget.outlook.expense'), value: -outlook.expense },
  ]
  if (outlook.saved !== 0) {
    facts.push({ id: 'saved', label: t(outlook.saved > 0 ? 'budget.outlook.saved' : 'budget.outlook.withdrawn'), value: -outlook.saved })
  }
  if (outlook.sentOut !== 0) {
    facts.push({ id: 'sentOut', label: t(outlook.sentOut > 0 ? 'budget.outlook.sentOut' : 'budget.outlook.receivedIn'), value: -outlook.sentOut })
  }
  if (outlook.current) {
    facts.push({
      id: 'upcoming',
      label: t('budget.outlook.upcoming'),
      value: outlook.upcomingTotal,
    })
  }

  return (
    <Card padding={5}>
      <div className="@container flex flex-col gap-5">
        <div className="flex min-w-0 flex-col gap-1.5">
          <div className="flex items-center gap-1.5">
            <Text type="label" color="secondary">{t(outlook.current ? 'budget.outlook.title' : 'budget.outlook.titlePast')}</Text>
            <InfoTip label={t('budget.outlook.helpLabel')} content={t('budget.outlook.help')} />
          </div>
          {/* Red only when the cycle ends short: spending past what came in is an overrun. */}
          <Text type="display-1" weight="semibold" hasTabularNumbers>
            <span className={cn(short && NEGATIVE_AMOUNT_CLASS)}>
              {short ? '-' : ''}{money.amount(Math.abs(outlook.leftAtEnd))}
            </span>
          </Text>
          <Text color="secondary">
            {t(
              outlook.current
                ? short ? 'budget.outlook.shortBy' : 'budget.outlook.leftBy'
                : short ? 'budget.outlook.wasShort' : 'budget.outlook.wasLeft',
              { date },
            )}
          </Text>
        </div>
        {/* A receipt on a phone: each part on its line with its amount at the end, between
            dividers, so the sum reads down. Wider, each part is a block of its own, all of one
            height: in one row once each has room for its label, before that in rows that fill
            the card (five parts: three then two; four: two by two), never with an orphan. The
            blocks take the app's muted fill: Astryx's own muted is the dark card's colour, and
            the blocks vanished in the dark theme. */}
        <dl
          className="grid grid-cols-1 divide-y divide-border border-t border-border @[40rem]:grid-cols-6 @[40rem]:gap-3 @[40rem]:divide-y-0 @[40rem]:border-t-0 @[56rem]:grid-cols-[repeat(var(--facts),minmax(0,1fr))]"
          style={{ '--facts': facts.length } as CSSProperties}
        >
          {facts.map((fact, index) => (
            <div
              key={fact.id}
              className={cn(
                'flex items-baseline justify-between gap-4 py-3',
                '@[40rem]:flex-col @[40rem]:items-start @[40rem]:justify-start @[40rem]:gap-1 @[40rem]:rounded-lg @[40rem]:bg-muted @[40rem]:p-4 @[56rem]:col-span-1',
                blockSpan(facts.length, index),
              )}
              data-fact={fact.id}
            >
              <dt><Text type="supporting" color="secondary">{fact.label}</Text></dt>
              <dd>
                <Text weight="semibold" size="lg" hasTabularNumbers>
                  {/* Money in is green; money out stays ink: spending is not an error. */}
                  <CurrencyDisplay value={fact.value} showSign colorBySign="inflow" className="whitespace-nowrap" />
                </Text>
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </Card>
  )
}

/** The most used envelopes, green while they hold and red once one is overspent. */
function EnvelopesCard() {
  const { t } = useTranslation()
  const money = useMoney()
  const budgetsQ = useBudgets()
  const budgets = budgetsQ.data
  const top = [...(budgets ?? [])].sort((a, b) => b.percent - a.percent).slice(0, TOP_ENVELOPES)
  const spent = (budgets ?? []).reduce((sum, b) => sum + b.spent, 0)
  const limit = (budgets ?? []).reduce((sum, b) => sum + b.monthlyLimit, 0)

  const status = (b: Budget) =>
    b.overBudget
      ? t('budget.envelope.over', { amount: money.amount(Math.abs(b.remaining)) })
      : t('budget.envelope.left', { amount: money.amount(Math.max(b.remaining, 0)) })

  let body: ReactNode
  if (budgetsQ.isError && !budgets) {
    body = <ErrorState message={t('budget.overview.envelopesError')} onRetry={() => void budgetsQ.refetch()} />
  } else if (!budgets) {
    body = <Skeleton height={160} />
  } else if (budgets.length === 0) {
    body = <Text color="secondary">{t('budget.overview.noEnvelopes')}</Text>
  } else {
    body = (
      <div className="flex flex-col gap-4">
        <Text color="secondary">
          {t('budget.overview.envelopesSpent', { spent: money.amount(spent), limit: money.amount(limit) })}
        </Text>
        {top.map((b) => (
          <ProgressBar
            key={b.id}
            label={b.categoryName}
            value={Math.min(b.percent, 100)}
            hasValueLabel
            // What is left, or by how much it is overspent, says more than a percentage.
            formatValueLabel={() => status(b)}
            variant={b.overBudget ? 'error' : 'accent'}
          />
        ))}
      </div>
    )
  }

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('budget.overview.envelopes')}
        action={<CardLink label={t('budget.overview.allEnvelopes')} href={budgetPath('envelopes')} />}
      />
      {body}
    </Card>
  )
}

/**
 * The recurring dues still ahead in the cycle, the ones the amount left already counts. Dividends
 * expected in the cycle follow as one line: gross estimates, often paid into an investment account,
 * they are told apart and kept out of that amount.
 */
function UpcomingCard({ outlook }: { outlook: MonthOutlook }) {
  const { t } = useTranslation()
  const money = useMoney()
  const date = formatLocalDate(outlook.to)
  const today = toLocalIsoDate()
  const dividendsQ = useUpcomingDividends(DIVIDEND_HORIZON_DAYS)
  const dividends = (dividendsQ.data ?? [])
    .filter((row) => row.countsInBudget)
    .filter((row) => {
      const day = row.paymentDate ?? row.expectedDate
      return day >= today && day <= outlook.to
    })
    .reduce((sum, row) => sum + row.amountEur, 0)
  const listed = outlook.upcoming.slice(0, LISTED_DUES)
  const more = outlook.upcoming.length - listed.length

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('budget.overview.dues')}
        action={<CardLink label={t('budget.tab.recurring')} href={budgetPath('subscriptions')} />}
      />
      {outlook.upcoming.length === 0 ? (
        <Text color="secondary">{t('budget.overview.noDues', { date })}</Text>
      ) : (
        <>
          <Text type="supporting" color="secondary">{t('budget.overview.duesUntil', { date })}</Text>
          <List density="compact" edge="outset" hasDividers className="mt-1">
            {listed.map((due: RecurringOccurrence) => (
              <ListItem
                key={`${due.seriesId}-${due.dueDate}`}
                label={<Text weight="medium">{due.label}</Text>}
                description={formatLocalDate(due.dueDate)}
                endContent={
                  <Text weight="medium" hasTabularNumbers>
                    <CurrencyDisplay value={due.expectedAmount} showSign colorBySign="inflow" className="whitespace-nowrap" />
                  </Text>
                }
              />
            ))}
          </List>
          {more > 0 && (
            <Text type="supporting" color="secondary">{t('budget.overview.moreDues', { count: more })}</Text>
          )}
        </>
      )}
      {dividends > 0 && (
        <div className="mt-3 flex items-center gap-1.5 border-t border-border pt-3">
          <Text type="supporting" color="secondary">
            {t('budget.overview.dividendsAhead', { amount: money.amount(dividends), date })}
          </Text>
          <InfoTip label={t('budget.overview.dividendsHelpLabel')} content={t('budget.overview.dividendsHelp')} />
        </div>
      )}
    </Card>
  )
}

/** The way to the operations still to classify, while some wait. */
function ToReviewNudge() {
  const { t } = useTranslation()
  const { data } = useUncategorized()
  const count = data?.length ?? 0
  if (count === 0) return null
  return (
    <Card padding={2}>
      <List density="compact">
        <ListItem
          href={TO_REVIEW_PATH}
          startContent={
            <span aria-hidden className="flex size-8 items-center justify-center rounded-full bg-muted text-lg">
              <Tag />
            </span>
          }
          label={<Text weight="medium">{t('budget.overview.toCategorize', { count })}</Text>}
          endContent={<Icon icon="chevronRight" color="secondary" />}
        />
      </List>
    </Card>
  )
}

/**
 * The top of the "This month" tab: the amount left and how it adds up, then the envelopes and the
 * dues of the cycle. The savings stock and the dividend card it used to carry are elsewhere: the
 * stock with the savings accounts, the dividends on their accounts and as a line of the dues.
 */
export function OverviewTab() {
  const { t } = useTranslation()
  const { anchor, setAnchor } = useBudgetPeriod()
  const outlookQ = useMonthOutlook(anchor)
  const outlook = outlookQ.data

  return (
    <div className="@container flex flex-col gap-4">
      <div className="flex justify-end">
        <PeriodNavigator period="CYCLE" from={outlook?.from} to={outlook?.to} onAnchorChange={setAnchor} />
      </div>
      {outlookQ.isError && !outlook ? (
        <ErrorState message={t('budget.overview.error')} onRetry={outlookQ.refetch} />
      ) : !outlook ? (
        <Skeleton height={220} />
      ) : (
        <OutlookCard outlook={outlook} />
      )}
      <ToReviewNudge />
      {/* Envelopes and dues are the current cycle's only: the API keeps no past envelope usage. */}
      {outlook && !outlook.current && (
        <Text color="secondary">{t('budget.overview.pastPeriodNote')}</Text>
      )}
      {outlook?.current && (
        <div className="grid grid-cols-1 gap-4 @[48rem]:grid-cols-2">
          <EnvelopesCard />
          <UpcomingCard outlook={outlook} />
        </div>
      )}
    </div>
  )
}
