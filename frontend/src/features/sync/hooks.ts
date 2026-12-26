import { useEffect, useRef } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import type { QueryKey, UseMutationResult, UseQueryResult } from '@tanstack/react-query'
import { QUERY_STALE_TIMES } from '@/lib/constants'
import { trackFeature } from '@/lib/telemetry'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { type LostConfirmationHandlers, useLostConfirmation } from './use-lost-confirmation'
import {
  bankSyncApi,
  trApi,
  cryptoExchangeApi,
  cryptoWalletApi,
  finaryApi,
  amexApi,
  revolutApi,
  degiroApi,
  ibkrApi,
  simplefinApi,
  wiseApi,
  yomoniApi,
  louveApi,
} from './api'
import { ACCOUNT_VIEWS, syncKeys } from './keys'
import { sidecarProviders } from './providers'
import type {
  PanelProviderId,
  ProviderCompleteResult,
  ProviderCompleteVars,
  ProviderIdWith,
  ProviderInitiateResult,
  ProviderInitiateVars,
  ProviderStatus,
  SidecarProviderEntry,
  SidecarProviderId,
} from './providers'
import type {
  ChainType,
  FinaryAccountMapping,
  FinaryImportRequest,
  LouveCallback,
  SidecarAuthInitResponse,
} from '@/types/api'


// ---------------------------------------------------------------------------
// Bank Sync (Enable Banking)
// ---------------------------------------------------------------------------

export function useBankSyncStatus() {
  return useQuery({
    queryKey: syncKeys.banks(),
    queryFn: bankSyncApi.getStatus,
    staleTime: 30_000,
    refetchInterval: 30_000,
  })
}

export function useSearchInstitutions(query: string, country: string) {
  return useQuery({
    queryKey: syncKeys.institutions(query, country),
    queryFn: () => bankSyncApi.searchInstitutions(query, country),
    enabled: query.length >= 2,
  })
}

/** Countries the active bank-sync provider covers, for the country picker. staleTime mirrors the backend's own 6h cache TTL. */
export function useBankCountries() {
  return useQuery({
    queryKey: syncKeys.countries(),
    queryFn: bankSyncApi.listCountries,
    staleTime: 6 * 60 * 60 * 1000,
  })
}

export function useInitiateBankSync() {
  return useInvalidatingMutation({
    mutationFn: ({ institutionId, institutionName }: { institutionId: string; institutionName: string }) =>
      bankSyncApi.initiate(institutionId, institutionName),
    onSuccess: () => {
      trackFeature('sync_triggered')
    },
    invalidates: [syncKeys.banks(), ...ACCOUNT_VIEWS],
  })
}

export function useCompleteBankSync() {
  return useInvalidatingMutation({
    // `state` is the OAuth nonce echoed on the redirect — dropping it would
    // route the backend into the legacy latest-CREATED guess.
    // Settled invalidation refreshes connection rows even when completion records a failure code.
    when: 'settled',
    mutationFn: ({ code, state }: { code: string; state?: string | null }) => bankSyncApi.complete(code, state),
    invalidates: [syncKeys.banks(), ...ACCOUNT_VIEWS],
  })
}

export function useRetryBankSync() {
  return useInvalidatingMutation({
    when: 'settled',
    mutationFn: (id: number) => bankSyncApi.retry(id),
    invalidates: [syncKeys.banks(), ...ACCOUNT_VIEWS],
  })
}

/**
 * Re-initiates the OAuth flow for a dead requisition. Navigating to the
 * returned authLink is the caller's concern (same as the initiate flow).
 */
export function useReconnectBankSync() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => bankSyncApi.reconnect(id),
    invalidates: [syncKeys.banks()],
  })
}

export function useDeleteBankConnection() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => bankSyncApi.deleteConnection(id),
    invalidates: [syncKeys.banks(), ...ACCOUNT_VIEWS],
  })
}

/**
 * Invalidates dependent views only when a polled sync transitions into `SUCCESS` or advances to a
 * newer `lastSyncCompletedAt` after mount — never on initial mount for an already-completed sync.
 */
function useRefreshOnSyncCompletion(
  scopeKey: string,
  hasData: boolean,
  syncStatus: string | undefined,
  completedAt: string | null | undefined,
  keys: readonly QueryKey[],
) {
  const queryClient = useQueryClient()
  const prevRef = useRef<{
    scopeKey: string
    syncStatus: string | undefined
    completedAt: string | null | undefined
  } | null>(null)

  useEffect(() => {
    if (!hasData) return
    const prev = prevRef.current
    prevRef.current = { scopeKey, syncStatus, completedAt }

    // Seed baseline on first observed status (or when switching provider) so opening a screen
    // with a previously completed sync does not defeat cached views' staleTime.
    if (!prev || prev.scopeKey !== scopeKey) return

    if (
      syncStatus === 'SUCCESS'
      && completedAt
      && (prev.syncStatus !== 'SUCCESS' || prev.completedAt !== completedAt)
    ) {
      for (const key of keys) queryClient.invalidateQueries({ queryKey: key })
    }
  }, [completedAt, hasData, keys, queryClient, scopeKey, syncStatus])
}

// ---------------------------------------------------------------------------
// Trade Republic
// ---------------------------------------------------------------------------

export function useTrSessionStatus() {
  const query = useQuery({
    queryKey: syncKeys.tr(),
    queryFn: trApi.getSessionStatus,
    staleTime: 30_000,
    // The sync is only queued by POST /tr/sync: follow it closely until it settles.
    refetchInterval: query => {
      const state = query.state.data?.syncStatus
      return state === 'QUEUED' || state === 'RUNNING' ? 1_500 : 60_000
    },
  })

  // The queued sync imports in the background: refresh the account views once a new one lands.
  useRefreshOnSyncCompletion(
    'tr',
    query.data !== undefined,
    query.data?.syncStatus,
    query.data?.lastSyncCompletedAt,
    ACCOUNT_VIEWS,
  )

  return query
}

export function useInitiateTrAuth() {
  return useMutation({
    mutationFn: ({ phoneNumber, pin }: { phoneNumber: string; pin: string }) =>
      trApi.initiateAuth(phoneNumber, pin),
  })
}

export function useReconnectTrAuth() {
  return useMutation({
    mutationFn: ({ pin }: { pin: string }) => trApi.reconnectAuth(pin),
  })
}

export function useCompleteTrAuth() {
  return useInvalidatingMutation({
    // No `tan` for the in-app confirmation: the request stays open until the member confirms.
    mutationFn: ({ processId, tan }: { processId: string; tan?: string }) => trApi.completeAuth(processId, tan),
    invalidates: [syncKeys.tr(), ...ACCOUNT_VIEWS],
  })
}

/** The backend waits 150 s at most for the confirmation. */
const TR_LOST_CONFIRMATION_WAIT_MS = 150_000

/**
 * Follows the login started at `startedAt`. A member can log in again over a session that still works,
 * which stays active until the new one replaces it: an older session does not count.
 */
export function useLostTrConfirmation(waiting: boolean) {
  const watch = useLostConfirmation(waiting)
  return (startedAt: string, handlers: LostConfirmationHandlers) => watch({
    readStatus: async (timeoutMs) => {
      const { isActive, connectedAt } = await trApi.getSessionStatusWithin(timeoutMs)
      return { isActive: isActive && !!connectedAt && Date.parse(connectedAt) >= Date.parse(startedAt) }
    },
    waitMs: TR_LOST_CONFIRMATION_WAIT_MS,
    refreshes: [syncKeys.tr(), ...ACCOUNT_VIEWS],
    ...handlers,
  })
}

export function useSyncTradeRepublic() {
  return useInvalidatingMutation({
    mutationFn: () => trApi.sync(),
    invalidates: [syncKeys.tr(), ...ACCOUNT_VIEWS],
  })
}

export function useImportTrCsv() {
  return useInvalidatingMutation({
    mutationFn: (file: File) => trApi.importCsv(file),
    invalidates: [syncKeys.tr(), ...ACCOUNT_VIEWS],
  })
}

export function useClearTrSession() {
  return useInvalidatingMutation({
    mutationFn: () => trApi.clearSession(),
    invalidates: [syncKeys.tr(), ...ACCOUNT_VIEWS],
  })
}

// ---------------------------------------------------------------------------
// Browser-sidecar providers (see `providers.ts`)
// ---------------------------------------------------------------------------

const entryOf = (id: SidecarProviderId): SidecarProviderEntry => sidecarProviders[id]

/**
 * Status poll shared by the sidecar providers: their backend only queues the
 * import, so an in-flight sync is polled every 1.5s (30s otherwise) and a
 * completed one refreshes the caches the imported accounts feed.
 */
export function useProviderStatus<I extends SidecarProviderId>(id: I): UseQueryResult<ProviderStatus<I>> {
  const { queryKey, getStatus, refreshOnSuccess } = entryOf(id)
  const query = useQuery({
    queryKey,
    queryFn: getStatus,
    staleTime: 0,
    refetchInterval: currentQuery => {
      const state = currentQuery.state.data?.syncStatus
      return state === 'QUEUED' || state === 'RUNNING' ? 1_500 : 30_000
    },
  })

  useRefreshOnSyncCompletion(
    id,
    query.data !== undefined,
    query.data?.syncStatus,
    query.data?.lastSyncCompletedAt,
    refreshOnSuccess,
  )

  return query as UseQueryResult<ProviderStatus<I>>
}

/** Login request. The mutation settles as soon as the call answers, then the status refetches. */
export function useProviderInitiate<I extends ProviderIdWith<'initiate'>>(
  id: I,
): UseMutationResult<ProviderInitiateResult<I>, Error, ProviderInitiateVars<I>> {
  const { queryKey, initiate, settleMutations, noSecondFactor } = entryOf(id)
  const mutate = useInvalidatingMutation({
    mutationFn: (vars: unknown) => (initiate as (vars: unknown) => Promise<unknown>)(vars),
    ...(settleMutations
      ? { when: 'settled' as const, invalidates: [queryKey], awaitRefresh: true }
      : { writesTo: noSecondFactor ? queryKey : undefined, invalidates: [queryKey] }),
  })
  return mutate as UseMutationResult<ProviderInitiateResult<I>, Error, ProviderInitiateVars<I>>
}

/** Second factor: the answer is the session status, seeded into the cache. */
export function useProviderComplete<I extends SidecarProviderId>(
  id: I,
): UseMutationResult<ProviderCompleteResult<I>, Error, ProviderCompleteVars<I>> {
  const { queryKey, complete, settleMutations, singleAttemptComplete, noSecondFactor } = entryOf(id)
  const mutate = useInvalidatingMutation({
    mutationFn: (vars: unknown) => (complete as (vars: unknown) => Promise<unknown>)(vars),
    ...(singleAttemptComplete ? { retry: false } : {}),
    ...(settleMutations
      ? { when: 'settled' as const, invalidates: [queryKey], awaitRefresh: true }
      : noSecondFactor || singleAttemptComplete
        ? { invalidates: noSecondFactor ? [] : [queryKey] }
        : { writesTo: queryKey, invalidates: [queryKey] }),
  })
  return mutate as UseMutationResult<ProviderCompleteResult<I>, Error, ProviderCompleteVars<I>>
}

export function useProviderSync<I extends SidecarProviderId>(id: I): UseMutationResult<ProviderStatus<I>, Error, void> {
  const { queryKey, sync, settleMutations } = entryOf(id)
  const mutate = useInvalidatingMutation({
    mutationFn: () => sync(),
    ...(settleMutations
      ? { when: 'settled' as const, invalidates: [queryKey], awaitRefresh: true }
      : { writesTo: queryKey, invalidates: [queryKey] }),
  })
  return mutate as UseMutationResult<ProviderStatus<I>, Error, void>
}

export function useProviderClear(id: SidecarProviderId): UseMutationResult<unknown, Error, void> {
  const { queryKey, clear, refreshOnClear = ACCOUNT_VIEWS, settleMutations } = entryOf(id)
  return useInvalidatingMutation({
    mutationFn: () => clear(),
    ...(settleMutations
      ? { when: 'settled' as const, invalidates: [queryKey, ...refreshOnClear], awaitRefresh: true }
      : { invalidates: [queryKey, ...refreshOnClear] }),
  })
}

/**
 * Logs in again from the credentials stored at the last login, answering like
 * `useProviderInitiate`. A provider with no such login rejects: callers gate on
 * the status' `canReconnect`.
 */
export function useProviderReconnect(id: SidecarProviderId): UseMutationResult<SidecarAuthInitResponse, Error, void> {
  const { queryKey, reconnect } = entryOf(id)
  return useInvalidatingMutation({
    mutationFn: reconnect ?? (() => Promise.reject(new Error('This provider cannot reconnect from stored credentials'))),
    invalidates: [queryKey],
  })
}

/** The BPCE banks, which can hold several connections per member. */
export type BpceProviderId = 'caisseEpargne' | 'banquePopulaire'

/** The sync outcome of a BPCE connection as the list last showed it. */
interface ConnectionSync {
  syncStatus: string
  lastSyncCompletedAt: string | null
}

/**
 * The connection list, with whether it was read after the latest status read (`isCurrent`) and
 * whether a read after it is still owed (`readPending`: not started yet or in flight, and not
 * failed since).
 */
export type BpceSessionsResult<T> = UseQueryResult<T[]> & { isCurrent: boolean, readPending: boolean }

/**
 * One status per BPCE connection, read again each time the provider's status is (`statusReadAt`
 * is its `dataUpdatedAt`), so a row's badge follows the status poll even when the aggregate
 * does not move. One query per provider, whatever the status read: a status poll never drops a
 * list request in flight (a slower list would otherwise never answer), it only asks for another
 * read once that request is over. Nested under the status key, so invalidating the status
 * refreshes it too.
 *
 * `isCurrent` says the list request started after the latest status read, which is what a login
 * baseline needs. A disabled list shows no rows: the cached ones may be those a final removal
 * just deleted.
 *
 * The aggregate status stays FAILED while one connection is failed, so it never reports the
 * others' completed syncs: the account views are refreshed from each connection's own
 * completion instead (a transition into `SUCCESS` or a newer `lastSyncCompletedAt` after the
 * list was first read, never for a sync that was already complete). Every screen that polls a
 * BPCE status (the provider panel, the Sync all dialog) calls this, so none depends on another
 * one being mounted; `listSessions` is undefined for a provider that holds one connection.
 */
export function useBpceSessions<T extends { id?: number | null } & ConnectionSync>(
  id: SidecarProviderId,
  listSessions: ((timeoutMs?: number) => Promise<T[]>) | undefined,
  statusReadAt: number,
  enabled: boolean,
): BpceSessionsResult<T> {
  const queryClient = useQueryClient()
  const active = enabled && listSessions !== undefined
  const seenStatusReadAt = useRef(statusReadAt)
  // Before the query's own effects, which start the request when the list becomes enabled.
  useEffect(() => {
    seenStatusReadAt.current = statusReadAt
  }, [statusReadAt])
  const query = useQuery({
    queryKey: [...entryOf(id).queryKey, 'sessions'],
    // Stamped with the status read this hook had already seen when the request started, not with
    // a clock: a list started before a status read stays older than it, even in the same
    // millisecond, however late it answers.
    queryFn: async (): Promise<{ rows: T[], afterStatusReadAt: number }> => {
      const afterStatusReadAt = seenStatusReadAt.current
      return { rows: listSessions ? await listSessions() : [], afterStatusReadAt }
    },
    enabled: active,
  })
  const { refetch, isFetching, errorUpdatedAt } = query
  const afterStatusReadAt = query.data?.afterStatusReadAt ?? -1
  const readPending = active && afterStatusReadAt < statusReadAt && errorUpdatedAt < statusReadAt
  useEffect(() => {
    if (readPending && !isFetching) void refetch({ cancelRefetch: false })
  }, [readPending, isFetching, refetch])
  const seenRef = useRef<{ provider: SidecarProviderId; rows: Map<number, ConnectionSync> } | null>(null)

  const rows = query.data?.rows
  useEffect(() => {
    if (!Array.isArray(rows)) return
    const previous = seenRef.current?.provider === id ? seenRef.current.rows : null
    const next = new Map<number, ConnectionSync>()
    let completed = false
    for (const row of rows) {
      if (row.id == null) continue
      next.set(row.id, { syncStatus: row.syncStatus, lastSyncCompletedAt: row.lastSyncCompletedAt })
      const before = previous?.get(row.id)
      if (
        previous
        && row.syncStatus === 'SUCCESS'
        && row.lastSyncCompletedAt
        && (before?.syncStatus !== 'SUCCESS' || before.lastSyncCompletedAt !== row.lastSyncCompletedAt)
      ) {
        completed = true
      }
    }
    seenRef.current = { provider: id, rows: next }
    if (completed) for (const key of ACCOUNT_VIEWS) queryClient.invalidateQueries({ queryKey: key })
  }, [id, rows, queryClient])

  return {
    ...query,
    data: active ? rows : undefined,
    isCurrent: active && Array.isArray(rows) && afterStatusReadAt >= statusReadAt,
    readPending,
  } as BpceSessionsResult<T>
}

/** Disconnects one BPCE connection by its id; the others stay. */
export function useBpceClearSession(
  id: BpceProviderId,
  clearSession: (sessionId: number) => Promise<unknown>,
): UseMutationResult<unknown, Error, number> {
  return useInvalidatingMutation({
    mutationFn: (sessionId: number) => clearSession(sessionId),
    invalidates: [syncKeys[id](), ...ACCOUNT_VIEWS],
  })
}

/** Every session hook of one provider the shared panel renders, in a single call. */
export function useProviderSession<I extends PanelProviderId>(id: I) {
  return {
    status: useProviderStatus(id),
    initiate: useProviderInitiate(id),
    reconnect: useProviderReconnect(id),
    complete: useProviderComplete(id),
    sync: useProviderSync(id),
    clear: useProviderClear(id),
  }
}

// ---------------------------------------------------------------------------
// Louve Invest (OAuth, shaped like Wise)
// ---------------------------------------------------------------------------

/** Views a Louve sync writes: the SCPI accounts and what feeds on them. */
const LOUVE_VIEWS = [...ACCOUNT_VIEWS, ['real-estate'], ['analysis'], ['scpi-funds']] as const

export function useLouveStatus() {
  return useQuery({
    queryKey: syncKeys.louve(),
    queryFn: louveApi.getStatus,
    staleTime: QUERY_STALE_TIMES.sync,
  })
}

/**
 * Reserves a connection attempt and answers Louve's consent URL. The caller sends the browser
 * there; the status refetches when the callback completes.
 */
export function useStartLouveConnection() {
  return useInvalidatingMutation({
    mutationFn: () => louveApi.start(),
    invalidates: [syncKeys.louve()],
  })
}

/** Posts the callback once: the code is single use, so never retried. */
export function useCompleteLouveConnection() {
  return useInvalidatingMutation({
    mutationFn: (callback: LouveCallback) => louveApi.complete(callback),
    retry: false,
    when: 'settled',
    invalidates: [syncKeys.louve(), ...LOUVE_VIEWS],
  })
}

export function useSyncLouve() {
  return useInvalidatingMutation({
    mutationFn: louveApi.sync,
    // A failed sync stores ERROR or REAUTH_REQUIRED on the connection, so refresh either way.
    when: 'settled',
    invalidates: [syncKeys.louve(), ...LOUVE_VIEWS],
  })
}

export function useDisconnectLouve() {
  return useInvalidatingMutation({
    mutationFn: louveApi.disconnect,
    invalidates: [syncKeys.louve(), ['accounts']],
  })
}

// ---------------------------------------------------------------------------
// Revolut (discovery of the harvest left by the member's interactive login)
// ---------------------------------------------------------------------------

export function useRevolutStatus() {
  return useQuery({
    queryKey: syncKeys.revolut(),
    queryFn: revolutApi.getSessionStatus,
    staleTime: 30_000,
    refetchInterval: 60_000,
  })
}

export function useSyncProgress(provider: 'revolut', enabled: boolean) {
  return useQuery({
    queryKey: ['sync', provider, 'progress'],
    queryFn: revolutApi.getSyncProgress,
    enabled,
    refetchInterval: (q) => (q.state.data?.running ? 1500 : false),
  })
}

export function useStartRevolutSync() {
  return useInvalidatingMutation({
    mutationFn: () => revolutApi.startSync(),
    writesTo: ['sync', 'revolut', 'progress'],
  })
}

export function useConfirmRevolutSync() {
  return useInvalidatingMutation({
    mutationFn: ({
      selectedExternalIds,
      voluntary,
    }: {
      selectedExternalIds: string[]
      voluntary: boolean
    }) => revolutApi.confirmSync(selectedExternalIds, voluntary),
    invalidates: [syncKeys.revolut(), ...ACCOUNT_VIEWS],
  })
}

export function useForgetRevolut() {
  return useInvalidatingMutation({
    mutationFn: () => revolutApi.clearSession(),
    invalidates: [syncKeys.revolut(), ...ACCOUNT_VIEWS],
  })
}

// ---------------------------------------------------------------------------
// DEGIRO
// ---------------------------------------------------------------------------

export function useDegiroSessionStatus() {
  return useQuery({
    queryKey: syncKeys.degiro(),
    queryFn: degiroApi.getStatus,
    staleTime: 30_000,
  })
}

export function useInitiateDegiroAuth() {
  return useMutation({
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      degiroApi.initiateAuth(username, password),
  })
}

export function useCompleteDegiroAuth() {
  return useInvalidatingMutation({
    mutationFn: ({ processId, code }: { processId: string; code: string }) =>
      degiroApi.completeAuth(processId, code),
    invalidates: [syncKeys.degiro(), ...ACCOUNT_VIEWS],
  })
}

export function useSyncDegiro() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: () => degiroApi.sync(),
    invalidates: [syncKeys.degiro(), ...ACCOUNT_VIEWS],
    // A sync that meets an expired session flips the stored status to
    // REAUTH_REQUIRED server-side. Without invalidating on failure too, the
    // cached status stays "active" until it goes stale and the UI keeps
    // offering a Sync button that can only fail again.
    onError: () => {
      queryClient.invalidateQueries({ queryKey: syncKeys.degiro() })
    },
  })
}

export function useClearDegiroSession() {
  return useInvalidatingMutation({
    mutationFn: () => degiroApi.clearSession(),
    invalidates: [syncKeys.degiro()],
  })
}

// ---------------------------------------------------------------------------
// American Express
// ---------------------------------------------------------------------------

export function useRecoverAmexHistory() {
  return useInvalidatingMutation({
    mutationFn: () => amexApi.recoverHistory(),
    when: 'settled',
    invalidates: [sidecarProviders.amex.queryKey, ...ACCOUNT_VIEWS],
  })
}

export function useEnableAmexAutoReconnect() {
  return useInvalidatingMutation({
    mutationFn: ({ login, password }: { login: string; password: string }) =>
      amexApi.enableAutoReconnect(login, password),
    writesTo: sidecarProviders.amex.queryKey,
    invalidates: [sidecarProviders.amex.queryKey],
  })
}

export function useDisableAmexAutoReconnect() {
  return useInvalidatingMutation({
    mutationFn: () => amexApi.disableAutoReconnect(),
    writesTo: sidecarProviders.amex.queryKey,
    invalidates: [sidecarProviders.amex.queryKey],
  })
}

// ---------------------------------------------------------------------------
// Interactive Brokers
// ---------------------------------------------------------------------------

/**
 * Shared with the "Sync all" modal, which is why this lives here rather than inline in
 * IbkrTab: two components polling IBKR under different query keys would show two different
 * connection states in the same session.
 */
export function useIbkrStatus() {
  return useQuery({
    queryKey: syncKeys.ibkr(),
    queryFn: ibkrApi.getStatus,
    staleTime: QUERY_STALE_TIMES.sync,
  })
}

export function useConnectIbkr() {
  return useInvalidatingMutation({
    mutationFn: ({ token, queryId }: { token: string; queryId: string }) => ibkrApi.connect(token, queryId),
    invalidates: [syncKeys.ibkr()],
    awaitRefresh: true,
  })
}

export function useSyncIbkr() {
  return useInvalidatingMutation({
    mutationFn: ibkrApi.sync,
    // A failed sync stores ERROR or REAUTH_REQUIRED on the connection: refresh either way.
    when: 'settled',
    invalidates: [syncKeys.ibkr(), ...ACCOUNT_VIEWS],
  })
}

export function useDisconnectIbkr() {
  return useInvalidatingMutation({
    mutationFn: ibkrApi.disconnect,
    invalidates: [syncKeys.ibkr()],
    awaitRefresh: true,
  })
}

// ---------------------------------------------------------------------------
// SimpleFIN
// ---------------------------------------------------------------------------

export function useSimplefinStatus() {
  return useQuery({
    queryKey: syncKeys.simplefin(),
    queryFn: simplefinApi.getStatus,
    staleTime: QUERY_STALE_TIMES.sync,
  })
}

export function useConnectSimplefin() {
  return useInvalidatingMutation({
    mutationFn: (token: string) => simplefinApi.connect(token),
    invalidates: [syncKeys.simplefin()],
    awaitRefresh: true,
  })
}

export function useSyncSimplefin() {
  return useInvalidatingMutation({
    mutationFn: simplefinApi.sync,
    invalidates: [syncKeys.simplefin(), ...ACCOUNT_VIEWS],
  })
}

export function useDisconnectSimplefin() {
  return useInvalidatingMutation({
    mutationFn: simplefinApi.disconnect,
    invalidates: [syncKeys.simplefin(), ['accounts']],
  })
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// Yomoni
// ---------------------------------------------------------------------------

export function useYomoniStatus() {
  return useQuery({
    queryKey: syncKeys.yomoni(),
    queryFn: yomoniApi.getStatus,
    staleTime: QUERY_STALE_TIMES.sync,
  })
}

export function useConnectYomoni() {
  return useInvalidatingMutation({
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      yomoniApi.connect(username, password),
    invalidates: [syncKeys.yomoni(), ...ACCOUNT_VIEWS],
    awaitRefresh: true,
  })
}

export function useSyncYomoni() {
  return useInvalidatingMutation({
    mutationFn: yomoniApi.sync,
    // A failed sync stores ERROR or REAUTH_REQUIRED on the connection, so refresh status either way.
    when: 'settled',
    invalidates: [syncKeys.yomoni(), ...ACCOUNT_VIEWS],
  })
}

export function useDisconnectYomoni() {
  return useInvalidatingMutation({
    mutationFn: yomoniApi.disconnect,
    invalidates: [syncKeys.yomoni(), ['accounts']],
  })
}

// ---------------------------------------------------------------------------
// Wise
// ---------------------------------------------------------------------------

export function useWiseStatus() {
  return useQuery({
    queryKey: syncKeys.wise(),
    queryFn: wiseApi.getStatus,
    staleTime: QUERY_STALE_TIMES.sync,
  })
}

export function useConnectWise() {
  return useInvalidatingMutation({
    mutationFn: (token: string) => wiseApi.connect(token),
    invalidates: [syncKeys.wise(), ...ACCOUNT_VIEWS],
    awaitRefresh: true,
  })
}

export function useSyncWise() {
  return useInvalidatingMutation({
    mutationFn: wiseApi.sync,
    // A failed sync stores ERROR on the connection, so the status must refresh either way.
    when: 'settled',
    invalidates: [syncKeys.wise(), ...ACCOUNT_VIEWS],
  })
}

export function useDisconnectWise() {
  return useInvalidatingMutation({
    mutationFn: wiseApi.disconnect,
    invalidates: [syncKeys.wise(), ['accounts']],
  })
}

// ---------------------------------------------------------------------------
// Crypto Exchanges
// ---------------------------------------------------------------------------

export function useCryptoExchangeStatuses() {
  return useQuery({
    queryKey: syncKeys.exchanges(),
    queryFn: cryptoExchangeApi.getStatuses,
    staleTime: 30_000,
    refetchInterval: 60_000,
  })
}

export function useAddCryptoExchange() {
  return useInvalidatingMutation({
    mutationFn: cryptoExchangeApi.add,
    invalidates: [syncKeys.exchanges(), ...ACCOUNT_VIEWS],
  })
}

export function useSyncCryptoExchange() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => cryptoExchangeApi.sync(id),
    invalidates: [syncKeys.exchanges(), ...ACCOUNT_VIEWS],
  })
}

export function useRemoveCryptoExchange() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => cryptoExchangeApi.remove(id),
    invalidates: [syncKeys.exchanges(), ...ACCOUNT_VIEWS],
  })
}

// ---------------------------------------------------------------------------
// Crypto Wallets
// ---------------------------------------------------------------------------

export function useCryptoWallets() {
  return useQuery({
    queryKey: syncKeys.wallets(),
    queryFn: cryptoWalletApi.list,
    staleTime: 30_000,
    refetchInterval: 60_000,
  })
}

export function useAddCryptoWallet() {
  return useInvalidatingMutation({
    mutationFn: ({ chain, address, label }: { chain: ChainType; address: string; label?: string }) =>
      cryptoWalletApi.add(chain, address, label),
    invalidates: [syncKeys.wallets(), ...ACCOUNT_VIEWS],
  })
}

export function useSyncCryptoWallet() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => cryptoWalletApi.sync(id),
    invalidates: [syncKeys.wallets(), ...ACCOUNT_VIEWS],
  })
}

export function useRemoveCryptoWallet() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => cryptoWalletApi.remove(id),
    invalidates: [syncKeys.wallets(), ...ACCOUNT_VIEWS],
  })
}

// ---------------------------------------------------------------------------
// Finary
// ---------------------------------------------------------------------------

export function useFinaryConnectionStatus() {
  return useQuery({
    queryKey: syncKeys.finary(),
    queryFn: finaryApi.getStatus,
    staleTime: 30_000,
    refetchInterval: 60_000,
  })
}

export function useFinaryLogin() {
  return useInvalidatingMutation({
    mutationFn: ({ email, password }: { email: string; password: string }) => finaryApi.login(email, password),
    invalidates: [syncKeys.finary()],
  })
}

export function useCheckFinaryTotp() {
  return useMutation({
    mutationFn: finaryApi.checkTotp,
  })
}

export function useFinaryDeleteSession() {
  return useInvalidatingMutation({
    mutationFn: () => finaryApi.deleteSession(),
    invalidates: [syncKeys.finary(), ...ACCOUNT_VIEWS],
  })
}

export function usePreviewFinaryFile() {
  return useMutation({
    mutationFn: (file: File) => finaryApi.previewFile(file),
  })
}

// Refreshes the connection status either way: a success records the sync time, and a
// failure may have forgotten credentials Finary refused, which brings back the login form.
export function usePreviewFinaryApi() {
  return useInvalidatingMutation({
    mutationFn: (totp?: string) => finaryApi.previewApi(totp),
    when: 'settled',
    invalidates: [syncKeys.finary()],
  })
}

const FINARY_VIEWS = [...ACCOUNT_VIEWS, ['real-estate'], ['analysis'], ['scpi-funds']] as const

export function useImportFinary() {
  return useInvalidatingMutation({
    mutationFn: (request: FinaryImportRequest) => finaryApi.import(request),
    invalidates: FINARY_VIEWS,
  })
}

export function useExecuteFinaryApiSync() {
  return useInvalidatingMutation({
    mutationFn: ({ syncToken, mappings }: { syncToken: string; mappings: FinaryAccountMapping[] }) =>
      finaryApi.executeApiSync(syncToken, mappings),
    invalidates: FINARY_VIEWS,
  })
}

export function useFinaryAutoSync() {
  const queryClient = useQueryClient()
  return useInvalidatingMutation({
    mutationFn: () => finaryApi.autoSync(),
    invalidates: data => (data.status === 'OK' ? [...FINARY_VIEWS, syncKeys.finary()] : []),
    // A refused password deletes the stored session server side: re-read the status so the
    // login form comes back.
    onError: () => queryClient.invalidateQueries({ queryKey: syncKeys.finary() }),
  })
}
