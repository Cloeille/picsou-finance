import { act, cleanup, render, screen } from '@testing-library/react'
import { StrictMode, Suspense } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { reloadOnceOnChunkError } from '@/lib/chunk-reload'
import { BudgetLayout, BudgetTransactionsPage, EnvelopesPage } from './lazy-pages'
import * as preloadable from './preloadable'
import { prefetchRoute } from './route-prefetch'

const mounted = vi.hoisted(() => vi.fn())
vi.mock('@/pages/budget/EnvelopesPage', () => ({
  EnvelopesPage: () => <div>envelopes</div>,
}))
vi.mock('@/pages/budget/BudgetLayout', () => ({
  BudgetLayout: () => <div>layout</div>,
}))
vi.mock('@/pages/budget/BudgetTransactionsPage', () => ({
  BudgetTransactionsPage: () => {
    mounted()
    return <div>transactions</div>
  },
}))

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  window.sessionStorage.clear()
})

it('renders both prefetched Budget chunks on the first commit without mounting on hover', async () => {
  prefetchRoute('/budget/transactions?month=2025-09')
  await vi.dynamicImportSettled()
  expect(mounted).not.toHaveBeenCalled()

  render(
    <Suspense fallback="waiting">
      <BudgetLayout />
      <BudgetTransactionsPage />
    </Suspense>,
  )

  // An async findBy would also pass after an unnecessary second Suspense cycle.
  expect(screen.queryByText('waiting')).toBeNull()
  expect(screen.getByText('layout')).toBeTruthy()
  expect(screen.getByText('transactions')).toBeTruthy()
})

it('keeps a cold navigation local to the page and renders synchronously on return', async () => {
  const { unmount } = render(
    <Suspense fallback="outer boundary">
      <EnvelopesPage />
    </Suspense>,
  )

  // The delayed route placeholder owns this wait, even when there was no hover.
  expect(screen.queryByText('outer boundary')).toBeNull()
  await screen.findByText('envelopes')
  unmount()

  render(<EnvelopesPage />)
  expect(screen.getByText('envelopes')).toBeTruthy()
})

it('shares an in-flight import and never mounts a page after navigation away', async () => {
  const content = vi.fn(() => <div>ready</div>)
  let finish!: () => void
  const waiting = new Promise<void>((resolve) => { finish = resolve })
  const load = vi.fn(async () => {
    await waiting
    return { default: content }
  })
  const Page = preloadable.lazy(load)
  const prefetch = Page.preload()
  const { unmount } = render(<StrictMode><Page /></StrictMode>)
  unmount()

  await act(async () => {
    finish()
    await prefetch
  })
  expect(content).not.toHaveBeenCalled()
  render(<Page />)
  expect(screen.getByText('ready')).toBeTruthy()
  expect(load).toHaveBeenCalledTimes(1)
})

it('ignores a chunk failure after navigation away and retries on the next visit', async () => {
  let reject!: (error: Error) => void
  const pending = new Promise<never>((_, fail) => { reject = fail })
  const load = vi.fn()
    .mockReturnValueOnce(pending)
    .mockResolvedValueOnce({ default: () => <div>recovered</div> })
  const Page = preloadable.lazy(load)
  const { unmount } = render(<Page />)
  unmount()

  await act(async () => {
    reject(new Error('Failed to fetch dynamically imported module'))
  })

  // Only the active route may consume the one reload allowed for its URL.
  expect(reloadOnceOnChunkError(vi.fn())).toBe(true)
  render(<Page />)
  expect(await screen.findByText('recovered')).toBeTruthy()
  expect(load).toHaveBeenCalledTimes(2)
})

it('retries a failed preload without consuming the reload guard until a page mounts', async () => {
  const reload = vi.fn()
  const load = vi.fn()
    .mockRejectedValueOnce(new Error('Failed to fetch dynamically imported module'))
    .mockResolvedValueOnce({ default: () => <div>recovered</div> })
  const Page = preloadable.lazy(load)

  expect(reloadOnceOnChunkError(reload)).toBe(true)
  await expect(Page.preload()).rejects.toThrow('Failed to fetch')
  await Page.preload()
  expect(reloadOnceOnChunkError(reload)).toBe(false)

  render(<Page />)
  expect(screen.getByText('recovered')).toBeTruthy()
  expect(load).toHaveBeenCalledTimes(2)
})

it('does not reload in a loop when a page loads and a part of it keeps failing', async () => {
  vi.useFakeTimers({ toFake: ['Date'] })
  const reload = vi.fn()
  expect(reloadOnceOnChunkError(reload)).toBe(true)

  // After that reload the page's own chunk is there, and its nested one fails again.
  render(<EnvelopesPage />)
  expect(await screen.findByText('envelopes')).toBeTruthy()
  expect(reloadOnceOnChunkError(reload)).toBe(false)

  // A later update of the server can still be recovered from.
  vi.setSystemTime(Date.now() + 60_000)
  expect(reloadOnceOnChunkError(reload)).toBe(true)
  expect(reload).toHaveBeenCalledTimes(2)
})
