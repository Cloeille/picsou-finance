import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import { useEffect, useState, type ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useBudgetSettings } from '@/features/budget/hooks'
import { createQueryClient } from '@/lib/query-client'

const api = vi.hoisted(() => ({
  dashboardGet: vi.fn(),
  dashboardGetPnl: vi.fn(),
  accountsList: vi.fn(),
  accountsListAll: vi.fn(),
  accountGet: vi.fn(),
  accountPositions: vi.fn(),
  accountHoldings: vi.fn(),
  accountHoldingsBatch: vi.fn(),
  accountPrices: vi.fn(),
  budgetSettings: vi.fn(),
}))

vi.mock('@/features/dashboard/api', () => ({
  dashboardApi: { get: api.dashboardGet, getPnl: api.dashboardGetPnl },
}))

vi.mock('@/features/accounts/api', () => ({
  accountsApi: {
    list: api.accountsList,
    listAll: api.accountsListAll,
    get: api.accountGet,
    positions: api.accountPositions,
    holdings: api.accountHoldings,
    holdingsBatch: api.accountHoldingsBatch,
    prices: api.accountPrices,
  },
  realEstateApi: {},
}))

vi.mock('@/features/budget/api', () => ({
  budgetApi: { getSettings: api.budgetSettings },
}))

import {
  useAccount,
  useAccountPositions,
  useAccounts,
  useAllAccounts,
  useHoldingsWithLivePrices,
  usePortfolio,
} from '@/features/accounts/hooks'
import { useDashboard, usePnl } from '@/features/dashboard/hooks'

const originalVisibility = Object.getOwnPropertyDescriptor(document, 'visibilityState')

function setVisibility(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => state })
  window.dispatchEvent(new Event('visibilitychange'))
}

function wrapperFor(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

interface ForegroundCase {
  name: string
  queryKey: readonly unknown[]
  useQueriesUnderTest: () => { isSuccess: boolean }
  apiCall: ReturnType<typeof vi.fn>
  arrange: () => void
}

const cases: ForegroundCase[] = [
  {
    name: 'useDashboard',
    queryKey: ['dashboard'],
    useQueriesUnderTest: () => useDashboard(),
    apiCall: api.dashboardGet,
    arrange: () => { api.dashboardGet.mockResolvedValue({ totalNetWorth: 1000 }) },
  },
  {
    name: 'usePnl',
    queryKey: ['pnl', [1], '2026-01-01'],
    useQueriesUnderTest: () => usePnl([1], '2026-01-01'),
    apiCall: api.dashboardGetPnl,
    arrange: () => {
      api.dashboardGetPnl.mockResolvedValue({ total: 1000, invested: 900, pnl: 100, pnlPercent: 11.11 })
    },
  },
  {
    name: 'useAccounts',
    queryKey: ['accounts'],
    useQueriesUnderTest: () => useAccounts(),
    apiCall: api.accountsList,
    arrange: () => { api.accountsList.mockResolvedValue([]) },
  },
  {
    name: 'useAllAccounts',
    queryKey: ['accounts', 'all'],
    useQueriesUnderTest: () => useAllAccounts(),
    apiCall: api.accountsListAll,
    arrange: () => { api.accountsListAll.mockResolvedValue([]) },
  },
  {
    name: 'useAccount',
    queryKey: ['accounts', 42],
    useQueriesUnderTest: () => useAccount(42),
    apiCall: api.accountGet,
    arrange: () => { api.accountGet.mockResolvedValue({ id: 42, name: 'PEA', type: 'PEA' }) },
  },
  {
    name: 'useAccountPositions',
    queryKey: ['accounts', 42, 'positions'],
    useQueriesUnderTest: () => useAccountPositions(42, true),
    apiCall: api.accountPositions,
    arrange: () => { api.accountPositions.mockResolvedValue([]) },
  },
  {
    name: 'usePortfolio',
    queryKey: ['accounts', 'portfolio'],
    useQueriesUnderTest: () => usePortfolio(),
    apiCall: api.accountHoldingsBatch,
    arrange: () => {
      api.accountsList.mockResolvedValue([
        { id: 1, name: 'PEA', type: 'PEA', color: '#6366f1', isManual: true },
      ])
      api.accountHoldingsBatch.mockResolvedValue({
        1: [{
          ticker: 'AAA',
          name: 'AAA',
          quantity: 2,
          currentPrice: 10,
          quoteCurrency: 'EUR',
          currentValueEur: 20,
          costBasisEur: 15,
          pnlEur: 5,
          pnlPercent: 33.33,
          priceUpdatedAt: null,
          priceAsOf: null,
          priceStale: false,
        }],
      })
      api.accountPrices.mockResolvedValue({ AAA: 11 })
    },
  },
  {
    name: 'useHoldingsWithLivePrices',
    queryKey: ['accounts', 42, 'holdings'],
    useQueriesUnderTest: () => useHoldingsWithLivePrices(42, true),
    apiCall: api.accountHoldings,
    arrange: () => {
      api.accountHoldings.mockResolvedValue([])
      api.accountGet.mockResolvedValue({ id: 42, name: 'CTO', type: 'COMPTE_TITRES' })
    },
  },
]

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-01-01T12:00:00Z'))
  api.dashboardGet.mockReset()
  api.dashboardGetPnl.mockReset()
  api.accountsList.mockReset()
  api.accountsListAll.mockReset()
  api.accountGet.mockReset()
  api.accountPositions.mockReset()
  api.accountHoldings.mockReset()
  api.accountHoldingsBatch.mockReset()
  api.accountPrices.mockReset()
  api.budgetSettings.mockReset()
  setVisibility('visible')
})

afterEach(() => {
  vi.useRealTimers()
  if (originalVisibility) Object.defineProperty(document, 'visibilityState', originalVisibility)
  else Reflect.deleteProperty(document, 'visibilityState')
})

describe.each(cases)('$name', ({ queryKey, useQueriesUnderTest, apiCall, arrange }) => {
  it('refetches stale data when the app comes back to the foreground', async () => {
    arrange()
    const client = createQueryClient()
    const { result } = renderHook(useQueriesUnderTest, { wrapper: wrapperFor(client) })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(apiCall).toHaveBeenCalledTimes(1)

    const query = client.getQueryCache().find({ queryKey })
    expect(query).toBeDefined()
    // 1 ms after the epoch is older than any staleTime without reading the real clock.
    act(() => { query!.setState({ dataUpdatedAt: 1 }) })

    act(() => { setVisibility('hidden') })
    act(() => { setVisibility('visible') })

    await waitFor(() => expect(apiCall).toHaveBeenCalledTimes(2))
  })

  it('does not refetch fresh data when the app comes back to the foreground', async () => {
    arrange()
    const client = createQueryClient()
    const { result } = renderHook(useQueriesUnderTest, { wrapper: wrapperFor(client) })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(apiCall).toHaveBeenCalledTimes(1)

    act(() => { setVisibility('hidden') })
    act(() => { setVisibility('visible') })
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 25)) })

    expect(apiCall).toHaveBeenCalledTimes(1)
  })
})

describe('queries that are not balance or price data', () => {
  it('keeps refetching on focus opt-in, so a draft seeded from another query is not reset', async () => {
    api.budgetSettings.mockResolvedValue({
      cycleStartDay: 1,
      logoFetchEnabled: false,
      aiAvailable: false,
      aiMode: 'SUGGEST_ONLY',
      aiConfidenceThreshold: 80,
      currentCycleStart: '2026-01-01',
      currentCycleEnd: '2026-01-31',
    })

    function CycleStartDraft() {
      const { data } = useBudgetSettings()
      const [day, setDay] = useState('')
      // A form copying query data into local state: the pattern the issue warns about.
      useEffect(() => {
        if (data) setDay(String(data.cycleStartDay))
      }, [data])
      return (
        <label>
          Cycle start
          <input value={day} onChange={(event) => setDay(event.target.value)} />
        </label>
      )
    }

    const client = createQueryClient()
    expect(client.getDefaultOptions().queries?.refetchOnWindowFocus).toBe(false)

    render(
      <QueryClientProvider client={client}>
        <CycleStartDraft />
      </QueryClientProvider>,
    )

    const input = await screen.findByLabelText('Cycle start')
    await waitFor(() => expect(input).toHaveValue('1'))
    fireEvent.change(input, { target: { value: '7' } })
    expect(input).toHaveValue('7')

    const settings = client.getQueryCache().find({ queryKey: ['budget', 'settings'] })
    expect(settings).toBeDefined()
    act(() => { settings!.setState({ dataUpdatedAt: 1 }) })
    api.budgetSettings.mockResolvedValue({
      cycleStartDay: 15,
      logoFetchEnabled: true,
      aiAvailable: true,
      aiMode: 'AUTO_HIGH_CONFIDENCE',
      aiConfidenceThreshold: 90,
      currentCycleStart: '2026-02-01',
      currentCycleEnd: '2026-02-28',
    })

    act(() => { setVisibility('hidden') })
    act(() => { setVisibility('visible') })
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 25)) })

    expect(api.budgetSettings).toHaveBeenCalledTimes(1)
    expect(input).toHaveValue('7')
  })
})
