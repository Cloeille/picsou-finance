import type { QueryClient } from '@tanstack/react-query'
import { authKeys, probeSession } from '@/features/auth/hooks'
import {
  SETUP_STATUS_KEY,
  SETUP_STATUS_STALE_TIME,
  fetchSetupStatus,
} from '@/features/setup/hooks'
import { runSpeculativePrefetch } from '@/lib/chunk-reload'
import { SESSION_PROBE_GC_TIME } from '@/lib/constants'
import { getErrorStatus } from '@/lib/errors'
import { isOAuthAuthorizeRedirect, safeRedirect } from '@/lib/utils'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { DashboardPage } from './lazy-pages'
import { prefetchRoute } from './route-prefetch'

export interface BootLocation {
  pathname: string
  search: string
}

/**
 * Routes where `RequireAuth` or `PublicOnly(probe=true)` will immediately need
 * the cookie-backed session probe. Excludes setup, MFA challenge (`/login/mfa` —
 * where a 401 refresh would clear `mfa_challenge_token`), SSO callback/complete,
 * OAuth consent/authorize, activation, and error pages.
 */
export function shouldPrefetchSession({ pathname, search }: BootLocation): boolean {
  if (
    pathname === '/setup' ||
    pathname.startsWith('/setup/') ||
    pathname === '/login/mfa' ||
    pathname.startsWith('/login/mfa/') ||
    pathname === '/login/sso-complete' ||
    pathname.startsWith('/login/sso/') ||
    pathname === '/consent' ||
    pathname.startsWith('/consent/') ||
    pathname.startsWith('/activate/') ||
    pathname.startsWith('/error/') ||
    pathname.startsWith('/oauth2/')
  ) {
    return false
  }
  const params = new URLSearchParams(search)
  const redirect = safeRedirect(params.get('redirect'))
  if (isOAuthAuthorizeRedirect(redirect)) {
    return false
  }
  return true
}

/**
 * Collapses the cold-start waterfall by firing `/api/setup/status`, the cookie
 * session probe, and the landing route chunk(s) in parallel with `i18nReady`
 * and `ConnectionGuard`'s `/actuator/health` check.
 *
 * All guards (`ConnectionGuard`, `RequireSetup`, `RequireAuth`) stay fail-closed;
 * they simply read the already-in-flight / resolved TanStack Query entries. Any
 * transient error (network/5xx/503 setup_required) is evicted so `ConnectionGuard`
 * Retry and post-setup navigation always probe fresh.
 */
export function startBootPrefetch(
  queryClient: QueryClient,
  location: BootLocation,
  preloadDashboard: () => Promise<unknown> = DashboardPage.preload,
  prefetchRoutePath: (pathname: string) => void = prefetchRoute,
): void {
  if (useAppStore.getState().demoMode) return

  void queryClient
    .prefetchQuery({
      queryKey: SETUP_STATUS_KEY,
      queryFn: () => fetchSetupStatus(queryClient),
      staleTime: SETUP_STATUS_STALE_TIME,
    })
    .then(() => {
      const query = queryClient.getQueryCache().find({ queryKey: SETUP_STATUS_KEY, exact: true })
      if (query?.state.status === 'error' && query.getObserversCount() === 0) {
        queryClient.removeQueries({ queryKey: SETUP_STATUS_KEY, exact: true })
      }
    })

  if (!useAuthStore.getState().isAuthenticated && shouldPrefetchSession(location)) {
    // A refused session sends the visitor from any protected page to the sign-in form: its code
    // must not wait for that answer.
    prefetchRoutePath('/login')
    void queryClient
      .prefetchQuery({
        queryKey: authKeys.sessionProbe,
        queryFn: () => probeSession(queryClient),
        staleTime: Infinity,
        gcTime: SESSION_PROBE_GC_TIME,
        retry: false,
      })
      .then(() => {
        // Evict any transient / non-auth error (network, 502/503 setup_required, 504) while no
        // guard is observing it so ConnectionGuard Retry and post-setup navigation probe fresh.
        const query = queryClient
          .getQueryCache()
          .find({ queryKey: authKeys.sessionProbe, exact: true })
        const status =
          query?.state.status === 'error' ? getErrorStatus(query.state.error) : undefined
        if (
          query?.state.status === 'error' &&
          query.getObserversCount() === 0 &&
          status !== 401 &&
          status !== 403
        ) {
          queryClient.removeQueries({ queryKey: authKeys.sessionProbe, exact: true })
        }
      })
  }

  if (location.pathname === '/') {
    void runSpeculativePrefetch(preloadDashboard).catch(() => undefined)
  } else {
    prefetchRoutePath(location.pathname)
  }
}
