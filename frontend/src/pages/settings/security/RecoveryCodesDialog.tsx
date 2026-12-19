import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useRegenerateRecoveryCodes } from '@/features/mfa/hooks'
import { formatApiError, getErrorStatus, safeBackendMessage } from '@/lib/errors'
import { RecoveryCodesView } from './RecoveryCodesView'
import { SecurityDialog, type RecoveryCodeControls } from './SecurityDialog'
import { CodeField, PasswordField } from '@/components/shared/AuthFields'

/** Replaces the recovery codes: the password and a code of the app, then the new codes, once. */
export function RecoveryCodesDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      {controls => <RecoveryCodesForm {...controls} close={() => onOpenChange(false)} />}
    </SecurityDialog>
  )
}

function RecoveryCodesForm({ close, locked, setLocked }: RecoveryCodeControls & { close: () => void }) {
  const { t } = useTranslation()
  const regenerate = useRegenerateRecoveryCodes()
  const [currentPassword, setCurrentPassword] = useState('')
  const [code, setCode] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [generated, setGenerated] = useState<string[] | null>(null)
  const ready = currentPassword.length > 0 && code.length === 6
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (locked) return
    if (!ready) {
      setAttempted(true)
      return
    }
    setLocked(true)
    setError(null)
    try {
      const data = await regenerate.mutateAsync({ currentPassword, code })
      setGenerated(data.recoveryCodes)
    } catch (err: unknown) {
      setLocked(false)
      const status = getErrorStatus(err)
      if (status === 400) setError(safeBackendMessage(err) ?? t('auth.mfaInvalidCode'))
      else setError(formatApiError(err, t))
    }
  }

  if (generated) {
    return (
      <RecoveryCodesView
        title={t('settings.mfaEnrollStep4Title')}
        subtitle={t('settings.mfaEnrollStep4Desc')}
        codes={generated}
        saveLabel={t('settings.mfaDone')}
        onSaved={close}
      />
    )
  }

  return (
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={t('settings.mfaRegenerateTitle')}
        subtitle={t('settings.mfaRegenerateDesc')}
        // While the request runs the old codes may already be gone: no way out until it answers.
        onClose={locked ? undefined : close}
        error={error}
        footer={
          <DialogActions>
            <Button
              label={t('common.cancel')}
              variant="secondary"
              isDisabled={locked}
              onClick={close}
              className="picsou-touch-hit"
            />
            <Button
              type="submit"
              label={t('settings.mfaRegenerateConfirm')}
              variant="primary"
              isLoading={locked}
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
        <CodeField
          value={code}
          onChange={setCode}
          error={attempted && code.length !== 6 ? t('auth.mfaCodeMissing') : undefined}
        />
      </DialogLayout>
    </form>
  )
}
