import { useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import {
  Warning,
  ArrowsClockwise,
  UploadSimple,
  SignOut,
} from '@phosphor-icons/react'
import {
  useClearTrSession,
  useImportTrCsv,
  useSyncTradeRepublic,
  useTrSessionStatus,
} from '@/features/sync/hooks'
import { useAccounts } from '@/features/accounts/hooks'
import { useConnectorError } from '@/features/sync/use-connector-error'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { formatTrAuthError, trErrorMessage } from '@/lib/errors'
import { ReportConnectorIssueButton } from '@/components/sync/ReportConnectorIssueButton'
import { TradeRepublicLogin } from '@/components/sync/TradeRepublicLogin'

export function TradeRepublicTab() {
  const { t } = useTranslation()
  const fileInputRef = useRef<HTMLInputElement>(null)
  const { error, errorCode, errorStep, reportable, setError, setLocalError } = useConnectorError()

  const { data: sessionStatus, isLoading: statusLoading } = useTrSessionStatus()
  const { data: accounts } = useAccounts()
  const syncMutation = useSyncTradeRepublic()
  const importCsvMutation = useImportTrCsv()
  const logoutMutation = useClearTrSession()

  const isConnected = sessionStatus?.isActive ?? false
  const syncStatus = sessionStatus?.syncStatus ?? 'IDLE'
  const isSyncing = syncStatus === 'QUEUED' || syncStatus === 'RUNNING'
  const requestingSync = syncMutation.isPending || isSyncing
  const backgroundError = syncStatus === 'FAILED'
    ? (trErrorMessage(t, sessionStatus?.lastSyncError) ?? t('sync.tr.errors.serverError'))
    : null
  const visibleError = error ?? backgroundError
  const canReportError = error ? reportable : Boolean(backgroundError)
  const visibleErrorCode = error ? errorCode : backgroundError ? (sessionStatus?.lastSyncError ?? null) : null
  const visibleErrorStep = error ? errorStep : backgroundError ? 'sync' : null
  // Accounts a past session imported stop updating once it is gone (an expiry, a disconnect, or
  // the upgrade that dropped the old sessions): say so, the daily sync skips them silently.
  // CSV imports (tr_csv_*) never had a session, so they say nothing.
  const staleAccounts = !isConnected && (accounts ?? []).some(
    account => account.provider === 'Trade Republic' && !account.isManual
      && !account.externalAccountId?.startsWith('tr_csv_'),
  )

  function handleCsvChange(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0]
    if (!file) return
    setError(null)
    importCsvMutation.mutate(file, {
      onSuccess: () => {
        if (fileInputRef.current) fileInputRef.current.value = ''
      },
      onError: (err: unknown) => setLocalError(formatTrAuthError(err, t)),
    })
  }

  function handleSync() {
    setError(null)
    syncMutation.mutate(undefined, { onError: (err: unknown) => setError(formatTrAuthError(err, t), extractTypedErrorCode(err), 'sync') })
  }

  function handleClear() {
    setError(null)
    logoutMutation.mutate(undefined, { onError: (err: unknown) => setError(formatTrAuthError(err, t), extractTypedErrorCode(err), 'disconnect') })
  }

  if (statusLoading) {
    return <p className="text-sm text-muted-foreground">{t('common.loading')}</p>
  }

  return (
    <div className="space-y-6">
      {/* Session status card */}
      <Card size="sm">
        <CardContent>
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-3">
              {isConnected ? (
                <Badge className="bg-green-500/10 text-green-600 dark:text-green-400">
                  {t('sync.tr.sessionActive')}
                </Badge>
              ) : (
                <Badge variant="outline">
                  {t('sync.tr.noSession')}
                </Badge>
              )}
            </div>
          </div>
          {isSyncing && (
            <p className="mt-2 text-sm text-muted-foreground">
              {syncStatus === 'QUEUED' ? t('sync.tr.queued') : t('sync.tr.syncing')}
            </p>
          )}
          {syncStatus === 'SUCCESS' && sessionStatus?.lastSyncCompletedAt && (
            <p className="mt-2 text-sm text-emerald-600 dark:text-emerald-400">
              {t('sync.tr.syncSuccess')}
            </p>
          )}
        </CardContent>
      </Card>

      {visibleError && (
        <Card size="sm" className="border-destructive/30">
          <CardContent className="flex flex-wrap items-center gap-3">
            <Warning className="size-5 shrink-0 text-destructive" />
            <p className="min-w-0 flex-1 text-sm text-destructive">{visibleError}</p>
            {canReportError && (
              <ReportConnectorIssueButton
                connectorId="trade-republic"
                errorCode={visibleErrorCode}
                step={visibleErrorStep}
              />
            )}
            {error && (
              <Button size="sm" variant="outline" onClick={() => setError(null)}>
                {t('common.retry')}
              </Button>
            )}
          </CardContent>
        </Card>
      )}

      {/* Connected controls */}
      {isConnected && (
        <div className="flex flex-wrap gap-3">
          <Button onClick={handleSync} disabled={requestingSync}>
            <ArrowsClockwise className={requestingSync ? 'animate-spin' : undefined} />
            {requestingSync ? t('sync.tr.syncing') : t('sync.tr.sync')}
          </Button>

          <Button variant="outline" onClick={() => fileInputRef.current?.click()} disabled={importCsvMutation.isPending}>
            <UploadSimple />
            {t('sync.tr.importCsv')}
          </Button>

          <Button variant="destructive" onClick={handleClear} disabled={logoutMutation.isPending}>
            <SignOut />
            {t('sync.tr.clearSession')}
          </Button>

          <input
            ref={fileInputRef}
            type="file"
            accept=".csv"
            className="hidden"
            onChange={handleCsvChange}
          />
        </div>
      )}

      {staleAccounts && !visibleError && (
        <p className="text-sm text-muted-foreground">{t('sync.tr.staleAccounts')}</p>
      )}

      {!isConnected && <TradeRepublicLogin variant="page" maskedPhone={sessionStatus?.maskedPhone ?? null} />}
    </div>
  )
}
