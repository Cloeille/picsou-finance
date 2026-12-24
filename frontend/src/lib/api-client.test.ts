import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import axios, { AxiosError, CanceledError, type AxiosAdapter } from 'axios'

// zustand's `persist` (profile-store) needs a working localStorage; jsdom here
// doesn't provide one, so install a tiny in-memory shim before importing stores.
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

const { api, isSetupRequiredResponse, registerImpersonationResetHandler } = await import('./api-client')
const { useAppStore } = await import('@/stores/app-store')
const { useAuthStore } = await import('@/stores/auth-store')
const { useConnectivityStore } = await import('@/stores/connectivity-store')
const { useProfileStore } = await import('@/stores/profile-store')
const { consumeSsoRevalidate } = await import('./sso-revalidate')

describe('isSetupRequiredResponse', () => {
  it('detects setup-required ProblemDetail code responses', () => {
    expect(isSetupRequiredResponse(503, {
      code: 'setup_required',
      detail: 'Picsou is not configured yet.',
    })).toBe(true)
  })

  it('keeps compatibility with setup-required detail responses', () => {
    expect(isSetupRequiredResponse(503, { detail: 'setup_required' })).toBe(true)
  })

  it('ignores generic 503 responses', () => {
    expect(isSetupRequiredResponse(503, { detail: 'Connector unavailable' })).toBe(false)
  })

  it('requires a 503 status', () => {
    expect(isSetupRequiredResponse(502, { code: 'setup_required' })).toBe(false)
  })
})

/**
 * The request interceptor must only attach `?memberId=` for admins (the backend
 * ignores the override for non-admins and rejects it for activated members). This
 * stops a stale persisted `activeMemberId` on a shared browser from ever scoping a
 * regular member's requests to someone else's data.
 */
describe('api-client memberId interceptor', () => {
  let captured: Record<string, unknown> | undefined

  beforeEach(() => {
    captured = undefined
    // Capture the outgoing params instead of hitting the network.
    const echoAdapter: AxiosAdapter = async (config) => {
      captured = config.params
      return {
        data: null,
        status: 200,
        statusText: 'OK',
        headers: {},
        config,
      }
    }
    api.defaults.adapter = echoAdapter
  })

  afterEach(() => {
    useAuthStore.getState().logout()
    useProfileStore.getState().reset()
  })

  function asUser(role: 'ADMIN' | 'MEMBER') {
    useAuthStore.getState().login({ username: 'u', role, memberId: 1, displayName: 'U' })
  }

  it('attaches memberId when an admin is impersonating a managed profile', async () => {
    asUser('ADMIN')
    useProfileStore.getState().setActiveMember(5)
    await api.get('/dashboard')
    expect(captured?.memberId).toBe(5)
  })

  it('does NOT attach memberId for a non-admin, even with a stale activeMemberId', async () => {
    asUser('MEMBER')
    useProfileStore.getState().setActiveMember(5)
    await api.get('/dashboard')
    expect(captured?.memberId).toBeUndefined()
  })

  it('does NOT attach memberId when no profile is active', async () => {
    asUser('ADMIN')
    useProfileStore.getState().reset()
    await api.get('/dashboard')
    expect(captured?.memberId).toBeUndefined()
  })

  it('does NOT attach memberId to admin family member management or instance admin endpoints', async () => {
    asUser('ADMIN')
    useProfileStore.getState().setActiveMember(5)
    await api.get('/family/members')
    expect(captured?.memberId).toBeUndefined()
    await api.delete('/family/members/5')
    expect(captured?.memberId).toBeUndefined()
    await api.get('/admin/telemetry')
    expect(captured?.memberId).toBeUndefined()
  })

  it('resets activeMemberId on concurrent impersonated 403s without redirecting to /error/403', async () => {
    const original = window.location
    const hrefs: string[] = []
    Object.defineProperty(window, 'location', {
      value: {
        pathname: '/accounts',
        get href() { return hrefs[hrefs.length - 1] ?? 'http://localhost/accounts' },
        set href(next: string) { hrefs.push(next) },
      },
      configurable: true,
      writable: true,
    })
    try {
      asUser('ADMIN')
      useProfileStore.getState().setActiveMember(5)
      api.defaults.adapter = async (config) => Promise.reject({
        config,
        response: { status: 403, data: { detail: "Cannot access an independent member's data" } },
      })

      const [first, second] = await Promise.allSettled([api.get('/dashboard'), api.get('/accounts')])
      expect(first.status).toBe('rejected')
      expect(second.status).toBe('rejected')
      expect(useProfileStore.getState().activeMemberId).toBeNull()
      expect(hrefs).toEqual(['/'])
    } finally {
      Object.defineProperty(window, 'location', { value: original, configurable: true })
    }
  })

  it('invalidates cached queries when an impersonated write returns 403', async () => {
    const onReset = vi.fn()
    const unregister = registerImpersonationResetHandler(onReset)
    try {
      asUser('ADMIN')
      useProfileStore.getState().setActiveMember(5)
      api.defaults.adapter = async (config) => Promise.reject({
        config,
        response: { status: 403, data: { detail: "Cannot access an independent member's data" } },
      })

      await expect(api.post('/accounts', { name: 'Test' })).rejects.toMatchObject({ response: { status: 403 } })
      expect(useProfileStore.getState().activeMemberId).toBeNull()
      expect(onReset).toHaveBeenCalledTimes(1)
    } finally {
      unregister()
    }
  })

  it('does not redirect global 5xx errors when a GET opts out', async () => {
    const href = window.location.href
    api.defaults.adapter = async (config) => Promise.reject({
      config,
      response: { status: 502, data: { detail: 'Connector unavailable' } },
    })

    await expect(
      api.get('/sync/institutions', { params: { query: 'boursobank' }, skipGlobalErrorRedirect: true }),
    ).rejects.toMatchObject({ response: { status: 502 } })

    expect(window.location.href).toBe(href)
  })
})

describe('api-client 5xx redirect', () => {
  const original = window.location

  afterEach(() => {
    Object.defineProperty(window, 'location', { value: original, configurable: true })
  })

  async function hrefAfterA504On(pathname: string, url = '/accounts', params = {}) {
    Object.defineProperty(window, 'location', {
      value: { href: pathname, pathname, search: '' },
      configurable: true,
      writable: true,
    })
    api.defaults.adapter = async (config) => Promise.reject({ config, response: { status: 504, data: '' } })
    await expect(api.get(url, { params })).rejects.toMatchObject({ response: { status: 504 } })
    return window.location.href
  }

  it.each(['/', '/accounts', '/accounts/12', '/analysis'])('keeps %s, which offers its own retry', async (path) => {
    expect(await hrefAfterA504On(path)).toBe(path)
  })

  it.each([
    '/dashboard', '/accounts/12', '/accounts/holdings', '/accounts/12/holdings', '/prices',
    '/history', '/history/pnl', '/analysis/pyramid', '/analysis/diversification',
  ])('keeps the page when %s fails', async (url) => {
    expect(await hrefAfterA504On('/accounts', url)).toBe('/accounts')
  })

  it.each(['/accounts/12/transactions', '/accounts/12/loan-summary', '/sync/status', '/prices/CW8/history'])(
    'still opens the error page when %s fails, which no block would tell',
    async (url) => {
      expect(await hrefAfterA504On('/accounts/12', url)).toBe('/error/500?code=504')
    },
  )

  it('still opens the error page when the list of the add-account dialog fails', async () => {
    expect(await hrefAfterA504On('/accounts', '/accounts', { includeHidden: true })).toBe('/error/500?code=504')
  })

  it.each(['/budget', '/accounts/12/other', '/settings'])('still leaves %s for the error page', async (path) => {
    expect(await hrefAfterA504On(path)).toBe('/error/500?code=504')
  })
})

describe('api-client: a save under way when the profile changes', () => {
  afterEach(() => {
    useProfileStore.getState().reset()
    useAuthStore.getState().logout()
  })

  // From the admin's own profile (null) as from a managed one.
  it.each([[2], [null]])('is written for the member it was sent for (%s), even sent again after a refresh', async (from) => {
    useAuthStore.setState({
      user: { username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' }, isAuthenticated: true,
    })
    useProfileStore.getState().setActiveMember(from)
    const written: unknown[] = []
    api.defaults.adapter = async (config) => {
      const answer = { data: {}, status: 200, statusText: 'OK', headers: {}, config }
      if (config.url === '/auth/refresh') {
        // The switch happens while the session is being renewed.
        useProfileStore.getState().setActiveMember(3)
        return answer
      }
      written.push((config.params as { memberId?: number } | undefined)?.memberId ?? null)
      return written.length === 1 ? Promise.reject({ config, response: { status: 401, data: {} } }) : answer
    }
    await api.put('/me/profile', { annualGrossIncome: 48000 })
    expect(written).toEqual([from, from])
  })
})

/**
 * The 401 refresh loop is the SSO session's death detector: when the backend refuses the
 * refresh with SSO_REVALIDATE (the re-validation window expired, todo 14), the client must
 * mark the one-shot flag so /login restarts SSO silently instead of showing a bare form.
 */
describe('api-client SSO revalidation flag', () => {
  let original: Location

  beforeEach(() => {
    sessionStorage.clear()
    original = window.location
    Object.defineProperty(window, 'location', {
      value: { assign: vi.fn(), href: 'http://localhost/', pathname: '/', search: '' },
      configurable: true,
      writable: true,
    })
  })

  afterEach(() => {
    Object.defineProperty(window, 'location', { value: original, configurable: true })
  })

  // Real axios errors carry their request config, which the interceptor reads.
  function failEveryRequest(refreshCode: string) {
    api.defaults.adapter = async (config) =>
      Promise.reject({
        config,
        response: { status: 401, data: config.url === '/auth/refresh' ? { code: refreshCode } : {} },
      })
  }

  it('marks the flag when the refresh fails with SSO_REVALIDATE', async () => {
    failEveryRequest('SSO_REVALIDATE')

    await expect(api.get('/dashboard')).rejects.toMatchObject({ response: { status: 401 } })

    expect(consumeSsoRevalidate()).toBe(true)
  })

  it('does not mark the flag when the refresh fails for another reason', async () => {
    failEveryRequest('SESSION_EXPIRED')

    await expect(api.get('/dashboard')).rejects.toMatchObject({ response: { status: 401 } })

    expect(consumeSsoRevalidate()).toBe(false)
  })

  it('refreshes an expired session for the SSO sign-in-method calls and retries them', async () => {
    const calls: string[] = []
    let refreshed = false
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') refreshed = true
      else if (!refreshed) return Promise.reject({ config, response: { status: 401, data: {} } })
      return { data: { hasPassword: true }, status: 200, statusText: 'OK', headers: {}, config }
    }

    await expect(api.get('/auth/sign-in-methods')).resolves.toMatchObject({ data: { hasPassword: true } })

    expect(calls).toEqual(['get /auth/sign-in-methods', 'post /auth/refresh', 'get /auth/sign-in-methods'])
  })

  it('never refreshes after a rejected re-authentication, so a wrong password is not replayed', async () => {
    const calls: string[] = []
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      return Promise.reject({ config, response: { status: 401, data: { code: 'REAUTH_FAILED' } } })
    }

    await expect(api.post('/auth/reauth', { password: 'wrong' })).rejects.toMatchObject({ response: { status: 401 } })

    expect(calls).toEqual(['post /auth/reauth'])
  })

  it('refreshes an expired session for the password re-authentication and retries it', async () => {
    const calls: string[] = []
    let refreshed = false
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') refreshed = true
      else if (!refreshed) return Promise.reject({ config, response: { status: 401, data: {} } })
      return { data: '', status: 204, statusText: 'No Content', headers: {}, config }
    }

    await expect(api.post('/auth/reauth', { password: 'right' })).resolves.toMatchObject({ status: 204 })

    expect(calls).toEqual(['post /auth/reauth', 'post /auth/refresh', 'post /auth/reauth'])
  })

  it.each([
    ['get', '/desktop/lock'],
    ['put', '/desktop/lock'],
  ])('refreshes an expired session for %s %s and retries it', async (method, url) => {
    const calls: string[] = []
    let refreshed = false
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') refreshed = true
      else if (!refreshed) return Promise.reject({ config, response: { status: 401, data: {} } })
      return { data: { enabled: false }, status: 200, statusText: 'OK', headers: {}, config }
    }

    await expect(api.request({ method, url })).resolves.toMatchObject({ data: { enabled: false } })

    expect(calls).toEqual([`${method} ${url}`, 'post /auth/refresh', `${method} ${url}`])
  })

  it.each([
    ['put', '/auth/password'],
    ['delete', '/auth/password'],
    ['delete', '/auth/identities/7'],
    ['put', '/desktop/lock'],
  ])('hands a refused re-authentication on %s %s straight to the caller, without a refresh', async (method, url) => {
    const calls: string[] = []
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      return Promise.reject({ config, response: { status: 401, data: { code: 'REAUTH_FAILED' } } })
    }

    await expect(api.request({ method, url })).rejects.toMatchObject({ response: { data: { code: 'REAUTH_FAILED' } } })

    expect(calls).toEqual([`${method} ${url}`])
  })
})

describe('api-client 401 refresh path matching and connectivity detection', () => {
  let original: Location

  beforeEach(() => {
    sessionStorage.clear()
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    useConnectivityStore.setState({ isConnected: true, isChecking: false })
    original = window.location
    Object.defineProperty(window, 'location', {
      value: { assign: vi.fn(), href: 'http://localhost/', pathname: '/', search: '' },
      configurable: true,
      writable: true,
    })
  })

  afterEach(() => {
    useAuthStore.getState().logout()
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    useConnectivityStore.setState({ isConnected: true, isChecking: false })
    Object.defineProperty(window, 'location', { value: original, configurable: true })
  })

  function installRefreshOnceAdapter(calls: string[]) {
    let refreshed = false
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') refreshed = true
      else if (!refreshed) return Promise.reject({ config, response: { status: 401, data: {} } })
      return { data: { ok: true }, status: 200, statusText: 'OK', headers: {}, config }
    }
  }

  it.each([
    ['post', '/tr/auth/initiate'],
    ['post', '/tr/auth/reconnect'],
    ['post', '/tr/auth/complete'],
    ['post', '/caisse-epargne/auth/keypad'],
    ['post', '/lbp/auth/complete'],
    ['post', '/bnp/auth/initiate'],
    ['post', '/louve/auth/start'],
    ['post', '/louve/auth/complete'],
  ])('silently refreshes on 401 for bank connector auth route %s %s', async (method, url) => {
    const calls: string[] = []
    installRefreshOnceAdapter(calls)

    await expect(api.request({ method, url })).resolves.toMatchObject({ data: { ok: true } })
    expect(calls).toEqual([`${method} ${url}`, 'post /auth/refresh', `${method} ${url}`])
  })

  it.each([
    ['get', '/auth/mfa/status'],
    ['post', '/auth/mfa/enroll/init'],
    ['post', '/auth/mfa/enroll/verify'],
    ['post', '/auth/mfa/disable'],
    ['post', '/auth/mfa/recovery-codes/regenerate'],
    ['get', '/auth/sessions'],
    ['delete', '/auth/sessions'],
    ['delete', '/auth/sessions/42'],
    ['patch', '/auth/username'],
  ])('silently refreshes on 401 for authenticated account route %s %s', async (method, url) => {
    const calls: string[] = []
    installRefreshOnceAdapter(calls)

    await expect(api.request({ method, url })).resolves.toMatchObject({ data: { ok: true } })
    expect(calls).toEqual([`${method} ${url}`, 'post /auth/refresh', `${method} ${url}`])
  })

  it.each([
    ['post', '/auth/login'],
    ['post', '/auth/refresh'],
    ['post', '/auth/logout'],
    ['get', '/auth/desktop-bootstrap'],
    ['post', '/auth/desktop-autologin'],
    ['post', '/auth/mfa/verify'],
    ['get', '/auth/sso'],
    ['get', '/auth/sso?check=1'],
    ['post', '/auth/activate/invite-token'],
    ['post', '/auth/change-password'],
  ])('never refreshes on 401 for excluded auth route %s %s', async (method, url) => {
    const calls: string[] = []
    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      return Promise.reject({ config, response: { status: 401, data: {} } })
    }

    await expect(api.request({ method, url })).rejects.toMatchObject({ response: { status: 401 } })
    expect(calls).toEqual([`${method} ${url}`])
  })

  it.each([
    ['post', '/tr/auth/complete'],
    ['post', '/louve/auth/start'],
    ['get', '/auth/mfa/status'],
    ['get', '/auth/sessions'],
    ['post', '/auth/change-password'],
  ])('marks offline on network error for authenticated route %s %s', async (method, url) => {
    api.defaults.adapter = async (config) => Promise.reject({ config, code: 'ERR_NETWORK' })

    await expect(api.request({ method, url })).rejects.toMatchObject({ code: 'ERR_NETWORK' })
    expect(useConnectivityStore.getState().isConnected).toBe(false)
  })

  it.each([
    ['post', '/auth/login'],
    ['post', '/auth/refresh'],
    ['get', '/auth/sso'],
    ['post', '/auth/mfa/verify'],
  ])('keeps connectivity state unchanged on network error for unauthenticated route %s %s', async (method, url) => {
    api.defaults.adapter = async (config) => Promise.reject({ config, code: 'ERR_NETWORK' })

    await expect(api.request({ method, url })).rejects.toMatchObject({ code: 'ERR_NETWORK' })
    expect(useConnectivityStore.getState().isConnected).toBe(true)
  })
})

function deferred() {
  let release!: () => void
  const promise = new Promise<void>((resolve) => {
    release = resolve
  })
  return { promise, release }
}

describe('api-client 401 refresh queue', () => {
  let original: Location

  beforeEach(() => {
    sessionStorage.clear()
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    original = window.location
    Object.defineProperty(window, 'location', {
      value: { assign: vi.fn(), href: 'http://localhost/login', pathname: '/login', search: '' },
      configurable: true,
      writable: true,
    })
  })

  afterEach(() => {
    useAuthStore.getState().logout()
    useAppStore.setState({ demoMode: false, desktopMode: false, desktopLockEnabled: false })
    Object.defineProperty(window, 'location', { value: original, configurable: true })
  })

  it('rejects and drains queued requests when refresh fails instead of hanging', async () => {
    const calls: string[] = []
    const refreshGate = deferred()
    let refreshAttempts = 0

    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') {
        refreshAttempts += 1
        if (refreshAttempts === 1) {
          await refreshGate.promise
          return Promise.reject({ config, response: { status: 401, data: { code: 'SESSION_EXPIRED' } } })
        }
        return { data: {}, status: 200, statusText: 'OK', headers: {}, config }
      }
      if (config.url === '/goals' && refreshAttempts >= 2) {
        return { data: { items: [] }, status: 200, statusText: 'OK', headers: {}, config }
      }
      return Promise.reject({ config, response: { status: 401, data: {} } })
    }

    const first = api.get('/accounts')
    const second = api.get('/dashboard')
    await Promise.resolve()
    await Promise.resolve()
    refreshGate.release()

    const [firstResult, secondResult] = await Promise.allSettled([first, second])
    expect(firstResult.status).toBe('rejected')
    expect(secondResult.status).toBe('rejected')

    // A later successful refresh must not replay stale subscribers from the failed wave.
    calls.length = 0
    await expect(api.get('/goals')).resolves.toMatchObject({ data: { items: [] } })
    expect(calls).toEqual(['get /goals', 'post /auth/refresh', 'get /goals'])
  })

  it('marks queued requests as retried so a second 401 after refresh does not trigger another refresh', async () => {
    const calls: string[] = []
    const refreshGate = deferred()
    let refreshed = false

    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') {
        await refreshGate.promise
        refreshed = true
        return { data: {}, status: 200, statusText: 'OK', headers: {}, config }
      }
      if (config.url === '/accounts' && refreshed) {
        return { data: { accounts: [] }, status: 200, statusText: 'OK', headers: {}, config }
      }
      return Promise.reject({ config, response: { status: 401, data: {} } })
    }

    const first = api.get('/accounts')
    const second = api.get('/dashboard')
    await Promise.resolve()
    await Promise.resolve()
    refreshGate.release()

    const [firstResult, secondResult] = await Promise.allSettled([first, second])
    expect(firstResult.status).toBe('fulfilled')
    expect(secondResult.status).toBe('rejected')
    expect(calls.filter((c) => c === 'post /auth/refresh')).toHaveLength(1)
    expect(calls.filter((c) => c === 'get /dashboard')).toHaveLength(2)
  })

  it('replays queued requests after desktop-autologin fallback succeeds and rejects them if it fails', async () => {
    useAppStore.setState({ demoMode: false, desktopMode: true, desktopLockEnabled: false })
    const refreshGate = deferred()
    let autologgedIn = false

    api.defaults.adapter = async (config) => {
      if (config.url === '/auth/refresh') {
        await refreshGate.promise
        return Promise.reject({ config, response: { status: 401, data: {} } })
      }
      if (config.url === '/auth/desktop-autologin') {
        autologgedIn = true
        return {
          data: { username: 'jane', role: 'ADMIN', memberId: 1, displayName: 'Jane Doe' },
          status: 200,
          statusText: 'OK',
          headers: {},
          config,
        }
      }
      if (!autologgedIn) return Promise.reject({ config, response: { status: 401, data: {} } })
      return { data: { url: config.url }, status: 200, statusText: 'OK', headers: {}, config }
    }

    const first = api.get('/accounts')
    const second = api.get('/dashboard')
    await Promise.resolve()
    await Promise.resolve()
    refreshGate.release()

    await expect(Promise.all([first, second])).resolves.toEqual([
      expect.objectContaining({ data: { url: '/accounts' } }),
      expect.objectContaining({ data: { url: '/dashboard' } }),
    ])

    const secondGate = deferred()
    api.defaults.adapter = async (config) => {
      if (config.url === '/auth/refresh') await secondGate.promise
      return Promise.reject({ config, response: { status: 401, data: {} } })
    }

    const third = api.get('/accounts')
    const fourth = api.get('/dashboard')
    await Promise.resolve()
    await Promise.resolve()
    secondGate.release()

    const [thirdResult, fourthResult] = await Promise.allSettled([third, fourth])
    expect(thirdResult.status).toBe('rejected')
    expect(fourthResult.status).toBe('rejected')
  })

  it('clears isRefreshing before replaying the first request so a concurrent new 401 does not hang', async () => {
    const replayGate = deferred()
    let refreshCount = 0
    let accountsAttempt = 0
    let goalsAttempt = 0

    api.defaults.adapter = async (config) => {
      if (config.url === '/auth/refresh') {
        refreshCount += 1
        return { data: {}, status: 200, statusText: 'OK', headers: {}, config }
      }
      if (config.url === '/accounts') {
        accountsAttempt += 1
        if (accountsAttempt === 1) return Promise.reject({ config, response: { status: 401, data: {} } })
        await replayGate.promise
        return { data: { accounts: [] }, status: 200, statusText: 'OK', headers: {}, config }
      }
      if (config.url === '/goals') {
        goalsAttempt += 1
        if (goalsAttempt === 1) return Promise.reject({ config, response: { status: 401, data: {} } })
        return { data: { goals: [] }, status: 200, statusText: 'OK', headers: {}, config }
      }
      return { data: {}, status: 200, statusText: 'OK', headers: {}, config }
    }

    const first = api.get('/accounts')
    await vi.waitFor(() => expect(accountsAttempt).toBe(2))

    const second = api.get('/goals')
    await expect(second).resolves.toMatchObject({ data: { goals: [] } })

    replayGate.release()
    await expect(first).resolves.toMatchObject({ data: { accounts: [] } })
    expect(refreshCount).toBe(2)
  })

  it('still drains queued subscribers and resets isRefreshing when logout throws on refresh failure', async () => {
    const refreshGate = deferred()
    const calls: string[] = []
    let refreshAttempts = 0

    api.defaults.adapter = async (config) => {
      calls.push(`${config.method} ${config.url}`)
      if (config.url === '/auth/refresh') {
        refreshAttempts += 1
        if (refreshAttempts === 1) {
          await refreshGate.promise
          return Promise.reject({ config, response: { status: 401, data: { code: 'SESSION_EXPIRED' } } })
        }
        return { data: {}, status: 200, statusText: 'OK', headers: {}, config }
      }
      if (config.url === '/goals' && refreshAttempts >= 2) {
        return { data: { items: [] }, status: 200, statusText: 'OK', headers: {}, config }
      }
      return Promise.reject({ config, response: { status: 401, data: {} } })
    }

    const removeItemSpy = vi.spyOn(sessionStorage, 'removeItem').mockImplementationOnce(() => {
      throw new Error('storage blocked')
    })

    try {
      const first = api.get('/accounts')
      const second = api.get('/dashboard')
      await Promise.resolve()
      await Promise.resolve()
      refreshGate.release()

      const [firstResult, secondResult] = await Promise.allSettled([first, second])
      expect(firstResult.status).toBe('rejected')
      expect(secondResult.status).toBe('rejected')
    } finally {
      removeItemSpy.mockRestore()
    }

    calls.length = 0
    await expect(api.get('/goals')).resolves.toMatchObject({ data: { items: [] } })
    expect(calls).toEqual(['get /goals', 'post /auth/refresh', 'get /goals'])
  })
})

describe('api-client offline detection', () => {
  beforeEach(() => {
    useAppStore.setState({ demoMode: false })
    useConnectivityStore.setState({ isConnected: true, isChecking: false })
  })

  afterEach(() => {
    useConnectivityStore.setState({ isConnected: true, isChecking: false })
  })

  it('does not mark the app offline when an in-flight request is canceled via AbortSignal', async () => {
    const controller = new AbortController()
    let onStarted!: () => void
    const started = new Promise<void>((resolve) => {
      onStarted = resolve
    })
    api.defaults.adapter = (config) =>
      new Promise((_, reject) => {
        onStarted()
        config.signal?.addEventListener?.('abort', () => {
          reject(new CanceledError('canceled', config))
        })
      })

    const request = api.post(
      '/categorization-rules/preview',
      { matchType: 'KEYWORDS_ALL', pattern: 'netflix' },
      { signal: controller.signal },
    )
    await started
    controller.abort()

    let caught: unknown
    try {
      await request
    } catch (err) {
      caught = err
    }

    expect(axios.isCancel(caught)).toBe(true)
    expect(useConnectivityStore.getState().isConnected).toBe(true)
  })

  it('marks the app offline on a network error with no response', async () => {
    api.defaults.adapter = async (config) =>
      Promise.reject(new AxiosError('Network Error', 'ERR_NETWORK', config))

    await expect(
      api.post('/categorization-rules/preview', { matchType: 'KEYWORDS_ALL', pattern: 'netflix' }),
    ).rejects.toMatchObject({ code: 'ERR_NETWORK' })

    expect(useConnectivityStore.getState().isConnected).toBe(false)
  })
})
