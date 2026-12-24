import { QueryClient } from '@tanstack/react-query'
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

const getStatus = vi.hoisted(() => vi.fn())
const refresh = vi.hoisted(() => vi.fn())
const desktopAutologin = vi.hoisted(() => vi.fn())

vi.mock('@/features/setup/api', () => ({
  setupApi: { getStatus },
}))
vi.mock('@/features/auth/api', () => ({
  authApi: { refresh, desktopAutologin },
}))

const { shouldPrefetchSession, startBootPrefetch } = await import('./boot-prefetch')
const { authKeys, probeSession } = await import('@/features/auth/hooks')
const { SETUP_STATUS_KEY, fetchSetupStatus } = await import('@/features/setup/hooks')
const { useAppStore } = await import('@/stores/app-store')
const { useAuthStore } = await import('@/stores/auth-store')

describe('shouldPrefetchSession', () => {
  it('enables prefetch on standard app and login routes, and skips setup, MFA, SSO, consent, activation, and OAuth authorize flows', () => {
    expect(shouldPrefetchSession({ pathname: '/', search: '' })).toBe(true)
    expect(shouldPrefetchSession({ pathname: '/accounts', search: '' })).toBe(true)
    expect(shouldPrefetchSession({ pathname: '/login', search: '' })).toBe(true)
    expect(shouldPrefetchSession({ pathname: '/login', search: '?redirect=%2Faccounts' })).toBe(true)

    expect(shouldPrefetchSession({ pathname: '/setup', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/setup/done', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/login/mfa', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/login/sso/callback', search: '?code=1' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/login/sso-complete', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/consent', search: '?client_id=x' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/activate/token', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/error/403', search: '' })).toBe(false)
    expect(shouldPrefetchSession({ pathname: '/oauth2/authorize', search: '?client_id=x' })).toBe(false)
    expect(
      shouldPrefetchSession({
        pathname: '/login',
        search: '?redirect=%2Foauth2%2Fauthorize%3Fclient_id%3Dabc',
      }),
    ).toBe(false)
  })
})

describe('startBootPrefetch', () => {
  let queryClient: QueryClient

  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    useAuthStore.setState({ isAuthenticated: false, user: null })
    getStatus.mockReset()
    refresh.mockReset()
    desktopAutologin.mockReset()
  })

  afterEach(() => {
    queryClient.clear()
  })

  it('fires setup/status, session probe, and Dashboard chunk preload in parallel on /', async () => {
    getStatus.mockResolvedValue({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
    })
    refresh.mockResolvedValue({ username: 'camille', role: 'ADMIN' })
    const preloadDashboard = vi.fn().mockResolvedValue({})

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, preloadDashboard)

    await vi.waitFor(() => {
      expect(queryClient.getQueryData(SETUP_STATUS_KEY)).toBeDefined()
      expect(queryClient.getQueryData(authKeys.sessionProbe)).toEqual({
        username: 'camille',
        role: 'ADMIN',
      })
    })
    expect(getStatus).toHaveBeenCalledTimes(1)
    expect(refresh).toHaveBeenCalledWith({ skipGlobalErrorRedirect: true })
    expect(preloadDashboard).toHaveBeenCalledTimes(1)
  })

  it.each(['/', '/accounts'])('requests the sign-in page in parallel with the session probe, from %s', (pathname) => {
    getStatus.mockReturnValue(new Promise(() => {}))
    refresh.mockReturnValue(new Promise(() => {}))
    const prefetchRoutePath = vi.fn()

    startBootPrefetch(queryClient, { pathname, search: '' }, vi.fn().mockResolvedValue({}), prefetchRoutePath)

    expect(prefetchRoutePath).toHaveBeenCalledWith('/login')
  })

  it('leaves the sign-in page alone when this tab is already signed in', () => {
    getStatus.mockReturnValue(new Promise(() => {}))
    useAuthStore.setState({ isAuthenticated: true })
    const prefetchRoutePath = vi.fn()

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, vi.fn().mockResolvedValue({}), prefetchRoutePath)

    expect(prefetchRoutePath).not.toHaveBeenCalled()
  })

  it('does nothing in demo mode', () => {
    useAppStore.setState({ demoMode: true })
    const preloadDashboard = vi.fn().mockResolvedValue({})
    const prefetchRoutePath = vi.fn()

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, preloadDashboard, prefetchRoutePath)
    startBootPrefetch(
      queryClient,
      { pathname: '/budget/transactions', search: '' },
      preloadDashboard,
      prefetchRoutePath,
    )

    expect(getStatus).not.toHaveBeenCalled()
    expect(refresh).not.toHaveBeenCalled()
    expect(preloadDashboard).not.toHaveBeenCalled()
    expect(prefetchRoutePath).not.toHaveBeenCalled()
  })

  it('prefetches deep-link route chunks on cold boot outside /', async () => {
    getStatus.mockResolvedValue({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
    })
    refresh.mockResolvedValue({ username: 'camille', role: 'ADMIN' })
    const preloadDashboard = vi.fn().mockResolvedValue({})
    const prefetchRoutePath = vi.fn()

    startBootPrefetch(
      queryClient,
      { pathname: '/budget/transactions', search: '' },
      preloadDashboard,
      prefetchRoutePath,
    )

    await vi.waitFor(() => {
      expect(queryClient.getQueryData(SETUP_STATUS_KEY)).toBeDefined()
    })
    expect(preloadDashboard).not.toHaveBeenCalled()
    expect(prefetchRoutePath).toHaveBeenCalledWith('/budget/transactions')
  })

  it('evicts cached transient errors on both setup/status and sessionProbe, without calling desktopAutologin on 503', async () => {
    useAppStore.setState({ desktopMode: true, desktopLockEnabled: false })
    getStatus.mockRejectedValue(new Error('Network Error'))
    refresh.mockRejectedValue({
      response: { status: 503, data: { code: 'setup_required' } },
    })

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, vi.fn().mockResolvedValue({}))

    await vi.waitFor(() => {
      expect(getStatus).toHaveBeenCalledTimes(1)
      expect(refresh).toHaveBeenCalledTimes(1)
      expect(queryClient.getQueryState(SETUP_STATUS_KEY)).toBeUndefined()
      expect(queryClient.getQueryState(authKeys.sessionProbe)).toBeUndefined()
    })
    expect(desktopAutologin).not.toHaveBeenCalled()
  })

  it('keeps an explicit 401 session refusal cached so RequireAuth does not fire a second refresh', async () => {
    getStatus.mockResolvedValue({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
    })
    refresh.mockRejectedValue({ response: { status: 401 } })

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, vi.fn().mockResolvedValue({}))

    await vi.waitFor(() => {
      expect(queryClient.getQueryState(authKeys.sessionProbe)?.status).toBe('error')
    })
    expect(desktopAutologin).not.toHaveBeenCalled()
  })

  it('waits for an in-flight setup/status before deciding on desktop autologin when refresh returns 401', async () => {
    let resolveStatus!: (value: unknown) => void
    getStatus.mockImplementation(
      () => new Promise((resolve) => { resolveStatus = resolve }),
    )
    refresh.mockRejectedValue({ response: { status: 401 } })
    desktopAutologin.mockResolvedValue({ username: 'camille', role: 'ADMIN' })

    const statusPromise = queryClient.prefetchQuery({
      queryKey: SETUP_STATUS_KEY,
      queryFn: () => fetchSetupStatus(queryClient),
    })
    const probePromise = probeSession(queryClient)

    await vi.waitFor(() => expect(refresh).toHaveBeenCalledTimes(1))
    expect(desktopAutologin).not.toHaveBeenCalled()

    resolveStatus({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
      desktopMode: true,
      desktopLockEnabled: false,
    })

    const [user] = await Promise.all([probePromise, statusPromise])
    expect(user).toEqual({ username: 'camille', role: 'ADMIN' })
    expect(desktopAutologin).toHaveBeenCalledTimes(1)
  })

  it('clears a cached 401 session probe once setup/status recovers and discovers unlocked Desktop mode', async () => {
    // 1. setup/status fails transiently while the parallel session probe gets 401.
    getStatus.mockRejectedValueOnce(new Error('Network Error'))
    refresh.mockRejectedValue({ response: { status: 401 } })
    desktopAutologin.mockResolvedValue({ username: 'camille', role: 'ADMIN' })

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, vi.fn().mockResolvedValue({}))

    await vi.waitFor(() => {
      expect(queryClient.getQueryState(authKeys.sessionProbe)?.status).toBe('error')
    })
    expect(desktopAutologin).not.toHaveBeenCalled()

    // 2. Later, setup/status succeeds with unlocked Desktop mode: stale 401 must be cleared.
    getStatus.mockResolvedValueOnce({
      state: 'COMPLETE',
      needsSetup: false,
      integrations: {},
      sso: { enabled: false, providerName: '', adminBootstrap: false },
      referenceCurrency: 'EUR',
      desktopMode: true,
      desktopLockEnabled: false,
    })
    await fetchSetupStatus(queryClient)

    expect(queryClient.getQueryState(authKeys.sessionProbe)).toBeUndefined()
    const user = await probeSession(queryClient)
    expect(user).toEqual({ username: 'camille', role: 'ADMIN' })
    expect(desktopAutologin).toHaveBeenCalledTimes(1)
  })

  it('does not evict transient boot-prefetch errors while a mounted observer is subscribed', async () => {
    const { QueryObserver } = await import('@tanstack/react-query')
    let rejectStatus!: (err: unknown) => void
    let rejectRefresh!: (err: unknown) => void
    getStatus.mockImplementation(() => new Promise((_, reject) => { rejectStatus = reject }))
    refresh.mockImplementation(() => new Promise((_, reject) => { rejectRefresh = reject }))

    startBootPrefetch(queryClient, { pathname: '/', search: '' }, vi.fn().mockResolvedValue({}))

    const statusUnsub = new QueryObserver(queryClient, {
      queryKey: SETUP_STATUS_KEY,
      enabled: false,
    }).subscribe(() => undefined)
    const probeUnsub = new QueryObserver(queryClient, {
      queryKey: authKeys.sessionProbe,
      enabled: false,
    }).subscribe(() => undefined)

    try {
      rejectStatus(new Error('Network Error'))
      rejectRefresh({ response: { status: 502 } })

      await vi.waitFor(() => {
        expect(queryClient.getQueryState(SETUP_STATUS_KEY)?.status).toBe('error')
        expect(queryClient.getQueryState(authKeys.sessionProbe)?.status).toBe('error')
      })
      // Allow the prefetchQuery().then(...) microtask to settle and confirm entries stay intact.
      await new Promise((resolve) => setTimeout(resolve, 0))
      expect(queryClient.getQueryState(SETUP_STATUS_KEY)?.status).toBe('error')
      expect(queryClient.getQueryState(authKeys.sessionProbe)?.status).toBe('error')
    } finally {
      statusUnsub()
      probeUnsub()
    }
  })
})
