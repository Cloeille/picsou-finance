import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { authApi } from './api'
import { SETUP_STATUS_KEY, SETUP_STATUS_STALE_TIME, fetchSetupStatus } from '@/features/setup/hooks'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { ANY_PROFILE } from '@/features/family/profile-switch'
import { resetClientState } from '@/lib/reset-client-state'
import { SESSION_PROBE_GC_TIME, SESSION_PROBE_KEY } from '@/lib/constants'
import { getErrorCode, getErrorStatus } from '@/lib/errors'
import { markSsoRevalidate } from '@/lib/sso-revalidate'
import { isHttpUrl } from '@/lib/utils'

export const authKeys = {
  sessionProbe: SESSION_PROBE_KEY,
}

// The interactive login path lives in features/mfa/hooks.ts
// (`useLoginWithRememberMe` / `useVerifyMfa`) because login is MFA-aware. This
// file only owns logout; both crossings funnel through `resetClientState` so no
// per-user cache or impersonation target survives the auth boundary.
export function useLogout() {
  const logout = useAuthStore(s => s.logout)
  const queryClient = useQueryClient()
  const { t } = useTranslation()
  return useMutation({
    mutationFn: () => authApi.logout(),
    meta: ANY_PROFILE,
    // onSuccess only (not onSettled): if the server call fails, the session cookies
    // are still valid server-side, so the client must NOT pretend to be logged out --
    // RequireAuth's session-probe would otherwise silently resurrect it moments later.
    onSuccess: (data) => {
      logout()
      resetClientState(queryClient)
      if (data?.endSessionUrl && isHttpUrl(data.endSessionUrl)) window.location.assign(data.endSessionUrl)
    },
    // The click leaves local state intact on failure (by design, above), so surface
    // the error -- otherwise the button just silently re-enables and the user can't
    // tell logout didn't happen. Every call site (SettingsPage, AppSidebar) inherits
    // this feedback for free.
    onError: () => {
      toast.error(t('settings.logoutError'))
    },
  })
}

/**
 * Probes the cookie-backed session via `POST /auth/refresh`. `isAuthenticated` mirrors
 * sessionStorage, which is wiped on every tab/browser close -- unrelated to the HttpOnly
 * access/refresh/persistent_token cookies, which can keep the session alive for up to 90
 * days (Remember Me). Rather than trust the stale sessionStorage flag and bounce straight
 * to /login, RequireAuth probes the cookie-backed session once; a valid refresh_token or
 * persistent_token (re-minted by PersistentTokenAuthFilter) rehydrates the store instead
 * of forcing a fresh login.
 *
 * The probe bypasses the API client's 401 interceptor, so it marks the SSO re-validation flag
 * itself: /login then restarts the IdP round trip instead of showing a bare form.
 */
export async function probeSession(queryClient: QueryClient) {
  try {
    return await authApi.refresh({ skipGlobalErrorRedirect: true })
  } catch (err: unknown) {
    if (getErrorCode(err) === 'SSO_REVALIDATE') {
      markSsoRevalidate()
      throw err
    }
    // Skip Desktop autologin on setup_required, 5xx, 403/429, or network errors.
    const status = getErrorStatus(err)
    const axiosCode = (err as { code?: string })?.code
    if (
      getErrorCode(err) === 'setup_required' ||
      (status !== undefined && status !== 401) ||
      axiosCode === 'ERR_NETWORK' ||
      axiosCode === 'ECONNABORTED' ||
      axiosCode === 'ETIMEDOUT'
    ) {
      throw err
    }
    // When boot prefetch runs setup/status and session-probe in parallel, refresh may
    // return 401 before setup/status populates desktopMode. Wait only on this 401 path.
    let setupStatus = queryClient.getQueryData<{ needsSetup?: boolean }>(SETUP_STATUS_KEY)
    if (
      !useAppStore.getState().desktopMode &&
      queryClient.getQueryState(SETUP_STATUS_KEY)?.fetchStatus === 'fetching'
    ) {
      setupStatus = await queryClient
        .ensureQueryData({
          queryKey: SETUP_STATUS_KEY,
          queryFn: () => fetchSetupStatus(queryClient),
          staleTime: SETUP_STATUS_STALE_TIME,
        })
        .catch(() => undefined)
    }
    const { desktopMode, desktopLockEnabled } = useAppStore.getState()
    if (desktopMode && !desktopLockEnabled && !setupStatus?.needsSetup) {
      return await authApi.desktopAutologin()
    }
    throw err
  }
}

export function useSessionProbe(enabled: boolean) {
  const queryClient = useQueryClient()
  const cachedState = queryClient.getQueryState(authKeys.sessionProbe)
  const cachedErrorStatus =
    cachedState?.status === 'error' ? getErrorStatus(cachedState.error) : undefined
  const isConfirmedUnauthenticated = cachedErrorStatus === 401 || cachedErrorStatus === 403
  return useQuery({
    queryKey: authKeys.sessionProbe,
    queryFn: () => probeSession(queryClient),
    enabled,
    retry: false,
    // Keep a confirmed 401/403 cached from boot prefetch so RequireAuth does not double-fire
    // /api/auth/refresh on mount, while allowing transient (network/5xx) errors from ErrorLayout
    // or startup races to retry on a later mount.
    retryOnMount: !isConfirmedUnauthenticated,
    staleTime: Infinity,
    gcTime: SESSION_PROBE_GC_TIME,
  })
}
