import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ArrowsClockwise, SignOut, Warning, CircleNotch, EnvelopeSimple, LockSimple } from '@phosphor-icons/react'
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
    return <p className="text-sm text-muted-foreground">{t('common.loading')}</p>
  }
  if (!status && statusError) {
    return (
      <div role="alert" className="space-y-2">
        <p>{formatYomoniError(statusError, t, 'sync.yomoni.errors.statusFailed')}</p>
        <Button variant="outline" onClick={() => void refetch()}>{t('common.retry')}</Button>
      </div>
    )
  }

  const loginForm = (
    <form onSubmit={handleConnect} className="mx-auto max-w-lg space-y-4">
      <p className="text-sm text-muted-foreground">
        {t(needsReauth ? 'sync.yomoni.reauthHint' : 'sync.yomoni.setupHint')}
      </p>
      <Card size="sm">
        <CardContent className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="yomoni-email">
              <EnvelopeSimple className="mr-1 inline-block size-4" />
              {t('sync.yomoni.email')}
            </Label>
            <Input
              id="yomoni-email"
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder={t('sync.yomoni.emailPlaceholder')}
              autoComplete="username"
              required
            />
          </div>
          <div className="space-y-2">
            <Label htmlFor="yomoni-password">
              <LockSimple className="mr-1 inline-block size-4" />
              {t('sync.yomoni.password')}
            </Label>
            <Input
              id="yomoni-password"
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="current-password"
              required
            />
          </div>
          <Button
            type="submit"
            disabled={connectMutation.isPending || !email.trim() || !password}
            className="w-full"
          >
            {connectMutation.isPending && <CircleNotch className="size-4 animate-spin" />}
            {t(needsReauth ? 'sync.yomoni.reconnect' : 'sync.yomoni.connect')}
          </Button>
        </CardContent>
      </Card>
    </form>
  )

  const disconnectButton = (
    <Button
      variant="destructive"
      onClick={() => setShowDisconnectConfirm(true)}
      disabled={disconnectMutation.isPending}
    >
      <SignOut className="size-4" />
      {t('sync.yomoni.disconnect')}
    </Button>
  )

  return (
    <div className="space-y-6">
      <p className="mx-auto max-w-lg text-sm text-muted-foreground">{t('sync.yomoni.intro')}</p>

      {isConnected && status && (
        <Card size="sm">
          <CardContent className="flex items-center justify-between">
            <div className="flex flex-wrap items-center gap-3">
              {needsReauth ? (
                <Badge className="bg-destructive/10 text-destructive">{t('sync.yomoni.statusReauth')}</Badge>
              ) : lastSyncFailed ? (
                <Badge className="bg-destructive/10 text-destructive">{t('sync.yomoni.statusError')}</Badge>
              ) : (
                <Badge className="bg-emerald-500/10 text-emerald-700 dark:text-emerald-400">
                  {t('sync.yomoni.connected')}
                </Badge>
              )}
              {status.lastSyncedAt ? (
                <span className="text-xs text-muted-foreground">
                  {t('common.labelColon', { label: t('sync.yomoni.lastSync') })} {formatDateTime(status.lastSyncedAt)}
                </span>
              ) : (
                <span className="text-xs text-muted-foreground">{t('sync.yomoni.neverSynced')}</span>
              )}
            </div>
          </CardContent>
        </Card>
      )}

      {error && (
        <Card size="sm" className="border-destructive/30">
          <CardContent className="flex items-center gap-3">
            <Warning className="size-5 shrink-0 text-destructive" />
            <p className="flex-1 text-sm text-destructive">{error}</p>
          </CardContent>
        </Card>
      )}

      {isConnected && !needsReauth && (
        <div className="flex flex-wrap gap-3">
          <Button
            onClick={() => syncMutation.mutate(undefined, {
              onSuccess: (result) => {
                setError(null)
                toast.success(t('sync.yomoni.syncedToast', { count: result.contracts }))
              },
              onError: (err: unknown) => setError(formatYomoniError(err, t, 'sync.yomoni.errors.syncFailed')),
            })}
            disabled={syncMutation.isPending}
          >
            {syncMutation.isPending ? (
              <>
                <CircleNotch className="size-4 animate-spin" />
                {t('sync.yomoni.syncing')}
              </>
            ) : (
              <>
                <ArrowsClockwise className="size-4" />
                {t('sync.yomoni.sync')}
              </>
            )}
          </Button>
          {disconnectButton}
        </div>
      )}

      {(!isConnected || needsReauth) && loginForm}

      {isConnected && needsReauth && <div className="mx-auto flex max-w-lg">{disconnectButton}</div>}

      <p className="mx-auto max-w-lg text-sm text-muted-foreground">{t('sync.yomoni.scopeNote')}</p>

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
