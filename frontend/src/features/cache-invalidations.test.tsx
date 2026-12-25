import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ACCOUNT_VIEWS } from './sync/keys'
import { useToggleAccountVisibility } from './accounts/hooks'
import {
  useArchiveCategory,
  useCategorize,
  useUnarchiveCategory,
  useDeleteRecurring,
  useRecategorize,
  useUpdateCategory,
  useUpdateRecurring,
} from './budget/hooks'
import { useSetPriceAlias } from './analysis/hooks'
import { useCreateMember, useUpdateSharingSettings } from './family/hooks'
import { useDeleteManualContribution, useSetMonthOverride } from './goals/hooks'
import { useImportHomeBank } from './homebank/hooks'
import { useAddPeerLoanRepayment, useCreatePeerLoanFromTransaction } from './peer-loans/hooks'

const mocks = vi.hoisted(() => ({
  setVisibility: vi.fn().mockResolvedValue(undefined),
  categorize: vi.fn().mockResolvedValue(undefined),
  recategorize: vi.fn().mockResolvedValue(undefined),
  updateCategory: vi.fn().mockResolvedValue(undefined),
  archiveCategory: vi.fn().mockResolvedValue(undefined),
  unarchiveCategory: vi.fn().mockResolvedValue(undefined),
  updateRecurring: vi.fn().mockResolvedValue(undefined),
  deleteRecurring: vi.fn().mockResolvedValue(undefined),
  setMonthOverride: vi.fn().mockResolvedValue(undefined),
  deleteManualContribution: vi.fn().mockResolvedValue(undefined),
  executeHomeBank: vi.fn().mockResolvedValue(undefined),
  addRepayment: vi.fn().mockResolvedValue(undefined),
  createFromTransaction: vi.fn().mockResolvedValue(undefined),
  createMember: vi.fn().mockResolvedValue({ id: 1 }),
  updateSharingSettings: vi.fn().mockResolvedValue(undefined),
  setPriceAlias: vi.fn().mockResolvedValue({ ticker: 'L', target: 'T', editable: true }),
}))

vi.mock('./accounts/api', () => ({
  accountsApi: { setVisibility: mocks.setVisibility },
}))
vi.mock('./budget/api', () => ({
  budgetApi: {
    categorize: mocks.categorize,
    recategorize: mocks.recategorize,
    updateCategory: mocks.updateCategory,
    archiveCategory: mocks.archiveCategory,
    unarchiveCategory: mocks.unarchiveCategory,
    updateRecurring: mocks.updateRecurring,
    deleteRecurring: mocks.deleteRecurring,
  },
}))
vi.mock('./goals/api', () => ({
  goalsApi: {
    setMonthOverride: mocks.setMonthOverride,
    deleteManualContribution: mocks.deleteManualContribution,
  },
}))
vi.mock('./homebank/api', () => ({
  homeBankApi: { execute: mocks.executeHomeBank },
}))
vi.mock('./peer-loans/api', () => ({
  peerLoansApi: {
    addRepayment: mocks.addRepayment,
    createFromTransaction: mocks.createFromTransaction,
  },
}))
vi.mock('./analysis/api', () => ({
  analysisApi: { setPriceAlias: mocks.setPriceAlias },
}))
vi.mock('./family/api', () => ({
  familyApi: {
    createMember: mocks.createMember,
    updateSharingSettings: mocks.updateSharingSettings,
  },
}))

function createHarness() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const spy = vi.spyOn(queryClient, 'invalidateQueries')
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  )
  return { queryClient, spy, wrapper }
}

function invalidatedKeys(spy: { mock: { calls: unknown[][] } }) {
  return spy.mock.calls
    .map((args: unknown[]) => (args[0] as { queryKey?: unknown[] } | undefined)?.queryKey)
    .filter((k: unknown): k is unknown[] => Array.isArray(k))
}

describe('cache invalidations across feature mutations', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('ACCOUNT_VIEWS and HomeBank import invalidate all derived wealth and budget views', async () => {
    const syncRequired = [
      ['accounts'],
      ['dashboard'],
      ['history'],
      ['pnl'],
      ['net-worth-intraday'],
      ['budget'],
      ['goals'],
      ['dividends'],
    ]
    for (const key of syncRequired) {
      expect(ACCOUNT_VIEWS).toContainEqual(key)
    }

    const { spy, wrapper } = createHarness()
    const { result } = renderHook(() => useImportHomeBank(), { wrapper })
    await result.current.mutateAsync({ fileToken: 'tok', mappings: [] } as never)
    for (const key of [...syncRequired, ['analysis'], ['real-estate']]) {
      expect(invalidatedKeys(spy)).toContainEqual(key)
    }
  })

  it('useToggleAccountVisibility invalidates real-estate, peer-loans, and sync views too', async () => {
    const { spy, wrapper } = createHarness()
    const { result } = renderHook(() => useToggleAccountVisibility(), { wrapper })
    await result.current.mutateAsync({ id: 4, hidden: true })
    const keys = invalidatedKeys(spy)
    expect(keys).toContainEqual(['real-estate'])
    expect(keys).toContainEqual(['peer-loans', 'open'])
    expect(keys).toContainEqual(['peer-loans', 'overview'])
    expect(keys).toContainEqual(['sync'])
  })

  it('recurring series mutations refresh the list and the calendar projected from it', async () => {
    const { spy, wrapper } = createHarness()
    const { result: update } = renderHook(() => useUpdateRecurring(), { wrapper })
    await update.current.mutateAsync({ id: 3, data: { label: 'Gym', expectedAmount: -30, cadence: 'MONTHLY' } })
    // The list key also feeds the home page's "to confirm" line.
    expect(invalidatedKeys(spy)).toContainEqual(['budget', 'recurring'])
    expect(invalidatedKeys(spy)).toContainEqual(['budget', 'calendar'])

    spy.mockClear()
    const { result: remove } = renderHook(() => useDeleteRecurring(), { wrapper })
    await remove.current.mutateAsync(3)
    expect(invalidatedKeys(spy)).toContainEqual(['budget', 'recurring'])
    expect(invalidatedKeys(spy)).toContainEqual(['budget', 'calendar'])
  })

  it('goal month overrides and manual contributions refresh goal summary, list, and dashboard', async () => {
    const { queryClient, wrapper } = createHarness()
    const goalKeys = [['goals', 7, 'months'], ['goals', 7], ['goals'], ['dashboard']] as const

    const seed = () => {
      for (const key of goalKeys) queryClient.setQueryData(key, { ok: true })
    }

    seed()
    const { result: overrideHook } = renderHook(() => useSetMonthOverride(), { wrapper })
    await overrideHook.current.mutateAsync({ id: 7, ym: '2026-03', amount: 500 })
    for (const key of goalKeys) {
      expect(queryClient.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }

    seed()
    const { result: manualHook } = renderHook(() => useDeleteManualContribution(), { wrapper })
    await manualHook.current.mutateAsync({ id: 7, ym: '2026-03' })
    for (const key of goalKeys) {
      expect(queryClient.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
  })

  it('budget category and categorization mutations invalidate cached account transaction ledgers', async () => {
    const { queryClient, wrapper } = createHarness()
    queryClient.setQueryData(['accounts', 3, 'transactions'], [])
    queryClient.setQueryData(['accounts', 3, 'holdings'], [])

    const checkInvalidatesTxOnly = async (run: () => Promise<unknown>) => {
      queryClient.setQueryData(['accounts', 3, 'transactions'], [])
      queryClient.setQueryData(['accounts', 3, 'holdings'], [])
      await run()
      expect(queryClient.getQueryState(['accounts', 3, 'transactions'])?.isInvalidated).toBe(true)
      expect(queryClient.getQueryState(['accounts', 3, 'holdings'])?.isInvalidated).toBe(false)
    }

    const { result: categorize } = renderHook(() => useCategorize(), { wrapper })
    await checkInvalidatesTxOnly(() => categorize.current.mutateAsync({ id: 1, data: { categoryId: 2 } } as never))

    const { result: recategorize } = renderHook(() => useRecategorize(), { wrapper })
    await checkInvalidatesTxOnly(() => recategorize.current.mutateAsync())

    const { result: updateCat } = renderHook(() => useUpdateCategory(), { wrapper })
    await checkInvalidatesTxOnly(() => updateCat.current.mutateAsync({ id: 2, data: { name: 'Food' } } as never))

    const { result: archiveCat } = renderHook(() => useArchiveCategory(), { wrapper })
    await checkInvalidatesTxOnly(() => archiveCat.current.mutateAsync(2))

    // Undo after archiving: the ledgers showed the category archived and must show it back.
    const { result: unarchiveCat } = renderHook(() => useUnarchiveCategory(), { wrapper })
    await checkInvalidatesTxOnly(() => unarchiveCat.current.mutateAsync(2))
  })

  it('peer-loan mutations invalidate analysis, goals, and pnl', async () => {
    const { spy, wrapper } = createHarness()
    const { result: repay } = renderHook(() => useAddPeerLoanRepayment(11), { wrapper })
    await repay.current.mutateAsync({} as never)
    expect(invalidatedKeys(spy)).toEqual(expect.arrayContaining([['analysis'], ['goals'], ['pnl']]))

    spy.mockClear()
    const { result: fromTx } = renderHook(() => useCreatePeerLoanFromTransaction(), { wrapper })
    await fromTx.current.mutateAsync({} as never)
    expect(invalidatedKeys(spy)).toEqual(expect.arrayContaining([['analysis'], ['goals'], ['pnl']]))
  })

  it('family mutations invalidate the family dashboard', async () => {
    const { spy, wrapper } = createHarness()
    const { result: create } = renderHook(() => useCreateMember(), { wrapper })
    await create.current.mutateAsync({ displayName: 'Alex' })
    expect(invalidatedKeys(spy)).toContainEqual(['family', 'dashboard'])

    spy.mockClear()
    const { result: sharing } = renderHook(() => useUpdateSharingSettings(), { wrapper })
    await sharing.current.mutateAsync({ resourceType: 'ACCOUNTS', sharingLevel: 'ALL' })
    expect(invalidatedKeys(spy)).toContainEqual(['family', 'dashboard'])
  })

  it('a price alias refreshes what the line borrows from the followed instrument', async () => {
    const { spy, wrapper } = createHarness()
    const { result } = renderHook(() => useSetPriceAlias(), { wrapper })
    await result.current.mutateAsync({ accountId: 1, ticker: 'L', target: 'T' })
    expect(invalidatedKeys(spy)).toEqual(
      expect.arrayContaining([['price-history'], ['security-insight'], ['dividends'], ['analysis']]),
    )
  })

  it('a price alias refreshes the curves of the history it rebuilt', async () => {
    const { spy, wrapper } = createHarness()
    const { result } = renderHook(() => useSetPriceAlias(), { wrapper })
    await result.current.mutateAsync({ accountId: 1, ticker: 'L', target: null })
    expect(invalidatedKeys(spy)).toEqual(expect.arrayContaining([['accounts'], ['history'], ['pnl'], ['goals']]))
  })
})
