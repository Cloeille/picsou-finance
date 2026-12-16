import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { IbkrFlexGuide } from '@/components/sync/IbkrFlexGuide'
import { Hash, Key } from '@phosphor-icons/react'
import { ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit } from './ConnectorControls'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import { useIbkrStatus, useConnectIbkr, useSyncIbkr, useDisconnectIbkr } from '@/features/sync/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

interface IbkrPanelProps {
  onConnected?: () => void
}

export function IbkrPanel({ onConnected }: IbkrPanelProps = {}) {
  const { t } = useTranslation()

  const [token, setToken] = useState('')
  const [queryId, setQueryId] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false)

  const { data: status, isLoading: statusLoading } = useIbkrStatus()

  const isConnected = status?.connected ?? false
  const isError = status?.status === 'ERROR'

  const connectMutation = useConnectIbkr()
  const syncMutation = useSyncIbkr()
  const disconnectMutation = useDisconnectIbkr()

  function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    if (!token.trim() || !queryId.trim()) return
    connectMutation.mutate(
      { token: token.trim(), queryId: queryId.trim() },
      {
        onSuccess: () => {
          setToken('')
          setQueryId('')
          setError(null)
          onConnected?.()
        },
        onError: (err: unknown) => setError(extractErrorMessage(err, t('sync.ibkr.errors.connectFailed'))),
      },
    )
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  return (
    <div className="flex flex-col gap-6">
      {isConnected && status && (
        <ConnectorStatus
          connected
          activeLabel={t('sync.ibkr.connected')}
          attention={isError ? { label: t('sync.ibkr.statusError'), severity: 'error' } : undefined}
        >
          {status.maskedToken && <ConnectorNote>{status.maskedToken}</ConnectorNote>}
          <ConnectorNote>
            {status.lastSyncedAt
              ? `${t('common.labelColon', { label: t('sync.ibkr.lastSync') })} ${formatDateTime(status.lastSyncedAt)}`
              : t('sync.ibkr.neverSynced')}
          </ConnectorNote>
        </ConnectorStatus>
      )}

      {error && <ConnectorErrorCard message={error} />}

      {isConnected ? (
        <ConnectorSessionActions
          translationPrefix="sync.ibkr"
          syncing={syncMutation.isPending}
          disconnecting={disconnectMutation.isPending}
          disconnectLabel={t('sync.ibkr.disconnect')}
          onSync={() => syncMutation.mutate(undefined, {
            onSuccess: (accounts) => {
              setError(null)
              toast.success(t('sync.ibkr.syncedToast', { count: accounts.length }))
            },
            onError: (err: unknown) => setError(extractErrorMessage(err, t('sync.ibkr.errors.syncFailed'))),
          })}
          onDisconnect={() => setShowDisconnectConfirm(true)}
        />
      ) : (
        <form onSubmit={handleConnect} className="flex flex-col gap-4">
          <Text type="supporting" color="secondary">{t('sync.ibkr.setupHint')}</Text>
          <ConnectorField
            id="ibkr-token" kind="text" icon={Key} label={t('sync.ibkr.token')}
            placeholder={t('sync.ibkr.tokenPlaceholder')} value={token} onChange={setToken}
          />
          <ConnectorField
            id="ibkr-query" kind="text" icon={Hash} label={t('sync.ibkr.queryId')}
            placeholder={t('sync.ibkr.queryIdPlaceholder')} value={queryId} onChange={setQueryId}
          />
          <ConnectorSubmit
            busy={connectMutation.isPending} disabled={!token.trim() || !queryId.trim()}
            label={t('sync.ibkr.connect')}
          />
        </form>
      )}

      <IbkrFlexGuide />

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.ibkr.disconnect')}
        description={t('sync.ibkr.disconnectConfirm')}
        onConfirm={() => disconnectMutation.mutate(undefined, {
          onSuccess: () => {
            setShowDisconnectConfirm(false)
            setError(null)
          },
          onError: (err: unknown) => {
            setShowDisconnectConfirm(false)
            setError(extractErrorMessage(err, t('sync.ibkr.errors.disconnectFailed')))
          },
        })}
        loading={disconnectMutation.isPending}
      />
    </div>
  )
}
