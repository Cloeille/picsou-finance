import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DownloadSimple } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useExportArchive } from '@/features/export/hooks'
import { useMfaStatus } from '@/features/mfa/hooks'
import { archiveCodeKey, ARCHIVE_MIN_PASSPHRASE_CHARS, passphraseLength } from '@/features/setup/archive-import'
import { formatSsoApiError } from '@/features/sso/errors'
import { useSignInMethods } from '@/features/sso/hooks'
import { formatApiError, getErrorCode, getErrorStatus } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'
import { ReauthPanel } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'
import { CodeField, FieldToggle, PasswordField } from '@/components/shared/AuthFields'

/**
 * Downloads the encrypted archive of the whole instance (`.picsou-archive`), to move it to
 * another install. Same proof as the data export: the current password (or the TOTP code when
 * 2FA is on), or an IdP confirmation for a password-less account (ReauthPanel). The desktop app
 * without its password lock asks for nothing first: the window stands for the proof of the
 * account it signs in itself. Any other client of that account has no password to type, so the
 * dialog sends the user to the lock card instead of asking for one.
 *
 * The archive passphrase is typed twice, lives in this component's state only and is gone when
 * the dialog closes. It cannot be recovered: nothing on the server keeps it.
 */
export function ExportArchiveDialog({
  open,
  onOpenChange,
  resumed = false,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Mounted on the way back from the IdP re-authentication (`resume=archive`): skip the confirmation. */
  resumed?: boolean
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <ExportArchiveForm resumed={resumed} close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function ExportArchiveForm({ resumed, close }: { resumed: boolean; close: () => void }) {
  const { t } = useTranslation()
  const { data: mfaStatus } = useMfaStatus()
  const signInMethods = useSignInMethods()
  const exportMutation = useExportArchive()

  const [passphrase, setPassphrase] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const [revealed, setRevealed] = useState(false)
  const [password, setPassword] = useState('')
  const [totpCode, setTotpCode] = useState('')
  const [error, setError] = useState<string | null>(null)
  // Download stays pressable: what is missing is said under its field once pressed.
  const [attempted, setAttempted] = useState(false)
  const [reauthConfirmed, setReauthConfirmed] = useState(resumed)
  const [reauthExpired, setReauthExpired] = useState(false)
  const [windowRefused, setWindowRefused] = useState(false)
  const passwordless = signInMethods.data?.hasPassword === false
  const desktopUnlocked = useAppStore((s) => s.desktopMode && !s.desktopLockEnabled)
  const asksCredentials = !passwordless && !(desktopUnlocked && !windowRefused)
  const usesCode = mfaStatus?.enabled === true
  // The window did not vouch for this session: a password is asked, and the quick-start account
  // has none anyone knows, so the lock has to set one first.
  const needsLock = desktopUnlocked && windowRefused
  const step = signInMethods.isPending
    ? 'loading'
    : !signInMethods.data
      ? 'error'
      : passwordless && !reauthConfirmed
        ? 'reauth'
        : 'form'

  const length = passphraseLength(passphrase)
  // A short passphrase and a confirmation that differs are said as typed; an empty field once
  // Download is pressed.
  const tooShort = (attempted || length > 0) && length < ARCHIVE_MIN_PASSPHRASE_CHARS
  const mismatch = (attempted || confirmation.length > 0) && confirmation !== passphrase
  const credentialsReady = !asksCredentials || (usesCode ? totpCode.length === 6 : password.length > 0)
  const credentialsError = attempted && !credentialsReady
    ? t(usesCode ? 'auth.mfaCodeMissing' : 'auth.passwordMissing')
    : undefined
  const canSubmit = length >= ARCHIVE_MIN_PASSPHRASE_CHARS && confirmation === passphrase && credentialsReady

  const frame = { title: t('settings.archive.title'), subtitle: t('settings.archive.description'), onClose: close }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (exportMutation.isPending) return
    if (!canSubmit) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await exportMutation.mutateAsync({
        passphrase,
        // Password-less: the proof cookie minted through ReauthPanel authorizes the export.
        ...(asksCredentials ? { reAuth: usesCode ? { totpCode } : { password } } : {}),
      }, { onSuccess: close })
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      const code = getErrorCode(err)
      if (code === 'PASSPHRASE_TOO_SHORT' || code === 'PASSPHRASE_REQUIRED') {
        setError(t(archiveCodeKey(code)))
      } else if (status === 401 && passwordless) {
        // The proof expired before the archive was built.
        setReauthConfirmed(false)
        setReauthExpired(true)
      } else if (status === 401 && !asksCredentials) {
        // Not the account the app signs in itself: its password is asked, or has to be set.
        setWindowRefused(true)
      } else if (status === 401) setError(t('settings.exportInvalidCredentials'))
      else if (status === 429) setError(t('settings.archive.rateLimited'))
      else if (code === 'EXPORT_UNAVAILABLE') setError(t('settings.archive.unavailable'))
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
        action="archive"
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
              label={t('settings.archive.download')}
              icon={<Icon icon={DownloadSimple} />}
              variant="primary"
              isLoading={exportMutation.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {/* Said before the passphrase is chosen: nobody can recover it afterwards. */}
        <Banner
          status="warning"
          title={t('settings.archive.warning')}
          description={t('settings.archive.warningDetail')}
          role="note"
        />

        <div className="flex flex-col gap-3">
          <TextInput
            type={revealed ? 'text' : 'password'}
            label={t('settings.archive.passphraseLabel')}
            description={t('settings.archive.passphraseHint')}
            value={passphrase}
            onChange={setPassphrase}
            autoComplete="new-password"
            autoCapitalize="none"
            hasSpellCheck={false}
            hasAutoFocus
            status={tooShort ? { type: 'error', message: t('settings.archive.passphraseTooShort') } : undefined}
          />
          <TextInput
            type={revealed ? 'text' : 'password'}
            label={t('settings.archive.confirmationLabel')}
            value={confirmation}
            onChange={setConfirmation}
            autoComplete="new-password"
            autoCapitalize="none"
            hasSpellCheck={false}
            status={mismatch ? { type: 'error', message: t('settings.archive.mismatch') } : undefined}
          />
          {/* One switch for both fields: the member compares what they typed in each. */}
          <FieldToggle
            label={revealed ? t('settings.archive.hidePassphrase') : t('settings.archive.showPassphrase')}
            onClick={() => setRevealed((shown) => !shown)}
          />
        </div>

        {asksCredentials && (usesCode ? (
          <CodeField value={totpCode} onChange={setTotpCode} error={credentialsError} />
        ) : (
          <PasswordField label={t('settings.currentPassword')} value={password} onChange={setPassword} error={credentialsError} />
        ))}

        {needsLock && <Banner status="error" title={t('settings.archive.needsLock')} role="alert" />}
      </DialogLayout>
    </form>
  )
}
