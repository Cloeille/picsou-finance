import { Suspense, useMemo, useState, type ReactElement } from 'react'
import { useTranslation } from 'react-i18next'
import { Button as AstryxButton } from '@astryxdesign/core/Button'
import { Card as AstryxCard } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useDashboard } from '@/features/dashboard/hooks'
import { useBankSyncStatus } from '@/features/sync/hooks'
import { useRecurring, useUncategorized } from '@/features/budget/hooks'
import { ChristmasGifts } from '@/components/christmas/ChristmasGifts'
import { SnowCap } from '@/components/christmas/SnowCap'
import { Snowfall } from '@/components/christmas/Snowfall'
import { SnowfallToggle } from '@/components/christmas/SnowfallToggle'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { useReducedMotion } from '@/hooks/use-reduced-motion'
import { isChristmasSeason } from '@/lib/christmas'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { ArrowsClockwise, Plus } from '@phosphor-icons/react'
import { AllocationCard } from './AllocationCard'
import { FavouriteAccounts } from './FavouriteAccounts'
import { GoalsCard } from './GoalsCard'
import { PERIODS, pnlFromDate, type Period } from '@/lib/periods'
import { buildTodo } from './home-todo'
import { LiabilitiesCard } from './LiabilitiesCard'
import { MonthCard } from './MonthCard'
import { TodoCard } from './TodoCard'
import { WealthCard } from './WealthCard'
import { EXCLUDED_FINANCIAL, type WealthMode } from './wealth-mode'
import { toLocalIsoDate } from '@/lib/utils'
import { useAppStore } from '@/stores/app-store'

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
  // One "today" for the page's life, so the period, the cards and their tests agree on it.
  const [now] = useState(() => new Date())
  const [showSyncModal, setShowSyncModal] = useState(false)
  const [hasActiveSync, setHasActiveSync] = useState(false)
  const [showAddAccountModal, setShowAddAccountModal] = useState(false)
  const [addAccountMounted, setAddAccountMounted] = useState(false)
  const [range, setRange] = useState<Period>('1Y')
  const [wealthMode, setWealthMode] = useState<WealthMode>('net')
  const mountSyncModal = showSyncModal || hasActiveSync
  const christmasMode = useAppStore((s) => s.christmasMode)
  const christmas = christmasMode !== 'off' && isChristmasSeason(now)
  // Under "reduce motion" nothing falls, so there is nothing to stop either: no button.
  const canSnow = !useReducedMotion() && christmas
  // The snow goes beside the page's root, never in it: `space-y` would give it a margin that cuts
  // it 24 px above the window's bottom, and in browsers from before 2025 a container
  // (`@container`) holds its `fixed` children, so the snow would cover the column alone.
  const withSnow = (page: ReactElement) => (
    <>
      {canSnow && christmasMode === 'snowing' && <Snowfall />}
      {page}
    </>
  )

  const { data, isLoading, isError, refetch } = useDashboard()
  const { data: bankConnections } = useBankSyncStatus()
  const { data: uncategorized } = useUncategorized()
  // The whole list, the query the Recurring page reads, so answering there updates this line.
  const { data: recurring } = useRecurring()

  const holdingAccountIds = useMemo(
    () => new Set(data?.assets.filter(d => d.hasHoldings).map(d => d.accountId) ?? []),
    [data],
  )

  // In financial mode the allocation mirrors the figure's filter, so it never shows a group the
  // figure leaves out. Its shares are worked out over what remains.
  const displayDistribution = useMemo(() => {
    if (!data) return []
    return wealthMode === 'financial'
      ? data.distribution.filter(d => !EXCLUDED_FINANCIAL.has(d.accountType))
      : data.distribution
  }, [data, wealthMode])

  const syncLabel = t('dashboard.syncAccounts')
  // One title, the period that drives every figure of the page, one action. On a narrow header
  // the period fills the row and the sync button keeps its icon only.
  const header = (
    <PageHeader
      title={t('dashboard.title')}
      actions={
        <div className="flex w-full items-center gap-2 @[40rem]:w-auto">
          {/* On a narrow header the period takes the whole row: the flake sits on the title's.
              Astryx's controls are translucent: the page's own colour behind each of them keeps
              the falling flakes out of their labels. */}
          {canSnow && (
            <span className="absolute top-0 right-0 flex rounded-lg bg-background @[40rem]:static">
              <SnowfallToggle />
            </span>
          )}
          <div className="min-w-0 flex-1 rounded-lg bg-background @[40rem]:w-[272px] @[40rem]:flex-none">
            <SegmentedControl
              label={t('dashboard.period')}
              value={range}
              onChange={(v) => setRange(v as Period)}
              size="sm"
              layout="fill"
            >
              {PERIODS.map((r) => (
                <SegmentedControlItem key={r} value={r} label={t(`dashboard.periods.${r}`)} />
              ))}
            </SegmentedControl>
          </div>
          <span className="hidden rounded-lg bg-background @[40rem]:flex">
            <AstryxButton label={syncLabel} icon={<Icon icon={ArrowsClockwise} />} variant="secondary" onClick={() => setShowSyncModal(true)} />
          </span>
          <span className="flex rounded-lg bg-background @[40rem]:hidden">
            <AstryxButton label={syncLabel} icon={<Icon icon={ArrowsClockwise} />} variant="secondary" isIconOnly onClick={() => setShowSyncModal(true)} />
          </span>
        </div>
      }
    />
  )

  // A failed refresh still has cached figures. Keep the dialogs mounted so a draft survives.
  if (isError && !data) {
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
    return withSnow(
      <div className="@container relative space-y-6" aria-busy="true">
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
    recurringToConfirm: recurring?.filter((s) => s.status === 'SUGGESTED').length,
    liabilities: data.liabilities,
    goals: data.goalSummaries,
    today: toLocalIsoDate(now),
  })

  // The bottom row: allocation and goals always, debts when there are any. Three cards share
  // the wide grid in thirds and two in halves; on two columns the debts take a row of their own.
  const hasDebts = data.liabilities.length > 0
  const bottomCell = hasDebts ? '@min-[65rem]:col-span-4' : '@min-[65rem]:col-span-6'

  return withSnow(
    <div className="@container relative space-y-6">
      {header}

      {isError && <ErrorState title={t('common.error')} onRetry={() => void refetch()} />}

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
        <div className={`relative ${HERO_CELL}`}>
          {/* Before the card, so Tab meets the presents in the order the eye does; positioned,
              they still paint over it. An empty space has its first-account card right above:
              the presents would cover its text. */}
          {christmas && (
            <>
              <SnowCap />
              {!hasNoAccounts && <ChristmasGifts />}
            </>
          )}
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

      <FavouriteAccounts holdingAccountIds={holdingAccountIds} pnlFromDate={pnlFromDate(range, now)} range={range} />

      {/* Real estate, SCPI and the list of positions left this page for Accounts, where the
          properties and the investment accounts are listed. */}
      <div className={TOP_GRID}>
        <div className={bottomCell}><AllocationCard items={displayDistribution} /></div>
        <div className={bottomCell}><GoalsCard goals={data.goalSummaries} /></div>
        {hasDebts && (
          <div className={`@2xl:col-span-2 ${bottomCell}`}>
            <LiabilitiesCard liabilities={data.liabilities} />
          </div>
        )}
      </div>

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
