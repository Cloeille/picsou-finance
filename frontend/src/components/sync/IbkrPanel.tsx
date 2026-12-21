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
import { extractErrorMessage, getErrorCode } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

/** IBKR refused the Flex token (expired, revoked or mistyped): only a new one clears it. */
const STATUS_REAUTH_REQUIRED = 'REAUTH_REQUIRED'
const SESSION_EXPIRED = 'SESSION_EXPIRED'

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
  const tokenRefused = status?.status === STATUS_REAUTH_REQUIRED

  const connectMutation = useConnectIbkr()
  const syncMutation = useSyncIbkr()
  const disconnectMutation = useDisconnectIbkr()
  const changingConnection = connectMutation.isPending || disconnectMutation.isPending

  function errorMessage(err: unknown, fallbackKey: string) {
    return getErrorCode(err) === SESSION_EXPIRED
      ? t('sync.ibkr.errors.tokenRefused')
      : extractErrorMessage(err, t(fallbackKey))
  }

  function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    // A removal still in flight would delete the token stored meanwhile, or come after it.
    if (!token.trim() || !queryId.trim() || changingConnection) return
    connectMutation.mutate(
      { token: token.trim(), queryId: queryId.trim() },
      {
        onSuccess: () => {
          setToken('')
          setQueryId('')
          setError(null)
          onConnected?.()
        },
        onError: (err: unknown) => setError(errorMessage(err, 'sync.ibkr.errors.connectFailed')),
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
          attention={tokenRefused ? { label: t('sync.ibkr.statusTokenRefused'), severity: 'error' }
            : isError ? { label: t('sync.ibkr.statusError'), severity: 'error' } : undefined}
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

      {(!isConnected || tokenRefused) && (
        <form onSubmit={handleConnect} className="flex flex-col gap-4">
          <Text type="supporting" color="secondary">{t(tokenRefused ? 'sync.ibkr.replaceTokenHint' : 'sync.ibkr.setupHint')}</Text>
          <ConnectorField
            id="ibkr-token" kind="text" icon={Key} label={t('sync.ibkr.token')}
            placeholder={t('sync.ibkr.tokenPlaceholder')} value={token} onChange={setToken}
          />
          <ConnectorField
            id="ibkr-query" kind="text" icon={Hash} label={t('sync.ibkr.queryId')}
            placeholder={t('sync.ibkr.queryIdPlaceholder')} value={queryId} onChange={setQueryId}
          />
          <ConnectorSubmit
            busy={changingConnection}
            label={t(tokenRefused ? 'sync.ibkr.replaceToken' : 'sync.ibkr.connect')}
          />
        </form>
      )}

      {isConnected && (
        // A refused token keeps its connection: replacing it is the form's job, removing it this one.
        <ConnectorSessionActions
          translationPrefix="sync.ibkr"
          syncing={syncMutation.isPending}
          // A replacement still in flight would store the connection again after its removal.
          disconnecting={changingConnection}
          disconnectLabel={t('sync.ibkr.disconnect')}
          onSync={tokenRefused ? undefined : () => syncMutation.mutate(undefined, {
            onSuccess: (accounts) => {
              setError(null)
              toast.success(t('sync.ibkr.syncedToast', { count: accounts.length }))
            },
            onError: (err: unknown) => setError(errorMessage(err, 'sync.ibkr.errors.syncFailed')),
          })}
          onDisconnect={() => { if (!connectMutation.isPending) setShowDisconnectConfirm(true) }}
        />
      )}

      <IbkrFlexGuide />

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.ibkr.disconnect')}
        description={t('sync.ibkr.disconnectConfirm')}
        onConfirm={() => !connectMutation.isPending && disconnectMutation.mutate(undefined, {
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
