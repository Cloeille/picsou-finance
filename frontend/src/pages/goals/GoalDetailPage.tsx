import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useLocation, useNavigate, useParams, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PencilSimple, Trash } from '@phosphor-icons/react'
import { useDeleteGoal, useGoal } from '@/features/goals/hooks'
import { useHistory } from '@/features/history/hooks'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ErrorState } from '@/components/shared/ErrorState'
import { PageHeader } from '@/components/shared/PageHeader'
import { ValueChart, type ValuePoint } from '@/components/shared/ValueChart'
import { useMoney } from '@/hooks/use-money'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { toDate, toLocalIsoDate } from '@/lib/utils'
import { GoalStateLabel, RecurringPlanSummary, SavingsGoalSummary } from './GoalCards'
import { GoalMonthsSection } from './GoalMonths'
import { goalOutlook } from './goal-months'
import { planSchedule, planStatus, savingsGoalState } from './plan-math'
import { useMonthFormat } from './use-month-format'
import type { GoalProgress } from '@/types/api'

/** Local midnight of a `YYYY-MM` month's first day, in epoch ms. */
function monthStartMs(yearMonth: string): number {
  return toDate(`${yearMonth}-01`).getTime()
}

/**
 * The points of a goal's curve: the linked accounts' balance from the goal's first month, then,
 * for a savings target still running, today's balance carried on at the last three months' pace
 * to the deadline. The deadline gets a point even without a forecast, so the axis shows the time
 * left. Today's point carries the balance the page states above the chart, so the curve ends on it.
 */
function goalPoints(
  goal: GoalProgress,
  history: readonly { date: string; total: number }[],
  startMonth: string,
  todayMs: number,
  forecast: boolean,
): ValuePoint[] {
  const startMs = monthStartMs(startMonth)
  const points: ValuePoint[] = history
    .map((point) => ({ t: toDate(point.date).getTime(), total: point.total }))
    .filter((point) => point.t >= startMs)
  if (points.length === 0) return points
  const last = points[points.length - 1]
  if (last.t < todayMs) points.push({ t: todayMs, total: goal.currentTotal })
  const deadlineMs = goal.deadline ? toDate(goal.deadline).getTime() : null
  if (deadlineMs == null || deadlineMs <= todayMs) return points
  if (forecast && goal.avgMonthlyContribution != null) {
    const now = points[points.length - 1]
    now.forecast = now.total
    points.push({ t: deadlineMs, total: null, forecast: (now.total ?? 0) + goal.avgMonthlyContribution * Math.max(goal.monthsLeft, 0) })
  } else {
    points.push({ t: deadlineMs, total: null })
  }
  return points
}

/** The accounts a goal adds up, each opening its own page. */
function IncludedAccounts({ goal }: { goal: GoalProgress }) {
  const { t } = useTranslation()
  const money = useMoney()
  const location = useLocation()
  if (goal.accounts.length === 0) return null
  return (
    <div className="mt-5 border-t border-[var(--color-border)] pt-4">
      <Text weight="medium">{t('goals.includedAccounts')}</Text>
      {/* Beside the chart, the list may close the card: a hovered last row then keeps the same
          room below it as beside it. Above the chart, on a narrow card, the chart follows it. */}
      <ul className="-mx-3 mt-1 flex flex-col @3xl:-mb-3">
        {goal.accounts.map((account) => (
          <li key={account.id}>
            <Link
              to={`/accounts/${account.id}`}
              state={buildBackState(location)}
              className="flex items-baseline justify-between gap-3 rounded-lg px-3 py-2 hover:bg-[var(--color-overlay-hover)]"
            >
              <Text>{account.name}</Text>
              <Text color="secondary" hasTabularNumbers>
                {money.amount(account.currentBalanceEur, undefined, { maximumFractionDigits: 0 })}
              </Text>
            </Link>
          </li>
        ))}
      </ul>
    </div>
  )
}

type GoalSection = 'overview' | 'months'

/**
 * A goal on one page: where it stands, where it is heading, and month by month how the saving
 * went. It used to be two tabs, an overview whose target and pace were two near-identical dotted
 * lines under six periods to pick from, and a "Calendar" tab holding a second "Calendar".
 * `/goals/:id/calendar` and `?tab=calendar` still land here, on the months.
 */
export function GoalDetailPage({ initialSection = 'overview' }: { initialSection?: GoalSection }) {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const location = useLocation()
  const [searchParams] = useSearchParams()
  const { t } = useTranslation()
  const money = useMoney()
  const month = useMonthFormat()
  const whole = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })

  const goalId = id && /^\d+$/.test(id) ? Number(id) : Number.NaN
  const hasValidGoalId = Number.isSafeInteger(goalId) && goalId > 0

  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)
  const [deleteError, setDeleteError] = useState<string | null>(null)
  const [prevGoalId, setPrevGoalId] = useState(goalId)
  if (!Object.is(goalId, prevGoalId)) {
    setPrevGoalId(goalId)
    setShowDeleteConfirm(false)
    setDeleteError(null)
  }

  // The goal this page shows now: a delete that answers after the member moved to another goal
  // must neither send them back to the list nor show its error there.
  const activeGoalIdRef = useRef<number | null>(null)
  useEffect(() => {
    activeGoalIdRef.current = hasValidGoalId ? goalId : null
    return () => {
      activeGoalIdRef.current = null
    }
  }, [goalId, hasValidGoalId])

  const { data: goal, isLoading: goalLoading, isError, error: goalError, refetch } = useGoal(
    hasValidGoalId ? goalId : 0,
  )
  const accountIds = useMemo(() => goal?.accounts.map((a) => a.id) ?? [], [goal])
  const { data: history, isLoading: historyLoading } = useHistory(accountIds, 1200)
  const deleteGoal = useDeleteGoal()

  // Captured once, so today's point, the marker and the month in progress agree for the visit.
  const [today] = useState(() => toLocalIsoDate())
  const todayMs = toDate(today).getTime()

  // Straight to the months from the goals list's menu or an old calendar link, once per goal.
  const wantsMonths = initialSection === 'months' || searchParams.get('tab') === 'calendar'
  const scrolledFor = useRef<number | null>(null)
  useEffect(() => {
    if (!wantsMonths || !goal || scrolledFor.current === goal.id) return
    scrolledFor.current = goal.id
    const heading = document.getElementById('goal-months')
    heading?.scrollIntoView({ block: 'start' })
    heading?.focus({ preventScroll: true })
  }, [wantsMonths, goal])

  const header = (title: string, actions?: React.ReactNode) => (
    <PageHeader title={title} back={{ to: '/goals' }} actions={actions} />
  )

  if (!hasValidGoalId) {
    return (
      <div className="flex flex-col space-y-6">
        {header(t('goals.title'))}
        <ErrorState message={t('common.notFound')} />
      </div>
    )
  }

  if (goalLoading) {
    return (
      <div className="flex flex-col space-y-6">
        {header(t('goals.title'))}
        <Card padding={5}>
          <div className="flex flex-col gap-3">
            <Skeleton width={224} height={40} />
            <Skeleton height={8} />
            <Skeleton height={220} />
          </div>
        </Card>
      </div>
    )
  }

  if (isError || !goal) {
    const isNotFound = !isError || getErrorStatus(goalError) === 404
    return (
      <div className="flex flex-col space-y-6">
        {header(t('goals.title'))}
        <ErrorState
          message={isNotFound ? t('common.notFound') : formatApiError(goalError, t)}
          onRetry={isNotFound ? undefined : () => void refetch()}
        />
      </div>
    )
  }

  const isRecurring = goal.type === 'RECURRING_INVESTMENT'
  const state = isRecurring ? null : savingsGoalState(goal, today)
  const outlook = isRecurring ? null : goalOutlook(goal, today)
  const status = isRecurring ? planStatus(goal, today) : null

  // A goal's curve starts with the goal: its own first month, or the earlier month its history
  // was extended to. A plan's starts with its first payment.
  const createdMonth = goal.createdAt.slice(0, 7)
  const startMonth = isRecurring
    ? (goal.startDate ?? goal.createdAt).slice(0, 7)
    : goal.historyStartMonth && goal.historyStartMonth < createdMonth ? goal.historyStartMonth : createdMonth
  const points = goalPoints(goal, history ?? [], startMonth, todayMs, outlook != null)
  const hasFuture = points.some((point) => point.t > todayMs)

  const outlookText =
    outlook?.kind === 'reaches'
      ? t('goals.detail.outlookReaches', { target: whole(goal.targetAmount ?? 0), month: month(outlook.month) })
      : outlook?.kind === 'short'
        ? t('goals.detail.outlookShort', { amount: whole(outlook.projected), month: month(outlook.month), gap: whole(outlook.gap) })
        : null

  const menuItems: DropdownMenuOption[] = [
    {
      label: t('common.delete'),
      icon: <Icon icon={Trash} />,
      variant: 'destructive',
      onClick: () => {
        setDeleteError(null)
        setShowDeleteConfirm(true)
      },
    },
  ]

  const chart = historyLoading ? (
    <Skeleton height={220} />
  ) : points.length > 1 ? (
    <ValueChart
      points={points}
      label={isRecurring ? t('goals.detail.planChartLabel', { account: goal.accounts[0]?.name ?? '' }) : t('goals.detail.chartTotal')}
      forecastLabel={outlook ? t('goals.atCurrentPace') : undefined}
      level={!isRecurring && goal.targetAmount != null
        ? { value: goal.targetAmount, label: t('goals.detail.chartTarget', { amount: whole(goal.targetAmount) }) }
        : undefined}
      marker={hasFuture ? { t: todayMs, label: t('common.today') } : undefined}
    />
  ) : (
    <Text color="secondary">{t('goals.detail.noHistory')}</Text>
  )

  return (
    <div className="@container flex flex-col space-y-6">
      {header(
        goal.name,
        <>
          <Button
            label={t('common.edit')}
            variant="secondary"
            icon={<Icon icon={PencilSimple} />}
            onClick={() =>
              // Replaces this entry: saving returns here, and Back from here still goes to the list.
              navigate(`/goals?edit=${goal.id}`, {
                replace: true,
                state: { returnTo: `${location.pathname}${location.search}`, returnState: location.state },
              })
            }
          />
          <MoreMenu
            label={t('common.actionsFor', { name: goal.name })}
            variant="secondary"
            items={menuItems}
            alignment="end"
            presentation="adaptive"
          />
        </>,
      )}

      <Card padding={5}>
        {/* Figures and words first, the curve beside them on a wide screen and under them on a
            narrow one: the sentence answers "am I keeping up", the curve shows how. */}
        <div className="grid gap-6 @3xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] @3xl:gap-8">
          <div className="flex min-w-0 flex-col">
            {state && <div className="mb-3 flex"><GoalStateLabel state={state} /></div>}
            {status && status !== 'active' && <div className="mb-3 flex"><Badge label={t(`goals.planStatus.${status}`)} /></div>}
            {isRecurring && status ? (
              <RecurringPlanSummary goal={goal} status={status} schedule={planSchedule(goal, today)} />
            ) : (
              <SavingsGoalSummary goal={goal} today={today} />
            )}
            {outlookText && <Text color="secondary" className="mt-0.5">{outlookText}</Text>}
            {!isRecurring && <IncludedAccounts goal={goal} />}
          </div>
          <div className="min-w-0">{chart}</div>
        </div>
      </Card>

      {!isRecurring && (
        <Card padding={5}>
          <GoalMonthsSection key={goal.id} goal={goal} today={today} />
        </Card>
      )}

      <ConfirmDialog
        open={showDeleteConfirm}
        onOpenChange={(open) => {
          setShowDeleteConfirm(open)
          if (!open) setDeleteError(null)
        }}
        title={t('goals.deleteGoal')}
        description={t('goals.deleteGoalConfirm', { name: goal.name })}
        error={deleteError ?? undefined}
        onConfirm={async () => {
          const deletedId = goal.id
          setDeleteError(null)
          try {
            await deleteGoal.mutateAsync(deletedId)
            if (activeGoalIdRef.current === deletedId) {
              setShowDeleteConfirm(false)
              navigate('/goals', { replace: true })
            }
          } catch (err) {
            if (activeGoalIdRef.current === deletedId) {
              setDeleteError(formatApiError(err, t))
            }
          }
        }}
        loading={deleteGoal.isPending}
        variant="destructive"
      />
    </div>
  )
}
