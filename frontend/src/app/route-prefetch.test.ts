import { describe, expect, it, vi } from 'vitest'
import { createRoutePrefetcher, normalizeRoutePath } from './route-prefetch'

describe('normalizeRoutePath', () => {
  it('strips query strings, hashes, and trailing slashes while preserving root', () => {
    expect(normalizeRoutePath('/')).toBe('/')
    expect(normalizeRoutePath('/budget/')).toBe('/budget')
    expect(normalizeRoutePath('/budget/transactions/?month=2026-12#top')).toBe('/budget/transactions')
    expect(normalizeRoutePath('/settings#security')).toBe('/settings')
  })
})

describe('createRoutePrefetcher', () => {
  it('deduplicates repeated prefetches and shares layout chunks across nested routes', async () => {
    const loadBudgetLayout = vi.fn().mockResolvedValue({})
    const loadBudgetOverview = vi.fn().mockResolvedValue({})
    const loadBudgetTransactions = vi.fn().mockResolvedValue({})

    const prefetch = createRoutePrefetcher(
      {
        '/budget': [loadBudgetLayout, loadBudgetOverview],
        '/budget/transactions': [loadBudgetLayout, loadBudgetTransactions],
      },
      () => false,
    )

    prefetch('/budget')
    prefetch('/budget/')
    prefetch('/budget/transactions?tab=1')

    await vi.waitFor(() => {
      expect(loadBudgetLayout).toHaveBeenCalledTimes(1)
      expect(loadBudgetOverview).toHaveBeenCalledTimes(1)
      expect(loadBudgetTransactions).toHaveBeenCalledTimes(1)
    })
  })

  it('retries a failed chunk loader on the next prefetch while keeping succeeded loaders cached', async () => {
    const loadLayout = vi.fn().mockResolvedValue({})
    const loadPage = vi
      .fn()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce({})

    const prefetch = createRoutePrefetcher(
      { '/budget': [loadLayout, loadPage] },
      () => false,
    )

    prefetch('/budget')
    await vi.waitFor(() => {
      expect(loadLayout).toHaveBeenCalledTimes(1)
      expect(loadPage).toHaveBeenCalledTimes(1)
    })
    // Wait a microtask for the rejection handler to evict `loadPage`.
    await Promise.resolve()

    prefetch('/budget')
    await vi.waitFor(() => {
      expect(loadPage).toHaveBeenCalledTimes(2)
    })
    expect(loadLayout).toHaveBeenCalledTimes(1)
  })

  it('skips prefetching when saveData is enabled and ignores unknown or prototype keys', async () => {
    const loadAccounts = vi.fn().mockResolvedValue({})
    const skipPrefetch = createRoutePrefetcher({ '/accounts': [loadAccounts] }, () => true)
    skipPrefetch('/accounts')

    const activePrefetch = createRoutePrefetcher({ '/accounts': [loadAccounts] }, () => false)
    activePrefetch('/unknown/route')
    activePrefetch('constructor')
    activePrefetch('toString')

    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(loadAccounts).not.toHaveBeenCalled()
  })
})
