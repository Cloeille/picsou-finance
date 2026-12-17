import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Heading } from '@astryxdesign/core/Heading'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { formatLocalDate, formatPercent, localeFromLanguage, toDate } from '@/lib/utils'
import { savingsGoalState, type PlanStatus } from './plan-math'
import type { GoalProgress } from '@/types/api'

/** "août 2027": a goal is due in a month, never on a day the member would have to remember. */
function useMonthFormat(): (isoDate: string) => string {
  const { i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const format = new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' })
  return (isoDate) => format.format(toDate(`${isoDate.slice(0, 7)}-01`))
}

/** The card's name, its state and its menu on one row; the name wraps, the rest keeps its width. */
function CardTop({ title, aside }: { title: ReactNode; aside: ReactNode }) {
  return (
    <div className="flex items-start justify-between gap-3">
      <Heading level={3}>{title}</Heading>
      {/* Above the stretched link, so the menu opens instead of the goal; pulled into the card's
          padding by as much as the menu button's own, so its dots line up with the edge. */}
      <div className="relative z-10 -my-1 -me-2 flex shrink-0 items-center gap-2">{aside}</div>
    </div>
  )
}

/**
 * A savings target: what is there, out of what, and in words what is left to put aside each
 * month until when, beside what actually goes in. The old card showed the amount to the cent and
 * a bar, and left the member to work out whether they were keeping up.
 */
export function SavingsGoalCard({
  goal,
  today,
  detailTo,
  detailState,
  menu,
}: {
  goal: GoalProgress
  today: string
  detailTo: string
  detailState: unknown
  menu: ReactNode
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const month = useMonthFormat()
  const whole = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })

  const target = goal.targetAmount ?? 0
  const percent = goal.percentComplete ?? 0
  const remaining = Math.max(0, target - goal.currentTotal)
  const state = savingsGoalState(goal, today)
  const overdue = state === 'late' && goal.deadline != null && goal.deadline.slice(0, 7) < today.slice(0, 7)

  const sentence =
    state === 'reached'
      ? goal.currentTotal - target >= 1
        ? t('goals.card.reachedOver', { amount: whole(goal.currentTotal - target) })
        : t('goals.card.reached')
      : overdue && goal.deadline
        ? t('goals.card.overdue', { month: month(goal.deadline), amount: whole(remaining) })
        : goal.deadline && goal.monthlyNeeded != null
          ? t('goals.card.remaining', {
              amount: whole(remaining),
              month: month(goal.deadline),
              monthly: whole(goal.monthlyNeeded),
            })
          : t('goals.card.remainingNoDeadline', { amount: whole(remaining) })
  // What actually goes in, beside what is asked: the two figures the member compares. Left out
  // once the target is reached, and while there is no history to average.
  const avg = goal.avgMonthlyContribution
  const pace =
    state === 'reached' || avg == null
      ? null
      : avg >= 1
        ? t('goals.card.pace', { amount: whole(avg) })
        : t('goals.card.paceNone')

  return (
    <Card padding={5} className="relative h-full">
      <CardTop
        title={
          // Stretched over the card: the whole card opens the goal, with no button nested in a link.
          <Link to={detailTo} state={detailState} className="break-words after:absolute after:inset-0 after:rounded-[inherit]">
            {goal.name}
          </Link>
        }
        aside={
          <>
            {state && (
              <span className="flex items-center gap-1.5">
                {/* The word names the state; the dot repeats it in colour, red for a delay. */}
                <span aria-hidden className="flex">
                  <StatusDot variant={state === 'late' ? 'error' : 'success'} label={t(`goals.card.state.${state}`)} />
                </span>
                <Text type="supporting">{t(`goals.card.state.${state}`)}</Text>
              </span>
            )}
            {menu}
          </>
        }
      />
      <div className="mt-3 flex items-baseline justify-between gap-3">
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          <Text type="display-3" weight="semibold" hasTabularNumbers>{whole(goal.currentTotal)}</Text>
          <Text color="secondary" hasTabularNumbers>{t('goals.card.of', { target: whole(target) })}</Text>
        </span>
        {/* A share, so it survives privacy mode when the amounts beside it do not. */}
        <Text color="secondary" hasTabularNumbers>{formatPercent(percent, { fractionDigits: 0 })}</Text>
      </div>
      <div className="mt-3">
        <ProgressBar
          label={t('goals.card.progressLabel', { name: goal.name })}
          isLabelHidden
          value={Math.min(100, Math.max(0, percent))}
        />
      </div>
      <div className="mt-3 flex flex-col gap-0.5">
        <Text>{sentence}</Text>
        {pace && <Text color="secondary">{pace}</Text>}
      </div>
    </Card>
  )
}

/**
 * A scheduled investment has no target and no percentage, so it does not borrow the savings
 * card's bar for one. It leads with what goes in every month and the account it goes into; when
 * both dates are set, how far through its schedule it is, the one honest progress a plan has. An
 * ended plan says so, because it no longer counts in the projection and nothing else would
 * explain why.
 */
export function RecurringPlanCard({
  goal,
  status,
  schedule,
  menu,
}: {
  goal: GoalProgress
  status: PlanStatus
  schedule: { current: number; total: number } | null
  menu: ReactNode
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const month = useMonthFormat()
  const whole = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })
  const account = goal.accounts[0]

  const monthlyAmount = goal.monthlyAmount ?? 0
  const allocated = goal.allocations.reduce((sum, line) => sum + line.monthlyAmount, 0)
  // Shown as its own row rather than left implicit: an incomplete split is a legitimate state,
  // and a breakdown that silently does not add up to the amount above it reads as a bug.
  const unallocated = monthlyAmount - allocated

  const scheduleText =
    status === 'active' && schedule && goal.endDate
      ? t('goals.card.scheduleUntil', { current: schedule.current, total: schedule.total, month: month(goal.endDate) })
      : null
  const dateText =
    status === 'ended' && goal.endDate
      ? `${t('goals.endedOn', { date: formatLocalDate(goal.endDate) })} ${t('goals.endedHint')}`
      : status === 'upcoming' && goal.startDate
        ? t('goals.startsOn', { date: formatLocalDate(goal.startDate) })
        : status === 'active' && !scheduleText && goal.endDate
          ? t('goals.card.untilMonth', { month: month(goal.endDate) })
          : null

  return (
    <Card padding={5} className="h-full">
      <CardTop
        title={goal.name}
        aside={
          <>
            {status !== 'active' && <Badge label={t(`goals.planStatus.${status}`)} />}
            {menu}
          </>
        }
      />
      <div className="mt-3 flex flex-wrap items-baseline gap-x-2">
        <Text type="display-3" weight="semibold" hasTabularNumbers>{whole(monthlyAmount)}</Text>
        <Text color="secondary">{t('goals.card.perMonth')}</Text>
      </div>
      {account && (
        <Text color="secondary" className="mt-1">
          {t('goals.card.onAccount', { account: account.name, amount: whole(goal.currentTotal) })}
        </Text>
      )}
      {scheduleText && schedule && (
        // The sentence is the bar's own visible label: read once, as the bar's name, rather than
        // once as a hidden label and again as the text beside it.
        <div className="mt-3">
          <ProgressBar label={scheduleText} value={schedule.current} max={schedule.total} />
        </div>
      )}
      {dateText && <Text className="mt-3">{dateText}</Text>}

      {goal.allocations.length > 0 && (
        <div className="mt-3 border-t border-[var(--color-border)] pt-2">
          <Collapsible defaultIsOpen={false} trigger={<Text weight="medium">{t('goals.allocation.title')}</Text>}>
            <ul className="flex flex-col gap-2 pb-1">
              {goal.allocations.map((line) => (
                <li key={line.ticker} className="flex items-baseline justify-between gap-3">
                  <span className="flex min-w-0 items-baseline gap-2">
                    <Text weight="medium">{line.ticker}</Text>
                    {line.name && line.name !== line.ticker && (
                      <Text color="secondary" maxLines={1}>{line.name}</Text>
                    )}
                  </span>
                  <span className="flex shrink-0 items-baseline gap-3">
                    {/* A share, so it survives privacy mode; the amount beside it does not. */}
                    {monthlyAmount > 0 && (
                      <Text color="secondary" hasTabularNumbers>
                        {formatPercent((line.monthlyAmount / monthlyAmount) * 100, { fractionDigits: 0 })}
                      </Text>
                    )}
                    <Text hasTabularNumbers>{whole(line.monthlyAmount)}</Text>
                  </span>
                </li>
              ))}
              {unallocated >= 1 && (
                <li className="flex items-baseline justify-between gap-3">
                  <Text color="secondary">{t('goals.allocation.unallocated')}</Text>
                  <Text hasTabularNumbers>{whole(unallocated)}</Text>
                </li>
              )}
            </ul>
          </Collapsible>
        </div>
      )}
    </Card>
  )
}
