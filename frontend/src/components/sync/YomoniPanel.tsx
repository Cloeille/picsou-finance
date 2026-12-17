import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit } from './ConnectorControls'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import {
  useYomoniStatus,
  useConnectYomoni,
  useSyncYomoni,
  useDisconnectYomoni,
} from '@/features/sync/hooks'
import { formatYomoniError } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

const STATUS_ERROR = 'ERROR'
const STATUS_REAUTH_REQUIRED = 'REAUTH_REQUIRED'

interface YomoniPanelProps {
  onConnected?: () => void
}

export function YomoniPanel({ onConnected }: YomoniPanelProps = {}) {
  const { t } = useTranslation()

  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false)

  const { data: status, isLoading: statusLoading, error: statusError, refetch } = useYomoniStatus()

  const isConnected = status?.connected ?? false
  const needsReauth = status?.status === STATUS_REAUTH_REQUIRED
  const lastSyncFailed = status?.status === STATUS_ERROR

  const connectMutation = useConnectYomoni()
  const syncMutation = useSyncYomoni()
  const disconnectMutation = useDisconnectYomoni()

  function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    if (!email.trim() || !password) return
    setError(null)
    connectMutation.mutate({ username: email.trim(), password }, {
      onSuccess: (result) => {
        setPassword('')
        toast.success(t('sync.yomoni.syncedToast', { count: result.contracts }))
        onConnected?.()
      },
      onError: (err) => setError(formatYomoniError(err, t, 'sync.yomoni.errors.connectFailed')),
    })
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }
  if (!status && statusError) {
    return (
      <ConnectorErrorCard
        message={formatYomoniError(statusError, t, 'sync.yomoni.errors.statusFailed')}
        onRetry={() => void refetch()}
      />
    )
  }

  const loginForm = (
    <form onSubmit={handleConnect} className="flex flex-col gap-4">
      <Text type="supporting" color="secondary">
        {t(needsReauth ? 'sync.yomoni.reauthHint' : 'sync.yomoni.setupHint')}
      </Text>
      <ConnectorField
        id="yomoni-email" kind="email" label={t('sync.yomoni.email')}
        placeholder={t('sync.yomoni.emailPlaceholder')} value={email} onChange={setEmail}
      />
      <ConnectorField
        id="yomoni-password" kind="password" label={t('sync.yomoni.password')}
        value={password} onChange={setPassword}
      />
      <ConnectorSubmit
        busy={connectMutation.isPending} disabled={!email.trim() || !password}
        label={t(needsReauth ? 'sync.yomoni.reconnect' : 'sync.yomoni.connect')}
      />
    </form>
  )

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={isConnected}
        activeLabel={t('sync.yomoni.connected')}
        attention={!isConnected ? undefined
          : needsReauth ? { label: t('sync.yomoni.statusReauth'), severity: 'warning' }
            : lastSyncFailed ? { label: t('sync.yomoni.statusError'), severity: 'error' } : undefined}
        scope={t('sync.yomoni.intro')}
      >
        {isConnected && status && (
          <ConnectorNote>
            {status.lastSyncedAt
              ? `${t('common.labelColon', { label: t('sync.yomoni.lastSync') })} ${formatDateTime(status.lastSyncedAt)}`
              : t('sync.yomoni.neverSynced')}
          </ConnectorNote>
        )}
      </ConnectorStatus>

      {error && <ConnectorErrorCard message={error} />}

      {(!isConnected || needsReauth) && loginForm}

      {isConnected && (
        // Signing in again is the form's job; removing the connection stays possible meanwhile.
        <ConnectorSessionActions
          translationPrefix="sync.yomoni"
          syncing={syncMutation.isPending}
          disconnecting={disconnectMutation.isPending}
          disconnectLabel={t('sync.yomoni.disconnect')}
          onSync={needsReauth ? undefined : () => syncMutation.mutate(undefined, {
            onSuccess: (result) => {
              setError(null)
              toast.success(t('sync.yomoni.syncedToast', { count: result.contracts }))
            },
            onError: (err: unknown) => setError(formatYomoniError(err, t, 'sync.yomoni.errors.syncFailed')),
          })}
          onDisconnect={() => setShowDisconnectConfirm(true)}
        />
      )}

      <Text type="supporting" color="secondary">{t('sync.yomoni.scopeNote')}</Text>

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.yomoni.disconnect')}
        description={t('sync.yomoni.disconnectConfirm')}
        onConfirm={() => disconnectMutation.mutate(undefined, {
          onSuccess: () => {
            setShowDisconnectConfirm(false)
            setError(null)
          },
          onError: (err: unknown) => {
            setShowDisconnectConfirm(false)
            setError(formatYomoniError(err, t, 'sync.yomoni.errors.disconnectFailed'))
          },
        })}
        loading={disconnectMutation.isPending}
      />
    </div>
  )
}
