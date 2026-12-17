import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { QueryKey } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { QUERY_STALE_TIMES } from '@/lib/constants'
import type { DashboardData } from '@/types/api'

const {
  priceHistory, priceIntraday, securityInsight, holdings, holdingsBatch, prices, list, updateScpiPosition, updateOwnership, get, accountHistory,
  importExecute, setVisibility, positions, addTransaction, deleteTransaction, updateTransaction,
  addSnapshot, updateHolding, deleteHolding, createAccount, updateAccount, deleteAccount,
  restore, importTRTransactions, updateDebtMetadata, updateRealEstateMetadata, refreshValuation,
} = vi.hoisted(() => ({
  priceHistory: vi.fn(),
  priceIntraday: vi.fn(),
  securityInsight: vi.fn(),
  holdings: vi.fn(),
  holdingsBatch: vi.fn(),
  prices: vi.fn(),
  list: vi.fn(),
  updateScpiPosition: vi.fn(),
  updateOwnership: vi.fn(),
  get: vi.fn(),
  accountHistory: vi.fn(),
  importExecute: vi.fn(),
  setVisibility: vi.fn(),
  positions: vi.fn(),
  addTransaction: vi.fn(),
  deleteTransaction: vi.fn(),
  updateTransaction: vi.fn(),
  addSnapshot: vi.fn(),
  updateHolding: vi.fn(),
  deleteHolding: vi.fn(),
  createAccount: vi.fn(),
  updateAccount: vi.fn(),
  deleteAccount: vi.fn(),
  restore: vi.fn(),
  importTRTransactions: vi.fn(),
  updateDebtMetadata: vi.fn(),
  updateRealEstateMetadata: vi.fn(),
  refreshValuation: vi.fn(),
}))

const { getHistory } = vi.hoisted(() => ({
  getHistory: vi.fn(),
}))

const { dashboardGet, dashboardGetPnl, dashboardGetIntraday } = vi.hoisted(() => ({
  dashboardGet: vi.fn(),
  dashboardGetPnl: vi.fn(),
  dashboardGetIntraday: vi.fn(),
}))

vi.mock('./api', () => ({
  accountsApi: {
    priceHistory, priceIntraday, securityInsight, holdings, holdingsBatch, prices, list, updateScpiPosition, updateOwnership, get, history: accountHistory,
    importExecute, setVisibility, positions, addTransaction, deleteTransaction, updateTransaction,
    addSnapshot, updateHolding, deleteHolding, create: createAccount, update: updateAccount,
    delete: deleteAccount, restore, importTRTransactions, updateDebtMetadata,
    updateRealEstateMetadata, refreshValuation,
  },
}))

vi.mock('@/features/history/api', () => ({ historyApi: { getHistory } }))
vi.mock('@/features/dashboard/api', () => ({
  dashboardApi: { get: dashboardGet, getPnl: dashboardGetPnl, getIntraday: dashboardGetIntraday },
}))

const {
  useAccount, useAccountHistory, useAccountPositions, useAccounts, useAddSnapshot, useAddTransaction,
  useCreateAccount, useDeleteAccount, useDeleteHolding, useDeleteTransaction, useExecuteImport,
  useHoldingsWithLivePrices, useImportTRTransactions, usePortfolio, useRefreshValuation, usePriceHistory, useSecurityInsight,
  useRestoreAccount, useToggleAccountVisibility, useUpdateAccount, useUpdateDebtMetadata,
  useUpdateHolding, useUpdateOwnership, useUpdateRealEstateMetadata, useUpdateScpiPosition,
  useUpdateTransaction,
} = await import('./hooks')
const { useHistory } = await import('@/features/history/hooks')
const { useDashboard, usePnl } = await import('@/features/dashboard/hooks')

function makeWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

afterEach(() => {
  vi.useRealTimers()
})

describe('useHoldingsWithLivePrices', () => {
  beforeEach(() => {
    holdings.mockReset()
    prices.mockReset()
    get.mockReset()
    get.mockResolvedValue({ id: 42, name: 'CTO', type: 'COMPTE_TITRES' })
  })

  it('never quotes a non-crypto ISIN line through its ticker (#706)', async () => {
    holdings.mockResolvedValue([
    {
      ticker: 'MULYF',
      isin: 'LU1829219390',
      name: 'Amundi Euro Stoxx Banks',
      quantity: 80,
      averageBuyIn: 3.81,
      currentPrice: 4.41,
      quoteCurrency: 'EUR',
      currentValueEur: 352.8,
      costBasisEur: 304.8,
      pnlEur: 48,
      pnlPercent: 15.75,
      priceUpdatedAt: '2026-01-14T08:00:00Z',
      priceAsOf: null,
      priceStale: false,
    },
    {
      ticker: 'AAPL',
      name: 'Apple',
      quantity: 1,
      averageBuyIn: 180,
      currentPrice: 200,
      quoteCurrency: 'EUR',
      currentValueEur: 200,
      costBasisEur: 180,
      pnlEur: 20,
      pnlPercent: 11.11,
      priceUpdatedAt: '2026-01-14T08:00:00Z',
      priceAsOf: null,
      priceStale: false,
    },
    ])
    prices.mockResolvedValue({ MULYF: 99, AAPL: 210 })

    const { result } = renderHook(() => useHoldingsWithLivePrices(42), {
      wrapper: makeWrapper(),
    })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(prices).toHaveBeenCalledWith(['AAPL'])
    expect(result.current.data?.find(h => h.ticker === 'MULYF')).toMatchObject({
      currentPrice: 4.41,
      currentValueEur: 352.8,
      pnlEur: 48,
    })
    expect(result.current.data?.find(h => h.ticker === 'AAPL')?.currentPrice).toBe(210)
  })

  it('sends no /prices request when every line has an ISIN', async () => {
    holdings.mockResolvedValue([{
      ticker: 'MULYF',
      isin: 'LU1829219390',
      name: 'Amundi Euro Stoxx Banks',
      quantity: 80,
      averageBuyIn: 3.81,
      currentPrice: 4.41,
      quoteCurrency: 'EUR',
      currentValueEur: 352.8,
      costBasisEur: 304.8,
      pnlEur: 48,
      pnlPercent: 15.75,
      priceUpdatedAt: '2026-01-14T08:00:00Z',
      priceAsOf: null,
      priceStale: false,
    }])
    prices.mockResolvedValue({ MULYF: 99 })

    const { result } = renderHook(() => useHoldingsWithLivePrices(42), {
      wrapper: makeWrapper(),
    })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(prices).not.toHaveBeenCalled()
    expect(result.current.data?.[0].currentValueEur).toBe(352.8)
  })

  it('keeps the backend crypto-only valuation of a token sharing a stock symbol', async () => {
    get.mockResolvedValue({ id: 42, name: 'Finary wallet', type: 'CRYPTO' })
    holdings.mockResolvedValue([{
      ticker: 'REG',
      name: 'RealToken',
      quantity: 10,
      averageBuyIn: 1,
      currentPrice: 1,
      quoteCurrency: 'EUR',
      currentValueEur: 10,
      costBasisEur: 10,
      pnlEur: 0,
      pnlPercent: 0,
      priceUpdatedAt: '2026-10-31T08:00:00Z',
      priceAsOf: null,
      priceStale: false,
    }])
    prices.mockResolvedValue({ REG: 60 })

    const { result } = renderHook(() => useHoldingsWithLivePrices(42), {
      wrapper: makeWrapper(),
    })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data?.[0]).toMatchObject({
      currentPrice: 1,
      currentValueEur: 10,
      costBasisEur: 10,
      pnlEur: 0,
    })
  })

  it('uses the backend EUR cost basis when enriching a foreign quote', async () => {
    holdings.mockResolvedValue([
      {
        ticker: 'US',
        name: 'US share',
        quantity: 2,
        averageBuyIn: 80,
        currentPrice: 100,
        quoteCurrency: 'USD',
        currentValueEur: 180,
        costBasisEur: 140,
        pnlEur: 40,
        pnlPercent: 28.57,
        priceUpdatedAt: '2026-07-20T08:00:00Z',
        priceAsOf: '2026-07-19',
        priceStale: true,
      },
    ])
    prices.mockResolvedValue({ US: 95 })

    const { result } = renderHook(() => useHoldingsWithLivePrices(42), {
      wrapper: makeWrapper(),
    })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data).toHaveLength(1)
    expect(result.current.data?.[0]).toMatchObject({
      currentPrice: 95,
      quoteCurrency: 'EUR',
      currentValueEur: 190,
      costBasisEur: 140,
      pnlEur: 50,
      priceAsOf: null,
      priceStale: false,
    })
    expect(result.current.data?.[0].pnlPercent).toBeCloseTo(35.714, 3)
  })

  it('keeps the backend stale NAV value and date when no live quote is returned', async () => {
    holdings.mockResolvedValue([{
      ticker: 'EURO-FUND',
      name: 'PER euro fund',
      quantity: 10,
      averageBuyIn: null,
      currentPrice: 95,
      quoteCurrency: 'EUR',
      currentValueEur: 950,
      costBasisEur: null,
      pnlEur: null,
      pnlPercent: null,
      priceUpdatedAt: '2026-08-18T08:00:00Z',
      priceAsOf: '2026-08-18',
      priceStale: true,
    }])
    prices.mockResolvedValue({})

    const { result } = renderHook(() => useHoldingsWithLivePrices(42), {
      wrapper: makeWrapper(),
    })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data?.[0]).toMatchObject({
      quantity: 10,
      currentPrice: 95,
      quoteCurrency: 'EUR',
      currentValueEur: 950,
      priceAsOf: '2026-08-18',
      priceStale: true,
    })
  })
})

describe('useHoldingsWithLivePrices price polling', () => {
  it('refreshes balances, history, and P&L only when the live quote changes', async () => {
    for (const mock of [holdings, prices, get, accountHistory, getHistory, dashboardGetPnl]) mock.mockReset()
    vi.useFakeTimers()
    const liveQuote = { value: undefined as number | undefined }
    const balance = () => liveQuote.value == null ? 950 : liveQuote.value * 10
    const account = {
      id: 42,
      name: 'PER',
      type: 'PER',
      color: '#000',
      currency: 'EUR',
      currentBalance: 950,
      currentBalanceEur: 950,
      cashBalance: 0,
      lastSyncedAt: null,
      isManual: false,
      provider: null,
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-08-01T00:00:00Z',
      hidden: false,
    }

    get.mockImplementation(async () => ({ ...account, currentBalanceEur: balance() }))
    holdings.mockResolvedValue([{
      ticker: 'EURO-FUND',
      name: 'PER euro fund',
      logoUrl: null,
      quantity: 10,
      averageBuyIn: null,
      currentPrice: 95,
      quoteCurrency: 'EUR',
      currentValueEur: 950,
      costBasisEur: null,
      pnlEur: null,
      pnlPercent: null,
      priceUpdatedAt: '2026-08-18T08:00:00Z',
      priceAsOf: '2026-08-18',
      priceStale: true,
    }])
    prices.mockImplementation(async () => liveQuote.value == null ? {} : { 'EURO-FUND': liveQuote.value })
    accountHistory.mockImplementation(async () => [{ id: 1, date: '2026-08-19', balance: balance() }])
    getHistory.mockImplementation(async (accountIds: number[]) => {
      const total = accountIds.includes(42) ? balance() : 500
      return [{ date: '2026-08-19', total, invested: 900, pnl: total - 900 }]
    })
    dashboardGetPnl.mockImplementation(async (accountIds: number[]) => {
      const total = accountIds.includes(42) ? balance() : 500
      return { total, invested: 900, pnl: total - 900, pnlPercent: ((total - 900) / 900) * 100 }
    })

    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    const { result } = renderHook(() => {
      const account = useAccount(42)
      const holdings = useHoldingsWithLivePrices(42)
      const accountHistory = useAccountHistory(42)
      const history = useHistory([42])
      const pnl = usePnl([42])
      const otherHistory = useHistory([99])
      const otherPnl = usePnl([99])
      return {
        account: account.data,
        accountIsSuccess: account.isSuccess,
        holdings: holdings.data,
        holdingsIsSuccess: holdings.isSuccess,
        accountHistory: accountHistory.data,
        accountHistoryIsSuccess: accountHistory.isSuccess,
        history: history.data,
        historyIsSuccess: history.isSuccess,
        pnl: pnl.data,
        pnlIsSuccess: pnl.isSuccess,
        otherHistory: otherHistory.data,
        otherHistoryIsSuccess: otherHistory.isSuccess,
        otherPnl: otherPnl.data,
        otherPnlIsSuccess: otherPnl.isSuccess,
      }
    }, { wrapper })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(result.current.holdingsIsSuccess).toBe(true)
    expect(result.current.accountIsSuccess).toBe(true)
    expect(result.current.accountHistoryIsSuccess).toBe(true)
    expect(result.current.historyIsSuccess).toBe(true)
    expect(result.current.pnlIsSuccess).toBe(true)
    expect(result.current.otherHistoryIsSuccess).toBe(true)
    expect(result.current.otherPnlIsSuccess).toBe(true)

    liveQuote.value = 110
    await act(async () => {
      await vi.advanceTimersByTimeAsync(QUERY_STALE_TIMES.accountDetail)
    })
    await vi.waitFor(() => {
      expect(result.current.account?.currentBalanceEur).toBe(1100)
      expect(result.current.accountHistory?.[0].balance).toBe(1100)
      expect(result.current.history?.[0].total).toBe(1100)
      expect(result.current.pnl?.total).toBe(1100)
    })
    expect(result.current.account?.currentBalanceEur).toBe(1100)
    expect(result.current.holdings?.[0]).toMatchObject({
      currentPrice: 110,
      currentValueEur: 1100,
      quoteCurrency: 'EUR',
      priceAsOf: null,
      priceStale: false,
    })
    expect(result.current.accountHistory?.[0].balance).toBe(1100)
    expect(result.current.history?.[0].total).toBe(1100)
    expect(result.current.pnl?.total).toBe(1100)
    expect(result.current.otherHistory?.[0].total).toBe(500)
    expect(result.current.otherPnl?.total).toBe(500)

    expect(holdings).toHaveBeenCalledTimes(2)
    expect(get).toHaveBeenCalledTimes(2)
    expect(accountHistory).toHaveBeenCalledTimes(2)
    expect(getHistory).toHaveBeenCalledTimes(3)
    expect(dashboardGetPnl).toHaveBeenCalledTimes(3)
    expect(getHistory.mock.calls.filter(([ids]) => ids.includes(99))).toHaveLength(1)
    expect(dashboardGetPnl.mock.calls.filter(([ids]) => ids.includes(99))).toHaveLength(1)

    await act(async () => {
      await vi.advanceTimersByTimeAsync(QUERY_STALE_TIMES.accountDetail)
    })
    expect(holdings).toHaveBeenCalledTimes(3)
    expect(get).toHaveBeenCalledTimes(2)
    expect(accountHistory).toHaveBeenCalledTimes(2)
    expect(getHistory).toHaveBeenCalledTimes(3)
    expect(dashboardGetPnl).toHaveBeenCalledTimes(3)
  })
})

describe('usePortfolio', () => {
  beforeEach(() => {
    holdings.mockReset()
    holdingsBatch.mockReset()
    prices.mockReset()
    list.mockReset()
    getHistory.mockReset()
    dashboardGet.mockReset()
    dashboardGetPnl.mockReset()
    dashboardGetIntraday.mockReset()
  })

  const brokerage = {
    id: 1,
    name: 'PEA',
    type: 'PEA',
    color: '#000',
    currentBalanceEur: 1000,
  }

  it('keeps the Groupama fund value in both views without sending its private code to market endpoints', async () => {
    const ticker = 'GES-FIXTURE'
    const account = { ...brokerage, type: 'EMPLOYEE_SAVINGS' }
    const fund = { ticker, quantity: 0, currentPrice: null, currentValueEur: 30 }
    get.mockResolvedValue(account)
    list.mockResolvedValue([account])
    holdings.mockResolvedValue([fund])
    holdingsBatch.mockResolvedValue({ [account.id]: [fund] })
    const { result } = renderHook(() => ({
      portfolio: usePortfolio(),
      holdings: useHoldingsWithLivePrices(account.id),
      monthly: usePriceHistory(ticker, 1, '1M'),
      intraday: usePriceHistory(ticker, 1, '24H'),
      insight: useSecurityInsight(ticker, 'Fund'),
    }), { wrapper: makeWrapper() })
    await waitFor(() => {
      expect(result.current.portfolio.data?.[0]).toMatchObject({ ticker, valueEur: 30 })
      expect(result.current.holdings.data).toEqual([fund])
    })
    for (const lookup of [prices, priceHistory, priceIntraday, securityInsight]) expect(lookup).not.toHaveBeenCalled()
  })

  it('quotes a stock live but keeps the crypto-only value of a token with the same symbol', async () => {
    const wallet = { id: 2, name: 'Finary wallet', type: 'CRYPTO', color: '#000', currentBalanceEur: 10 }
    list.mockResolvedValue([brokerage, wallet])
    const line = (name: string, price: number, quantity: number) => ({
      ticker: 'REG',
      name,
      quantity,
      averageBuyIn: price,
      currentPrice: price,
      quoteCurrency: 'EUR',
      currentValueEur: price * quantity,
      costBasisEur: price * quantity,
      pnlEur: 0,
      pnlPercent: 0,
      priceUpdatedAt: '2026-10-31T08:00:00Z',
    })
    holdingsBatch.mockResolvedValue({
      [brokerage.id]: [line('Regency Centers', 55, 2)],
      [wallet.id]: [line('RealToken', 1, 10)],
    })
    prices.mockResolvedValue({ REG: 60 })

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(holdingsBatch).toHaveBeenCalledTimes(1)
    expect(holdingsBatch).toHaveBeenCalledWith([brokerage.id, wallet.id])
    expect(holdings).not.toHaveBeenCalled()
    const byAccount = (id: number) => result.current.data?.find(l => l.accountId === id)
    expect(byAccount(brokerage.id)).toMatchObject({ valueEur: 120, pnlEur: 10 })
    expect(byAccount(wallet.id)).toMatchObject({ valueEur: 10, costBasisEur: 10, pnlEur: 0 })
  })

  it('never quotes a non-crypto ISIN line through its ticker (#706)', async () => {
    list.mockResolvedValue([brokerage])
    holdingsBatch.mockResolvedValue({
      [brokerage.id]: [
        {
          ticker: 'MULYF',
          isin: 'LU1829219390',
          name: 'Amundi Euro Stoxx Banks',
          quantity: 80,
          averageBuyIn: 3.81,
          currentPrice: 4.41,
          quoteCurrency: 'EUR',
          currentValueEur: 352.8,
          costBasisEur: 304.8,
          pnlEur: 48,
          pnlPercent: 15.75,
          priceUpdatedAt: '2026-01-14T08:00:00Z',
          priceAsOf: null,
          priceStale: false,
        },
        {
          ticker: 'AAPL',
          name: 'Apple',
          quantity: 1,
          averageBuyIn: 180,
          currentPrice: 200,
          quoteCurrency: 'EUR',
          currentValueEur: 200,
          costBasisEur: 180,
          pnlEur: 20,
          pnlPercent: 11.11,
          priceUpdatedAt: '2026-01-14T08:00:00Z',
          priceAsOf: null,
          priceStale: false,
        },
      ],
    })
    prices.mockResolvedValue({ MULYF: 99, AAPL: 210 })

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(holdingsBatch).toHaveBeenCalledWith([brokerage.id])
    expect(holdings).not.toHaveBeenCalled()
    expect(prices).toHaveBeenCalledWith(['AAPL'])
    expect(result.current.data?.find(l => l.ticker === 'MULYF')).toMatchObject({
      valueEur: 352.8,
      pnlEur: 48,
    })
    expect(result.current.data?.find(l => l.ticker === 'AAPL')?.valueEur).toBe(210)
  })

  it('exposes the holding ISIN on portfolio lines and null when absent', async () => {
    list.mockResolvedValue([brokerage])
    holdingsBatch.mockResolvedValue({
      [brokerage.id]: [
        {
          ticker: 'MULYF',
          isin: 'LU1829219390',
          name: 'Amundi Euro Stoxx Banks',
          quantity: 80,
          averageBuyIn: 3.81,
          currentPrice: 4.41,
          quoteCurrency: 'EUR',
          currentValueEur: 352.8,
          costBasisEur: 304.8,
          pnlEur: 48,
          pnlPercent: 15.75,
          priceUpdatedAt: '2026-01-14T08:00:00Z',
        },
        {
          ticker: 'AAPL',
          name: 'Apple',
          quantity: 1,
          averageBuyIn: 180,
          currentPrice: 200,
          quoteCurrency: 'EUR',
          currentValueEur: 200,
          costBasisEur: 180,
          pnlEur: 20,
          pnlPercent: 11.11,
          priceUpdatedAt: '2026-01-14T08:00:00Z',
        },
      ],
    })
    prices.mockResolvedValue({})

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data?.find(l => l.ticker === 'MULYF')?.isin).toBe('LU1829219390')
    expect(result.current.data?.find(l => l.ticker === 'AAPL')?.isin).toBeNull()
  })

  it('fails the query when an account\'s holdings cannot be loaded', async () => {
    list.mockResolvedValue([brokerage])
    holdingsBatch.mockRejectedValue(new Error('boom'))
    prices.mockResolvedValue({})

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.data).toBeUndefined()
  })

  it('keeps backend values when only the live-price call fails', async () => {
    list.mockResolvedValue([brokerage])
    holdingsBatch.mockResolvedValue({
      [brokerage.id]: [
        {
          ticker: 'AAA',
          name: 'Fund',
          quantity: 1,
          averageBuyIn: 10,
          currentPrice: 12,
          quoteCurrency: 'EUR',
          currentValueEur: 12,
          costBasisEur: 10,
          pnlEur: 2,
          pnlPercent: 20,
          priceUpdatedAt: '2026-07-20T08:00:00Z',
        },
      ],
    })
    prices.mockRejectedValue(new Error('price provider down'))

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data?.[0]).toMatchObject({ valueEur: 12, pnlEur: 2 })
  })

  it('keeps the fallback NAV date, value, and currency when no quote is returned', async () => {
    list.mockResolvedValue([{
      id: 8,
      name: 'PER Caisse d’Epargne',
      type: 'PER',
      color: '#000',
      currentBalanceEur: 950,
    }])
    holdingsBatch.mockResolvedValue({
      8: [{
        ticker: 'EURO-FUND',
        name: 'PER euro fund',
        quantity: 10,
        averageBuyIn: null,
        currentPrice: 95,
        quoteCurrency: 'EUR',
        currentValueEur: 950,
        costBasisEur: null,
        pnlEur: null,
        pnlPercent: null,
        priceUpdatedAt: '2026-08-19T08:00:00Z',
        priceAsOf: '2026-08-18',
        priceStale: true,
      }],
    })
    prices.mockResolvedValue({})

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data?.find(line => line.ticker === 'EURO-FUND')).toMatchObject({
      valueEur: 950,
      quoteCurrency: 'EUR',
      priceUpdatedAt: '2026-08-19T08:00:00Z',
      priceAsOf: '2026-08-18',
      priceStale: true,
    })
  })

  it('clears stale NAV metadata and recomputes the value when a live quote is returned', async () => {
    list.mockResolvedValue([{
      id: 9,
      name: 'PER Caisse d’Epargne',
      type: 'PER',
      color: '#000',
      currentBalanceEur: 950,
    }])
    holdingsBatch.mockResolvedValue({
      9: [{
        ticker: 'EURO-FUND',
        name: 'PER euro fund',
        quantity: 10,
        averageBuyIn: null,
        currentPrice: 95,
        quoteCurrency: 'USD',
        currentValueEur: 950,
        costBasisEur: 800,
        pnlEur: 150,
        pnlPercent: 18.75,
        priceUpdatedAt: '2026-08-19T08:00:00Z',
        priceAsOf: '2026-08-18',
        priceStale: true,
      }],
    })
    prices.mockResolvedValue({ 'EURO-FUND': 110 })

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    const line = result.current.data?.find(item => item.ticker === 'EURO-FUND')
    expect(line).toMatchObject({
      valueEur: 1100,
      quoteCurrency: 'EUR',
      pnlEur: 300,
      pnlPercent: 37.5,
      priceAsOf: null,
      priceStale: false,
    })
    expect(line?.priceUpdatedAt).not.toBe('2026-08-19T08:00:00Z')
  })

  it('adds the euro fund of synced BPCE insurer assurance vie contracts even with a renamed provider, not of manual or other-provider ones', async () => {
    list.mockResolvedValue([
      { id: 11, name: 'AV CE renamed', type: 'ASSURANCE_VIE', provider: 'Custom insurer', isManual: false, isInsurerContract: true, color: '#000', currentBalanceEur: 500, cashBalance: 300 },
      { id: 14, name: 'AV BP synced', type: 'ASSURANCE_VIE', provider: 'Banque Populaire Rives de Paris', isManual: false, isInsurerContract: true, color: '#000', currentBalanceEur: 700, cashBalance: 400 },
      { id: 13, name: 'AV hand-made', type: 'ASSURANCE_VIE', provider: "Caisse d'Epargne", isManual: true, color: '#000', currentBalanceEur: 500, cashBalance: 300 },
      { id: 15, name: 'AV CORUM', type: 'ASSURANCE_VIE', provider: 'CORUM', isManual: false, color: '#000', currentBalanceEur: 500, cashBalance: 300 },
      { id: 12, name: 'AV manual', type: 'ASSURANCE_VIE', provider: null, isManual: true, color: '#000', currentBalanceEur: 500, cashBalance: 300 },
    ])
    holdingsBatch.mockResolvedValue({})
    prices.mockResolvedValue({})

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    const funds = (result.current.data ?? []).filter(line => line.id.startsWith('per-euro-fund-'))
    expect(funds).toEqual([
      expect.objectContaining({ accountId: 11, nameKey: 'accounts.lifeEuroFundBalance', valueEur: 300 }),
      expect.objectContaining({ accountId: 14, nameKey: 'accounts.lifeEuroFundBalance', valueEur: 400 }),
    ])
  })

  it('includes the PER euro fund alongside units without double-counting the account total', async () => {
    list.mockResolvedValue([
      {
        id: 5,
        name: 'PER Caisse d’Epargne',
        type: 'PER',
        color: '#000',
        currentBalanceEur: 820,
        cashBalance: 220,
      },
      { id: 6, name: 'Checking', type: 'CHECKING', color: '#000', currentBalanceEur: 1500 },
    ])
    holdingsBatch.mockResolvedValue({
      5: [
        {
          ticker: 'UC-1',
          name: 'Unit-linked fund',
          quantity: 6,
          averageBuyIn: null,
          currentPrice: 100,
          quoteCurrency: 'EUR',
          currentValueEur: 600,
          costBasisEur: null,
          pnlEur: null,
          pnlPercent: null,
          priceUpdatedAt: '2026-08-19T08:00:00Z',
          priceAsOf: null,
          priceStale: false,
        },
      ],
    })
    prices.mockResolvedValue({})

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    const lines = result.current.data ?? []
    expect(lines).toEqual(expect.arrayContaining([
      expect.objectContaining({ id: '5-UC-1', accountId: 5, valueEur: 600 }),
      expect.objectContaining({
        accountId: 5,
        accountName: 'PER Caisse d’Epargne',
        accountType: 'PER',
        ticker: 'EUR',
        isCash: true,
        valueEur: 220,
        costBasisEur: null,
        pnlEur: null,
        pnlPercent: null,
      }),
      expect.objectContaining({
        id: 'cash-aggregated',
        accountId: null,
        accountName: 'Checking',
        accountIds: [6],
        isCash: true,
        valueEur: 1500,
      }),
    ]))
    expect(lines.reduce((sum, line) => sum + line.valueEur, 0)).toBe(2320)
    expect(prices).toHaveBeenCalledWith(['UC-1'])
  })

  it('includes a PER euro fund balance when there are no unit-linked holdings', async () => {
    list.mockResolvedValue([{
      id: 7,
      name: 'PER Caisse d’Epargne',
      type: 'PER',
      color: '#000',
      currentBalanceEur: 350,
      cashBalance: 350,
    }])
    holdingsBatch.mockResolvedValue({ 7: [] })

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data).toHaveLength(1)
    expect(result.current.data?.[0]).toMatchObject({ accountId: 7, ticker: 'EUR', isCash: true, valueEur: 350 })
    expect(prices).not.toHaveBeenCalled()
  })

  it('leaves loans and credit cards out of the Euros cash line', async () => {
    list.mockResolvedValue([
      { id: 2, name: 'Checking', type: 'CHECKING', color: '#000', currentBalanceEur: 1500 },
      { id: 3, name: 'Mortgage', type: 'LOAN', color: '#000', currentBalanceEur: 90000 },
      { id: 4, name: 'Card', type: 'CREDIT_CARD', color: '#000', currentBalanceEur: -800 },
    ])

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(holdingsBatch).not.toHaveBeenCalled()
    expect(result.current.data).toEqual([
      expect.objectContaining({ id: 'cash-aggregated', accountName: 'Checking', valueEur: 1500 }),
    ])
  })

  it('leaves property and SCPI out of the Euros cash line and counts a listed pocket once', async () => {
    list.mockResolvedValue([
      { id: 2, name: 'Checking', type: 'CHECKING', color: '#000', currentBalanceEur: 1500 },
      { id: 3, name: 'Flat', type: 'REAL_ESTATE', color: '#000', currentBalanceEur: 300000 },
      { id: 4, name: 'SCPI', type: 'SCPI', color: '#000', currentBalanceEur: 20000 },
      // A Revolut wallet carries the sum of its pockets.
      { id: 10, name: 'Revolut', type: 'CHECKING', color: '#000', currentBalanceEur: 1000 },
      { id: 11, name: 'Holiday', type: 'SAVINGS', color: '#000', currentBalanceEur: 400, parentAccountId: 10 },
      // A pocket whose wallet is not listed has nothing else carrying it.
      { id: 12, name: 'Shared pocket', type: 'SAVINGS', color: '#000', currentBalanceEur: 200, parentAccountId: 99 },
    ])

    const { result } = renderHook(() => usePortfolio(), { wrapper: makeWrapper() })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(result.current.data).toEqual([
      expect.objectContaining({
        id: 'cash-aggregated',
        accountIds: [2, 10, 12],
        accountName: 'Checking, Revolut, Shared pocket',
        accountType: 'CHECKING',
        valueEur: 2700,
      }),
    ])
  })

  it('refreshes mounted dashboard, history and PnL queries only when a polled value changes', async () => {
    vi.useFakeTimers()
    let livePrice = 10
    list.mockResolvedValue([brokerage])
    holdingsBatch.mockResolvedValue({
      [brokerage.id]: [{
        ticker: 'AAA',
        name: 'Fund',
        quantity: 1,
        averageBuyIn: 10,
        currentPrice: 10,
        quoteCurrency: 'EUR',
        currentValueEur: 10,
        costBasisEur: 10,
        pnlEur: 0,
        pnlPercent: 0,
        priceUpdatedAt: '2026-08-19T08:00:00Z',
      }],
    })
    prices.mockImplementation(async () => ({ AAA: livePrice }))
    dashboardGet.mockImplementation(async () => ({
      totalNetWorth: livePrice,
      totalLiabilities: 0,
      netWorthHistory: [],
      distribution: [],
      assets: [],
      liabilities: [],
      goalSummaries: [],
    } satisfies DashboardData))
    dashboardGetPnl.mockImplementation(async (accountIds: number[]) => ({
      total: accountIds.includes(1) ? livePrice : 1,
      invested: 10,
      pnl: livePrice - 10,
      pnlPercent: 0,
      valueAtFrom: 10,
      rangePnl: livePrice - 10,
      rangePnlPercent: 0,
    }))
    getHistory.mockImplementation(async (accountIds: number[]) => ([{
      date: '2026-08-19',
      total: accountIds.includes(1) ? livePrice : 1,
    }]))

    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    const { result } = renderHook(() => ({
      portfolio: usePortfolio(),
      dashboard: useDashboard('1Y'),
      history: useHistory([1]),
      unrelatedHistory: useHistory([99]),
      dashboardPnl: usePnl([1], '2026-01-01'),
      unrelatedDashboardPnl: usePnl([99], '2026-01-01'),
    }), { wrapper })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(result.current.portfolio.data?.[0].valueEur).toBe(10)
    expect(result.current.dashboard.data?.totalNetWorth).toBe(10)
    expect(result.current.history.data?.[0].total).toBe(10)
    expect(result.current.dashboardPnl.data?.total).toBe(10)
    expect(result.current.unrelatedHistory.data).toBeDefined()
    expect(result.current.unrelatedDashboardPnl.data).toBeDefined()
    expect(dashboardGet).toHaveBeenCalledTimes(1)
    expect(getHistory).toHaveBeenCalledTimes(2)
    expect(dashboardGetPnl).toHaveBeenCalledTimes(2)

    livePrice = 12
    await act(async () => {
      await vi.advanceTimersByTimeAsync(QUERY_STALE_TIMES.accountDetail)
    })
    await vi.waitFor(() => {
      expect(result.current.portfolio.data?.[0].valueEur).toBe(12)
      expect(result.current.dashboard.data?.totalNetWorth).toBe(12)
      expect(result.current.history.data?.[0].total).toBe(12)
      expect(result.current.dashboardPnl.data?.total).toBe(12)
    })
    expect(dashboardGet).toHaveBeenCalledTimes(2)
    expect(getHistory).toHaveBeenCalledTimes(3)
    expect(dashboardGetPnl).toHaveBeenCalledTimes(3)
    expect(result.current.unrelatedHistory.data?.[0].total).toBe(1)
    expect(result.current.unrelatedDashboardPnl.data?.total).toBe(1)
    expect(list).toHaveBeenCalledTimes(2)
    expect(holdingsBatch).toHaveBeenCalledTimes(2)
    expect(prices).toHaveBeenCalledTimes(2)

    await act(async () => {
      await vi.advanceTimersByTimeAsync(QUERY_STALE_TIMES.accountDetail)
    })
    await vi.waitFor(() => expect(list).toHaveBeenCalledTimes(3))
    expect(holdingsBatch).toHaveBeenCalledTimes(3)
    expect(prices).toHaveBeenCalledTimes(3)
    expect(dashboardGet).toHaveBeenCalledTimes(2)
    expect(getHistory).toHaveBeenCalledTimes(3)
    expect(dashboardGetPnl).toHaveBeenCalledTimes(3)
  })

  it('shares the accounts cache with useAccounts so mounting both calls accountsApi.list once', async () => {
    list.mockResolvedValue([
      { id: 2, name: 'Checking', type: 'CHECKING', color: '#000', currentBalanceEur: 500 },
    ])

    const { result } = renderHook(() => ({
      accounts: useAccounts(),
      portfolio: usePortfolio(),
    }), { wrapper: makeWrapper() })

    await waitFor(() => {
      expect(result.current.accounts.isSuccess).toBe(true)
      expect(result.current.portfolio.isSuccess).toBe(true)
    })
    expect(list).toHaveBeenCalledTimes(1)
  })
})

describe('useHistory and usePnl range placeholderData', () => {
  beforeEach(() => {
    getHistory.mockReset()
    dashboardGetPnl.mockReset()
  })

  it('keeps previous data across range changes for the same accounts, but not across different accounts or split modes', async () => {
    let resolveHistoryAll!: (rows: { date: string; total: number }[]) => void
    let resolveHistorySplit!: (rows: { date: string; total: number }[]) => void
    let resolveHistoryOther!: (rows: { date: string; total: number }[]) => void
    getHistory
      .mockResolvedValueOnce([{ date: '2026-06-01', total: 1000 }])
      .mockImplementationOnce(() => new Promise((resolve) => { resolveHistoryAll = resolve }))
      .mockImplementationOnce(() => new Promise((resolve) => { resolveHistorySplit = resolve }))
      .mockImplementationOnce(() => new Promise((resolve) => { resolveHistoryOther = resolve }))

    let resolvePnl3M!: (value: { total: number; invested: number; pnl: number; pnlPercent: number; valueAtFrom: number; rangePnl: number; rangePnlPercent: number }) => void
    let resolvePnlOther!: (value: { total: number; invested: number; pnl: number; pnlPercent: number; valueAtFrom: number; rangePnl: number; rangePnlPercent: number }) => void
    dashboardGetPnl
      .mockResolvedValueOnce({ total: 1000, invested: 800, pnl: 200, pnlPercent: 25, valueAtFrom: 900, rangePnl: 100, rangePnlPercent: 11.1 })
      .mockImplementationOnce(() => new Promise((resolve) => { resolvePnl3M = resolve }))
      .mockImplementationOnce(() => new Promise((resolve) => { resolvePnlOther = resolve }))

    const { result, rerender } = renderHook(
      ({ ids, months, split, from }: { ids: number[]; months: number; split: boolean; from: string }) => ({
        history: useHistory(ids, months, split),
        pnl: usePnl(ids, from),
      }),
      {
        initialProps: { ids: [1, 2], months: 12, split: false, from: '2025-06-01' },
        wrapper: makeWrapper(),
      },
    )

    await waitFor(() => {
      expect(result.current.history.data?.[0].total).toBe(1000)
      expect(result.current.pnl.data?.rangePnl).toBe(100)
    })

    // Same accountIds & split, different range -> preserves previous data while refetching
    rerender({ ids: [1, 2], months: 1200, split: false, from: '2026-03-01' })
    expect(result.current.history.data?.[0].total).toBe(1000)
    expect(result.current.pnl.data?.rangePnl).toBe(100)

    await act(async () => {
      resolveHistoryAll([{ date: '2024-01-01', total: 800 }])
      resolvePnl3M({ total: 1000, invested: 800, pnl: 200, pnlPercent: 25, valueAtFrom: 950, rangePnl: 50, rangePnlPercent: 5.3 })
    })
    await waitFor(() => {
      expect(result.current.history.data?.[0].total).toBe(800)
      expect(result.current.pnl.data?.rangePnl).toBe(50)
    })

    // Different split mode -> does NOT bleed previous split mode's series
    rerender({ ids: [1, 2], months: 1200, split: true, from: '2026-03-01' })
    expect(result.current.history.data).toBeUndefined()
    await act(async () => {
      resolveHistorySplit([{ date: '2024-01-01', total: 800 }])
    })
    await waitFor(() => expect(result.current.history.data?.[0].total).toBe(800))

    // Different accountIds -> does NOT bleed previous account's data
    rerender({ ids: [99], months: 1200, split: true, from: '2026-03-01' })
    expect(result.current.history.data).toBeUndefined()
    expect(result.current.pnl.data).toBeUndefined()

    await act(async () => {
      resolveHistoryOther([{ date: '2026-06-01', total: 42 }])
      resolvePnlOther({ total: 42, invested: 40, pnl: 2, pnlPercent: 5, valueAtFrom: 41, rangePnl: 1, rangePnlPercent: 2.4 })
    })
  })
})

describe('useUpdateScpiPosition', () => {
  it('refreshes all account-derived views after a manual SCPI correction', async () => {
    const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
    const keys = [
      ['accounts'], ['accounts', 42], ['real-estate', 'summary'],
      ['dashboard'], ['analysis', 'wealth-pyramid'], ['goals'], ['dividends', 'upcoming', 60],
      ['accounts', 42, 'history'], ['history', [42], 12, true],
      ['pnl', [42]], ['pnl', [13, 42], '2026-10-01'], ['net-worth-intraday', [42]],
    ]
    const unrelatedKeys = [
      ['history', [13], 12, true], ['pnl', [13]], ['net-worth-intraday', [13]],
    ]
    keys.forEach(key => client.setQueryData(key, { previous: true }))
    unrelatedKeys.forEach(key => client.setQueryData(key, { previous: true }))
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    updateScpiPosition.mockResolvedValue({})
    const { result } = renderHook(() => useUpdateScpiPosition(), { wrapper })
    const data = { shareCount: 12, corumFundCode: '', sofidyFundCode: 'DY' }
    await act(() => result.current.mutateAsync({ id: 42, data }))

    expect(updateScpiPosition).toHaveBeenCalledWith(42, data)
    for (const key of keys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
    for (const key of unrelatedKeys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
    }
  })
})

describe('useUpdateOwnership', () => {
  it('invalidates the loan summary query for the updated account', async () => {
    const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
    const keys = [
      ['accounts'],
      ['accounts', 42, 'ownership'],
      ['loan-summary', 42],
      ['real-estate', 'summary'],
      ['dashboard'],
      ['history', [42], 12, true],
      ['pnl', [42]],
      ['net-worth-intraday', [42]],
      ['analysis', 'pyramid'],
      ['goals'],
    ]
    const unrelatedKeys = [['loan-summary', 99]]
    keys.forEach(key => client.setQueryData(key, { previous: true }))
    unrelatedKeys.forEach(key => client.setQueryData(key, { previous: true }))
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    updateOwnership.mockResolvedValue({ shares: [], totalAssigned: 100, unassigned: 0 })
    const { result } = renderHook(() => useUpdateOwnership(), { wrapper })
    const data = { shares: [{ memberId: 1, sharePercent: 50 }, { memberId: 2, sharePercent: 50 }] }
    await act(() => result.current.mutateAsync({ id: 42, data }))

    expect(updateOwnership).toHaveBeenCalledWith(42, data)
    for (const key of keys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
    for (const key of unrelatedKeys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
    }
  })
})

describe('useToggleAccountVisibility', () => {
  it('refreshes the budget queries, whose categorization queue leaves hidden accounts out', async () => {
    const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
    const keys = [['accounts'], ['dashboard'], ['history'], ['goals'], ['budget', 'uncategorized'], ['budget', 'summary']]
    const unrelatedKeys = [['connectedApps']]
    keys.forEach(key => client.setQueryData(key, { previous: true }))
    unrelatedKeys.forEach(key => client.setQueryData(key, { previous: true }))
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    setVisibility.mockResolvedValue({ id: 42, hidden: true })
    const { result } = renderHook(() => useToggleAccountVisibility(), { wrapper })
    await act(() => result.current.mutateAsync({ id: 42, hidden: true }))

    expect(setVisibility).toHaveBeenCalledWith(42, true)
    for (const key of keys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
    for (const key of unrelatedKeys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
    }
  })
})

describe('useExecuteImport', () => {
  it('invalidates accounts, budget, dashboard, and account-scoped queries after an import', async () => {
    const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
    const keys = [
      ['accounts'],
      ['accounts', 42],
      ['accounts', 42, 'transactions'],
      ['accounts', 42, 'holdings'],
      ['accounts', 42, 'history'],
      ['accounts', 42, 'realized-pnl'],
      ['budget'],
      ['budget', 'summary'],
      ['dashboard'],
      ['history', [42], 12, false],
      ['pnl', [42]],
      ['net-worth-intraday', [42]],
      ['analysis', 'pyramid'],
      ['goals'],
      ['dividends', 'upcoming', 60],
    ]
    const unrelatedKeys = [['connectedApps']]
    keys.forEach(key => client.setQueryData(key, { previous: true }))
    unrelatedKeys.forEach(key => client.setQueryData(key, { previous: true }))
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    importExecute.mockResolvedValue({ imported: 2, skipped: 0, errors: [], duplicates: 0 })
    const { result } = renderHook(() => useExecuteImport(42), { wrapper })
    const payload = {
      fileToken: 'tok-1',
      mapping: {
        date: 0, side: null, tickerOrIsin: null, name: null, quantity: null, unitPrice: null,
        fees: null, currency: null, amount: 2, description: 1, debit: null, credit: null,
      },
      dialect: { delimiter: ';', decimal: 'COMMA' as const, dateFormat: 'dd/MM/yyyy' },
      hasHeaderRow: true,
      feesIncludedInAmount: false,
      invertSign: false,
    }
    await act(() => result.current.mutateAsync(payload))

    expect(importExecute).toHaveBeenCalledWith(42, payload)
    for (const key of keys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
    for (const key of unrelatedKeys) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
    }
  })
})

describe('account write cache invalidation', () => {
  type Wrapper = ({ children }: { children: ReactNode }) => ReactNode

  async function assertInvalidates(
    expected: readonly QueryKey[],
    unrelated: readonly QueryKey[],
    run: (wrapper: Wrapper) => Promise<void>,
  ) {
    const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
    expected.forEach(key => client.setQueryData(key, { previous: true }))
    unrelated.forEach(key => client.setQueryData(key, { previous: true }))
    const wrapper: Wrapper = ({ children }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    await run(wrapper)
    for (const key of expected) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    }
    for (const key of unrelated) {
      expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
    }
  }

  const valueKeys: readonly QueryKey[] = [
    ['accounts'], ['accounts', 'portfolio'], ['accounts', 42], ['accounts', 42, 'history'],
    ['dashboard', '1Y'], ['history', [42], 12, false], ['pnl', [42]], ['net-worth-intraday', [42]],
    ['analysis', 'pyramid'], ['goals'],
  ]
  const holdingKeys: readonly QueryKey[] = [...valueKeys, ['accounts', 42, 'holdings'], ['dividends', 'upcoming', 60]]
  const txKeys: readonly QueryKey[] = [...holdingKeys, ['accounts', 42, 'transactions'], ['accounts', 42, 'realized-pnl'], ['budget', 'cashflow', 'month', 'now']]
  const lifecycleKeys: readonly QueryKey[] = [...txKeys, ['accounts', 'deleted'], ['real-estate', 'summary'], ['scpi-funds'], ['peer-loans', 'open'], ['peer-loans', 'overview']]
  const createKeys: readonly QueryKey[] = [...valueKeys, ['real-estate', 'summary'], ['peer-loans', 'open'], ['peer-loans', 'overview']]
  const updateKeys: readonly QueryKey[] = [...createKeys, ['peer-loan', 42]]
  const realEstateKeys: readonly QueryKey[] = [...valueKeys, ['real-estate', 'summary'], ['real-estate', 42, 'valuations']]
  const debtKeys: readonly QueryKey[] = [...valueKeys, ['real-estate', 'summary'], ['loan-summary', 42]]
  const sampleTx = { date: '2026-05-10', description: 'Coffee', amount: -4.5, txType: 'WITHDRAWAL' as const }
  const sampleAccount = { name: 'Checking', type: 'CHECKING' as const, currency: 'EUR', isManual: true, color: '#000' }

  it.each<[string, () => void, (wrapper: Wrapper) => Promise<void>]>([
    ['add transaction', () => { addTransaction.mockResolvedValue({ id: 1 }) }, async (wrapper) => {
      const { result } = renderHook(() => useAddTransaction(42), { wrapper })
      await act(() => result.current.mutateAsync(sampleTx))
    }],
    ['update transaction', () => { updateTransaction.mockResolvedValue({ id: 1 }) }, async (wrapper) => {
      const { result } = renderHook(() => useUpdateTransaction(42), { wrapper })
      await act(() => result.current.mutateAsync({ txId: 1, data: sampleTx }))
    }],
    ['delete transaction', () => { deleteTransaction.mockResolvedValue(undefined) }, async (wrapper) => {
      const { result } = renderHook(() => useDeleteTransaction(42), { wrapper })
      await act(() => result.current.mutateAsync(1))
    }],
    ['import TR transactions', () => { importTRTransactions.mockResolvedValue({ inserted: 3, skipped: 0 }) }, async (wrapper) => {
      const { result } = renderHook(() => useImportTRTransactions(42), { wrapper })
      await act(() => result.current.mutateAsync(new File(['a,b'], 'tr.csv', { type: 'text/csv' })))
    }],
  ])('invalidates all transaction-dependent views on %s', async (_label, setup, run) => {
    setup()
    await assertInvalidates(txKeys, [['connectedApps']], run)
  })

  it('invalidates all balance-dependent views after recording a snapshot', async () => {
    addSnapshot.mockResolvedValue({ id: 1, date: '2026-04-30', balance: 1500 })
    await assertInvalidates(valueKeys, [['budget', 'categories'], ['connectedApps']], async (wrapper) => {
      const { result } = renderHook(() => useAddSnapshot(), { wrapper })
      await act(() => result.current.mutateAsync({ id: 42, balance: 1500, date: '2026-04-30' }))
    })
  })

  it.each<[string, () => void, (wrapper: Wrapper) => Promise<void>]>([
    ['update holding', () => { updateHolding.mockResolvedValue({}) }, async (wrapper) => {
      const { result } = renderHook(() => useUpdateHolding(42), { wrapper })
      await act(() => result.current.mutateAsync({ ticker: 'IWDA.AS', data: { quantity: 10, averageBuyIn: 80 } }))
    }],
    ['delete holding', () => { deleteHolding.mockResolvedValue(undefined) }, async (wrapper) => {
      const { result } = renderHook(() => useDeleteHolding(42), { wrapper })
      await act(() => result.current.mutateAsync('IWDA.AS'))
    }],
  ])('invalidates all holding-dependent views on %s', async (_label, setup, run) => {
    setup()
    await assertInvalidates(holdingKeys, [['budget', 'categories'], ['connectedApps']], run)
  })

  it.each<[string, () => void, (wrapper: Wrapper) => Promise<void>]>([
    ['delete account', () => { deleteAccount.mockResolvedValue(undefined) }, async (wrapper) => {
      const { result } = renderHook(() => useDeleteAccount(), { wrapper })
      await act(() => result.current.mutateAsync(42))
    }],
    ['restore account', () => { restore.mockResolvedValue({ id: 42 }) }, async (wrapper) => {
      const { result } = renderHook(() => useRestoreAccount(), { wrapper })
      await act(() => result.current.mutateAsync(42))
    }],
  ])('invalidates all account lifecycle views on %s', async (_label, setup, run) => {
    setup()
    await assertInvalidates(lifecycleKeys, [['connectedApps']], run)
  })

  it.each<[string, readonly QueryKey[], readonly QueryKey[], () => void, (wrapper: Wrapper) => Promise<void>]>([
    ['create account', createKeys, [['connectedApps']], () => { createAccount.mockResolvedValue({ id: 42 }) }, async (wrapper) => {
      const { result } = renderHook(() => useCreateAccount(), { wrapper })
      await act(() => result.current.mutateAsync(sampleAccount))
    }],
    ['update account', updateKeys, [['connectedApps']], () => { updateAccount.mockResolvedValue({ id: 42 }) }, async (wrapper) => {
      const { result } = renderHook(() => useUpdateAccount(), { wrapper })
      await act(() => result.current.mutateAsync({ id: 42, data: sampleAccount }))
    }],
    ['update debt metadata', debtKeys, [['loan-summary', 99], ['connectedApps']], () => { updateDebtMetadata.mockResolvedValue({}) }, async (wrapper) => {
      const { result } = renderHook(() => useUpdateDebtMetadata(), { wrapper })
      await act(() => result.current.mutateAsync({ id: 42, data: { borrowedAmount: 200000 } }))
    }],
    ['update real estate metadata', realEstateKeys, [['connectedApps']], () => { updateRealEstateMetadata.mockResolvedValue({}) }, async (wrapper) => {
      const { result } = renderHook(() => useUpdateRealEstateMetadata(), { wrapper })
      await act(() => result.current.mutateAsync({ id: 42, data: { purchasePrice: 300000 } }))
    }],
    ['refresh valuation', realEstateKeys, [['connectedApps']], () => { refreshValuation.mockResolvedValue({}) }, async (wrapper) => {
      const { result } = renderHook(() => useRefreshValuation(), { wrapper })
      await act(() => result.current.mutateAsync(42))
    }],
  ])('invalidates dependent views on %s', async (_label, keys, unrelated, setup, run) => {
    setup()
    await assertInvalidates(keys, unrelated, run)
  })
})

describe('account query enable guards', () => {
  beforeEach(() => {
    positions.mockReset()
    holdings.mockReset()
    get.mockReset()
  })

  it.each([Number.NaN, 0, -5])('does not fetch positions when account id is invalid (%s)', async (invalidId) => {
    positions.mockResolvedValue([])
    renderHook(() => useAccountPositions(invalidId), { wrapper: makeWrapper() })

    await act(async () => {
      await Promise.resolve()
    })
    expect(positions).not.toHaveBeenCalled()
  })

  it('does not fetch positions when disabled for non-holding accounts, and fetches when enabled with a valid id', async () => {
    positions.mockResolvedValue([])
    const wrapper = makeWrapper()
    const { rerender } = renderHook(
      ({ id, enabled }) => useAccountPositions(id, enabled),
      { wrapper, initialProps: { id: 42, enabled: false } },
    )

    await act(async () => {
      await Promise.resolve()
    })
    expect(positions).not.toHaveBeenCalled()

    rerender({ id: 42, enabled: true })
    await waitFor(() => expect(positions).toHaveBeenCalledWith(42))
  })

  it('does not fetch or poll holdings when disabled for non-holding accounts', async () => {
    vi.useFakeTimers()
    holdings.mockResolvedValue([])
    get.mockResolvedValue({ id: 42, name: 'Checking', type: 'CHECKING' })

    renderHook(() => useHoldingsWithLivePrices(42, false), { wrapper: makeWrapper() })

    await act(async () => {
      await vi.advanceTimersByTimeAsync(QUERY_STALE_TIMES.accountDetail * 3)
    })
    expect(holdings).not.toHaveBeenCalled()
    expect(get).not.toHaveBeenCalled()
  })
})
