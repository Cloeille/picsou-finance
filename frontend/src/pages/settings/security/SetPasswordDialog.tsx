import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { Button } from '@astryxdesign/core/Button'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { formatSsoApiError } from '@/features/sso/errors'
import { useSetPassword } from '@/features/sso/hooks'
import { getErrorCode } from '@/lib/errors'
import { ReauthPanel } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'
import { PasswordField } from '@/components/shared/AuthFields'

const MIN_PASSWORD_LENGTH = 8
const MAX_PASSWORD_LENGTH = 128

interface SetPasswordDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Back from the IdP re-authentication: open on the password form. */
  resumed: boolean
  providerName: string
}

/** Gives a password-less account a password, after the IdP confirmed who is asking. */
export function SetPasswordDialog({ open, onOpenChange, resumed, providerName }: SetPasswordDialogProps) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <SetPasswordSteps resumed={resumed} providerName={providerName} onDone={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function SetPasswordSteps({ resumed, providerName, onDone }: { resumed: boolean; providerName: string; onDone: () => void }) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const save = useSetPassword()
  const [confirmed, setConfirmed] = useState(resumed)
  const [expired, setExpired] = useState(false)
  const [password, setPassword] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const [fieldError, setFieldError] = useState<{ field: 'password' | 'confirmation'; message: string } | null>(null)
  const [error, setError] = useState<string | null>(null)
  const frame = {
    title: t('settings.signInMethods.setPassword'),
    subtitle: t('settings.signInMethods.setPasswordDesc', { provider: providerName }),
    onClose: onDone,
  }

  if (!confirmed) {
    return <ReauthPanel {...frame} action="set-password" expired={expired} onConfirmed={() => setConfirmed(true)} />
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (save.isPending) return
    // The same rules as the server's, said under the field before the round trip; the button is
    // never greyed out, so an empty field lands here too.
    if (password.length < MIN_PASSWORD_LENGTH) {
      setFieldError({ field: 'password', message: t('auth.validation.passwordTooShort') })
      return
    }
    if (password !== confirmation) {
      setFieldError({ field: 'confirmation', message: t('settings.signInMethods.passwordMismatch') })
      return
    }
    setFieldError(null)
    setError(null)
    try {
      await save.mutateAsync(password)
      // A new password signs every other device out.
      void queryClient.invalidateQueries({ queryKey: ['mfa'] })
      onDone()
    } catch (err: unknown) {
      if (getErrorCode(err) === 'REAUTH_FAILED') {
        setExpired(true)
        setConfirmed(false)
      } else {
        setError(formatSsoApiError(err, t))
      }
    }
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        {...frame}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={onDone} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('settings.signInMethods.setPassword')}
              variant="primary"
              isLoading={save.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        <PasswordField
          label={t('settings.newPassword')}
          value={password}
          onChange={(value) => {
            setPassword(value)
            setFieldError(null)
          }}
          autoComplete="new-password"
          maxLength={MAX_PASSWORD_LENGTH}
          autoFocus
          error={fieldError?.field === 'password' ? fieldError.message : undefined}
        />
        <PasswordField
          label={t('settings.confirmPassword')}
          value={confirmation}
          onChange={(value) => {
            setConfirmation(value)
            setFieldError(null)
          }}
          autoComplete="new-password"
          maxLength={MAX_PASSWORD_LENGTH}
          error={fieldError?.field === 'confirmation' ? fieldError.message : undefined}
        />
      </DialogLayout>
    </form>
  )
}
