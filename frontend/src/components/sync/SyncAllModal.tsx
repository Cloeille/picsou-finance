import { useState, useCallback, useEffect, useRef } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import {
  buildEnableBankingCallbackPath,
  openDesktopEnableBankingAuth,
  shouldUseDesktopEnableBankingWindow,
} from '@/features/desktop/enable-banking'
import { useAppStore } from '@/stores/app-store'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { EmptyState } from '@/components/shared/EmptyState'
import { Skeleton } from '@/components/ui/skeleton'
import { ConnectorField, ConnectorSubmit } from './ConnectorControls'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import {
  Warning,
  CircleNotch,
  ArrowsClockwise,
  ArrowSquareOut,
  Bank,
  Coins,
  Wallet,
  Buildings,
  ChartLineUp,
  CreditCard,
  Info,
  DeviceMobile,
  PiggyBank,
} from '@phosphor-icons/react'
import {
  useBankSyncStatus,
  useBpceSessions,
  useProviderStatus,
  useProviderSync,
  useCryptoExchangeStatuses,
  useCryptoWallets,
  useTrSessionStatus,
  useRevolutStatus,
  useStartRevolutSync,
  useSyncProgress,
  useConfirmRevolutSync,
  useFinaryConnectionStatus,
  useRetryBankSync,
  useReconnectBankSync,
  useSyncCryptoExchange,
  useSyncCryptoWallet,
  useSyncTradeRepublic,
  useInitiateTrAuth,
  useReconnectTrAuth,
  useCompleteTrAuth,
  useDegiroSessionStatus,
  useSyncDegiro,
  useIbkrStatus,
  useSyncIbkr,
  useSimplefinStatus,
  useSyncSimplefin,
  useYomoniStatus,
  useSyncYomoni,
  useWiseStatus,
  useSyncWise,
  useLouveStatus,
  useSyncLouve,
} from '@/features/sync/hooks'
import { banquePopulaireApi, caisseEpargneApi } from '@/features/sync/api'
import { useAccounts } from '@/features/accounts/hooks'
import { formatDateTime, formatTimeAgo, isHttpUrl } from '@/lib/utils'
import type { Account, CaisseEpargneSessionStatus, SidecarSessionStatus } from '@/types/api'
import { ConnectorDiagnostic } from './ConnectorDiagnostic'
import type { SidecarProviderId } from '@/features/sync/providers'
import { extractTypedErrorCode, sanitizeConnectorErrorCode, SIDECAR_PROVIDER_TO_CONNECTOR_ID } from '@/lib/connector-report'
import { formatApiError, formatCryptoExchangeError, formatTrAuthError, formatYomoniError, isTrAttemptOverError, isTrInvalidSessionStateError, isTrSessionDeadError } from '@/lib/errors'
import { TrAppConfirmation } from '@/components/sync/TrAppConfirmation'
import { syncKeys } from '@/features/sync/keys'
import { isRevolutReady, revolutErrorLabel } from '@/features/sync/revolut-phase'
import { TR_AUTHENTICATOR_CODE_LENGTH, TR_PIN_MAX_LENGTH, TR_VERIFICATION_CODE_LENGTH } from '@/lib/constants'
import type { TrAuthInitResponse } from '@/types/api'

const REVOLUT_CONNECTION_ID = 'revolut'

/**
 * The provider labels the Banque Populaire sync stamps: the official name of the regional bank the
 * session was opened at (`BanquePopulaireRegion.institutionName()` on the backend), one per region.
 */
const BANQUE_POPULAIRE_PROVIDERS: ReadonlySet<string> = new Set([
  'Banque Populaire Alsace Lorraine Champagne',
  'Banque Populaire Aquitaine Centre Atlantique',
  'Banque Populaire Auvergne Rhône Alpes',
  'Banque Populaire Bourgogne Franche-Comté',
  'BRED Banque Populaire',
  'Banque Populaire Grand Ouest',
  'Banque Populaire Méditerranée',
  'Banque Populaire du Nord',
  'Banque Populaire Occitane',
  'Banque Populaire Rives de Paris',
  'Banque Populaire du Sud',
  'Banque Populaire Val de France',
])

type SyncConnection = {
  /** The connector's server-side job is queued or running. */
  running?: boolean
  id: string
  providerType: 'bank' | 'exchange' | 'wallet' | 'tr' | 'finary' | 'revolut' | 'degiro'
    | 'ibkr' | 'simplefin' | 'wise' | 'yomoni' | 'louve' | (typeof SIDECAR_PROVIDER_TO_CONNECTOR_ID)[SidecarProviderId]
  syncSidecar?: ReturnType<typeof useProviderSync>['mutate']
  retryStatus?: () => void
  failureCode?: string
  lastFailedAt?: string | null
  name: string
  status: string
  lastSyncedAt: string | null
  syncId?: number
  /** Session-based providers open their tab to re-authenticate instead of firing a doomed sync. */
  needsReauth?: boolean
  /** Its tab can log in again from stored credentials, so the row asks it to start at once. */
  canReconnect?: boolean
}

type SessionProvider = Pick<SyncConnection,
  'name' | 'lastSyncedAt' | 'lastFailedAt' | 'syncSidecar' | 'retryStatus' | 'failureCode' | 'running' | 'canReconnect'
> & {
  type: SyncConnection['providerType']
  provider: string | null
  ownsAccount?: (account: Account) => boolean
  active: boolean
  failed: boolean
  reauth?: boolean
  isLoading?: boolean
  hasSession?: boolean
}

const ProviderIcon: Record<SyncConnection['providerType'], React.ComponentType<{ className?: string }>> = {
  bank: Bank,
  exchange: Coins,
  wallet: Wallet,
  tr: Buildings,
  finary: ChartLineUp,
  bourso: Buildings,
  revolut: CreditCard,
  amundi: PiggyBank,
  fortuneo: PiggyBank,
  'bourse-direct': ChartLineUp,
  degiro: ChartLineUp,
  ibkr: ChartLineUp,
  simplefin: Bank,
  yomoni: ChartLineUp,
  wise: PiggyBank,
  amex: CreditCard,
  corum: Buildings,
  sofidy: Buildings,
  'premiere-brique': Buildings,
  louve: Buildings,
  'caisse-epargne': Bank,
  'banque-populaire': Bank,
  lbp: Bank,
  bnp: Bank,
  cmes: PiggyBank,
  natixis: PiggyBank,
  cic: PiggyBank,
}

/**
 * The Sync-page tab a row's button opens instead of syncing in place, or undefined when the
 * row syncs inline. Single source of truth for both the row button (`handleSync`) and the
 * batch filter (`isBatchSyncable`) so the two cannot disagree about who navigates:
 * - Finary is a manual two-phase import;
 * - an expired session re-authenticates through its own tab's form;
 * - Revolut when not ready (`!isRevolutReady`) needs its own tab to log in.
 */
function ownTab(c: SyncConnection, revolutReady: boolean): string | undefined {
  if (c.providerType === 'finary') return 'finary'
  // Session connector ids are their tab slugs. Enable Banking reconnects inline.
  if (c.needsReauth && c.providerType !== 'bank') return c.providerType
  if (c.providerType === 'revolut' && !revolutReady) return 'revolut'
  return undefined
}

function statusVariant(status: string): 'default' | 'secondary' | 'destructive' | 'outline' {
  switch (status) {
    case 'LINKED':
    case 'CONNECTED':
    case 'active':
      return 'default'
    case 'CREATED':
      return 'secondary'
    case 'SESSION_EXPIRED':
    case 'EXPIRED':
      return 'outline'
    case 'FAILED':
    case 'NO_ACCOUNTS':
    case 'ERROR':
      return 'destructive'
    default:
      return 'outline'
  }
}

/**
 * A sidecar sync is asynchronous: the request is accepted at once and the job runs on the
 * server, so the row's spinner follows the polled job state rather than the request.
 */
function isJobRunning(syncStatus: string | undefined): boolean {
  return syncStatus === 'QUEUED' || syncStatus === 'RUNNING'
}

function sessionDates(status: SidecarSessionStatus | undefined) {
  // Older backends only expose the completion time. It proves a successful
  // import only when the corresponding job actually succeeded.
  return {
    lastSyncedAt: status?.lastSuccessfulSyncAt
      ?? (status?.syncStatus === 'SUCCESS' ? status.lastSyncCompletedAt : null) ?? null,
    lastFailedAt: status?.syncStatus === 'FAILED' ? status.lastSyncCompletedAt : null,
  }
}

function SyncTime({ label, at }: { label: string, at: string }) {
  const { t } = useTranslation()
  return (
    <p className="text-sm text-muted-foreground">
      {t('common.labelColon', { label })}{' '}
      <time aria-label={label} dateTime={at} title={formatDateTime(at)}>{formatTimeAgo(at)}</time>
    </p>
  )
}

// Keep one mutation observer per bank. Sharing one observer across a batch would
// only run the last mutate call's callbacks, leaving the other rows spinning.
// `listConnections` is given by the banks that hold several connections per member: the status
// is then only their aggregate, so a connection that completes next to a failed one is only seen
// through that list, which also refreshes the account views.
function useSidecarRow(
  id: SidecarProviderId,
  name: string,
  provider: string | null = name,
  ownsAccount?: (account: Account) => boolean,
  listConnections?: (timeoutMs?: number) => Promise<CaisseEpargneSessionStatus[]>,
): SessionProvider {
  const { data, isLoading, isError, error, refetch, dataUpdatedAt } = useProviderStatus(id)
  const { mutate } = useProviderSync(id)
  useBpceSessions(
    id,
    listConnections,
    dataUpdatedAt,
    data != null && (data.isActive === true || data.syncStatus !== 'IDLE'),
  )
  const unavailable = !data && isError
  const failed = data?.syncStatus === 'FAILED'
  return {
    type: SIDECAR_PROVIDER_TO_CONNECTOR_ID[id], name, provider, ownsAccount,
    active: data?.isActive === true,
    isLoading,
    // A failed status GET gives no evidence that the bank wants a fresh login.
    retryStatus: unavailable ? () => { void refetch() } : undefined,
    // A first import can fail before the connector has created a single account.
    hasSession: data != null && (data.syncStatus !== 'IDLE'
      || ('savedIdentifier' in data && data.savedIdentifier != null)),
    canReconnect: data != null && 'canReconnect' in data && data.canReconnect === true,
    ...sessionDates(data),
    failed,
    failureCode: unavailable ? extractTypedErrorCode(error)
      : failed ? sanitizeConnectorErrorCode(data.lastSyncError) : undefined,
    running: isJobRunning(data?.syncStatus),
    syncSidecar: mutate,
  }
}

interface SyncAllModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Signals whether an in-modal sync (e.g. Revolut discover -> confirm) needs the modal kept mounted while closed. */
  onActiveSyncChange?: (active: boolean) => void
}

/**
 * Every provider connection with its status, synced in place from one dialog. A row that needs its
 * own form (Finary, an expired session, Revolut without remembered credentials) opens its Sync
 * tab instead, and a row spins while its server-side job is queued or running.
 */
export function SyncAllModal({ open, onOpenChange, onActiveSyncChange }: SyncAllModalProps) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const [reconnectingBankWindowId, setReconnectingBankWindowId] = useState<number | null>(null)

  // Queries
  const { data: banks, isLoading: banksLoading } = useBankSyncStatus()
  const { data: exchanges, isLoading: exchangesLoading } = useCryptoExchangeStatuses()
  const { data: wallets, isLoading: walletsLoading } = useCryptoWallets()
  const { data: trStatus } = useTrSessionStatus()
  const { data: revolutStatus } = useRevolutStatus()
  const { data: finaryStatus } = useFinaryConnectionStatus()
  const { data: degiroStatus } = useDegiroSessionStatus()
  const { data: ibkrStatus } = useIbkrStatus()
  const { data: simplefinStatus } = useSimplefinStatus()
  const { data: yomoniStatus } = useYomoniStatus()
  const { data: wiseStatus } = useWiseStatus()
  const { data: louveStatus } = useLouveStatus()
  const { data: accounts } = useAccounts()

  // Show TR in modal if: there are active TR accounts, the session is active, or the session
  // is deactivated but a sync once ran on it. This keeps TR visible even when accounts were
  // soft-deleted — the session still exists and the user can reconnect from here.
  // isActive=false + no sync ever started means no session has ever been created → hide TR.
  const hasTrSession = trStatus?.isActive === true
    || trStatus?.lastSyncStartedAt != null
    || trStatus?.lastSyncCompletedAt != null
  const hasTrAccount = (accounts?.some(a => a.provider === 'Trade Republic') ?? false) || hasTrSession
  // Same "keep visible across soft-delete" rule as TR — see comment above.
  // Remembered credentials play the role expiresAt played for TR: they mean
  // a Revolut connection exists even if every synced account was soft-deleted.
  const hasRevolutSession = revolutStatus?.connected === true || revolutStatus?.remembered === true
  const hasRevolutAccount = (accounts?.some(a => a.provider === 'Revolut') ?? false) || hasRevolutSession
  const revolutReady = isRevolutReady(revolutStatus)

  // The provider string matches the accounts the connector stamps. An adopted
  // manual SCPI keeps its original provider, so also match its fund code.
  const sessionProviders: SessionProvider[] = [
    useSidecarRow('amundi', 'Amundi', 'Amundi Épargne Salariale'),
    useSidecarRow('fortuneo', 'Fortuneo'),
    useSidecarRow('bourso', 'BoursoBank'),
    useSidecarRow('caisseEpargne', "Caisse d'Epargne", "Caisse d'Epargne", undefined, caisseEpargneApi.listSessions),
    // Manual accounts picked from the regional bank catalog are not imports.
    useSidecarRow('banquePopulaire', 'Banque Populaire', null, a =>
      !a.isManual && a.provider != null && BANQUE_POPULAIRE_PROVIDERS.has(a.provider),
    banquePopulaireApi.listSessions),
    useSidecarRow('lbp', 'La Banque Postale'),
    useSidecarRow('bnp', 'BNP Paribas / Hello bank!', 'BNP Paribas'),
    useSidecarRow('bourseDirect', 'Bourse Direct'),
    {
      type: 'degiro' as const, name: 'DEGIRO', provider: 'DEGIRO',
      active: degiroStatus?.isActive ?? false, lastSyncedAt: degiroStatus?.lastSyncedAt ?? null,
      failed: degiroStatus?.status === 'FAILED',
      // DEGIRO says so explicitly; the others only ever report an inactive session.
      reauth: degiroStatus?.status === 'REAUTH_REQUIRED',
    },
    {
      // `connected` stays true through a failed sync -- the Flex connection exists, it is the
      // last run that broke -- so without `failed` an errored IBKR row would read as healthy.
      type: 'ibkr' as const, name: 'Interactive Brokers', provider: 'Interactive Brokers',
      active: ibkrStatus?.connected ?? false, lastSyncedAt: ibkrStatus?.lastSyncedAt ?? null,
      failed: ibkrStatus?.status === 'ERROR',
    },
    {
      type: 'simplefin' as const, name: 'SimpleFIN', provider: 'SimpleFIN',
      active: simplefinStatus?.connected ?? false, lastSyncedAt: simplefinStatus?.lastSyncedAt ?? null,
      failed: simplefinStatus?.status === 'ERROR',
    },
    {
      type: 'yomoni' as const, name: 'Yomoni', provider: 'Yomoni',
      active: yomoniStatus?.connected ?? false, lastSyncedAt: yomoniStatus?.lastSyncedAt ?? null,
      failed: yomoniStatus?.status === 'ERROR' || yomoniStatus?.status === 'REAUTH_REQUIRED',
      reauth: yomoniStatus?.status === 'REAUTH_REQUIRED',
    },
    {
      type: 'wise' as const, name: 'Wise Jars', provider: 'Wise Jars',
      active: wiseStatus?.connected ?? false, lastSyncedAt: wiseStatus?.lastSyncedAt ?? null,
      failed: wiseStatus?.status === 'ERROR' || wiseStatus?.status === 'REAUTH_REQUIRED',
      // A refused token only clears with a new one, pasted on the Wise Jars tab.
      reauth: wiseStatus?.status === 'REAUTH_REQUIRED',
    },
    useSidecarRow('amex', 'American Express'),
    useSidecarRow('corum', 'CORUM', 'CORUM', a => a.scpi?.corumFundCode != null),
    useSidecarRow('sofidy', 'Sofidy', 'Sofidy', a => a.scpi?.sofidyFundCode != null),
    useSidecarRow('premiereBrique', 'La Première Brique'),
    {
      type: 'louve' as const, name: 'Louve Invest', provider: 'Louve Invest',
      ownsAccount: (a: Account) => a.scpi?.louveFundCode != null,
      active: louveStatus?.connected ?? false, lastSyncedAt: louveStatus?.lastSyncedAt ?? null,
      failed: louveStatus?.status === 'ERROR' || louveStatus?.status === 'REAUTH_REQUIRED',
      // A refused grant only clears with a new consent, given from the Louve Invest tab.
      reauth: louveStatus?.status === 'REAUTH_REQUIRED',
    },
    useSidecarRow('cmes', 'Crédit Mutuel / CIC Épargne Salariale', 'Crédit Mutuel Épargne Salariale'),
    useSidecarRow('natixis', 'Natixis Interépargne'),
    // Crédit Mutuel also names Enable Banking accounts. Only match CIC by name.
    useSidecarRow('cic', 'CIC / Crédit Mutuel (livrets)', 'CIC'),
  ]

  const retryBankMutation     = useRetryBankSync()
  const reconnectBankMutation = useReconnectBankSync()
  const syncExchangeMutation = useSyncCryptoExchange()
  const syncWalletMutation   = useSyncCryptoWallet()
  const syncTrMutation       = useSyncTradeRepublic()
  const initiateTrMutation   = useInitiateTrAuth()
  const reconnectTrMutation  = useReconnectTrAuth()
  const completeTrMutation   = useCompleteTrAuth()
  const syncDegiroMutation       = useSyncDegiro()
  const syncIbkrMutation         = useSyncIbkr()
  const syncSimplefinMutation    = useSyncSimplefin()
  const syncYomoniMutation = useSyncYomoni()
  const syncWiseMutation         = useSyncWise()
  const startRevolutMutation     = useStartRevolutSync()
  const confirmRevolutMutation   = useConfirmRevolutSync()
  const syncLouveMutation        = useSyncLouve()

  // Track syncing state per connection
  const [syncingIds, setSyncingIds] = useState<Set<string>>(new Set())

  // TR inline auth state
  const [trAuthStep, setTrAuthStep] = useState<'idle' | 'phone' | 'app' | 'tan'>('idle')
  const [trPhone, setTrPhone] = useState('')
  const [trPin, setTrPin] = useState('')
  const [trTan, setTrTan] = useState('')
  const [trProcessId, setTrProcessId] = useState<string | null>(null)
  const [trCountdown, setTrCountdown] = useState(0)
  const [trAuthenticator, setTrAuthenticator] = useState(false)
  const [trReconnectOff, setTrReconnectOff] = useState(false)
  const trMaskedPhone = trStatus?.maskedPhone ?? null
  const trReconnecting = trMaskedPhone !== null && !trReconnectOff
  const trCodeLength = trAuthenticator ? TR_AUTHENTICATOR_CODE_LENGTH : TR_VERIFICATION_CODE_LENGTH
  const [trAuthError, setTrAuthError] = useState<string | null>(null)

  // Per-connection sync/retry errors, keyed by connection id
  const [rowErrors, setRowErrors] = useState<Record<string, string | {
    code: string
    completedAt: string | null
  }>>({})

  // Remembered-Revolut in-place sync: a discovery job runs in the background (202 + progress),
  // polled until it finishes, then everything found is confirmed. Mirrors RevolutTab's quick sync.
  const [revolutPolling, setRevolutPolling] = useState(false)
  const revolutProgress = useSyncProgress('revolut', revolutPolling)
  const prevRevolutRunningRef = useRef<boolean | undefined>(undefined)

  // Keep the modal mounted while an in-modal sync (including Revolut discovery -> confirm or a
  // desktop Enable Banking auth window) is in flight so closing the dialog does not drop the handoff.
  const hasActiveInModalSync =
    syncingIds.size > 0
    || revolutPolling
    || reconnectingBankWindowId !== null
    || reconnectBankMutation.isPending
    // A sidecar or Trade Republic sync answers QUEUED at once and keeps running server-side: keep
    // the status hooks mounted until it ends so they refresh the account views when it completes.
    || sessionProviders.some(p => p.running)
    || isJobRunning(trStatus?.syncStatus)

  useEffect(() => {
    onActiveSyncChange?.(hasActiveInModalSync)
  }, [hasActiveInModalSync, onActiveSyncChange])

  useEffect(() => () => {
    onActiveSyncChange?.(false)
  }, [onActiveSyncChange])

  const isLoading = banksLoading || exchangesLoading || walletsLoading

  const connections: SyncConnection[] = []
  if (banks) {
    banks
      .filter(b => b.status !== 'CREATED')
      .forEach(b => {
        const noAccounts = b.errorCode === 'ENABLE_BANKING_NO_ACCOUNTS'
        connections.push({
          id: `bank-${b.id}`,
          providerType: 'bank',
          name: b.institutionName,
          status: noAccounts ? 'NO_ACCOUNTS' : b.status,
          lastSyncedAt: b.lastSyncedAt,
          syncId: b.id,
          needsReauth: noAccounts,
        })
      })
  }
  if (exchanges) {
    exchanges.forEach(e => {
      connections.push({
        id: `exchange-${e.id}`,
        providerType: 'exchange',
        name: e.exchangeType,
        status: e.status,
        lastSyncedAt: e.lastSyncedAt,
        syncId: e.id,
      })
    })
  }
  if (wallets) {
    wallets.forEach(w => {
      connections.push({
        id: `wallet-${w.id}`,
        providerType: 'wallet',
        name: w.label || `${w.chain} - ${w.address.slice(0, 8)}...`,
        status: 'CONNECTED',
        lastSyncedAt: w.lastSyncedAt,
        syncId: w.id,
      })
    })
  }
  // Show TR when user has a TR account, regardless of session status
  if (hasTrAccount) {
    const trAccount = accounts?.find(a => a.provider === 'Trade Republic')
    connections.push({
      id: 'tr',
      providerType: 'tr',
      name: 'Trade Republic',
      status: !trStatus?.isActive ? 'SESSION_EXPIRED' : trStatus.syncStatus === 'FAILED' ? 'FAILED' : 'active',
      failureCode: trStatus?.syncStatus === 'FAILED' ? sanitizeConnectorErrorCode(trStatus.lastSyncError) : undefined,
      running: isJobRunning(trStatus?.syncStatus),
      ...(hasTrSession ? sessionDates(trStatus) : { lastSyncedAt: trAccount?.lastSyncedAt ?? null }),
    })
  }
  for (const provider of sessionProviders) {
    if (provider.isLoading) continue
    const hasAccount = accounts?.some(a =>
      (provider.provider !== null && a.provider === provider.provider)
      || provider.ownsAccount?.(a) === true) ?? false
    if (!provider.active && !provider.hasSession && !hasAccount) continue
    // A rejected request has no job of its own. Stop showing it once a later
    // background run takes over, even if the member never clicked Retry.
    const request = rowErrors[provider.type]
    const completedAt = provider.lastFailedAt ?? provider.lastSyncedAt
    const requestCode = !provider.running && typeof request === 'object' && request.completedAt === completedAt
      ? request.code : undefined
    const failureCode = requestCode ?? provider.failureCode
    const { retryStatus } = provider
    // A live session can have a failed job. Only a rejected session or an
    // explicit provider instruction should lead the user through login again.
    const needsReauth = !retryStatus && (!provider.active || provider.reauth === true
      || failureCode === 'SESSION_EXPIRED' || failureCode === 'INVALID_SESSION_STATE')
    let status = provider.active ? 'active' : 'SESSION_EXPIRED'
    if (provider.failed || requestCode) status = 'FAILED'
    if (retryStatus) status = 'ERROR'
    connections.push({
      id: provider.type,
      providerType: provider.type,
      name: provider.name,
      status,
      retryStatus,
      lastSyncedAt: provider.lastSyncedAt,
      needsReauth,
      canReconnect: provider.canReconnect,
      syncSidecar: provider.syncSidecar,
      failureCode: failureCode ?? (provider.failed ? 'UNKNOWN' : undefined),
      lastFailedAt: provider.lastFailedAt,
      running: provider.running,
    })
  }
  if (hasRevolutAccount) {
    const revolutAccount = accounts?.find(a => a.provider === 'Revolut')
    connections.push({
      id: REVOLUT_CONNECTION_ID,
      providerType: 'revolut',
      name: 'Revolut',
      status: revolutReady ? 'active' : 'SESSION_EXPIRED',
      lastSyncedAt: revolutAccount?.lastSyncedAt ?? revolutStatus?.lastSyncedAt ?? null,
    })
  }
  if (finaryStatus?.connected) {
    connections.push({
      id: 'finary',
      providerType: 'finary',
      name: 'Finary',
      status: finaryStatus.status || 'CONNECTED',
      lastSyncedAt: finaryStatus.lastSyncedAt,
    })
  }

  const clearRowErrorById = useCallback((id: string) => {
    setRowErrors(prev => {
      if (!(id in prev)) return prev
      const next = { ...prev }
      delete next[id]
      return next
    })
  }, [])

  /**
   * Fires the in-place sync of one row. Never navigates and never closes the modal: callers
   * must have routed rows that own a surface (`ownTab`) beforehand, which is why the batch
   * path calls this directly instead of going through `handleSync`.
   */
  const syncInPlace = useCallback((connection: SyncConnection) => {
    setSyncingIds(prev => new Set(prev).add(connection.id))

    const clearSyncing = () => setSyncingIds(prev => {
      const next = new Set(prev)
      next.delete(connection.id)
      return next
    })
    const clearRowError = () => clearRowErrorById(connection.id)
    /** Row-scoped mutation callbacks: clear the spinner, and show the row's error on failure. */
    const rowCallbacks = (formatError: (err: unknown) => string) => ({
      onSettled: clearSyncing,
      onSuccess: clearRowError,
      onError: (err: unknown) => setRowErrors(prev => ({ ...prev, [connection.id]: formatError(err) })),
    })
    const formatGeneric = (err: unknown) => formatApiError(err, t, 'common.errors.serverError')

    if (connection.syncSidecar) {
      connection.syncSidecar(undefined, {
        onSettled: clearSyncing,
        onSuccess: clearRowError,
        onError: err => {
          const code = extractTypedErrorCode(err)
          setRowErrors(prev => ({ ...prev, [connection.id]: { code, completedAt: connection.lastFailedAt ?? connection.lastSyncedAt } }))
        },
      })
      return
    }

    switch (connection.providerType) {
      case 'bank':
        if (connection.syncId !== undefined) {
          retryBankMutation.mutate(connection.syncId, {
            onSettled: clearSyncing,
            onSuccess: clearRowError,
            onError: (err: unknown) => {
              // Refetching `/sync/status` transitions the row to `NO_ACCOUNTS`, which already
              // renders `sync.banks.noAccountsError` — avoid duplicating it in `rowErrors`.
              if (extractTypedErrorCode(err) === 'ENABLE_BANKING_NO_ACCOUNTS') {
                clearRowError()
              } else {
                setRowErrors(prev => ({ ...prev, [connection.id]: formatGeneric(err) }))
              }
            },
          })
        }
        break
      case 'exchange':
        if (connection.syncId !== undefined) {
          syncExchangeMutation.mutate(connection.syncId,
            rowCallbacks(err => formatCryptoExchangeError(err, t, 'common.errors.serverError')))
        }
        break
      case 'wallet':
        if (connection.syncId !== undefined) syncWalletMutation.mutate(connection.syncId, rowCallbacks(formatGeneric))
        break
      case 'tr':
        syncTrMutation.mutate(undefined, {
          onSettled: clearSyncing,
          onSuccess: clearRowError,
          onError: (err: unknown) => {
            setRowErrors(prev => ({ ...prev, [connection.id]: formatTrAuthError(err, t) }))
            // Session truly dead (refresh rejected or session cleared): refetch
            // the now-inactive status and fall back to the inline phone/PIN form.
            if (isTrSessionDeadError(err)) {
              queryClient.invalidateQueries({ queryKey: syncKeys.tr() })
              setTrAuthStep('phone')
            }
          },
        })
        break
      case 'degiro':
        syncDegiroMutation.mutate(undefined, rowCallbacks(formatGeneric))
        break
      case 'ibkr':
        syncIbkrMutation.mutate(undefined, rowCallbacks(formatGeneric))
        break
      case 'simplefin':
        syncSimplefinMutation.mutate(undefined, rowCallbacks(formatGeneric))
        break
      case 'yomoni':
        syncYomoniMutation.mutate(undefined, rowCallbacks(err => formatYomoniError(err, t, 'sync.yomoni.errors.syncFailed')))
        break
      case 'wise':
        syncWiseMutation.mutate(undefined, rowCallbacks(formatGeneric))
        break
      case 'louve':
        syncLouveMutation.mutate(undefined, rowCallbacks(formatGeneric))
        break
      case 'revolut':
        // Remembered credentials: a blank body makes the backend fall back to them. The spinner
        // stays on until the discover → confirm effect below finishes or fails.
        clearRowError()
        prevRevolutRunningRef.current = undefined
        startRevolutMutation.mutate({}, {
          onSuccess: () => {
            // The hook caches the start response before this callback. Arm the transition
            // explicitly so a discovery that already finished is handled on the next effect.
            prevRevolutRunningRef.current = true
            setRevolutPolling(true)
          },
          onError: (err: unknown) => {
            setRowErrors(prev => ({ ...prev, [REVOLUT_CONNECTION_ID]: formatGeneric(err) }))
            queryClient.invalidateQueries({ queryKey: syncKeys.revolut() })
            prevRevolutRunningRef.current = undefined
            setRevolutPolling(false)
            clearSyncing()
          },
        })
        break
      case 'finary':
        // Unreachable: Finary always owns its tab (see `ownTab`). Kept so the switch stays exhaustive.
        clearSyncing()
        break
    }
  }, [
    retryBankMutation,
    syncExchangeMutation,
    syncWalletMutation,
    syncTrMutation,
    syncDegiroMutation,
    syncIbkrMutation,
    syncSimplefinMutation,
    syncYomoniMutation,
    syncWiseMutation,
    startRevolutMutation,
    syncLouveMutation,
    clearRowErrorById,
    queryClient,
    t,
  ])

  // Revolut discovery job finished: surface its error, or confirm everything
  // it found. Keep `remember` true only when credentials are already remembered (server mode),
  // so a desktop WebView session stays `remember_credentials = FALSE` just like RevolutTab's
  // quick sync. voluntary=false keeps accounts the user deleted from coming back.
  useEffect(() => {
    const running = revolutProgress.data?.running
    if (revolutPolling && prevRevolutRunningRef.current === true && running === false) {
      setRevolutPolling(false)
      const data = revolutProgress.data
      const clearSyncing = () => setSyncingIds(prev => {
        const next = new Set(prev)
        next.delete(REVOLUT_CONNECTION_ID)
        return next
      })
      const setError = (message: string) => setRowErrors(prev => ({ ...prev, [REVOLUT_CONNECTION_ID]: message }))
      if (data?.error) {
        setError(revolutErrorLabel(t, data))
        queryClient.invalidateQueries({ queryKey: syncKeys.revolut() })
        clearSyncing()
      } else if (data && data.discovered.length > 0) {
        confirmRevolutMutation.mutate(
          {
            selectedExternalIds: data.discovered.map(d => d.externalId),
            remember: revolutStatus?.remembered === true,
            voluntary: false,
          },
          {
            onSuccess: () => setRowErrors(prev => {
              if (!(REVOLUT_CONNECTION_ID in prev)) return prev
              const next = { ...prev }
              delete next[REVOLUT_CONNECTION_ID]
              return next
            }),
            onError: (err: unknown) => setError(formatApiError(err, t, 'common.errors.serverError')),
            onSettled: clearSyncing,
          },
        )
      } else {
        clearSyncing()
      }
    }
    prevRevolutRunningRef.current = running
    // revolutProgress.data/confirmRevolutMutation/t are read through the running dep on purpose
    // (same pattern as RevolutTab) — the mutation object is a fresh one every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [revolutPolling, revolutProgress.data?.running])

  const handleSync = useCallback((connection: SyncConnection) => {
    if (connection.retryStatus) {
      connection.retryStatus()
      return
    }
    // TR without active session: open inline auth instead of syncing
    if (connection.providerType === 'tr' && !trStatus?.isActive) {
      setTrAuthError(null)
      setTrAuthStep('phone')
      return
    }
    // Rows that own a surface (expired session, Finary, unready Revolut) go to their tab:
    // those flows need multi-step forms or a mobile approval, and firing a sync would only 401.
    const tab = ownTab(connection, revolutReady)
    if (tab) {
      // A lapsed session with stored credentials only needs the phone confirmation: the tab
      // starts that reconnect on arrival instead of showing the login form.
      const reconnect = connection.needsReauth && connection.canReconnect ? '&reconnect=1' : ''
      navigate(`/sync?tab=${tab}${reconnect}`)
      onOpenChange(false)
      return
    }
    syncInPlace(connection)
  }, [trStatus?.isActive, revolutReady, syncInPlace, navigate, onOpenChange])

  // "Sync all" only fires what a single click can actually complete in place: every row that
  // owns a surface (`ownTab`) is excluded, as is TR without a session (inline auth). Those rows
  // keep their own button. The batch calls `syncInPlace` directly, so it can never navigate.
  const isBatchSyncable = useCallback((c: SyncConnection) =>
    !c.retryStatus && !ownTab(c, revolutReady) &&
    !(c.providerType === 'bank' && c.needsReauth) &&
    !(c.providerType === 'tr' && !trStatus?.isActive)
  , [trStatus?.isActive, revolutReady])

  const handleSyncAll = () => {
    connections
      .filter(isBatchSyncable)
      .forEach(connection => {
        if (!syncingIds.has(connection.id) && !connection.running) {
          syncInPlace(connection)
        }
      })
  }

  // With only Finary rows and expired sessions in the list there is nothing for "Sync all" to
  // do, and an enabled button that quietly does nothing reads as a broken one.
  const hasBatchSyncable = connections.some(isBatchSyncable)

  const isSyncAll = connections.some(c => syncingIds.has(c.id) || c.running === true) && connections
    .filter(isBatchSyncable)
    .every(c => syncingIds.has(c.id) || c.running === true)

  // --- TR inline auth ---
  // Error-state semantics (see docs/features/trade-republic.md): an initiate
  // failure has no valid processId, so stay on the phone/PIN step and clear
  // pending state; a complete failure keeps the processId so the user can
  // retry the code without re-entering phone/PIN.
  function completeTrLogin(processId: string, tan?: string) {
    completeTrMutation.mutate(
      { processId, tan },
      {
        onSuccess: () => {
          resetTrAuth()
          // Query invalidation (status, accounts, dashboard) is handled by
          // useCompleteTrAuth itself; the background sync results arrive via
          // the existing refetch intervals.
        },
        onError: (err: unknown) => {
          setTrAuthError(formatTrAuthError(err, t))
          setTrTan('')
          // An in-app confirmation or a dead attempt cannot be retried: start over.
          if (tan === undefined || isTrAttemptOverError(err)) {
            setTrProcessId(null)
            setTrAuthStep('phone')
          }
        },
      },
    )
  }

  function handleTrInitiate(e: React.FormEvent) {
    e.preventDefault()
    const callbacks = {
      onSuccess: (data: TrAuthInitResponse) => {
        setTrProcessId(data.processId)
        setTrAuthError(null)
        if (data.flow === 'confirmInApp') {
          setTrCountdown(data.countdownInSeconds)
          setTrAuthStep('app')
          completeTrLogin(data.processId)
          return
        }
        setTrAuthenticator(data.flow === 'authenticator')
        setTrAuthStep('tan')
      },
      onError: (err: unknown) => {
        if (trReconnecting && isTrInvalidSessionStateError(err)) {
          // No phone stored server-side: fall back to the full phone + PIN form.
          setTrReconnectOff(true)
          setTrPin('')
          setTrAuthError(null)
        } else {
          setTrAuthError(formatTrAuthError(err, t))
        }
        setTrProcessId(null)
        setTrTan('')
        setTrAuthStep('phone')
      },
    }
    if (trReconnecting) reconnectTrMutation.mutate({ pin: trPin }, callbacks)
    else initiateTrMutation.mutate({ phoneNumber: trPhone, pin: trPin }, callbacks)
  }

  function handleTrComplete(e: React.FormEvent) {
    e.preventDefault()
    if (!trProcessId || trTan.length !== trCodeLength) return
    completeTrLogin(trProcessId, trTan)
  }

  function resetTrAuth() {
    setTrAuthStep('idle')
    setTrPhone('')
    setTrPin('')
    setTrTan('')
    setTrProcessId(null)
    setTrAuthError(null)
    setTrAuthenticator(false)
    setTrReconnectOff(false)
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col overflow-hidden sm:max-w-lg">
        <DialogHeader className="shrink-0">
          <DialogTitle>{t('sync.all.title')}</DialogTitle>
          <DialogDescription className="sr-only">
            {connections.length > 0 ? t('sync.all.lastSync') : t('sync.all.noConnections')}
          </DialogDescription>
        </DialogHeader>

        {isLoading ? (
          <div className="-mx-1 min-h-0 flex-1 space-y-3 overflow-y-auto px-1">
            {Array.from({ length: 3 }).map((_, i) => (
              <Card key={i} size="sm">
                <CardContent className="flex items-center justify-between">
                  <div className="space-y-2">
                    <Skeleton className="h-4 w-32" />
                    <Skeleton className="h-3 w-24" />
                  </div>
                  <Skeleton className="size-8" />
                </CardContent>
              </Card>
            ))}
          </div>
        ) : connections.length === 0 ? (
          <EmptyState
            title={t('sync.all.noConnections')}
            icon={<ArrowsClockwise className="size-12" />}
          />
        ) : (
          <div className="-mx-1 min-h-0 flex-1 space-y-2 overflow-y-auto px-1">
            {connections.map(connection => {
              const Icon = ProviderIcon[connection.providerType]
              const isSyncing = syncingIds.has(connection.id) || connection.running === true
              const rowError = rowErrors[connection.id]
              const failureCode = connection.failureCode
              const isTr = connection.providerType === 'tr'
              const isRevolut = connection.providerType === 'revolut'
              const revolutNeedsEnrolment = isRevolut && !revolutReady && revolutStatus?.webviewLoginSupported !== true
              const tab = ownTab(connection, revolutReady)
              const actionTitle = connection.retryStatus ? t('common.retry') : tab
                ? tab === 'finary'
                  ? t('sync.all.openFinary')
                  : tab === 'revolut'
                    ? t('sync.all.openRevolut')
                    : t('sync.all.reconnect')
                : isTr && !trStatus?.isActive
                  // handleSync opens the phone sign-in here instead of syncing.
                  ? `${t('sync.tr.connect')} ${connection.name}`
                  : t('sync.all.syncOne', { name: connection.name })
              return (
                <Card key={connection.id} size="sm">
                  <CardContent className="flex flex-col gap-0">
                    <div className="flex items-center justify-between">
                      <div className="flex min-w-0 items-center gap-3">
                        <Icon className="size-5 shrink-0 text-muted-foreground" />
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-sm font-medium">{connection.name}</span>
                            <Badge variant={statusVariant(connection.status)} className="text-xs">
                              {connection.status === 'SESSION_EXPIRED'
                                ? isTr
                                  ? t('sync.tr.noSession')
                                  : isRevolut
                                    ? t('sync.revolut.notConnected')
                                    : t('sync.all.sessionExpired')
                                : t(`sync.connectionStatus.${connection.status}`, { defaultValue: connection.status })}
                            </Badge>
                            {isTr && (
                              <Tooltip>
                                <TooltipTrigger asChild>
                                  <Info className="size-3.5 text-muted-foreground cursor-help" />
                                </TooltipTrigger>
                                <TooltipContent side="top" className="max-w-xs text-xs">
                                  {t('sync.all.trManualInfo')}
                                </TooltipContent>
                              </Tooltip>
                            )}
                            {revolutNeedsEnrolment && (
                              <Tooltip>
                                <TooltipTrigger asChild>
                                  <Info className="size-3.5 text-muted-foreground cursor-help" />
                                </TooltipTrigger>
                                <TooltipContent side="top" className="max-w-xs text-xs">
                                  {t('sync.all.revolutManualInfo')}
                                </TooltipContent>
                              </Tooltip>
                            )}
                          </div>
                          {connection.lastSyncedAt && (
                            <SyncTime
                              label={t(connection.syncSidecar || isTr ? 'sync.all.lastSuccess' : 'sync.all.lastSync')}
                              at={connection.lastSyncedAt}
                            />
                          )}
                          {connection.lastFailedAt && (
                            <SyncTime label={t('sync.failure.lastAttempt')} at={connection.lastFailedAt} />
                          )}
                          {connection.providerType === 'bank' && connection.status === 'NO_ACCOUNTS' && (
                            <p className="text-sm text-foreground">
                              {t('sync.banks.noAccountsError')}
                            </p>
                          )}
                        </div>
                      </div>
                      <div className="flex items-center gap-1">
                        {connection.providerType === 'bank' && (connection.status === 'FAILED' || connection.status === 'NO_ACCOUNTS') && connection.syncId !== undefined && (() => {
                          // Pending state scoped to THIS row — the mutation is shared,
                          // so isPending alone would spin every bank's button at once.
                          const isReconnecting =
                            (reconnectBankMutation.isPending && reconnectBankMutation.variables === connection.syncId) ||
                            reconnectingBankWindowId === connection.syncId
                          return (
                            <Button
                              size="icon-sm"
                              variant="ghost"
                              title={t('sync.banks.reconnect')}
                              aria-label={t('sync.banks.reconnect')}
                              disabled={isReconnecting || reconnectingBankWindowId !== null}
                              onClick={() => reconnectBankMutation.mutate(connection.syncId!, {
                                onSuccess: (data) => {
                                  clearRowErrorById(connection.id)
                                  if (!data.authLink) return
                                  if (!isHttpUrl(data.authLink)) {
                                    setRowErrors(prev => ({
                                      ...prev,
                                      [connection.id]: t('sync.banks.initiateError'),
                                    }))
                                    return
                                  }
                                  if (!shouldUseDesktopEnableBankingWindow(desktopMode)) {
                                    window.location.href = data.authLink
                                    return
                                  }
                                  setReconnectingBankWindowId(connection.syncId!)
                                  void openDesktopEnableBankingAuth(data.authLink)
                                    .then((outcome) => {
                                      if (outcome.status === 'callback') {
                                        onOpenChange(false)
                                        navigate(buildEnableBankingCallbackPath(outcome.query), { replace: true })
                                      }
                                    })
                                    .catch((err: unknown) => setRowErrors(prev => ({
                                      ...prev,
                                      [connection.id]: formatApiError(err, t, 'sync.banks.initiateError'),
                                    })))
                                    .finally(() => setReconnectingBankWindowId(null))
                                },
                                onError: (err: unknown) => setRowErrors(prev => ({
                                  ...prev,
                                  [connection.id]: formatApiError(err, t, 'sync.banks.initiateError'),
                                })),
                              })}
                            >
                              {isReconnecting
                                ? <CircleNotch className="size-4 animate-spin" />
                                : <ArrowSquareOut className="size-4" />}
                            </Button>
                          )
                        })()}
                        {!(connection.providerType === 'bank' && connection.status === 'NO_ACCOUNTS') && (
                          <Button
                            size="icon-sm"
                            variant="ghost"
                            disabled={isSyncing}
                            onClick={() => handleSync(connection)}
                            title={actionTitle}
                            aria-label={actionTitle}
                          >
                            {isSyncing ? (
                              <CircleNotch className="size-4 animate-spin" />
                            ) : tab ? (
                              <ArrowSquareOut className="size-4" />
                            ) : (
                              <ArrowsClockwise className="size-4" />
                            )}
                          </Button>
                        )}
                      </div>
                    </div>

                    {typeof rowError === 'string' ? (
                      <p className="mt-2 flex items-center gap-1.5 text-sm text-destructive">
                        <Warning className="size-3 shrink-0" />
                        {rowError}
                      </p>
                    ) : failureCode && !isSyncing && !(isTr && trAuthStep !== 'idle') && (
                      <ConnectorDiagnostic
                        key={failureCode}
                        code={failureCode}
                        statusUnavailable={!!connection.retryStatus}
                        reconnect={connection.needsReauth || (isTr && !trStatus?.isActive)}
                      />
                    )}

                    {/* TR inline auth form */}
                    {isTr && trAuthStep !== 'idle' && !trStatus?.isActive && (
                      <div className="mt-3 border-t pt-3">
                        <p className="mb-3 text-sm text-muted-foreground">
                          {t('sync.all.trSlowWarning')}
                        </p>
                        {trAuthError && (
                          <p className="mb-3 flex items-center gap-2 text-sm text-destructive">
                            <Warning className="size-3.5 shrink-0" />
                            {trAuthError}
                          </p>
                        )}
                        {trAuthStep === 'phone' && (
                          <form onSubmit={handleTrInitiate} className="space-y-3">
                            {trReconnecting ? (
                              <div className="space-y-1">
                                <p className="text-sm text-muted-foreground">
                                  <DeviceMobile className="size-3 inline-block mr-1" />
                                  {t('sync.tr.reconnectPhone')}
                                </p>
                                <p className="font-mono text-sm" data-testid="tr-modal-masked-phone">{trMaskedPhone}</p>
                              </div>
                            ) : (
                              <ConnectorField
                                id="tr-modal-phone" kind="phone" label={t('sync.tr.phone')} placeholder="+49..."
                                value={trPhone} onChange={setTrPhone}
                              />
                            )}
                            <ConnectorField
                              id="tr-modal-pin" kind="password" label={t('sync.tr.pin')} maxLength={TR_PIN_MAX_LENGTH}
                              value={trPin} onChange={setTrPin}
                            />
                            <div className="flex gap-2">
                              <ConnectorSubmit
                                busy={initiateTrMutation.isPending || reconnectTrMutation.isPending}
                                label={t('sync.tr.connect')} layout="compact"
                              />
                              <Button type="button" size="sm" variant="outline" onClick={resetTrAuth}>
                                {t('common.cancel')}
                              </Button>
                            </div>
                          </form>
                        )}
                        {trAuthStep === 'app' && (
                          <TrAppConfirmation countdownInSeconds={trCountdown} />
                        )}
                        {trAuthStep === 'tan' && (
                          <form onSubmit={handleTrComplete} className="space-y-3">
                            <ConnectorField
                              id="tr-modal-tan" kind="otp" label={trAuthenticator ? t('sync.tr.authenticatorCode') : t('sync.tr.tan')}
                              minLength={trCodeLength} maxLength={trCodeLength} value={trTan} onChange={setTrTan} autoFocus
                              hint={trAuthenticator ? t('sync.tr.authenticatorPrompt') : undefined}
                            />
                            <div className="flex gap-2">
                              <ConnectorSubmit
                                busy={completeTrMutation.isPending} disabled={trTan.length !== trCodeLength}
                                label={t('sync.tr.connect')} layout="compact"
                              />
                              <Button type="button" size="sm" variant="outline" onClick={resetTrAuth}>
                                {t('common.cancel')}
                              </Button>
                            </div>
                          </form>
                        )}
                      </div>
                    )}

                  </CardContent>
                </Card>
              )
            })}
          </div>
        )}

        {connections.length > 0 && (
          <DialogFooter className="shrink-0">
            <Button
              onClick={handleSyncAll}
              disabled={isSyncAll || isLoading || !hasBatchSyncable}
            >
              {isSyncAll ? (
                <>
                  <CircleNotch className="size-4 animate-spin" />
                  {t('sync.all.syncing')}
                </>
              ) : (
                <>
                  <ArrowsClockwise className="size-4" />
                  {t('sync.all.syncAll')}
                </>
              )}
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  )
}
