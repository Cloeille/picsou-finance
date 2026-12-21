import { useQuery } from '@tanstack/react-query'
import { dashboardApi } from './api'
import { QUERY_STALE_TIMES } from '@/lib/constants'

function sameAccountIds(previous: unknown, current: readonly number[]): boolean {
  return (
    Array.isArray(previous) &&
    previous.length === current.length &&
    previous.every((id, index) => id === current[index])
  )
}

export function useDashboard(range?: string) {
  return useQuery({
    queryKey: range ? ['dashboard', range] : ['dashboard'],
    queryFn: () => dashboardApi.get(range),
    staleTime: QUERY_STALE_TIMES.dashboard,
    // An installed web app stays mounted in the background, so coming back to it must
    // refetch balances that went stale. staleTime keeps this to data older than five
    // minutes; the global default stays off so unrelated queries and form drafts are
    // not refetched.
    refetchOnWindowFocus: true,
  })
}

export function useNetWorthIntraday(accountIds: number[], enabled: boolean) {
  return useQuery({
    queryKey: ['net-worth-intraday', accountIds],
    queryFn: () => dashboardApi.getIntraday(accountIds),
    enabled: enabled && accountIds.length > 0,
    staleTime: 2 * 60 * 1000, // 2 minutes
  })
}

export function usePnl(accountIds: number[], from?: string) {
  return useQuery({
    queryKey: ['pnl', accountIds, from],
    queryFn: () => dashboardApi.getPnl(accountIds, from),
    enabled: accountIds.length > 0,
    staleTime: QUERY_STALE_TIMES.dashboard,
    refetchOnWindowFocus: true,
    placeholderData: (prev, prevQuery) =>
      sameAccountIds(prevQuery?.queryKey[1], accountIds) ? prev : undefined,
  })
}
