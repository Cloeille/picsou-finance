import { Suspense, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import { Button as AstryxButton } from '@astryxdesign/core/Button'
import { Card as AstryxCard } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useDashboard } from '@/features/dashboard/hooks'
import { useBankSyncStatus } from '@/features/sync/hooks'
import { useUncategorized } from '@/features/budget/hooks'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { PageHeader } from '@/components/shared/PageHeader'
import { DistributionPie } from '@/components/shared/DistributionPie'
import { ErrorState } from '@/components/shared/ErrorState'
import { HoldingsCard } from '@/components/shared/HoldingsCard'
import { LiabilitiesCard } from '@/components/shared/LiabilitiesCard'
import { RealEstateSummaryCard } from '@/components/property/RealEstateSummaryCard'
import { lazyWithRetry } from '@/lib/chunk-reload'
import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  CardAction,
} from '@/components/ui/card'
import {
  Item,
  ItemContent,
  ItemDescription,
  ItemFooter,
  ItemGroup,
} from '@/components/ui/item'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { ArrowsClockwise, Plus } from '@phosphor-icons/react'
import { FavouriteAccounts } from './FavouriteAccounts'
import { HOME_RANGES, pnlFromDate, type HomeRange } from './home-period'
import { buildTodo } from './home-todo'
import { MonthCard } from './MonthCard'
import { TodoCard } from './TodoCard'
import { WealthCard } from './WealthCard'
import { EXCLUDED_FINANCIAL, type WealthMode } from './wealth-mode'
import { buildBackState } from '@/lib/back-navigation'
import { formatPercent, toLocalIsoDate } from '@/lib/utils'

const AddAccountModal = lazyWithRetry(() =>
  import('@/components/shared/AddAccountModal').then((m) => ({ default: m.AddAccountModal })),
)
const SyncAllModal = lazyWithRetry(() =>
  import('@/components/sync/SyncAllModal').then((m) => ({ default: m.SyncAllModal })),
)

/**
 * The top grid follows the width of this page, not of the screen (container queries on the
 * root): the menu takes 260 px from 1024 px on, so the same screen can leave 700 px or 1100 px.
 * Three columns need about 1040 px, two about 670 px.
 */
const TOP_GRID = 'grid grid-cols-1 gap-4 @2xl:grid-cols-2 @min-[65rem]:grid-cols-12'
const HERO_CELL = '@2xl:col-span-2 @min-[65rem]:col-span-8'
const SIDE_CELL =
  'grid gap-4 @2xl:col-span-2 @2xl:grid-cols-2 @min-[65rem]:col-span-4 @min-[65rem]:flex @min-[65rem]:flex-col'

export function DashboardPage() {
  const { t } = useTranslation()
  const location = useLocation()
  // One "today" for the page's life, so the period, the cards and their tests agree on it.
  const [now] = useState(() => new Date())
  const [showSyncModal, setShowSyncModal] = useState(false)
  const [hasActiveSync, setHasActiveSync] = useState(false)
  const [showAddAccountModal, setShowAddAccountModal] = useState(false)
  const [addAccountMounted, setAddAccountMounted] = useState(false)
  const [range, setRange] = useState<HomeRange>('1Y')
  const [wealthMode, setWealthMode] = useState<WealthMode>('net')
  const mountSyncModal = showSyncModal || hasActiveSync

  const { data, isLoading, isError, refetch } = useDashboard()
  const { data: bankConnections } = useBankSyncStatus()
  const { data: uncategorized } = useUncategorized()

  const holdingAccountIds = useMemo(
    () => new Set(data?.assets.filter(d => d.hasHoldings).map(d => d.accountId) ?? []),
    [data],
  )

  // Distribution shown beside the hero: in financial mode it mirrors the same
  // filter as the headline value and the history curve, so the donut never
  // shows a category the figure excludes. Percentages are recomputed over the
  // filtered total — the backend shares cover the whole portfolio.
  const displayDistribution = useMemo(() => {
    if (!data) return []
    if (wealthMode !== 'financial') return data.distribution
    const filtered = data.distribution.filter(d => !EXCLUDED_FINANCIAL.has(d.accountType))
    const total = filtered.reduce((s, d) => s + d.balanceEur, 0)
    if (total <= 0) return filtered.map(d => ({ ...d, percentage: 0 }))
    return filtered.map(d => ({ ...d, percentage: (d.balanceEur / total) * 100 }))
  }, [data, wealthMode])

  const syncLabel = t('dashboard.syncAccounts')
  // One title, the period that drives every figure of the page, one action. On a narrow header
  // the period fills the row and the sync button keeps its icon only.
  const header = (
    <PageHeader
      title={t('dashboard.title')}
      actions={
        <div className="flex w-full items-center gap-2 @[40rem]:w-auto">
          <div className="min-w-0 flex-1 @[40rem]:w-[272px] @[40rem]:flex-none">
            <SegmentedControl
              label={t('dashboard.period')}
              value={range}
              onChange={(v) => setRange(v as HomeRange)}
              size="sm"
              layout="fill"
            >
              {HOME_RANGES.map((r) => (
                <SegmentedControlItem key={r} value={r} label={t(`dashboard.periods.${r}`)} />
              ))}
            </SegmentedControl>
          </div>
          <span className="hidden @[40rem]:block">
            <AstryxButton label={syncLabel} icon={<Icon icon={ArrowsClockwise} />} variant="secondary" onClick={() => setShowSyncModal(true)} />
          </span>
          <span className="@[40rem]:hidden">
            <AstryxButton label={syncLabel} icon={<Icon icon={ArrowsClockwise} />} variant="secondary" isIconOnly onClick={() => setShowSyncModal(true)} />
          </span>
        </div>
      }
    />
  )

  if (isError) {
    return (
      <div className="space-y-6">
        <PageHeader title={t('dashboard.title')} />
        <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
      </div>
    )
  }

  if (isLoading || !data) {
    // The header does not wait for the figures, and the placeholders take the grid and about
    // the height of the cards they stand for, so little moves when the figures arrive.
    return (
      <div className="@container space-y-6" aria-busy="true">
        {header}
        <div className={TOP_GRID}>
          <div className={HERO_CELL}><Skeleton height={420} /></div>
          <div className={SIDE_CELL}>
            <Skeleton height={200} />
            <Skeleton height={200} />
          </div>
        </div>
      </div>
    )
  }

  const hasNoAccounts =
    data.assets.length === 0 &&
    data.liabilities.length === 0 &&
    data.totalNetWorth === 0

  const todo = buildTodo({
    banks: bankConnections,
    uncategorizedCount: uncategorized?.length,
    liabilities: data.liabilities,
    goals: data.goalSummaries,
    today: toLocalIsoDate(now),
  })

  return (
    <div className="@container space-y-6">
      {header}

      {/* First-account call to action for an empty space */}
      {hasNoAccounts && (
        <AstryxCard padding={5}>
          <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex flex-col gap-1">
              <Text weight="semibold">{t('desktop.emptyDashboard.title')}</Text>
              <Text color="secondary">{t('desktop.emptyDashboard.description')}</Text>
            </div>
            <AstryxButton
              label={t('desktop.emptyDashboard.cta')}
              icon={<Icon icon={Plus} />}
              variant="primary"
              onClick={() => {
                setAddAccountMounted(true)
                setShowAddAccountModal(true)
              }}
            />
          </div>
        </AstryxCard>
      )}

      {/* The figure and its curve, and beside them what needs a decision and the month so far. */}
      <div className={TOP_GRID}>
        <div className={HERO_CELL}>
          <WealthCard data={data} mode={wealthMode} onModeChange={setWealthMode} range={range} now={now} />
        </div>
        <div className={SIDE_CELL}>
          <TodoCard items={todo} onFixBanks={() => setShowSyncModal(true)} />
          {/* Grows in the stacked column, so the column ends level with the hero card. */}
          <div className="@min-[65rem]:flex-1">
            <MonthCard />
          </div>
        </div>
      </div>

      <FavouriteAccounts holdingAccountIds={holdingAccountIds} pnlFromDate={pnlFromDate(range, now)} />

      <DistributionPie data={displayDistribution} />

      {/* Property wealth: gross, mortgage debt and the equity between them. Renders nothing
          when the member owns no visible property or SCPI. */}
      {data.assets.some(d => d.accountType === 'REAL_ESTATE' || d.accountType === 'SCPI') && (
        <RealEstateSummaryCard />
      )}

      {/* Goals section */}
      <Card>
        <CardHeader>
          <CardTitle>{t('dashboard.goals')}</CardTitle>
          {data.goalSummaries.length > 0 && (
            <CardAction>
              <Button variant="outline" size="sm" asChild>
                <Link to="/goals">
                  <Plus />
                  {t('dashboard.newGoal')}
                </Link>
              </Button>
            </CardAction>
          )}
        </CardHeader>
        <CardContent>
          {data.goalSummaries.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('dashboard.noGoals')}</p>
          ) : (
            <ItemGroup className="gap-3">
              {/* Savings targets only — the backend already filters recurring plans out of
                  goalSummaries, and this card is built entirely around a completion percentage. */}
              {data.goalSummaries
                .filter((g) => g.percentComplete != null && g.targetAmount != null)
                .sort((a, b) => (b.percentComplete ?? 0) - (a.percentComplete ?? 0))
                .slice(0, 3)
                .map((goal) => (
                <Link
                  key={goal.id}
                  to={`/goals/${goal.id}`}
                  state={buildBackState(location)}
                  className="block rounded-xl transition-colors hover:bg-muted/70"
                >
                  <Item
                    variant="muted"
                    className="flex-col items-stretch rounded-xl px-4 py-3 gap-4 cursor-pointer"
                  >
                    <ItemContent className="gap-3">
                      <ItemDescription className="cn-font-heading text-sm font-semibold text-foreground">
                        {goal.name}
                      </ItemDescription>
                      <CurrencyDisplay
                        value={goal.currentTotal}
                        className="text-3xl font-semibold tabular-nums"
                      />
                      <Progress value={goal.percentComplete ?? 0} />
                    </ItemContent>
                    <ItemFooter>
                      <span className="text-sm text-muted-foreground">
                        {formatPercent(goal.percentComplete ?? 0, { fractionDigits: 0 })} {t('dashboard.achieved')}
                      </span>
                      <CurrencyDisplay
                        value={goal.targetAmount ?? 0}
                        className="text-sm font-medium tabular-nums"
                      />
                    </ItemFooter>
                  </Item>
                </Link>
              ))}
              {data.goalSummaries.length > 3 && (
                <Button variant="ghost" size="sm" className="w-full" asChild>
                  <Link to="/goals">
                    {t('dashboard.otherGoals', { count: data.goalSummaries.length - 3 })}
                  </Link>
                </Button>
              )}
            </ItemGroup>
          )}
        </CardContent>
      </Card>

      {/* Liabilities overview */}
      {data.liabilities.length > 0 && (
        <LiabilitiesCard
          liabilities={data.liabilities}
          totalMonthlyPayment={data.totalMonthlyPayment ?? null}
        />
      )}

      {/* Holdings overview */}
      <HoldingsCard />

      {/* Sync all modal (mounted only while open or finishing an in-modal sync) */}
      {mountSyncModal && (
        <Suspense fallback={null}>
          <SyncAllModal
            open={showSyncModal}
            onOpenChange={setShowSyncModal}
            onActiveSyncChange={setHasActiveSync}
          />
        </Suspense>
      )}

      {/* Add first account modal (mounted on first open so Manual/Property sub-dialogs survive picker close) */}
      {addAccountMounted && (
        <Suspense fallback={null}>
          <AddAccountModal open={showAddAccountModal} onOpenChange={setShowAddAccountModal} />
        </Suspense>
      )}
    </div>
  )
}
