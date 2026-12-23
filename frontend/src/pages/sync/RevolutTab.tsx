import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { Bank } from '@phosphor-icons/react'
import {
  useRevolutStatus,
  useForgetRevolut,
  useConfirmRevolutSync,
} from '@/features/sync/hooks'
import { isRevolutReady, revolutPhaseLabel } from '@/features/sync/revolut-phase'
import { useRevolutDiscovery, useRevolutWebview } from '@/features/sync/use-revolut-discovery'
import { RemoteLoginDialog } from '@/components/sync/RemoteLoginDialog'
import { ConnectorErrorCard } from '@/components/sync/ConnectorDiagnostic'
import {
  ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus, ConnectorWaiting,
} from '@/components/sync/ConnectorControls'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { formatApiError } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'

export function RevolutTab() {
  const { t } = useTranslation()
  // A success line once the auto-confirm below has saved the discovery; gone as soon as the
  // next sync starts.
  const [justSynced, setJustSynced] = useState(false)
  const [confirmingForget, setConfirmingForget] = useState(false)

  const { data: status, isLoading: statusLoading } = useRevolutStatus()
  const confirmSync = useConfirmRevolutSync()
  const forgetMutation = useForgetRevolut()

  const webviewSupported = status?.webviewLoginSupported === true
  const revolutReady = isRevolutReady(status)
  // Remote-browser installs never quick-sync, but a connected member must still be able to forget
  // the session and its browser profile.
  const canForget = revolutReady || status?.connected === true
  if (confirmingForget && !canForget && !forgetMutation.isPending) {
    setConfirmingForget(false)
  }

  // This tab is pure auto-sync — no selection step — so a successful discovery immediately
  // persists everything found: refreshes accounts already imported and auto-adds any new
  // pocket/vault.
  const { errorMsg, errorCode, setErrorMsg, isSyncing, progress, startPending, startDiscovery, attachDiscovery } =
    useRevolutDiscovery({
      onStart: () => setJustSynced(false),
      onFinished: (data) => {
        if (data && data.discovered.length > 0) {
          confirmSync.mutate(
            { selectedExternalIds: data.discovered.map((d) => d.externalId), remember: false, voluntary: false },
            {
              onSuccess: () => setJustSynced(true),
              onError: (err) => setErrorMsg(formatApiError(err, t), extractTypedErrorCode(err)),
            },
          )
        } else {
          setJustSynced(true)
        }
      },
    })

  const {
    webviewState,
    webviewInProgress,
    webviewStarting,
    webviewProcessId,
    webviewRemoteView,
    startWebview,
    cancelWebview,
  } =
    useRevolutWebview({
      onStart: () => {
        setErrorMsg(null)
        setJustSynced(false)
      },
      onSyncing: () => attachDiscovery(),
      onError: (msg, code) => setErrorMsg(msg, code),
    })

  // Once signed in (FETCHING) the accounts are read in the background: the member has nothing
  // left to do in the browser, so the fetching state replaces the remote view.
  const showRemoteView =
    webviewInProgress && webviewState !== 'FETCHING' && webviewRemoteView && webviewProcessId !== null

  // Covers the brief round-trip before the 202 response flips isSyncing to true, plus
  // the auto-confirm that follows discovery.
  const busy = isSyncing || startPending || confirmSync.isPending || webviewStarting || webviewInProgress

  function handleQuickSync() {
    startDiscovery({})
  }

  function handleForget() {
    setErrorMsg(null)
    setJustSynced(false)
    forgetMutation.mutate(undefined, {
      onSuccess: () => setConfirmingForget(false),
      onError: (err: unknown) => {
        setConfirmingForget(false)
        setErrorMsg(formatApiError(err, t), extractTypedErrorCode(err))
      },
    })
  }

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={revolutReady} activeLabel={t('sync.revolut.connected')}>
        {status?.lastSyncedAt && (
          <ConnectorNote>
            {t('common.labelColon', { label: t('sync.revolut.lastSync') })} {formatDateTime(status.lastSyncedAt)}
          </ConnectorNote>
        )}
        {justSynced && !busy && !errorMsg && <ConnectorNote tone="success">{t('sync.revolut.syncSuccess')}</ConnectorNote>}
      </ConnectorStatus>

      {errorMsg && (
        <ConnectorErrorCard message={errorMsg} code={errorCode} connectorId="revolut" onRetry={() => setErrorMsg(null)} />
      )}

      {showRemoteView && (
        <RemoteLoginDialog
          processId={webviewProcessId}
          wsPath="/api/revolut/webview/view"
          title={t('sync.revolut.webview.remoteWaiting')}
          onCancel={cancelWebview}
        />
      )}

      {/* The desktop sign-in window is open: Revolut waits on the member, Picsou on Revolut. */}
      {webviewInProgress && !showRemoteView && (
        <ConnectorWaiting
          title={webviewState === 'FETCHING' ? t('sync.revolut.webview.fetching') : t('sync.revolut.webview.waiting')}
          hint={webviewState === 'WAITING' ? t('sync.revolut.webview.waitingHint') : undefined}
          action={webviewState === 'WAITING' && (
            <Button label={t('common.cancel')} variant="secondary" size="sm" onClick={cancelWebview} />
          )}
        />
      )}

      {/* The discovery runs in the background: its phase (checking the session, signing in, the
          approval countdown, reading the accounts) rather than one spinner for all of it. */}
      {isSyncing && <ConnectorWaiting title={revolutPhaseLabel(t, progress.data)} />}

      {/* Discovery done: the refresh and any new pocket are saved, there is nothing to pick here. */}
      {confirmSync.isPending && <ConnectorWaiting title={t('sync.revolut.selection.importing')} />}

      {revolutReady && !webviewInProgress ? (
        <ConnectorSessionActions
          translationPrefix="sync.revolut" syncing={busy} disconnecting={busy || forgetMutation.isPending}
          disconnectLabel={t('sync.revolut.forget')} onSync={handleQuickSync} onDisconnect={() => setConfirmingForget(true)}
        >
          {webviewSupported && (
            <Button
              label={t('sync.revolut.webview.reconnect')}
              icon={<Icon icon={Bank} />}
              variant="secondary"
              isDisabled={busy}
              onClick={() => void startWebview()}
            />
          )}
        </ConnectorSessionActions>
      ) : webviewSupported && !webviewInProgress ? (
        <ConnectorSection>
          <Text color="secondary">{t('sync.revolut.webview.hint')}</Text>
          <div className="flex flex-wrap gap-2">
            <Button
              label={webviewStarting ? t('sync.revolut.syncing') : t('sync.revolut.webview.connect')}
              icon={<Icon icon={Bank} />}
              variant="primary"
              isLoading={webviewStarting}
              isDisabled={busy}
              onClick={() => void startWebview()}
            />
            {canForget && (
              <Button
                label={t('sync.revolut.forget')}
                variant="secondary"
                isDisabled={busy || forgetMutation.isPending}
                onClick={() => setConfirmingForget(true)}
              />
            )}
          </div>
        </ConnectorSection>
      ) : !webviewSupported ? (
        <ConnectorNote>{t('sync.revolut.unavailable')}</ConnectorNote>
      ) : null}

      <ConfirmDialog
        open={confirmingForget}
        onOpenChange={(open) => {
          if (!open && !forgetMutation.isPending) setConfirmingForget(false)
        }}
        title={t('sync.revolut.forget')}
        description={t('sync.disconnectSessionConfirm')}
        confirmLabel={t('sync.revolut.forget')}
        variant="destructive"
        loading={forgetMutation.isPending}
        onConfirm={handleForget}
      />
    </div>
  )
}
