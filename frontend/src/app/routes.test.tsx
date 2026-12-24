import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, render, screen, within } from '@testing-library/react'
import { isValidElement, type ReactElement } from 'react'
import { Outlet, RouterProvider } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (key) => m.get(key) ?? null,
    setItem: (key, value) => void m.set(key, String(value)),
    removeItem: (key) => void m.delete(key),
    clear: () => m.clear(),
    key: (index) => [...m.keys()][index] ?? null,
    get length() { return m.size },
  } as Storage
}

vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())

const { refresh } = vi.hoisted(() => ({ refresh: vi.fn() }))
vi.mock('@/features/auth/api', () => ({ authApi: { refresh } }))

vi.mock('@/components/layout/AppLayout', () => ({
  AppLayout: () => (
    <main data-testid="app-shell">
      <Outlet />
    </main>
  ),
}))

const { crash, captureException } = vi.hoisted(() => ({ crash: vi.fn(), captureException: vi.fn() }))
vi.mock('@/lib/telemetry', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/telemetry')>()),
  captureException,
}))
vi.mock('@/pages/goals/GoalsPage', () => ({ GoalsPage: () => crash() }))

const { router } = await import('./routes')
const { KeepHashRedirect } = await import('./KeepHashRedirect')
const { useAuthStore } = await import('@/stores/auth-store')
const { useAppStore } = await import('@/stores/app-store')
// The error pages are lazy: the first case to reach one would also wait for its module to be
// transformed and loaded, which on a slow host outlasts findBy's one second. Loading them here
// leaves each case timing the render alone.
await Promise.all([
  import('@/pages/error/NotFoundPage'),
  import('@/pages/error/ForbiddenPage'),
  import('@/pages/error/ServerErrorPage'),
])

const USER = { username: 'alice', role: 'ADMIN' as const, memberId: 1, displayName: 'Alice' }

async function renderAt(path: string) {
  await act(() => router.navigate(path))
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  )
}

describe('error routes', () => {
  beforeEach(() => {
    refresh.mockReset()
    refresh.mockRejectedValue(new Error('401'))
    useAppStore.setState({ demoMode: false })
    useAuthStore.getState().logout()
  })
  afterEach(cleanup)

  it.each([
    ['/does-not-exist', 'error.notFoundTitle'],
    ['/error/403', 'error.forbiddenTitle'],
    ['/error/500', 'error.serverErrorTitle'],
  ])('renders %s inside the app shell for a signed-in user', async (path, title) => {
    useAuthStore.setState({ user: USER, isAuthenticated: true })

    await renderAt(path)

    const heading = await screen.findByRole('heading', { name: title })
    expect(within(screen.getByTestId('app-shell')).getByRole('heading', { name: title })).toBe(heading)
  })

  it('renders the 404 without the app shell for a signed-out visitor', async () => {
    await renderAt('/does-not-exist')

    expect(await screen.findByRole('heading', { name: 'error.notFoundTitle' })).toBeInTheDocument()
    expect(screen.queryByTestId('app-shell')).not.toBeInTheDocument()
    expect(refresh).toHaveBeenCalledTimes(1)
  })

  it('restores a Remember Me session and renders the 404 inside the app shell', async () => {
    refresh.mockResolvedValue(USER)

    await renderAt('/does-not-exist')

    const heading = await screen.findByRole('heading', { name: 'error.notFoundTitle' })
    expect(within(screen.getByTestId('app-shell')).getByRole('heading', { name: 'error.notFoundTitle' })).toBe(heading)
    expect(useAuthStore.getState().user).toEqual(USER)
  })

  it.each(['/does-not-exist', '/error/403', '/error/500'])(
    '%s offers back to the dashboard and back',
    async (path) => {
      await renderAt(path)

      expect(await screen.findByRole('link', { name: 'error.backToDashboard' })).toHaveAttribute('href', '/')
      expect(screen.getByRole('button', { name: 'common.back' })).toBeInTheDocument()
    },
  )
})

describe('a page that crashes', () => {
  beforeEach(() => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    useAuthStore.setState({ user: USER, isAuthenticated: true })
    // Skips the setup check, which would wait for a backend.
    useAppStore.setState({ demoMode: true })
  })
  afterEach(() => {
    cleanup()
    useAppStore.setState({ demoMode: false })
    vi.restoreAllMocks()
  })

  it.each([
    ['a chunk that never loads', new TypeError('Importing a module script failed.'), 'error.chunkDesc', 0],
    ['any other failure', new Error('boom'), 'error.crashDesc', 1],
  ])('offers to reload after %s, inside the app shell', async (_, error, description, reports) => {
    crash.mockImplementation(() => { throw error })
    captureException.mockReset()

    await renderAt('/goals')

    // The shell must stay: the runtime that sends the report lives in it.
    const shell = within(screen.getByTestId('app-shell'))
    expect(await shell.findByRole('heading', { name: 'error.crashTitle' })).toBeInTheDocument()
    expect(shell.getByText(description)).toBeInTheDocument()
    expect(shell.getByRole('button', { name: 'error.reload' })).toBeInTheDocument()
    expect(captureException.mock.calls).toEqual(Array(reports).fill([error]))
  })
})

describe('Budget routes', () => {
  // The seven tabs became four: the cash flow joined the month's page, the queue to classify is
  // a filter of the operations, and the budget's settings moved to Settings. Their old
  // addresses stay reachable from bookmarks and from links in older release notes.
  it('sends the former tab addresses to where their content now lives', () => {
    const app = router.routes.find((route) => route.path === '/')
    const pages = app?.children?.flatMap((child) => child.children ?? [])
    const budget = pages?.find((child) => child.path === 'budget')
    const redirects = Object.fromEntries(
      (budget?.children ?? [])
        .filter((child) => isValidElement(child.element) && child.element.type === KeepHashRedirect)
        .map((child) => [child.path, (child.element as ReactElement<{ to: string }>).props.to]),
    )

    expect(redirects).toEqual({
      spending: '/budget',
      review: '/budget/transactions?show=toReview',
      settings: '/settings?tab=budget',
    })
  })
})
