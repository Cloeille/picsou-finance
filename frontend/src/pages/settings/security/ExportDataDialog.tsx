import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { DownloadSimple } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useExportData } from '@/features/export/hooks'
import { useMfaStatus } from '@/features/mfa/hooks'
import { formatSsoApiError } from '@/features/sso/errors'
import { useSignInMethods } from '@/features/sso/hooks'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'
import { ReauthPanel } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'
import { CodeField, PasswordField } from '@/components/shared/AuthFields'

/**
 * GDPR self-service data export. Asks the user for re-auth (TOTP if 2FA is
 * on, current password otherwise) and an opt-in toggle for the historical
 * balance snapshots (off by default — they can dwarf the rest of the
 * archive). A password-less account confirms through the IdP instead
 * (ReauthPanel), and the resulting proof cookie authorizes the export.
 * The desktop app without its password lock first asks for nothing: the
 * account it signs in itself has no password to type, and the backend
 * accepts the app's own window for it. Any other account is refused there,
 * and the dialog then asks for its credentials.
 *
 * On success the browser starts downloading a ZIP and the dialog closes.
 * Each opening starts from empty fields (SecurityDialog).
 */
export function ExportDataDialog({
  open,
  onOpenChange,
  resumed = false,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Mounted on the way back from the IdP re-authentication (`resume=export`): skip the confirmation. */
  resumed?: boolean
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <ExportDataForm resumed={resumed} close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function ExportDataForm({ resumed, close }: { resumed: boolean; close: () => void }) {
  const { t } = useTranslation()
  const { data: mfaStatus } = useMfaStatus()
  const signInMethods = useSignInMethods()
  const exportMutation = useExportData()

  const [password, setPassword] = useState('')
  const [totpCode, setTotpCode] = useState('')
  const [includeBalanceSnapshots, setIncludeBalanceSnapshots] = useState(false)
  const snapshotsHintId = useId()
  const [error, setError] = useState<string | null>(null)
  const [reauthConfirmed, setReauthConfirmed] = useState(resumed)
  const [reauthExpired, setReauthExpired] = useState(false)
  const passwordless = signInMethods.data?.hasPassword === false
  const desktopUnlocked = useAppStore((s) => s.desktopMode && !s.desktopLockEnabled)
  const [windowRefused, setWindowRefused] = useState(false)
  const asksCredentials = !passwordless && !(desktopUnlocked && !windowRefused)
  const usesCode = mfaStatus?.enabled === true
  const ready = !asksCredentials || (usesCode ? totpCode.length === 6 : password.length > 0)
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)
  const step = signInMethods.isPending
    ? 'loading'
    : !signInMethods.data
      ? 'error'
      : passwordless && !reauthConfirmed
        ? 'reauth'
        : 'form'

  const frame = { title: t('settings.exportTitle'), subtitle: t('settings.exportDesc'), onClose: close }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (exportMutation.isPending) return
    if (!ready) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await exportMutation.mutateAsync({
        // Password-less: the proof cookie minted through ReauthPanel authorizes the export.
        ...(asksCredentials ? { reAuth: usesCode ? { totpCode } : { password } } : {}),
        includeBalanceSnapshots,
      }, { onSuccess: close })
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      if (status === 401 && passwordless) {
        // The ZIP endpoint answers with a Blob, so only the status is readable: the proof expired.
        setReauthConfirmed(false)
        setReauthExpired(true)
      } else if (status === 401 && !asksCredentials) {
        // Not the account the app signs in itself: its password or code is asked after all.
        setWindowRefused(true)
      } else if (status === 401) setError(t('settings.exportInvalidCredentials'))
      else if (status === 429) setError(t('settings.exportRateLimited'))
      else setError(formatApiError(err, t))
    }
  }

  if (step === 'loading') {
    return (
      <DialogLayout {...frame}>
        <div className="flex justify-center py-4">
          <Spinner size="md" />
        </div>
      </DialogLayout>
    )
  }
  if (step === 'error') return <DialogLayout {...frame} error={formatSsoApiError(signInMethods.error, t)}>{null}</DialogLayout>
  if (step === 'reauth') {
    return (
      <ReauthPanel
        {...frame}
        action="export"
        expired={reauthExpired}
        onConfirmed={() => {
          setReauthConfirmed(true)
          setReauthExpired(false)
        }}
      />
    )
  }

  return (
    // `contents`: the form draws no box, so the layout keeps its header and footer in place.
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        {...frame}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('settings.exportDownload')}
              icon={<Icon icon={DownloadSimple} />}
              variant="primary"
              isLoading={exportMutation.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {asksCredentials && (usesCode ? (
          <CodeField
            value={totpCode}
            onChange={setTotpCode}
            autoFocus
            error={attempted && totpCode.length !== 6 ? t('auth.mfaCodeMissing') : undefined}
          />
        ) : (
          <PasswordField
            label={t('settings.currentPassword')}
            value={password}
            onChange={setPassword}
            autoFocus
            error={attempted && !password ? t('auth.passwordMissing') : undefined}
          />
        ))}
        {/* The switch on the right, level with its label as in Appearance: Astryx's own
            description would centre it on the label and hint together. */}
        <div className="flex items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('settings.exportIncludeSnapshots')}</Text>
            <Text id={snapshotsHintId} type="supporting" color="secondary">
              {t('settings.exportIncludeSnapshotsHint')}
            </Text>
          </div>
          <Switch
            label={t('settings.exportIncludeSnapshots')}
            isLabelHidden
            aria-describedby={snapshotsHintId}
            value={includeBalanceSnapshots}
            onChange={setIncludeBalanceSnapshots}
          />
        </div>
      </DialogLayout>
    </form>
  )
}
