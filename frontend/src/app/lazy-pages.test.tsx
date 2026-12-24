import { act, cleanup, render, screen } from '@testing-library/react'
import { StrictMode, Suspense } from 'react'
import { createMemoryRouter, RouterProvider } from 'react-router'
import { afterEach, expect, it, vi } from 'vitest'
import { reloadOnceOnChunkError } from '@/lib/chunk-reload'
import { BudgetLayout, BudgetTransactionsPage, EnvelopesPage, LoginPage } from './lazy-pages'
import * as preloadable from './preloadable'
import { prefetchRoute } from './route-prefetch'

const mounted = vi.hoisted(() => vi.fn())
vi.mock('@/pages/budget/EnvelopesPage', () => ({
  EnvelopesPage: () => <div>envelopes</div>,
}))
vi.mock('@/pages/login/LoginPage', () => ({
  LoginPage: () => <div>sign in</div>,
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

it('shows the sign-in form on the first commit once the boot prefetch has its code', async () => {
  prefetchRoute('/login?redirect=%2Faccounts')
  await vi.dynamicImportSettled()

  render(
    <Suspense fallback="outer boundary">
      <LoginPage />
    </Suspense>,
  )

  expect(screen.queryByText('outer boundary')).toBeNull()
  expect(screen.getByText('sign in')).toBeTruthy()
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
  vi.setSystemTime(new Date('2026-01-15T10:00:00Z'))
  const reload = vi.fn()
  expect(reloadOnceOnChunkError(reload)).toBe(true)

  // After that reload the page's own chunk is there, and its nested one fails again, at once or
  // after the longest wait of a browser.
  render(<EnvelopesPage />)
  expect(await screen.findByText('envelopes')).toBeTruthy()
  expect(reloadOnceOnChunkError(reload)).toBe(false)
  vi.setSystemTime(new Date('2026-01-15T10:05:00Z'))
  expect(reloadOnceOnChunkError(reload)).toBe(false)

  // The tab stays open, and the server is updated later in the day.
  vi.setSystemTime(new Date('2026-01-15T11:05:00Z'))
  expect(reloadOnceOnChunkError(reload)).toBe(true)
  expect(reload).toHaveBeenCalledTimes(2)
})

/** The page as it starts after a reload: fresh modules, the same sessionStorage. */
async function openStalePage(error: unknown) {
  vi.resetModules()
  const fresh = await import('./preloadable')
  const { RouteError } = await import('@/components/shared/RouteError')
  const Page = fresh.lazy(() => Promise.reject(error))
  const router = createMemoryRouter([{ path: '/', element: <Page />, errorElement: <RouteError /> }])
  await act(async () => { render(<RouterProvider router={router} />) })
}

it('offers to reload by hand when a page still does not load after the automatic reload', async () => {
  // jsdom reports the navigation it does not implement, and React the error the router catches.
  const reported = vi.spyOn(console, 'error').mockImplementation(() => {})
  try {
    const missing = new TypeError('Importing a module script failed.')
    await openStalePage(missing)
    expect(screen.queryByRole('button', { name: 'error.reload' })).toBeNull()
    cleanup()

    await openStalePage(missing)
    expect(await screen.findByRole('button', { name: 'error.reload' })).toBeTruthy()
    expect(screen.getByText('error.chunkDesc')).toBeTruthy()
  } finally {
    reported.mockRestore()
  }
})

it('keeps the loading state while the page reloads, whatever the import turned into', async () => {
  const reported = vi.spyOn(console, 'error').mockImplementation(() => {})
  try {
    vi.resetModules()
    const { reloadOnceOnChunkError: reloadOnce, retryChunkError } = await import('@/lib/chunk-reload')
    const brokenImport = new TypeError("Cannot read properties of undefined (reading 'GoalsPage')")
    expect(retryChunkError(brokenImport)).toBe(false)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-01-15T10:00:00Z'))
    expect(reloadOnce(vi.fn())).toBe(true)
    expect(retryChunkError(brokenImport)).toBe(true)

    // The member stopped the reload, and opens another page.
    vi.setSystemTime(new Date('2026-01-15T10:00:10Z'))
    expect(retryChunkError(brokenImport)).toBe(false)
  } finally {
    reported.mockRestore()
  }
})
