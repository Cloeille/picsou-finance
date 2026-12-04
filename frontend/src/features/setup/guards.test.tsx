import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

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

const getStatus = vi.hoisted(() => vi.fn())
const refresh = vi.hoisted(() => vi.fn())

vi.mock('@/features/setup/api', () => ({ setupApi: { getStatus } }))
vi.mock('@/features/auth/api', () => ({ authApi: { refresh } }))

const { RequireSetup } = await import('./guards')
const { PublicOnly } = await import('@/features/auth/guards')
const { useAppStore } = await import('@/stores/app-store')
const { useAuthStore } = await import('@/stores/auth-store')

describe('RequireSetup wrapping PublicOnly (/login)', () => {
  beforeEach(() => {
    getStatus.mockReset()
    refresh.mockReset()
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    useAuthStore.setState({ user: null, isAuthenticated: false })
  })

  it('redirects direct /login visits to /setup when setup is incomplete without mounting LoginPage', async () => {
    getStatus.mockResolvedValue({
      state: 'NEEDS_SETUP',
      needsSetup: true,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
    })
    refresh.mockRejectedValue({ response: { status: 503, data: { code: 'setup_required' } } })

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/login']}>
          <Routes>
            <Route
              path="/login"
              element={(
                <RequireSetup>
                  <PublicOnly>
                    <div>login-form</div>
                  </PublicOnly>
                </RequireSetup>
              )}
            />
            <Route path="/setup" element={<div>setup-wizard</div>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(await screen.findByText('setup-wizard')).toBeInTheDocument()
    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('renders /login normally once setup is complete', async () => {
    getStatus.mockResolvedValue({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
    })
    refresh.mockRejectedValue({ response: { status: 401 } })

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/login']}>
          <Routes>
            <Route
              path="/login"
              element={(
                <RequireSetup>
                  <PublicOnly>
                    <div>login-form</div>
                  </PublicOnly>
                </RequireSetup>
              )}
            />
            <Route path="/setup" element={<div>setup-wizard</div>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(await screen.findByText('login-form')).toBeInTheDocument()
    expect(screen.queryByText('setup-wizard')).not.toBeInTheDocument()
  })
})
