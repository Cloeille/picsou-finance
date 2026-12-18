import { keepPreviousData, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { useCallback } from 'react'
import { budgetApi } from './api'
import type {
  BudgetRequest,
  BudgetSettingsRequest,
  CashflowPeriod,
  CategorizationRuleRequest,
  CategoryRequest,
  CategorizeRequest,
  RecurringSeriesRequest,
  RecurringStatus,
  RuleMatchType,
} from '@/types/api'
import { QUERY_STALE_TIMES } from '@/lib/constants'

/**
 * Query keys are all rooted at `['budget', …]` so a single `invalidateQueries({ queryKey:
 * ['budget'] })` refreshes every derived view at once. We use that broad sweep after any
 * mutation that changes the underlying transactions/categories (categorizing, editing an
 * envelope, moving the payday cycle), since cashflow/allocation/budgets are all aggregations
 * over the same data. CRUD that only touches a leaf list invalidates just that leaf.
 */
const ROOT = ['budget'] as const

function invalidateAccountTransactions(queryClient: QueryClient) {
  return queryClient.invalidateQueries({
    predicate: (query) => query.queryKey[0] === 'accounts' && query.queryKey[2] === 'transactions',
  })
}

// ─── Categories ──────────────────────────────────────────────────────────────

export function useCategories() {
  return useQuery({
    queryKey: ['budget', 'categories'],
    queryFn: budgetApi.listCategories,
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useCreateCategory() {
  return useInvalidatingMutation({
    mutationFn: (data: CategoryRequest) => budgetApi.createCategory(data),
    invalidates: [['budget', 'categories']],
    awaitRefresh: true,
  })
}

export function useUpdateCategory() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: CategoryRequest }) =>
      budgetApi.updateCategory(id, data),
    onSuccess: () => invalidateAccountTransactions(queryClient),
    invalidates: [ROOT],
    awaitRefresh: true,
  })
}

export function useArchiveCategory() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: (id: number) => budgetApi.archiveCategory(id),
    onSuccess: () => invalidateAccountTransactions(queryClient),
    invalidates: [ROOT],
    awaitRefresh: true,
  })
}

export function useUnarchiveCategory() {
  const queryClient = useQueryClient()
  // The mirror of archiving, which Undo runs right after it: every view archiving refreshed has
  // to show the category again.
  return useInvalidatingMutation({
    mutationFn: (id: number) => budgetApi.unarchiveCategory(id),
    onSuccess: () => invalidateAccountTransactions(queryClient),
    invalidates: [ROOT],
    awaitRefresh: true,
  })
}

// ─── Categorization rules ────────────────────────────────────────────────────

export function useRules() {
  return useQuery({
    queryKey: ['budget', 'rules'],
    queryFn: budgetApi.listRules,
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useCreateRule() {
  return useInvalidatingMutation({
    mutationFn: (data: CategorizationRuleRequest) => budgetApi.createRule(data),
    invalidates: [['budget', 'rules']],
    awaitRefresh: true,
  })
}

export function useUpdateRule() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: CategorizationRuleRequest }) =>
      budgetApi.updateRule(id, data),
    invalidates: [['budget', 'rules']],
    awaitRefresh: true,
  })
}

export function useDeleteRule() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => budgetApi.deleteRule(id),
    invalidates: [['budget', 'rules']],
    awaitRefresh: true,
  })
}

export function usePreviewRule(matchType: RuleMatchType, pattern: string) {
  const trimmed = pattern.trim()
  return useQuery({
    queryKey: ['budget', 'rule-preview', matchType, trimmed],
    queryFn: ({ signal }) => budgetApi.previewRule({ matchType, pattern: trimmed }, signal),
    enabled: trimmed.length > 0,
    staleTime: 0,
  })
}

export function useRecategorize() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: () => budgetApi.recategorize(),
    onSuccess: () => invalidateAccountTransactions(queryClient),
    invalidates: [ROOT],
    awaitRefresh: true,
  })
}

// ─── To-categorize inbox ─────────────────────────────────────────────────────

export function useUncategorized() {
  return useQuery({
    queryKey: ['budget', 'uncategorized'],
    queryFn: budgetApi.listUncategorized,
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useCategorize() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: CategorizeRequest }) =>
      budgetApi.categorize(id, data),
    // This covers the rule list, budget totals and transaction badges on every page.
    // A second invalidation in the caller would restart the active requests.
    onSuccess: () => {
      void invalidateAccountTransactions(queryClient)
    },
    invalidates: [ROOT, ['dashboard']],
  })
}

/**
 * Files several operations at once, or puts them back with `categoryId: null`: the Operations
 * table's own changes, its bulk action and every undo. The batch refreshes once, and does so even
 * when one request failed, since the others may have gone through before it.
 */
export function useCategorizeMany() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: async (items: readonly { id: number; categoryId: number | null }[]) => {
      const results = await Promise.allSettled(
        items.map((item) => budgetApi.categorize(item.id, { categoryId: item.categoryId, createRule: false })),
      )
      const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected')
      if (failed) throw failed.reason
    },
    when: 'settled',
    onSettled: () => {
      void invalidateAccountTransactions(queryClient)
    },
    invalidates: [ROOT, ['dashboard']],
  })
}

/** Poll the async AI categorization job; auto-refetches every 2 s while running. */
export function useCategorizeAiStatus(enabled: boolean) {
  return useQuery({
    queryKey: ['budget', 'ai-job'],
    queryFn: budgetApi.getCategorizeAiStatus,
    enabled,
    refetchInterval: (q) => (q.state.data?.running ? 2000 : false),
  })
}

/** Start an async AI categorization job and seed the query cache with the initial status. */
export function useStartCategorizeAi() {
  return useInvalidatingMutation({
    mutationFn: () => budgetApi.startCategorizeAi(),
    writesTo: ['budget', 'ai-job'],
  })
}

// ─── Envelopes ───────────────────────────────────────────────────────────────

export function useBudgets() {
  return useQuery({
    queryKey: ['budget', 'budgets'],
    queryFn: budgetApi.listBudgets,
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useCreateBudget() {
  return useInvalidatingMutation({
    mutationFn: (data: BudgetRequest) => budgetApi.createBudget(data),
    invalidates: [['budget', 'budgets']],
    awaitRefresh: true,
  })
}

export function useUpdateBudget() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: BudgetRequest }) =>
      budgetApi.updateBudget(id, data),
    invalidates: [['budget', 'budgets']],
    awaitRefresh: true,
  })
}

export function useDeleteBudget() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => budgetApi.deleteBudget(id),
    invalidates: [['budget', 'budgets']],
    awaitRefresh: true,
  })
}

// ─── Settings (payday cycle) ─────────────────────────────────────────────────

export function useBudgetSettings() {
  return useQuery({
    queryKey: ['budget', 'settings'],
    queryFn: budgetApi.getSettings,
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useUpdateBudgetSettings() {
  return useInvalidatingMutation({
    mutationFn: (data: BudgetSettingsRequest) => budgetApi.updateSettings(data),
    // The cycle boundary changes every spent/income figure → refresh the whole module.
    invalidates: [ROOT],
    awaitRefresh: true,
  })
}

/**
 * Returns a builder that maps a brand id to its opt-in logo proxy URL, or `null` when logos
 * are disabled or the id is missing. Call this once at the top of a list component, then apply
 * the returned function per row — that keeps it out of loops (no rules-of-hooks violation) and
 * reads the (cached) settings only once. The URL is same-origin, so `<img>` sends the auth cookie.
 */
export function useMerchantLogoUrl(): (brandId: number | null | undefined) => string | null {
  const { data: settings } = useBudgetSettings()
  const enabled = settings?.logoFetchEnabled ?? false
  return useCallback(
    (brandId) => (enabled && brandId != null ? `/api/merchants/${brandId}/logo` : null),
    [enabled],
  )
}

// ─── Cashflow & allocation ───────────────────────────────────────────────────

export function useCashflow(period: CashflowPeriod, anchor?: string) {
  return useQuery({
    queryKey: ['budget', 'cashflow', period, anchor ?? 'now'],
    queryFn: () => budgetApi.getCashflow(period, anchor),
    staleTime: QUERY_STALE_TIMES.budget,
    placeholderData: keepPreviousData,
  })
}

export function useAllocation(period: CashflowPeriod, anchor?: string) {
  return useQuery({
    queryKey: ['budget', 'allocation', period, anchor ?? 'now'],
    queryFn: () => budgetApi.getAllocation(period, anchor),
    staleTime: QUERY_STALE_TIMES.budget,
    placeholderData: keepPreviousData,
  })
}

export function useCashflowFlow(period: CashflowPeriod, anchor?: string) {
  return useQuery({
    queryKey: ['budget', 'flow', period, anchor ?? 'now'],
    queryFn: () => budgetApi.getCashflowFlow(period, anchor),
    staleTime: QUERY_STALE_TIMES.budget,
    placeholderData: keepPreviousData,
  })
}

// ─── Spending breakdown & drill ──────────────────────────────────────────────

export function useSpendingByCategory(period: CashflowPeriod, anchor?: string) {
  return useQuery({
    queryKey: ['budget', 'spending', period, anchor ?? 'now'],
    queryFn: () => budgetApi.getSpendingByCategory(period, anchor),
    staleTime: QUERY_STALE_TIMES.budget,
    placeholderData: keepPreviousData,
  })
}

export function useCategoryDetail(categoryId: number, period: CashflowPeriod, anchor?: string) {
  return useQuery({
    queryKey: ['budget', 'spending', 'category', categoryId, period, anchor ?? 'now'],
    queryFn: () => budgetApi.getCategoryDetail(categoryId, period, anchor),
    staleTime: QUERY_STALE_TIMES.budget,
    // Another period of the same category stays on screen while the new one loads, so the period
    // controls do not jump. Another category does not: a sub-category opened from its parent
    // would show the parent's name and amount until it loaded.
    placeholderData: (previous, previousQuery) =>
      previousQuery?.queryKey[3] === categoryId ? previous : undefined,
    enabled: Number.isFinite(categoryId) && categoryId > 0,
  })
}

// ─── Recurring series ────────────────────────────────────────────────────────

export function useRecurring(status?: RecurringStatus) {
  return useQuery({
    queryKey: ['budget', 'recurring', status ?? 'all'],
    queryFn: () => budgetApi.listRecurring(status),
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

export function useRecurringCalendar(horizonDays = 60) {
  return useQuery({
    queryKey: ['budget', 'calendar', horizonDays],
    queryFn: () => budgetApi.getCalendar(horizonDays),
    staleTime: QUERY_STALE_TIMES.budget,
  })
}

// Every series mutation can change both the list and the calendar projected from it.
function useRecurringMutation<TArgs>(fn: (args: TArgs) => Promise<unknown>) {
  return useInvalidatingMutation({
    mutationFn: fn,
    invalidates: [['budget', 'recurring'], ['budget', 'calendar']],
  })
}

export function useCreateRecurring() {
  return useRecurringMutation((data: RecurringSeriesRequest) => budgetApi.createRecurring(data))
}

export function useUpdateRecurring() {
  return useRecurringMutation(({ id, data }: { id: number; data: RecurringSeriesRequest }) =>
    budgetApi.updateRecurring(id, data))
}

export function useConfirmRecurring() {
  return useRecurringMutation((id: number) => budgetApi.confirmRecurring(id))
}

export function useIgnoreRecurring() {
  return useRecurringMutation((id: number) => budgetApi.ignoreRecurring(id))
}

export function useDeleteRecurring() {
  return useRecurringMutation((id: number) => budgetApi.deleteRecurring(id))
}

export function useDetectRecurring() {
  return useInvalidatingMutation({
    // No variables: detection scans existing transactions and upserts SUGGESTED series.
    mutationFn: () => budgetApi.detectRecurring(),
    invalidates: [['budget', 'recurring'], ['budget', 'calendar']],
  })
}

/**
 * Acknowledge a series' price step (the new amount stays), or reject a silent auto-confirm. The
 * page uses the first; the backend picks by the series' state.
 */
export function useUndoRecurring() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => budgetApi.undoRecurring(id),
    invalidates: [['budget', 'recurring'], ['budget', 'calendar']],
  })
}

export function useTransactions(params: {
  from: string
  to: string
  accountId?: number
  categoryId?: number
}) {
  return useQuery({
    queryKey: ['budget', 'transactions', params],
    queryFn: () => budgetApi.searchTransactions(params.from, params.to, params.accountId, params.categoryId),
    // The Operations tab knows its range only once the member's cycle start day has loaded.
    enabled: params.from !== '' && params.to !== '',
    staleTime: QUERY_STALE_TIMES.budget,
  })
}
