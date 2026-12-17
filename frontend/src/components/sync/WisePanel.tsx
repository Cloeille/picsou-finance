import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit } from './ConnectorControls'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import {
  useWiseStatus,
  useConnectWise,
  useSyncWise,
  useDisconnectWise,
} from '@/features/sync/hooks'
import { extractErrorMessage, getErrorCode } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

const CREATE_TOKEN_URL = 'https://wise.com/your-account/integrations-and-tools/api-tokens'
const STATUS_ERROR = 'ERROR'
const STATUS_REAUTH_REQUIRED = 'REAUTH_REQUIRED'

/** Codes the Wise endpoints attach to the failures a member can act on. */
const ERROR_KEYS: Record<string, string> = {
  SESSION_EXPIRED: 'sync.wise.errors.tokenRefused',
  INVALID_TOKEN: 'sync.wise.errors.invalidToken',
  RATE_LIMITED: 'sync.wise.errors.rateLimited',
}

interface WisePanelProps {
  onConnected?: () => void
}

export function WisePanel({ onConnected }: WisePanelProps = {}) {
  const { t } = useTranslation()

  const [token, setToken] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [showDisconnectConfirm, setShowDisconnectConfirm] = useState(false)

  const { data: status, isLoading: statusLoading } = useWiseStatus()

  const isConnected = status?.connected ?? false
  const tokenRefused = status?.status === STATUS_REAUTH_REQUIRED
  const lastSyncFailed = status?.status === STATUS_ERROR

  const connectMutation = useConnectWise()
  const syncMutation = useSyncWise()
  const disconnectMutation = useDisconnectWise()

  function errorMessage(err: unknown, fallbackKey: string) {
    const key = ERROR_KEYS[getErrorCode(err) ?? '']
    return key ? t(key) : extractErrorMessage(err, t(fallbackKey))
  }

  async function handleConnect(e: React.FormEvent) {
    e.preventDefault()
    if (!token.trim()) return
    setError(null)
    try {
      const jars = await connectMutation.mutateAsync(token.trim())
      setToken('')
      toast.success(t('sync.wise.syncedToast', { count: jars.length }))
      onConnected?.()
    } catch (err: unknown) {
      setError(errorMessage(err, 'sync.wise.errors.connectFailed'))
    }
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  const tokenForm = (
    <form onSubmit={handleConnect} className="flex flex-col gap-4">
      <Text type="supporting" color="secondary">
        {t(tokenRefused ? 'sync.wise.replaceTokenHint' : 'sync.wise.setupHint')}{' '}
        <Link href={CREATE_TOKEN_URL} isExternalLink>{t('sync.wise.createToken')}</Link>
      </Text>
      <ConnectorField
        id="wise-token" kind="token" label={t('sync.wise.token')}
        placeholder={t('sync.wise.tokenPlaceholder')} value={token} onChange={setToken}
      />
      <ConnectorSubmit
        busy={connectMutation.isPending} disabled={!token.trim()}
        label={t(tokenRefused ? 'sync.wise.replaceToken' : 'sync.wise.connect')}
      />
    </form>
  )

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={isConnected}
        activeLabel={t('sync.wise.connected')}
        attention={!isConnected ? undefined
          : tokenRefused ? { label: t('sync.wise.statusTokenRefused'), severity: 'error' }
            : lastSyncFailed ? { label: t('sync.wise.statusError'), severity: 'error' } : undefined}
        scope={t('sync.wise.intro')}
      >
        {isConnected && status?.maskedToken && <ConnectorNote>{status.maskedToken}</ConnectorNote>}
        {isConnected && status && (
          <ConnectorNote>
            {status.lastSyncedAt
              ? `${t('common.labelColon', { label: t('sync.wise.lastSync') })} ${formatDateTime(status.lastSyncedAt)}`
              : t('sync.wise.neverSynced')}
          </ConnectorNote>
        )}
      </ConnectorStatus>

      {error && <ConnectorErrorCard message={error} />}

      {(!isConnected || tokenRefused) && tokenForm}

      {isConnected && (
        // A refused token keeps its connection: replacing it is the form's job, removing it this one.
        <ConnectorSessionActions
          translationPrefix="sync.wise"
          syncing={syncMutation.isPending}
          disconnecting={disconnectMutation.isPending}
          disconnectLabel={t('sync.wise.disconnect')}
          onSync={tokenRefused ? undefined : () => syncMutation.mutate(undefined, {
            onSuccess: (jars) => {
              setError(null)
              toast.success(t('sync.wise.syncedToast', { count: jars.length }))
            },
            onError: (err: unknown) => setError(errorMessage(err, 'sync.wise.errors.syncFailed')),
          })}
          onDisconnect={() => setShowDisconnectConfirm(true)}
        />
      )}

      <Text type="supporting" color="secondary">{t('sync.wise.scopeNote')}</Text>

      <ConfirmDialog
        open={showDisconnectConfirm}
        onOpenChange={setShowDisconnectConfirm}
        title={t('sync.wise.disconnect')}
        description={t('sync.wise.disconnectConfirm')}
        onConfirm={() => disconnectMutation.mutate(undefined, {
          onSuccess: () => {
            setShowDisconnectConfirm(false)
            setError(null)
          },
          onError: (err: unknown) => {
            setShowDisconnectConfirm(false)
            setError(extractErrorMessage(err, t('sync.wise.errors.disconnectFailed')))
          },
        })}
        loading={disconnectMutation.isPending}
      />
    </div>
  )
}
