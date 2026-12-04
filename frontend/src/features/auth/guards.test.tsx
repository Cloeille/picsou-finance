import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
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

const { refresh } = vi.hoisted(() => ({ refresh: vi.fn() }))
vi.mock('@/features/auth/api', () => ({ authApi: { refresh } }))

const { PublicOnly, RequireAuth, RequireAdmin } = await import('./guards')
const { useAuthStore } = await import('@/stores/auth-store')
const { useAppStore } = await import('@/stores/app-store')
const { consumeSsoRevalidate } = await import('@/lib/sso-revalidate')

const USER = { username: 'alice', role: 'ADMIN' as const, memberId: 1, displayName: 'Alice' }

function renderPublicOnly(probe = true) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={['/login']}>
        <PublicOnly probe={probe}>
          <div>login-form</div>
        </PublicOnly>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('PublicOnly session probe', () => {
  beforeEach(() => {
    refresh.mockReset()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: false })
  })

  it('shows the login form when no session is restorable', async () => {
    refresh.mockRejectedValue(new Error('401'))

    renderPublicOnly()

    await waitFor(() => expect(screen.getByText('login-form')).toBeInTheDocument())
    expect(refresh).toHaveBeenCalledTimes(1)
  })

  it('holds the form and rehydrates the session when the cookie is still valid', async () => {
    refresh.mockResolvedValue(USER)

    renderPublicOnly()

    // The login form must never flash while a restorable session is being probed.
    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    await waitFor(() => expect(useAuthStore.getState().isAuthenticated).toBe(true))
    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
  })

  it('shows a centred spinner, not a page skeleton, while the probe is pending', async () => {
    refresh.mockReturnValue(new Promise(() => {}))

    const { container } = renderPublicOnly()

    expect(container.querySelector('[data-slot="skeleton"]')).toBeNull()
    expect(await screen.findByRole('status')).toHaveAccessibleName('common.loading')
    expect(container.querySelector('[data-slot="skeleton"]')).toBeNull()
  })

  it('skips the probe on the MFA challenge page (probe=false)', () => {
    renderPublicOnly(false)

    expect(screen.getByText('login-form')).toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('redirects an already-authenticated visitor without probing', () => {
    useAuthStore.setState({ user: USER, isAuthenticated: true })

    renderPublicOnly()

    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('redirects in demo mode without probing', () => {
    useAppStore.setState({ demoMode: true })

    renderPublicOnly()

    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })
})

describe('PublicOnly OAuth authorize resume', () => {
  const OAUTH_ENTRY = '/login?redirect=%2Foauth2%2Fauthorize%3Fclient_id%3Dx'

  beforeEach(() => {
    refresh.mockReset()
    sessionStorage.clear()
    localStorage.clear()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: false })
  })

  function renderOAuth(entry: string, probe = true) {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    return render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={[entry]}>
          <PublicOnly probe={probe}>
            <div>login-form</div>
          </PublicOnly>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it('marks the revalidation flag, drops the stale session and shows the form on SSO_REVALIDATE', async () => {
    useAuthStore.getState().login(USER)
    refresh.mockRejectedValue({ response: { status: 401, data: { code: 'SSO_REVALIDATE' } } })

    renderOAuth(OAUTH_ENTRY)

    await waitFor(() => expect(screen.getByText('login-form')).toBeInTheDocument())
    expect(refresh).toHaveBeenCalledTimes(1)
    expect(sessionStorage.getItem('picsou_user')).toBeNull()
    expect(useAuthStore.getState().isAuthenticated).toBe(false)
    expect(consumeSsoRevalidate()).toBe(true)
  })

  it('resumes the authorization with a full-page navigation that replaces this entry', async () => {
    useAuthStore.getState().login(USER)
    refresh.mockResolvedValue(USER)
    const assign = vi.fn()
    const replace = vi.fn()
    const original = window.location
    Object.defineProperty(window, 'location', {
      value: { assign, replace, href: 'http://localhost/' },
      configurable: true,
      writable: true,
    })
    try {
      renderOAuth(OAUTH_ENTRY)

      // Replaced, not pushed: Back must not return to the spent spinner.
      await waitFor(() => expect(replace).toHaveBeenCalledWith('/oauth2/authorize?client_id=x'))
      expect(assign).not.toHaveBeenCalled()
      expect(refresh).toHaveBeenCalledTimes(1)
      // The spinner holds until the navigation: the login form never flashes.
      expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    } finally {
      Object.defineProperty(window, 'location', { value: original, configurable: true })
    }
  })

  it('still redirects a signed-in visitor without probing when the redirect is not an /oauth2/ target', () => {
    useAuthStore.getState().login(USER)

    renderOAuth('/login?redirect=%2Fsettings')

    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('never probes in demo mode, even with an /oauth2/ redirect', () => {
    useAppStore.setState({ demoMode: true })
    refresh.mockResolvedValue(USER)

    renderOAuth(OAUTH_ENTRY)

    expect(screen.queryByText('login-form')).not.toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('never probes on the MFA challenge page, even with an /oauth2/ redirect', () => {
    renderOAuth('/login/mfa?redirect=%2Foauth2%2Fauthorize%3Fclient_id%3Dx', false)

    expect(screen.getByText('login-form')).toBeInTheDocument()
    expect(refresh).not.toHaveBeenCalled()
  })

  it('shows the form without marking the flag when the refresh fails for another reason', async () => {
    useAuthStore.getState().login(USER)
    refresh.mockRejectedValue(new Error('network down'))

    renderOAuth(OAUTH_ENTRY)

    await waitFor(() => expect(screen.getByText('login-form')).toBeInTheDocument())
    expect(consumeSsoRevalidate()).toBe(false)
    expect(sessionStorage.getItem('picsou_user')).toBeNull()
  })
})

describe('RequireAuth without a session', () => {
  beforeEach(() => {
    refresh.mockReset()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: false })
  })

  function LoginLocation() {
    const location = useLocation()
    return <div>{`login ${location.search}`}</div>
  }

  it.each([
    ['/accounts?x=1', 'login ?redirect=%2Faccounts%3Fx%3D1'],
    ['/settings#security', 'login ?redirect=%2Fsettings%23security'],
    ['/', 'login '],
  ])('sends %s to /login and keeps it as the redirect target', async (entry, expected) => {
    refresh.mockRejectedValue(new Error('401'))
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })

    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={[entry]}>
          <Routes>
            <Route path="/login" element={<LoginLocation />} />
            <Route path="*" element={<RequireAuth><div>app</div></RequireAuth>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect((await screen.findByText(/^login/)).textContent).toBe(expected)
  })
})

describe('RequireAuth in demo mode', () => {
  beforeEach(() => {
    refresh.mockReset()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: true })
  })

  it('opens the app at once and signs the demo user in from the session probe', async () => {
    refresh.mockResolvedValue(USER)
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })

    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/settings']}>
          <RequireAuth><div>app</div></RequireAuth>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByText('app')).toBeInTheDocument()
    await waitFor(() => expect(useAuthStore.getState().user).toEqual(USER))
  })
})

describe.each([true, false])('fresh admin navigation with demoMode=%s', (demoMode) => {
  beforeEach(() => {
    refresh.mockReset()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode })
  })

  function renderAdmin() {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    return render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/admin']}>
          <Routes>
            <Route path="/admin" element={<RequireAuth><RequireAdmin><div>admin-page</div></RequireAdmin></RequireAuth>} />
            <Route path="/login" element={<PublicOnly><div>login-form</div></PublicOnly>} />
            <Route path="/" element={<div>dashboard-page</div>} />
            <Route path="/error/403" element={<div>forbidden-page</div>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it('waits for the session and keeps an admin on the requested page', async () => {
    let resolve!: (user: typeof USER) => void
    refresh.mockReturnValue(new Promise<typeof USER>((done) => { resolve = done }))

    renderAdmin()

    expect(await screen.findByRole('status')).toHaveAccessibleName('common.loading')
    expect(screen.queryByText('admin-page')).not.toBeInTheDocument()
    expect(screen.queryByText('dashboard-page')).not.toBeInTheDocument()
    await act(async () => { resolve(USER) })
    expect(await screen.findByText('admin-page')).toBeInTheDocument()
    expect(refresh).toHaveBeenCalledTimes(1)
    expect(useAuthStore.getState().user).toEqual(USER)
  })

  it('denies admin access when the restored user is a member', async () => {
    refresh.mockResolvedValue({ ...USER, role: 'MEMBER' })

    renderAdmin()

    expect(await screen.findByText('forbidden-page')).toBeInTheDocument()
    expect(screen.queryByText('admin-page')).not.toBeInTheDocument()
  })

  it('leaves the admin route if the session probe fails', async () => {
    refresh.mockRejectedValue(new Error('401'))

    renderAdmin()

    expect(await screen.findByText(demoMode ? 'dashboard-page' : 'login-form')).toBeInTheDocument()
    expect(screen.queryByText('admin-page')).not.toBeInTheDocument()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
  })
})

describe('useSessionProbe retryOnMount policy', () => {
  beforeEach(() => {
    refresh.mockReset()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
  })

  it('retries a cached transient 502 error on a subsequent RequireAuth mount, while keeping a confirmed 401 cached', async () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const { authKeys } = await import('@/features/auth/hooks')

    // Simulate a transient 502 left in cache (e.g. from ErrorLayout).
    refresh.mockRejectedValueOnce({ response: { status: 502 } })
    await qc.prefetchQuery({ queryKey: authKeys.sessionProbe, queryFn: () => refresh() })
    expect(qc.getQueryState(authKeys.sessionProbe)?.status).toBe('error')

    // Mounting RequireAuth retries the transient error and restores the session.
    refresh.mockResolvedValueOnce(USER)
    const { unmount } = render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/']}>
          <RequireAuth><div>app-page</div></RequireAuth>
        </MemoryRouter>
      </QueryClientProvider>,
    )
    expect(await screen.findByText('app-page')).toBeInTheDocument()
    expect(refresh).toHaveBeenCalledTimes(2)
    unmount()

    // Confirmed 401 from boot prefetch stays cached without re-firing refresh on mount.
    qc.clear()
    useAuthStore.setState({ user: null, isAuthenticated: false })
    refresh.mockReset()
    refresh.mockRejectedValueOnce({ response: { status: 401 } })
    await qc.prefetchQuery({ queryKey: authKeys.sessionProbe, queryFn: () => refresh() })

    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={['/']}>
          <Routes>
            <Route path="/" element={<RequireAuth><div>app-page</div></RequireAuth>} />
            <Route path="/login" element={<div>login-form</div>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
    expect(await screen.findByText('login-form')).toBeInTheDocument()
    expect(refresh).toHaveBeenCalledTimes(1)
  })
})
