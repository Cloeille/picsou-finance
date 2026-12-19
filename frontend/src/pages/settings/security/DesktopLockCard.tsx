import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Lock, LockOpen } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useDesktopLockStatus, useUpdateDesktopLock } from '@/features/desktop/hooks'
import { useMfaStatus } from '@/features/mfa/hooks'
import { formatApiError, getErrorCode, getErrorStatus } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { ActionRow } from './ActionRow'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'

type LockDialog = 'closed' | 'enable' | 'disable'

/**
 * The desktop app's password lock, an administrator's: whether Picsou asks for a password when it
 * opens, and the dialogs that turn it on (a new password, twice) or off (the current one). Off is
 * refused while two-factor authentication is on, since the code guards that very password.
 */
export function DesktopLockCard() {
  const { t } = useTranslation()
  const user = useAuthStore((s) => s.user)
  const storeLocked = useAppStore((s) => s.desktopLockEnabled)
  const lockQuery = useDesktopLockStatus(true)
  const mfaStatus = useMfaStatus()
  const [dialog, setDialog] = useState<LockDialog>('closed')

  const locked = lockQuery.data?.enabled ?? storeLocked
  const disableBlockedByMfa = locked && mfaStatus.data?.enabled === true
  const close = () => setDialog('closed')

  return (
    <Card padding={5}>
      <CardHeader title={t('desktop.lock.title')} hint={t('desktop.lock.description')} />
      <div className="@container">
        <ActionRow
          icon={locked ? Lock : LockOpen}
          label={locked ? t('desktop.lock.statusEnabled') : t('desktop.lock.statusDisabled')}
          description={user?.username ? t('desktop.lock.usernameHint', { username: user.username }) : undefined}
          note={disableBlockedByMfa ? t('desktop.lock.disableBlockedByMfa') : undefined}
          noteId="desktop-lock-blocked"
        >
          {locked ? (
            <Button
              label={t('desktop.lock.disableButton')}
              variant="secondary"
              size="sm"
              isDisabled={disableBlockedByMfa}
              aria-describedby={disableBlockedByMfa ? 'desktop-lock-blocked' : undefined}
              onClick={() => setDialog('disable')}
              className="picsou-touch-hit"
            />
          ) : (
            <Button
              label={t('desktop.lock.enableButton')}
              variant="primary"
              size="sm"
              onClick={() => setDialog('enable')}
              className="picsou-touch-hit"
            />
          )}
        </ActionRow>
      </div>

      <Dialog isOpen={dialog !== 'closed'} onOpenChange={(open) => { if (!open) close() }} width={480} padding={6} purpose="form">
        {dialog === 'enable' && <EnableLockForm close={close} />}
        {dialog === 'disable' && <DisableLockForm close={close} />}
      </Dialog>
    </Card>
  )
}

function EnableLockForm({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const updateLock = useUpdateDesktopLock()
  const [newPassword, setNewPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [revealed, setRevealed] = useState(false)
  const [fieldError, setFieldError] = useState<{ field: 'new' | 'confirm'; message: string } | null>(null)
  const [error, setError] = useState<string | null>(null)

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    if (updateLock.isPending) return
    setError(null)
    // The server's rules, said under the field before the round trip: Enable is never greyed
    // out, so an empty field is said here too.
    if (newPassword.length < 8) return setFieldError({ field: 'new', message: t('desktop.lock.passwordTooShort') })
    if (newPassword !== confirmPassword) {
      return setFieldError({ field: 'confirm', message: t('desktop.lock.passwordMismatch') })
    }
    setFieldError(null)
    try {
      await updateLock.mutateAsync({ enabled: true, newPassword })
      toast.success(t('desktop.lock.enabledToast'))
      close()
    } catch (err: unknown) {
      setError(formatApiError(err, t, 'common.error'))
    }
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={t('desktop.lock.enableButton')}
        subtitle={t('desktop.lock.description')}
        onClose={close}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('desktop.lock.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('desktop.lock.enableConfirm')}
              variant="primary"
              isLoading={updateLock.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        <div className="flex flex-col gap-3">
          <PasswordField
            label={t('desktop.lock.newPasswordLabel')}
            value={newPassword}
            onChange={(value) => {
              setNewPassword(value)
              setFieldError(null)
            }}
            autoComplete="new-password"
            maxLength={128}
            autoFocus
            revealed={revealed}
            error={fieldError?.field === 'new' ? fieldError.message : undefined}
          />
          <PasswordField
            label={t('desktop.lock.confirmPasswordLabel')}
            value={confirmPassword}
            onChange={(value) => {
              setConfirmPassword(value)
              setFieldError(null)
            }}
            autoComplete="new-password"
            maxLength={128}
            revealed={revealed}
            error={fieldError?.field === 'confirm' ? fieldError.message : undefined}
          />
          {/* One switch for both fields: the member compares what they typed in each. */}
          <FieldToggle
            label={revealed ? t('auth.hidePassword') : t('auth.showPassword')}
            onClick={() => setRevealed((shown) => !shown)}
          />
        </div>
      </DialogLayout>
    </form>
  )
}

function DisableLockForm({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const updateLock = useUpdateDesktopLock()
  const [currentPassword, setCurrentPassword] = useState('')
  const [error, setError] = useState<string | null>(null)
  // Turn off is never greyed out: pressed with no password, it says so under the field.
  const [attempted, setAttempted] = useState(false)

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    if (updateLock.isPending) return
    if (!currentPassword) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await updateLock.mutateAsync({ enabled: false, currentPassword })
      toast.success(t('desktop.lock.disabledToast'))
      close()
    } catch (err: unknown) {
      if (getErrorStatus(err) === 401 && getErrorCode(err) === 'REAUTH_FAILED') {
        setError(t('desktop.lock.invalidPassword'))
      } else if (getErrorStatus(err) === 409 && getErrorCode(err) === 'MFA_ACTIVE') {
        setError(t('desktop.lock.disableBlockedByMfa'))
      } else {
        setError(formatApiError(err, t, 'common.error'))
      }
    }
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={t('desktop.lock.disableButton')}
        subtitle={t('desktop.lock.statusDisabled')}
        onClose={close}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('desktop.lock.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('desktop.lock.disableConfirm')}
              variant="destructive"
              isLoading={updateLock.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        <PasswordField
          label={t('desktop.lock.currentPasswordLabel')}
          value={currentPassword}
          onChange={setCurrentPassword}
          autoFocus
          error={attempted && !currentPassword ? t('auth.passwordMissing') : undefined}
        />
      </DialogLayout>
    </form>
  )
}
