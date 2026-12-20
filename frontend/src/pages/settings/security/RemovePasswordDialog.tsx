import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { Button } from '@astryxdesign/core/Button'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { formatSsoApiError } from '@/features/sso/errors'
import { useRemovePassword } from '@/features/sso/hooks'
import { getErrorCode } from '@/lib/errors'
import { ReauthPanel } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'

interface RemovePasswordDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Back from the IdP re-authentication: open on the final confirmation. */
  resumed: boolean
  providerName: string
}

/** Turns the password sign-in off once the member confirmed who they are, then asks once more. */
export function RemovePasswordDialog({ open, onOpenChange, resumed, providerName }: RemovePasswordDialogProps) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <RemovePasswordSteps resumed={resumed} providerName={providerName} onDone={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function RemovePasswordSteps({ resumed, providerName, onDone }: { resumed: boolean; providerName: string; onDone: () => void }) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const removePassword = useRemovePassword()
  const [confirmed, setConfirmed] = useState(resumed)
  const [expired, setExpired] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const frame = {
    title: t('settings.signInMethods.removePasswordTitle'),
    subtitle: t('settings.signInMethods.removePasswordDesc', { provider: providerName }),
    onClose: onDone,
  }

  if (!confirmed) {
    return <ReauthPanel {...frame} action="remove-password" expired={expired} onConfirmed={() => setConfirmed(true)} />
  }

  const handleConfirm = async () => {
    setError(null)
    try {
      await removePassword.mutateAsync(undefined)
      // The server also turned 2FA off and revoked every Remember-me session.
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
    <DialogLayout
      {...frame}
      error={error}
      footer={
        <DialogActions>
          <Button label={t('common.cancel')} variant="secondary" onClick={onDone} className="picsou-touch-hit" />
          <Button
            label={t('settings.signInMethods.turnOffShort')}
            variant="destructive"
            isLoading={removePassword.isPending}
            onClick={() => void handleConfirm()}
            className="picsou-touch-hit"
          />
        </DialogActions>
      }
    />
  )
}
