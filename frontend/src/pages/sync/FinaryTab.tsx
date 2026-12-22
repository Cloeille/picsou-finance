import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { getErrorStatus, getErrorDetail } from '@/lib/errors'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { formatDate } from '@/lib/utils'
import {
  FinaryLoginForm,
  FinaryMappingStep,
  FinaryResultStep,
  FinaryStepIndicator,
  FinaryTotpForm,
  FinaryUploadZone,
} from '@/components/sync/FinaryImportSteps'
import { ConnectorErrorCard } from '@/components/sync/ConnectorDiagnostic'
import {
  ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus,
} from '@/components/sync/ConnectorControls'
import {
  useFinaryConnectionStatus,
  useFinaryLogin,
  useFinaryDeleteSession,
  useFinaryAutoSync,
} from '@/features/sync/hooks'
import { useFinaryImport } from '@/features/sync/use-finary-import'
import type { FinaryAutoSyncResponse } from '@/types/api'

export function FinaryTab() {
  const { t } = useTranslation()
  const queryClient = useQueryClient()

  const { data: connectionStatus, isLoading: statusLoading } = useFinaryConnectionStatus()
  const loginMutation = useFinaryLogin()
  const deleteMutation = useFinaryDeleteSession()
  const autoSyncMutation = useFinaryAutoSync()

  const isConnected = connectionStatus?.connected ?? false
  const isTotpRequired = connectionStatus?.status === 'TOTP_REQUIRED'

  const wizard = useFinaryImport({
    errorMessage: getFinaryError,
    onImported: () => {
      queryClient.invalidateQueries({ queryKey: ['accounts'] })
      queryClient.invalidateQueries({ queryKey: ['dashboard'] })
    },
  })
  const { step, previewData, mappings, importResult, loading, error, totpRequired, totpCode } = wizard

  // Delete confirmation
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)

  // ----- Login -----

  function handleLogin(credentials: { email: string; password: string }) {
    wizard.setLoading(true)
    wizard.setError(null)
    loginMutation.mutate(credentials, {
      onSuccess: () => {
        wizard.setLoading(false)
        // Now trigger preview with stored credentials
        wizard.previewApiSync()
      },
      onError: (err: unknown) => {
        // Login signs in to Finary first: wrong credentials are refused here and nothing is stored.
        wizard.setLoading(false)
        wizard.setError(getFinaryError(err))
      },
    })
  }

  // ----- Auto-sync (primary path when connected) -----

  function handleAutoSync() {
    wizard.setLoading(true)
    wizard.setError(null)
    autoSyncMutation.mutate(undefined, {
      onSuccess: (data: FinaryAutoSyncResponse) => {
        wizard.setLoading(false)
        if (data.status === 'OK') {
          toast.success(t('sync.finary.accountsSyncedToast', { count: data.accountsSynced }))
        } else if (data.status === 'NEEDS_MAPPING') {
          wizard.previewApiSync()
        } else if (data.status === 'TOTP_REQUIRED') {
          wizard.setTotpRequired(true)
        } else {
          wizard.setError(t('sync.finary.notConnected'))
        }
      },
      onError: (err: unknown) => {
        wizard.setLoading(false)
        wizard.setError(getFinaryError(err))
      },
    })
  }

  function handleDelete() {
    deleteMutation.mutate(undefined, {
      onSuccess: () => setShowDeleteConfirm(false),
    })
  }

  function getFinaryError(err: unknown): string {
    const status = getErrorStatus(err)
    if (status === 502) return t('sync.finary.serviceUnavailable')
    const detail = getErrorDetail(err)
    if (detail) return detail
    return t('sync.finary.syncFailed')
  }

  // ----- Render -----

  if (statusLoading) {
    return <Text type="supporting" color="secondary">{t('common.loading')}</Text>
  }

  return (
    <div className="flex flex-col gap-6">
      {isConnected && connectionStatus && step === 1 && (
        <ConnectorStatus
          connected
          activeLabel={t('sync.finary.connected')}
          attention={isTotpRequired ? { label: t('sync.finary.totpRequired'), severity: 'warning' } : undefined}
        >
          {connectionStatus.maskedEmail && <ConnectorNote>{connectionStatus.maskedEmail}</ConnectorNote>}
          <ConnectorNote>
            {t('common.labelColon', { label: t('sync.finary.lastSync') })}{' '}
            {connectionStatus.lastSyncedAt ? formatDate(connectionStatus.lastSyncedAt) : t('sync.finary.neverSynced')}
          </ConnectorNote>
        </ConnectorStatus>
      )}

      {error && <ConnectorErrorCard message={error} onRetry={() => wizard.setError(null)} />}

      {(step === 2 || step === 3) && <FinaryStepIndicator step={step} variant="page" />}

      {step === 1 && (
        <ConnectorSection>
          {!isConnected ? (
            <FinaryLoginForm busy={loading} onLogin={handleLogin} />
          ) : (
            <>
              {/* While Finary waits for a code, Validate is the sync: a second Sync button
                  would only be turned back with the same request for a code. */}
              {(totpRequired || isTotpRequired) && (
                <FinaryTotpForm
                  code={totpCode}
                  busy={loading}
                  onCodeChange={wizard.setTotpCode}
                  onSubmit={wizard.syncWithTotp}
                  autoFocus={totpRequired}
                />
              )}
              <ConnectorSessionActions
                translationPrefix="sync.finary"
                syncing={loading}
                disconnecting={deleteMutation.isPending}
                disconnectLabel={t('sync.finary.deleteConnection')}
                onSync={totpRequired || isTotpRequired ? undefined : handleAutoSync}
                onDisconnect={() => setShowDeleteConfirm(true)}
              />
            </>
          )}

          <FinaryUploadZone onFile={wizard.uploadFile} disabled={loading} />
        </ConnectorSection>
      )}

      {step === 2 && previewData && (
        <FinaryMappingStep
          variant="page"
          preview={previewData}
          mappings={mappings}
          loading={loading}
          hasSkipAll={wizard.hasSkipAll}
          hasIncomplete={wizard.hasIncomplete}
          onBack={wizard.backToStart}
          onImport={wizard.importMapped}
          onActionChange={wizard.setMappingAction}
          onTargetChange={(index, id) => wizard.updateMapping(index, { targetAccountId: id })}
          onNewAccountField={wizard.updateNewAccountField}
        />
      )}

      {step === 3 && importResult && (
        <FinaryResultStep variant="page" result={importResult} onDone={wizard.reset} />
      )}

      <ConfirmDialog
        open={showDeleteConfirm}
        onOpenChange={setShowDeleteConfirm}
        title={t('sync.finary.deleteConnection')}
        description={t('sync.finary.deleteConnectionConfirm')}
        confirmLabel={t('sync.finary.deleteConnection')}
        variant="destructive"
        onConfirm={handleDelete}
        loading={deleteMutation.isPending}
      />
    </div>
  )
}
