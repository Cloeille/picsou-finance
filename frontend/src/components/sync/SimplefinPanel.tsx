import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit } from './ConnectorControls'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import {
  useSimplefinStatus,
  useConnectSimplefin,
  useSyncSimplefin,
  useDisconnectSimplefin,
} from '@/features/sync/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

const CREATE_TOKEN_URL = 'https://bridge.simplefin.org/simplefin/create'

interface SimplefinPanelProps {
  onConnected?: () => void
}

export function SimplefinPanel({ onConnected }: SimplefinPanelProps = {}) {
  const { t } = useTranslation()

  const [token, setToken] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false)

  const { data: status, isLoading: statusLoading } = useSimplefinStatus()

  const isConnected = status?.connected ?? false
  const isError = status?.status === 'ERROR'

  const connectMutation = useConnectSimplefin()
  const syncMutation = useSyncSimplefin()
  const disconnectMutation = useDisconnectSimplefin()

  async function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    if (!token.trim()) return
    setError(null)
    try {
      await connectMutation.mutateAsync(token.trim())
    } catch (err: unknown) {
      setError(extractErrorMessage(err, t('sync.simplefin.errors.connectFailed')))
      return
    }
    setToken('')
    try {
      const accounts = await syncMutation.mutateAsync()
      toast.success(t('sync.simplefin.syncedToast', { count: accounts.length }))
      onConnected?.()
    } catch (err: unknown) {
      // The token is already spent. Stay on the connected card so Sync can be retried.
      setError(extractErrorMessage(err, t('sync.simplefin.errors.syncFailed')))
    }
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  const connecting = connectMutation.isPending || syncMutation.isPending

  return (
    <div className="flex flex-col gap-6">
      {isConnected && status && (
        <ConnectorStatus
          connected
          activeLabel={t('sync.simplefin.connected')}
          attention={isError ? { label: t('sync.simplefin.statusError'), severity: 'error' } : undefined}
        >
          {status.maskedToken && <ConnectorNote>{status.maskedToken}</ConnectorNote>}
          <ConnectorNote>
            {status.lastSyncedAt
              ? `${t('common.labelColon', { label: t('sync.simplefin.lastSync') })} ${formatDateTime(status.lastSyncedAt)}`
              : t('sync.simplefin.neverSynced')}
          </ConnectorNote>
        </ConnectorStatus>
      )}

      {error && <ConnectorErrorCard message={error} />}

      {isConnected ? (
        <ConnectorSessionActions
          translationPrefix="sync.simplefin"
          syncing={syncMutation.isPending}
          disconnecting={disconnectMutation.isPending}
          disconnectLabel={t('sync.simplefin.disconnect')}
          onSync={() => syncMutation.mutate(undefined, {
            onSuccess: (accounts) => {
              setError(null)
              toast.success(t('sync.simplefin.syncedToast', { count: accounts.length }))
            },
            onError: (err: unknown) => setError(extractErrorMessage(err, t('sync.simplefin.errors.syncFailed'))),
          })}
          onDisconnect={() => setShowDisconnectConfirm(true)}
        />
      ) : (
        <form onSubmit={handleConnect} className="flex flex-col gap-4">
          <Text type="supporting" color="secondary">
            {t('sync.simplefin.setupHint')}{' '}
            <Link href={CREATE_TOKEN_URL} isExternalLink>{t('sync.simplefin.createToken')}</Link>
          </Text>
          <ConnectorField
            id="simplefin-token" kind="token" label={t('sync.simplefin.token')}
            placeholder={t('sync.simplefin.tokenPlaceholder')} value={token} onChange={setToken}
          />
          <ConnectorSubmit busy={connecting} disabled={!token.trim()} label={t('sync.simplefin.connect')} />
        </form>
      )}

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.simplefin.disconnect')}
        description={t('sync.simplefin.disconnectConfirm')}
        onConfirm={() => disconnectMutation.mutate(undefined, {
          onSuccess: () => {
            setShowDisconnectConfirm(false)
            setError(null)
          },
          onError: (err: unknown) => {
            setShowDisconnectConfirm(false)
            setError(extractErrorMessage(err, t('sync.simplefin.errors.disconnectFailed')))
          },
        })}
        loading={disconnectMutation.isPending}
      />
    </div>
  )
}
