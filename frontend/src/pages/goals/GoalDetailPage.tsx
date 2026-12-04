import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useLocation, useNavigate, useParams, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useDeleteGoal, useGoal } from '@/features/goals/hooks'
import { useHistory } from '@/features/history/hooks'
import { GoalCalendarSection } from './GoalCalendarPage'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { NetWorthChart } from '@/components/shared/NetWorthChart'
import { PageHeader } from '@/components/shared/PageHeader'
import { type TimeRange } from '@/components/shared/TimeRangeSelector'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { formatPercent, toDate } from '@/lib/utils'
import { DotsThree, PencilSimple, Trash } from '@phosphor-icons/react'

type GoalDetailTab = 'overview' | 'calendar'

const GOAL_HISTORY_RANGES: TimeRange[] = ['7D', '1M', '3M', 'YTD', '1Y', 'ALL']

interface GoalDetailPageProps {
  initialTab?: GoalDetailTab
}

export function GoalDetailPage({ initialTab = 'overview' }: GoalDetailPageProps) {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const location = useLocation()
  const [searchParams, setSearchParams] = useSearchParams()
  const { t } = useTranslation()

  const goalId = id && /^\d+$/.test(id) ? Number(id) : Number.NaN
  const hasValidGoalId = Number.isSafeInteger(goalId) && goalId > 0

  const [range, setRange] = useState<TimeRange>('ALL')
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)
  const [deleteError, setDeleteError] = useState<string | null>(null)
  const [prevGoalId, setPrevGoalId] = useState(goalId)
  if (!Object.is(goalId, prevGoalId)) {
    setPrevGoalId(goalId)
    setRange('ALL')
    setShowDeleteConfirm(false)
    setDeleteError(null)
  }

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
  // Always fetch full history so the goal creation baseline stays anchored even when zooming to shorter ranges.
  const { data: history, isLoading: historyLoading } = useHistory(accountIds, 1200)
  const deleteGoal = useDeleteGoal()

  // Baseline = balance at goal creation so the ideal trajectory starts in the same reference
  // frame as the live history curve (which starts from the linked accounts' pre-goal balance).
  const baseline = useMemo(() => {
    if (!goal || !history?.length) return 0
    const createdMs = toDate(goal.createdAt).getTime()
    if (!Number.isFinite(createdMs)) return 0
    const firstKept = history.find((p) => toDate(p.date).getTime() >= createdMs)
    return firstKept?.total ?? history[0]?.total ?? 0
  }, [goal, history])

  // Captured once at mount so the "today" guide and projection start stay aligned.
  const [todayMs] = useState(() => Date.now())

  const projection = useMemo(() => {
    if (!goal || goal.avgMonthlyContribution == null || goal.deadline == null) return undefined
    const endValue = goal.currentTotal + goal.avgMonthlyContribution * Math.max(goal.monthsLeft, 0)
    return {
      startDate: new Date(todayMs).toISOString(),
      startValue: goal.currentTotal,
      endDate: goal.deadline,
      endValue,
      label: t('goals.atCurrentPace'),
    }
  }, [goal, t, todayMs])

  if (!hasValidGoalId) {
    return (
      <div className="space-y-6">
        <PageHeader title={t('goals.title')} back={{ to: '/goals' }} />
        <ErrorState message={t('common.notFound')} />
      </div>
    )
  }

  if (goalLoading) {
    return (
      <div className="space-y-6">
        <PageHeader title={t('goals.title')} back={{ to: '/goals' }} />
        <Skeleton className="h-10 w-full" />
        <Card>
          <CardContent className="space-y-6">
            <Skeleton className="h-12 w-48" />
            <Skeleton className="h-64 w-full" />
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-4">
              {Array.from({ length: 4 }).map((_, i) => (
                <Skeleton key={i} className="h-12 w-full" />
              ))}
            </div>
          </CardContent>
        </Card>
      </div>
    )
  }

  if (isError || !goal) {
    const isNotFound = !isError || getErrorStatus(goalError) === 404
    return (
      <div className="space-y-6">
        <PageHeader title={t('goals.title')} back={{ to: '/goals' }} />
        <ErrorState
          message={isNotFound ? t('common.notFound') : formatApiError(goalError, t)}
          onRetry={isNotFound ? undefined : () => void refetch()}
        />
      </div>
    )
  }

  const isRecurring = goal.type === 'RECURRING_INVESTMENT'
  const hasCalendar = !isRecurring
  const tabParam = searchParams.get('tab')
  const activeTab: GoalDetailTab = !hasCalendar
    ? 'overview'
    : tabParam === 'calendar'
      ? 'calendar'
      : tabParam === 'overview'
        ? 'overview'
        : initialTab

  function handleTabChange(next: string) {
    const targetTab = next === 'calendar' ? 'calendar' : 'overview'
    if (initialTab === 'calendar' && targetTab === 'overview') {
      navigate(`/goals/${goalId}`, { replace: true, state: location.state })
      return
    }
    setSearchParams(targetTab === 'calendar' ? { tab: 'calendar' } : {}, {
      replace: true,
      state: location.state,
    })
  }

  const overviewCard = (
    <Card>
      <CardContent className="space-y-6">
        {/* Progress summary */}
        <div className="flex items-end justify-between gap-4">
          <div>
            <p className="text-xs text-muted-foreground mb-1">{t('goals.currentTotal')}</p>
            <CurrencyDisplay value={goal.currentTotal} className="text-3xl sm:text-4xl font-semibold tabular-nums" />
          </div>
          <div className="text-right">
            <p className="text-xs text-muted-foreground mb-1">
              {isRecurring ? t('goals.monthlyAmount') : t('goals.targetAmount')}
            </p>
            <CurrencyDisplay
              value={isRecurring ? (goal.monthlyAmount ?? 0) : (goal.targetAmount ?? 0)}
              className="text-xl font-medium tabular-nums text-foreground"
            />
          </div>
        </div>

        {/* Chart */}
        {historyLoading ? (
          <Skeleton className="h-64 w-full" />
        ) : history && history.length > 0 ? (
          <NetWorthChart
            data={history}
            range={range}
            ranges={GOAL_HISTORY_RANGES}
            onRangeChange={setRange}
            showInvested={false}
            totalLabel={t('goals.currentTotal')}
            target={
              !isRecurring && goal.deadline != null && goal.targetAmount != null
                ? {
                    startDate: goal.createdAt,
                    startValue: baseline,
                    endDate: goal.deadline,
                    endValue: goal.targetAmount,
                    label: t('goals.targetAmount'),
                  }
                : undefined
            }
            projection={projection}
            todayMs={todayMs}
            todayLabel={t('common.today')}
          />
        ) : null}

        {/* Stats grid — savings targets only (monthsLeft/monthlyNeeded are meaningless for recurring plans) */}
        {!isRecurring && (
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-4 pt-4 border-t">
            <div>
              <p className="text-xs text-muted-foreground mb-0.5">{t('goals.progress')}</p>
              <p className="text-sm font-semibold tabular-nums">{formatPercent(goal.percentComplete ?? 0, { fractionDigits: 0 })}</p>
            </div>
            <div>
              <p className="text-xs text-muted-foreground mb-0.5">{t('goals.monthsLeft')}</p>
              <p className="text-sm font-semibold tabular-nums">{goal.monthsLeft}</p>
            </div>
            <div>
              <p className="text-xs text-muted-foreground mb-0.5">{t('goals.monthlyNeeded')}</p>
              <p className="text-sm font-semibold tabular-nums"><CurrencyDisplay value={goal.monthlyNeeded ?? 0} /></p>
            </div>
            <div>
              <p className="text-xs text-muted-foreground mb-0.5">{t('goals.avgContribution')}</p>
              <p className="text-sm font-semibold tabular-nums">
                {goal.avgMonthlyContribution != null ? (
                  <CurrencyDisplay value={goal.avgMonthlyContribution} />
                ) : (
                  '\u2013'
                )}
              </p>
            </div>
          </div>
        )}

        {/* Linked accounts */}
        {goal.accounts.length > 0 && (
          <div className="pt-4 border-t">
            <p className="mb-2 text-sm font-medium text-muted-foreground">
              {t('goals.linkedAccounts')}
            </p>
            <div className="flex flex-wrap gap-2">
              {goal.accounts.map((a) => (
                <Link
                  key={a.id}
                  to={`/accounts/${a.id}`}
                  state={buildBackState(location)}
                  className="inline-flex items-center gap-2 rounded-lg bg-muted/50 px-3 py-1.5 transition-colors hover:bg-muted"
                >
                  <span
                    className="size-2 rounded-full shrink-0"
                    style={{ background: a.color }}
                  />
                  <span className="text-sm font-medium text-foreground">{a.name}</span>
                  <span className="text-xs text-foreground font-medium tabular-nums">
                    <CurrencyDisplay value={a.currentBalanceEur} />
                  </span>
                </Link>
              ))}
            </div>
          </div>
        )}
      </CardContent>
    </Card>
  )

  return (
    <div className="space-y-6">
      <PageHeader
        title={goal.name}
        back={{ to: '/goals' }}
        actions={
          <>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() =>
                navigate(`/goals?edit=${goal.id}`, {
                  replace: true,
                  state: {
                    returnTo: `${location.pathname}${location.search}`,
                    returnState: location.state,
                  },
                })
              }
            >
              <PencilSimple className="size-4" aria-hidden="true" />
              {t('common.edit')}
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  variant="outline"
                  size="icon-sm"
                  aria-label={t('common.actions')}
                >
                  <DotsThree className="size-4" aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => {
                    setDeleteError(null)
                    setShowDeleteConfirm(true)
                  }}
                >
                  <Trash className="size-4" aria-hidden="true" />
                  {t('common.delete')}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </>
        }
      />

      {hasCalendar ? (
        <Tabs value={activeTab} onValueChange={handleTabChange}>
          <TabsList className="w-full">
            <TabsTrigger value="overview">{t('accounts.tabOverview')}</TabsTrigger>
            <TabsTrigger value="calendar">{t('goals.calendar')}</TabsTrigger>
          </TabsList>
          <TabsContent value="overview" className="mt-4">
            {overviewCard}
          </TabsContent>
          <TabsContent value="calendar" className="mt-4">
            <GoalCalendarSection key={goal.id} goalId={goal.id} goal={goal} />
          </TabsContent>
        </Tabs>
      ) : (
        overviewCard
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
