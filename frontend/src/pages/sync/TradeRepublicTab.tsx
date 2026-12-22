import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { UploadSimple } from '@phosphor-icons/react'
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
import { ConnectorErrorCard } from '@/components/sync/ConnectorDiagnostic'
import { ConnectorNote, ConnectorSessionActions, ConnectorStatus } from '@/components/sync/ConnectorControls'
import { TradeRepublicLogin } from '@/components/sync/TradeRepublicLogin'

export function TradeRepublicTab() {
  const { t } = useTranslation()
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const { error, errorCode, errorStep, reportable, setError, setLocalError } = useConnectorError()

  const { data: sessionStatus, isLoading: statusLoading } = useTrSessionStatus()
  const { data: accounts } = useAccounts()
  const syncMutation = useSyncTradeRepublic()
  const importCsvMutation = useImportTrCsv()
  const logoutMutation = useClearTrSession()

  const isConnected = sessionStatus?.isActive ?? false
  if (confirmingDisconnect && !isConnected && !logoutMutation.isPending) {
    setConfirmingDisconnect(false)
  }
  const syncStatus = sessionStatus?.syncStatus ?? 'IDLE'
  const isSyncing = syncStatus === 'QUEUED' || syncStatus === 'RUNNING'
  const requestingSync = syncMutation.isPending || isSyncing
  const backgroundError = syncStatus === 'FAILED'
    ? (trErrorMessage(t, sessionStatus?.lastSyncError) ?? t('sync.tr.errors.serverError'))
    : null
  const visibleError = error ?? backgroundError
  const canReportError = error ? reportable : Boolean(backgroundError)
  const visibleErrorCode = error ? errorCode : backgroundError ? (sessionStatus?.lastSyncError ?? null) : null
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
    logoutMutation.mutate(undefined, {
      onSuccess: () => setConfirmingDisconnect(false),
      onError: (err: unknown) => {
        setConfirmingDisconnect(false)
        setError(formatTrAuthError(err, t), extractTypedErrorCode(err), 'disconnect')
      },
    })
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={isConnected} activeLabel={t('sync.tr.sessionActive')}>
        {isSyncing && <ConnectorNote>{syncStatus === 'QUEUED' ? t('sync.tr.queued') : t('sync.tr.syncing')}</ConnectorNote>}
        {syncStatus === 'SUCCESS' && sessionStatus?.lastSyncCompletedAt && (
          <ConnectorNote tone="success">{t('sync.tr.syncSuccess')}</ConnectorNote>
        )}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError} code={visibleErrorCode} step={error ? errorStep : 'sync'}
          connectorId={canReportError ? 'trade-republic' : undefined}
          onRetry={error ? () => setError(null) : undefined}
        />
      )}

      {isConnected && (
        <ConnectorSessionActions
          translationPrefix="sync.tr" syncing={requestingSync} disconnecting={logoutMutation.isPending}
          onSync={handleSync} onDisconnect={() => setConfirmingDisconnect(true)}
        >
          <Button
            label={t('sync.tr.importCsv')}
            icon={<Icon icon={UploadSimple} />}
            variant="secondary"
            isLoading={importCsvMutation.isPending}
            onClick={() => fileInputRef.current?.click()}
          />
          <input ref={fileInputRef} type="file" accept=".csv" className="hidden" onChange={handleCsvChange} />
        </ConnectorSessionActions>
      )}

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logoutMutation.isPending) setConfirmingDisconnect(false)
        }}
        title={t('sync.tr.clearSession')}
        description={t('sync.disconnectSessionConfirm')}
        confirmLabel={t('sync.tr.clearSession')}
        variant="destructive"
        loading={logoutMutation.isPending}
        onConfirm={handleClear}
      />

      {staleAccounts && !visibleError && (
        <Text type="supporting" color="secondary">{t('sync.tr.staleAccounts')}</Text>
      )}

      {!isConnected && <TradeRepublicLogin variant="page" maskedPhone={sessionStatus?.maskedPhone ?? null} />}
    </div>
  )
}
