import axios, { type AxiosAdapter } from 'axios'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { useConnectivityStore } from '@/stores/connectivity-store'
import { useProfileStore } from '@/stores/profile-store'
import { managedMemberId } from '@/lib/managed-member'
import { getErrorCode } from '@/lib/errors'
import { markSsoRevalidate } from '@/lib/sso-revalidate'

declare module 'axios' {
  interface AxiosRequestConfig {
    skipGlobalErrorRedirect?: boolean
  }
}

export const api = axios.create({
  baseURL: '/api',
  withCredentials: true,
  headers: { 'Content-Type': 'application/json' },
})

// The flag is a build-time constant: a production build drops this branch and never emits the
// demo chunk. The chunk starts loading now, and requests sent before it arrives wait for it
// instead of reaching the network. A failed load is forgotten, so the next request retries it.
if (import.meta.env.VITE_DEMO_MODE === 'true') {
  let demoAdapter: Promise<AxiosAdapter> | undefined
  const loadDemoAdapter = () =>
    (demoAdapter ??= import('@/demo')
      .then((m) => m.createDemoAdapter())
      .catch((error: unknown) => {
        demoAdapter = undefined
        throw error
      }))
  loadDemoAdapter().catch(() => {})
  api.defaults.adapter = async (config) => (await loadDemoAdapter())(config)
}

let onImpersonationReset: (() => void) | undefined

export function registerImpersonationResetHandler(handler: () => void): () => void {
  onImpersonationReset = handler
  return () => {
    if (onImpersonationReset === handler) onImpersonationReset = undefined
  }
}

// Admin-level instance endpoints operate on the instance itself, never inside an impersonated
// managed profile. Sending `?memberId=` to them would break member listing/recovery or admin
// actions if the impersonated profile was just deleted or activated.
const ADMIN_INSTANCE_PATH = /^\/?(?:family\/members|admin)(?:$|[/?#])/

// Add memberId to requests when an admin is viewing a managed profile.
// Only admins may impersonate (the backend ignores the override for non-admins and
// rejects it for activated members), so gating on role here keeps a stale persisted
// activeMemberId from ever affecting a regular member's requests.
api.interceptors.request.use((config) => {
  // Sent again after a token refresh: it stays with the member it was first sent for, whatever
  // profile is shown by now.
  if ((config as { _retry?: boolean })._retry) return config
  const memberId = managedMemberId()
  if (memberId !== null && !ADMIN_INSTANCE_PATH.test(config.url ?? '')) {
    config.params = { ...config.params, memberId }
  }
  return config
})

interface RefreshSubscriber {
  resolve: () => void
  reject: (error: unknown) => void
}

let isRefreshing = false
let refreshSubscribers: RefreshSubscriber[] = []

function subscribeToRefresh(subscriber: RefreshSubscriber) {
  refreshSubscribers.push(subscriber)
}

function notifyRefreshSubscribers() {
  const subscribers = refreshSubscribers
  refreshSubscribers = []
  subscribers.forEach(s => s.resolve())
}

function rejectRefreshSubscribers(error: unknown) {
  const subscribers = refreshSubscribers
  refreshSubscribers = []
  subscribers.forEach(s => s.reject(error))
}

// Unauthenticated /auth/* endpoints (matching backend permit_all rules): a 401 here means
// refused credentials, an invalid challenge/activation token, or a failed refresh itself, so
// silently calling /auth/refresh would replay bad credentials or loop. Network errors on these
// paths also skip global offline detection.
const UNAUTHENTICATED_AUTH_PATH =
  /^\/?auth\/(?:(?:login|refresh|logout|desktop-bootstrap|desktop-autologin|mfa\/verify|sso)(?:$|[/?#])|activate\/)/

// Authenticated /auth/* endpoints whose 401 can mean a rejected current credential without a
// REAUTH_FAILED code (POST /auth/change-password returns 401 BadCredentials on wrong password).
// They still participate in offline detection, but must not trigger a silent refresh and replay.
const CREDENTIAL_CHECK_AUTH_PATH = /^\/?auth\/change-password(?:$|[/?#])/

function isUnauthenticatedAuthPath(url: string | undefined): boolean {
  return Boolean(url && UNAUTHENTICATED_AUTH_PATH.test(url))
}

function refreshesOn401(url: string | undefined): boolean {
  if (!url) return true
  return !UNAUTHENTICATED_AUTH_PATH.test(url) && !CREDENTIAL_CHECK_AUTH_PATH.test(url)
}

// The home page, Accounts, one account and Analysis say themselves that their priced figures
// failed, with a retry: a 5xx on one of those reads (a proxy cutting a slow answer, say) keeps
// the page. `/prices` is the one said by no block: without it, the lines keep the prices they came
// with. Any other read still opens the error page, since nothing there would tell its failure.
const PAGE_WITH_RETRY = /^\/(?:accounts(?:\/[^/]+)?|analysis)?\/?$/
const READ_WITH_RETRY =
  /^\/(?:dashboard|accounts(?:\/\d+)?(?:\/holdings)?|prices|history(?:\/pnl)?|analysis\/(?:pyramid|diversification))$/

function retriedInPlace(config: { url?: string; params?: { includeHidden?: boolean } } | undefined): boolean {
  // The list with hidden accounts feeds the add-account dialog, which does not show its failure.
  if (config?.params?.includeHidden) return false
  return PAGE_WITH_RETRY.test(window.location.pathname) && READ_WITH_RETRY.test(config?.url ?? '')
}

export function isSetupRequiredResponse(status: number | undefined, data: unknown): boolean {
  if (status !== 503) return false
  if (typeof data === 'string') return data.includes('setup_required')
  if (data && typeof data === 'object') {
    const body = data as { code?: unknown; detail?: unknown }
    return body.code === 'setup_required' || body.detail === 'setup_required'
  }
  return false
}

api.interceptors.response.use(
  res => {
    // Mark as connected on any successful response (skip demo mode)
    if (!useAppStore.getState().demoMode) {
      useConnectivityStore.getState().setConnected(true)
    }
    return res
  },
  async error => {
    const originalRequest = error.config as (typeof error.config & { _retry?: boolean }) | undefined

    // Network error detection (no response at all, or CORS-blocked)
    if (!axios.isCancel(error) && !error.response && !isUnauthenticatedAuthPath(originalRequest?.url)) {
      if (!useAppStore.getState().demoMode) {
        useConnectivityStore.getState().setConnected(false)
      }
    }

    // Error pages render the app shell, whose own queries (members, telemetry,
    // instance status) can fail too. Redirecting from there would reload the
    // error page and refire those queries forever.
    const onErrorPage = window.location.pathname.startsWith('/error/')

    // 403: Forbidden
    if (error.response?.status === 403) {
      const { activeMemberId } = useProfileStore.getState()
      const sentMemberId = (error.config?.params as Record<string, unknown> | undefined)?.memberId
      // If a stale impersonation target (deleted or newly activated member) caused the 403,
      // drop impersonation immediately and never fall through to /error/403 (including for any
      // sibling in-flight impersonated requests that arrive after the first one reset the store).
      if (sentMemberId != null) {
        if (activeMemberId === sentMemberId) {
          useProfileStore.getState().reset()
          onImpersonationReset?.()
          if (error.config?.method === 'get' && !onErrorPage) {
            window.location.href = '/'
          }
        }
        return Promise.reject(error)
      }
      if (error.config?.method === 'get' && !onErrorPage) {
        window.location.href = '/error/403'
        return Promise.reject(error)
      }
    }

    // 503 setup-required: the backend's SetupFilter signals that the
    // wizard hasn't been completed yet. Bounce to /setup instead of the
    // generic 5xx error page.
    //
    // The backend sets code: "setup_required"; the detail fallback keeps
    // compatibility with older or stringified responses.
    const setupRequiredBody = isSetupRequiredResponse(
      error.response?.status,
      error.response?.data,
    )
    if (
      setupRequiredBody &&
      window.location.pathname !== '/setup' &&
      !error.config?.skipGlobalErrorRedirect
    ) {
      window.location.href = '/setup'
      return Promise.reject(error)
    }

    // 5xx: Server errors (GET only to avoid disrupting mutations)
    if (
      error.response?.status >= 500 &&
      error.response?.status < 600 &&
      error.config?.method === 'get' &&
      !error.config?.skipGlobalErrorRedirect &&
      !retriedInPlace(error.config) &&
      !onErrorPage
    ) {
      window.location.href = '/error/500?code=' + error.response.status
      return Promise.reject(error)
    }

    // 401: Unauthorized - token refresh. REAUTH_FAILED refuses the re-authentication of a signed-in
    // user (an expired proof, a wrong password or code): a refresh cannot fix it.
    if (
      error.response?.status === 401 &&
      originalRequest &&
      !originalRequest._retry &&
      getErrorCode(error) !== 'REAUTH_FAILED' &&
      refreshesOn401(originalRequest.url)
    ) {
      if (isRefreshing) {
        originalRequest._retry = true
        return new Promise((resolve, reject) => {
          subscribeToRefresh({
            resolve: () => resolve(api(originalRequest)),
            reject,
          })
        })
      }

      originalRequest._retry = true
      isRefreshing = true

      let refreshed = false
      try {
        await api.post('/auth/refresh')
        refreshed = true
      } catch (refreshError) {
        const { desktopMode, desktopLockEnabled } = useAppStore.getState()
        if (desktopMode && !desktopLockEnabled) {
          try {
            const res = await api.post<{
              username: string
              role: string
              memberId: number
              displayName: string
            }>('/auth/desktop-autologin')
            useAuthStore.getState().login({
              ...res.data,
              role: res.data.role as 'ADMIN' | 'MEMBER',
            })
            refreshed = true
          } catch {
            // Fall through to normal logout/login flow if lock was enabled server-side.
          }
        }
        if (!refreshed) {
          // Refresh failed: the session is dead. Clear the JS-side auth flag
          // (sessionStorage) before redirecting, otherwise PublicOnly on /login
          // sees `isAuthenticated=true` and bounces back to "/", which fires
          // /family/members → 401 → refresh → 401 → redirect → … infinite loop.
          try {
            if (getErrorCode(refreshError) === 'SSO_REVALIDATE') markSsoRevalidate()
            useAuthStore.getState().logout()
            if (window.location.pathname !== '/login') {
              window.location.href =
                '/login?redirect=' +
                encodeURIComponent(window.location.pathname + window.location.search)
            }
          } finally {
            isRefreshing = false
            rejectRefreshSubscribers(refreshError)
          }
          return Promise.reject(error)
        }
      } finally {
        isRefreshing = false
      }

      notifyRefreshSubscribers()
      return api(originalRequest)
    }

    return Promise.reject(error)
  }
)
