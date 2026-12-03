import { useQuery } from '@tanstack/react-query'
import { historyApi } from './api'
import { QUERY_STALE_TIMES } from '@/lib/constants'

function sameAccountIds(previous: unknown, current: readonly number[]): boolean {
  return (
    Array.isArray(previous) &&
    previous.length === current.length &&
    previous.every((id, index) => id === current[index])
  )
}

export function useHistory(accountIds: number[], months = 12, split = false, enabled = true) {
  return useQuery({
    queryKey: ['history', accountIds, months, split],
    queryFn: () => historyApi.getHistory(accountIds, months, split),
    staleTime: QUERY_STALE_TIMES.dashboard,
    enabled: enabled && accountIds.length > 0,
    placeholderData: (prev, prevQuery) =>
      sameAccountIds(prevQuery?.queryKey[1], accountIds) && prevQuery?.queryKey[3] === split
        ? prev
        : undefined,
  })
}
