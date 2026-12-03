import { useQuery, useMutation, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { SESSION_PROBE_KEY } from '@/lib/constants'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { setupApi } from './api'
import type {
  DesktopQuickStartRequest,
  EnableBankingConfigRequest,
  EnableBankingImportRequest,
  SetupAdminRequest,
  SetupSecurityRequest,
} from './api'

export const SETUP_STATUS_KEY = ['setup', 'status'] as const

export const SETUP_STATUS_STALE_TIME = 5_000

export async function fetchSetupStatus(queryClient?: QueryClient) {
  const wasDesktopMode = useAppStore.getState().desktopMode
  const status = await setupApi.getStatus()
  const app = useAppStore.getState()
  if (status.referenceCurrency) app.setReferenceCurrency(status.referenceCurrency)
  app.setDesktopStatus(
    Boolean(status.desktopMode),
    Boolean(status.desktopLockEnabled),
    Boolean(status.legacyPostgresDetected),
  )
  // If setup/status previously failed while a parallel session-probe cached a 401 before
  // desktopMode was known, clear or invalidate that stale error once on first Desktop
  // discovery so an unlocked Desktop session reaches autologin instead of sticking on /login.
  if (
    queryClient &&
    !wasDesktopMode &&
    status.desktopMode &&
    !status.desktopLockEnabled &&
    !status.needsSetup &&
    !useAuthStore.getState().isAuthenticated &&
    queryClient.getQueryState(SESSION_PROBE_KEY)?.status === 'error'
  ) {
    const query = queryClient.getQueryCache().find({ queryKey: SESSION_PROBE_KEY, exact: true })
    if (query && query.getObserversCount() > 0) {
      void queryClient.invalidateQueries({ queryKey: SESSION_PROBE_KEY, exact: true })
    } else {
      queryClient.removeQueries({ queryKey: SESSION_PROBE_KEY, exact: true })
    }
  }
  return status
}

/**
 * Polled on every page-load of a setup route. Short stale time so a second
 * browser tab that just hit `POST /complete` is reflected in the first tab
 * before the user can re-submit.
 */
export function useSetupStatus(enabled = true) {
  const queryClient = useQueryClient()
  return useQuery({
    queryKey: SETUP_STATUS_KEY,
    queryFn: () => fetchSetupStatus(queryClient),
    enabled,
    staleTime: SETUP_STATUS_STALE_TIME,
    retry: (failureCount, error) => {
      // Don't retry on 410 Gone (setup already complete) — the UI should
      // redirect immediately, not wait for 3 more 410 round-trips.
      const status = (error as { response?: { status?: number } })?.response?.status
      if (status === 410) return false
      return failureCount < 2
    },
  })
}

export function useSubmitAdmin() {
  return useInvalidatingMutation({
    mutationFn: (body: SetupAdminRequest) => setupApi.submitAdmin(body),
    invalidates: [SETUP_STATUS_KEY],
    awaitRefresh: true,
  })
}

export function useSubmitSecurity() {
  return useInvalidatingMutation({
    mutationFn: (body: SetupSecurityRequest) => setupApi.submitSecurity(body),
    invalidates: [SETUP_STATUS_KEY],
    awaitRefresh: true,
  })
}

export function useWriteEnableBankingConfig() {
  return useMutation({
    mutationFn: (body: EnableBankingConfigRequest) => setupApi.writeEnableBankingConfig(body),
  })
}

export function useGenerateEnableBankingKeyPair() {
  return useMutation({ mutationFn: () => setupApi.generateEnableBankingKeyPair() })
}

export function useImportEnableBankingPrivateKey() {
  return useMutation({
    mutationFn: (body: EnableBankingImportRequest) => setupApi.importEnableBankingPrivateKey(body),
  })
}

export function useTestEnableBanking() {
  return useInvalidatingMutation({
    mutationFn: () => setupApi.testEnableBanking(),
    invalidates: result => (result.ok ? [SETUP_STATUS_KEY] : []),
  })
}

export function useBoursoBankHealth() {
  return useInvalidatingMutation({
    mutationFn: () => setupApi.checkBoursoBankSidecar(),
    invalidates: result => (result.ok ? [SETUP_STATUS_KEY] : []),
  })
}

export function useGenerateCryptoKey() {
  return useInvalidatingMutation({
    mutationFn: () => setupApi.generateCryptoKey(),
    invalidates: [SETUP_STATUS_KEY],
    awaitRefresh: true,
  })
}

export function useAcknowledgeIntegration() {
  return useInvalidatingMutation({
    mutationFn: (key: 'bnp' | 'traderepublic' | 'revolut' | 'finary' | 'boursedirect' | 'fortuneo' | 'lbp') => setupApi.acknowledgeIntegration(key),
    invalidates: [SETUP_STATUS_KEY],
    awaitRefresh: true,
  })
}

export function useCompleteSetup() {
  return useInvalidatingMutation({
    mutationFn: () => setupApi.complete(),
    invalidates: [SETUP_STATUS_KEY],
    awaitRefresh: true,
  })
}

export function useDesktopQuickStart() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (body: DesktopQuickStartRequest) => setupApi.desktopQuickStart(body),
    onSuccess: async (user) => {
      useAuthStore.getState().login(user)
      useAppStore.getState().setDesktopStatus(true, false)
      await queryClient.invalidateQueries({ queryKey: SETUP_STATUS_KEY })
    },
  })
}
