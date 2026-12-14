import { runSpeculativePrefetch } from '@/lib/chunk-reload'
import * as pages from './lazy-pages'

type RouteLoader = () => Promise<unknown>

const loadAccounts = () => import('@/pages/accounts/AccountsPage')
const loadAnalysis = () => import('@/pages/analysis/AnalysisPage')
const loadGoals = () => import('@/pages/goals/GoalsPage')
const loadFamily = () => import('@/pages/family/FamilyDashboardPage')
const loadSettings = () => import('@/pages/settings/SettingsPage')
const loadSync = () => import('@/pages/sync/SyncPage')
const loadAdmin = () => import('@/pages/admin/AdminPage')

/**
 * JS-chunk-only loaders for top-level and Budget routes.
 *
 * Nested `/budget/*` entries preload both `BudgetLayout` and the target leaf page in
 * parallel so navigating to `/budget` avoids two sequential downloads without
 * pulling `BudgetLayout` (and its feature hooks) into the initial entry bundle.
 *
 * Intentionally never triggers API data prefetches on hover/focus.
 */
const ROUTE_LOADERS: Record<string, readonly RouteLoader[]> = {
  '/': [pages.DashboardPage.preload],
  '/accounts': [loadAccounts],
  '/analysis': [loadAnalysis],
  '/goals': [loadGoals],
  '/budget': [pages.BudgetLayout.preload, pages.BudgetOverviewPage.preload],
  '/budget/spending': [pages.BudgetLayout.preload, pages.SpendingPage.preload],
  '/budget/subscriptions': [pages.BudgetLayout.preload, pages.SubscriptionsPage.preload],
  '/budget/envelopes': [pages.BudgetLayout.preload, pages.EnvelopesPage.preload],
  '/budget/review': [pages.BudgetLayout.preload, pages.ReviewPage.preload],
  '/budget/transactions': [pages.BudgetLayout.preload, pages.BudgetTransactionsPage.preload],
  '/budget/settings': [pages.BudgetLayout.preload, pages.BudgetSettingsPage.preload],
  '/family': [loadFamily],
  '/settings': [loadSettings],
  '/sync': [loadSync],
  '/admin': [loadAdmin],
}

export function normalizeRoutePath(path: string): string {
  const withoutHash = path.split('#', 1)[0] ?? ''
  const withoutQuery = withoutHash.split('?', 1)[0] ?? ''
  if (withoutQuery.length > 1 && withoutQuery.endsWith('/')) {
    return withoutQuery.slice(0, -1)
  }
  return withoutQuery
}

export function isSaveDataEnabled(): boolean {
  if (typeof navigator === 'undefined') return false
  const connection = (navigator as { connection?: { saveData?: boolean } }).connection
  return connection?.saveData === true
}

export function createRoutePrefetcher(
  loaders: Record<string, readonly RouteLoader[]>,
  shouldSkip: () => boolean = isSaveDataEnabled,
) {
  const started = new Set<RouteLoader>()

  return function prefetch(path: string): void {
    if (shouldSkip()) return
    const key = normalizeRoutePath(path)
    if (!Object.hasOwn(loaders, key)) return
    const entry = loaders[key]

    for (const loader of entry) {
      if (started.has(loader)) continue
      started.add(loader)
      void Promise.resolve()
        .then(() => runSpeculativePrefetch(loader))
        .catch(() => {
          // Transient offline/network failure: drop from set so the next hover retries.
          started.delete(loader)
        })
    }
  }
}

export const prefetchRoute = createRoutePrefetcher(ROUTE_LOADERS)
