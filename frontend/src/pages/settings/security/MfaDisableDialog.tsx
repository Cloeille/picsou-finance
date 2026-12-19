import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useMfaDisable } from '@/features/mfa/hooks'
import { formatApiError, getErrorDetail, getErrorStatus } from '@/lib/errors'
import { SecurityDialog } from './SecurityDialog'
import { CodeField, FieldToggle, PasswordField } from '@/components/shared/AuthFields'

/** Turns two-factor authentication off: the password and a code of the app, or a recovery code. */
export function MfaDisableDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <MfaDisableForm close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function MfaDisableForm({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const disable = useMfaDisable()
  const [currentPassword, setCurrentPassword] = useState('')
  const [code, setCode] = useState('')
  const [isRecoveryCode, setIsRecoveryCode] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ready = currentPassword.length > 0 && (isRecoveryCode ? code.length > 0 : code.length === 6)
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (disable.isPending) return
    if (!ready) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await disable.mutateAsync({ currentPassword, code, isRecoveryCode }, { onSuccess: close })
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      if (status === 400) setError(getErrorDetail(err) ?? t('auth.mfaInvalidCode'))
      else setError(formatApiError(err, t))
    }
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={t('settings.mfaDisableTitle')}
        subtitle={t('settings.mfaDisableDesc')}
        onClose={close}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('settings.mfaDisableConfirm')}
              variant="destructive"
              isLoading={disable.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        <PasswordField
          label={t('settings.currentPassword')}
          value={currentPassword}
          onChange={setCurrentPassword}
          autoFocus
          error={attempted && !currentPassword ? t('auth.passwordMissing') : undefined}
        />
        <div className="flex flex-col gap-2">
          {/* Keyed: the field changes kind, so it starts empty rather than with the other's text. */}
          <CodeField
            key={String(isRecoveryCode)}
            value={code}
            onChange={setCode}
            recovery={isRecoveryCode}
            error={attempted && (isRecoveryCode ? code.length === 0 : code.length !== 6)
              ? t(isRecoveryCode ? 'auth.mfaRecoveryMissing' : 'auth.mfaCodeMissing')
              : undefined}
          />
          <FieldToggle
            label={isRecoveryCode ? t('auth.mfaUseTotp') : t('auth.mfaUseRecovery')}
            onClick={() => {
              setIsRecoveryCode(v => !v)
              setCode('')
              setError(null)
            }}
          />
        </div>
      </DialogLayout>
    </form>
  )
}
