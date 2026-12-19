import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { StrictMode } from 'react'
import { MemoryRouter, Outlet, Route, Routes, useNavigate } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
  }),
}))

// zustand stores read localStorage/sessionStorage at module evaluation (node 26 jsdom gap).
function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, String(v)),
    removeItem: (k) => void m.delete(k),
    clear: () => m.clear(),
    key: (i) => [...m.keys()][i] ?? null,
    get length() { return m.size },
  } as Storage
}
vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())

const setup = vi.hoisted(() => ({ complete: vi.fn(), getStatus: vi.fn() }))
vi.mock('@/features/setup/api', () => ({ setupApi: setup }))
const auth = vi.hoisted(() => ({ refresh: vi.fn(), login: vi.fn() }))
vi.mock('@/features/auth/api', () => ({ authApi: auth }))

const { SetupStepComplete } = await import('./SetupStepComplete')
const { RequireSetup, SetupOnly } = await import('@/features/setup/guards')
const { useAuthStore } = await import('@/stores/auth-store')
const { useAppStore } = await import('@/stores/app-store')
const { useSetupFlowStore } = await import('@/stores/setup-flow-store')
const { consumeSetupCredentials, stashSetupCredentials } = await import('@/stores/setup-credentials')

const USER = { username: 'alice', role: 'ADMIN' as const, memberId: 1, displayName: 'Alice' }

function deferred() {
  let resolve: () => void = () => {}
  const promise = new Promise<void>(r => { resolve = r })
  return { promise, resolve }
}

function renderDone() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={['/setup/done']}>
          <SetupStepComplete />
        </MemoryRouter>
      </QueryClientProvider>
    </StrictMode>,
  )
}

function renderGuardedDone(initialEntry = '/setup/done') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  let goTo: ((to: string) => void) | null = null

  function NavBridge() {
    const navigate = useNavigate()
    goTo = navigate
    return <Outlet />
  }

  render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={[initialEntry]}>
          <Routes>
            <Route element={<NavBridge />}>
              <Route path="/setup" element={<SetupOnly><Outlet /></SetupOnly>}>
                <Route path="integrations" element={<div>Integrations step</div>} />
                <Route path="done" element={<SetupStepComplete />} />
              </Route>
              <Route path="/" element={<RequireSetup><div>Dashboard page</div></RequireSetup>} />
              <Route path="/login" element={<div>Login page</div>} />
            </Route>
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    </StrictMode>,
  )

  return {
    navigate: (to: string) => {
      act(() => {
        goTo?.(to)
      })
    },
  }
}

describe('SetupStepComplete', () => {
  beforeEach(() => {
    Object.values(setup).forEach(fn => fn.mockReset())
    Object.values(auth).forEach(fn => fn.mockReset())
    setup.getStatus.mockResolvedValue({ state: 'COMPLETE', needsSetup: false, integrations: {} })
    consumeSetupCredentials()
    sessionStorage.clear()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: false })
    useSetupFlowStore.getState().reset()
    // The one-time sidebar prompt is a modal: open, it would hide the page from role queries.
  })

  it('probes the SSO session only once /complete has resolved, then signs in', async () => {
    const completion = deferred()
    setup.complete.mockReturnValue(completion.promise)
    auth.refresh.mockResolvedValue(USER)
    renderDone()
    expect(await screen.findByText(en.setup.complete.completing)).toBeInTheDocument()
    expect(auth.refresh).not.toHaveBeenCalled()

    completion.resolve()

    expect(await screen.findByRole('button', { name: en.setup.complete.cta })).toBeInTheDocument()
    expect(auth.refresh).toHaveBeenCalledTimes(1)
    expect(setup.complete.mock.invocationCallOrder[0]).toBeLessThan(auth.refresh.mock.invocationCallOrder[0])
    expect(useAuthStore.getState().user).toEqual(USER)
    expect(setup.complete).toHaveBeenCalledTimes(1)
  })

  it('still probes the session when another tab already completed the setup (410)', async () => {
    setup.complete.mockRejectedValue({ response: { status: 410 } })
    auth.refresh.mockResolvedValue(USER)
    renderDone()

    expect(await screen.findByRole('button', { name: en.setup.complete.cta })).toBeInTheDocument()
    expect(useAuthStore.getState().user).toEqual(USER)
  })

  it('says why /complete failed, without probing, and finishes on a retry', async () => {
    setup.complete.mockRejectedValueOnce({ response: { status: 500 } }).mockResolvedValueOnce(undefined)
    auth.refresh.mockResolvedValue(USER)
    renderDone()

    expect(await screen.findByText(en.setup.complete.failed)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: en.setup.complete.loginFallback })).not.toBeInTheDocument()
    expect(auth.refresh).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: en.common.retry }))

    expect(await screen.findByRole('button', { name: en.setup.complete.cta })).toBeInTheDocument()
    expect(setup.complete).toHaveBeenCalledTimes(2)
    expect(screen.queryByRole('button', { name: en.common.retry })).not.toBeInTheDocument()
  })

  it('falls back to the login page when there is no session to probe', async () => {
    setup.complete.mockResolvedValue(undefined)
    auth.refresh.mockRejectedValue({ response: { status: 401 } })
    renderDone()

    expect(await screen.findByRole('button', { name: en.setup.complete.loginFallback })).toBeInTheDocument()
    expect(useAuthStore.getState().isAuthenticated).toBe(false)
  })

  it('signs a password admin in once with the stashed credentials, without probing the session', async () => {
    stashSetupCredentials('alice', 'correct-horse-1')
    setup.complete.mockResolvedValue(undefined)
    auth.login.mockResolvedValue(USER)
    renderDone()

    expect(await screen.findByRole('button', { name: en.setup.complete.cta })).toBeInTheDocument()
    expect(auth.login).toHaveBeenCalledTimes(1)
    expect(auth.login).toHaveBeenCalledWith('alice', 'correct-horse-1')
    expect(auth.refresh).not.toHaveBeenCalled()
  })

  describe('under SetupOnly guard', () => {
    it('stays mounted after /complete flips needsSetup to false until password auto-login and CTA click', async () => {
      let setupComplete = false
      setup.getStatus.mockImplementation(async () => ({
        state: setupComplete ? 'COMPLETE' : 'IN_PROGRESS',
        needsSetup: !setupComplete,
        integrations: {},
      }))
      setup.complete.mockImplementation(async () => {
        setupComplete = true
      })
      auth.login.mockResolvedValue(USER)
      stashSetupCredentials('alice', 'correct-horse-1')
      useSetupFlowStore.getState().setAdminDisplayName('Alice')
      useSetupFlowStore.getState().markIntegrationDone('enablebanking')

      renderGuardedDone()

      const cta = await screen.findByRole('button', { name: en.setup.complete.cta })
      expect(cta).toBeInTheDocument()
      expect(screen.getByText(en.setup.complete.title)).toBeInTheDocument()
      expect(screen.queryByText('Dashboard page')).not.toBeInTheDocument()
      expect(auth.login).toHaveBeenCalledTimes(1)
      expect(auth.login).toHaveBeenCalledWith('alice', 'correct-horse-1')
      expect(useAuthStore.getState().user).toEqual(USER)

      fireEvent.click(cta)

      expect(await screen.findByText('Dashboard page')).toBeInTheDocument()
      expect(useSetupFlowStore.getState().adminDisplayName).toBeNull()
      expect(useSetupFlowStore.getState().completedIntegrations).toEqual([])
    })

    it('stays mounted for SSO auto-login after /complete flips needsSetup to false', async () => {
      let setupComplete = false
      setup.getStatus.mockImplementation(async () => ({
        state: setupComplete ? 'COMPLETE' : 'IN_PROGRESS',
        needsSetup: !setupComplete,
        integrations: {},
      }))
      setup.complete.mockImplementation(async () => {
        setupComplete = true
      })
      auth.refresh.mockResolvedValue(USER)

      renderGuardedDone()

      const cta = await screen.findByRole('button', { name: en.setup.complete.cta })
      expect(cta).toBeInTheDocument()
      expect(auth.refresh).toHaveBeenCalledTimes(1)
      expect(useAuthStore.getState().user).toEqual(USER)

      fireEvent.click(cta)
      expect(await screen.findByText('Dashboard page')).toBeInTheDocument()
    })

    it('redirects direct visits to /setup/done after setup is already complete without calling /complete', async () => {
      setup.getStatus.mockResolvedValue({ state: 'COMPLETE', needsSetup: false, integrations: {} })

      renderGuardedDone('/setup/done')

      expect(await screen.findByText('Dashboard page')).toBeInTheDocument()
      expect(setup.complete).not.toHaveBeenCalled()
      expect(auth.login).not.toHaveBeenCalled()
      expect(auth.refresh).not.toHaveBeenCalled()
    })

    it('redirects to / if the user navigates back from /setup/done to another wizard step after completion', async () => {
      let setupComplete = false
      setup.getStatus.mockImplementation(async () => ({
        state: setupComplete ? 'COMPLETE' : 'IN_PROGRESS',
        needsSetup: !setupComplete,
        integrations: {},
      }))
      setup.complete.mockImplementation(async () => {
        setupComplete = true
      })
      auth.refresh.mockResolvedValue(USER)

      const { navigate } = renderGuardedDone('/setup/done')

      expect(await screen.findByRole('button', { name: en.setup.complete.cta })).toBeInTheDocument()

      navigate('/setup/integrations')

      expect(await screen.findByText('Dashboard page')).toBeInTheDocument()
      expect(screen.queryByText('Integrations step')).not.toBeInTheDocument()
    })

    it('stays mounted and routes to /login cleanly when another tab finished (410) and no session exists', async () => {
      let statusCalls = 0
      setup.getStatus.mockImplementation(async () => {
        statusCalls += 1
        return statusCalls === 1
          ? { state: 'IN_PROGRESS', needsSetup: true, integrations: {} }
          : { state: 'COMPLETE', needsSetup: false, integrations: {} }
      })
      setup.complete.mockRejectedValue({ response: { status: 410 } })
      auth.refresh.mockRejectedValue({ response: { status: 401 } })

      renderGuardedDone('/setup/done')

      const fallback = await screen.findByRole('button', { name: en.setup.complete.loginFallback })
      expect(fallback).toBeInTheDocument()
      await waitFor(() => expect(statusCalls).toBeGreaterThanOrEqual(2))

      fireEvent.click(fallback)
      expect(await screen.findByText('Login page')).toBeInTheDocument()
    })
  })
})
