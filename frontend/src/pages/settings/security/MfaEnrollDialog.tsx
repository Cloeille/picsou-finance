import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useMfaEnrollInit, useMfaEnrollVerify } from '@/features/mfa/hooks'
import { formatApiError, getErrorStatus, safeBackendMessage } from '@/lib/errors'
import { RecoveryCodesView } from './RecoveryCodesView'
import { SecurityDialog, type RecoveryCodeControls } from './SecurityDialog'
import { CodeField, PasswordField } from '@/components/shared/AuthFields'

type Step = 1 | 2 | 3 | 4

/**
 * Turns two-factor authentication on, in four steps: the password, the QR code to scan, a first
 * code from the app, then the recovery codes, shown once.
 */
export function MfaEnrollDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      {controls => <MfaEnrollForm {...controls} close={() => onOpenChange(false)} />}
    </SecurityDialog>
  )
}

function MfaEnrollForm({ close, locked, setLocked }: RecoveryCodeControls & { close: () => void }) {
  const { t } = useTranslation()
  const enrollInit = useMfaEnrollInit()
  const enrollVerify = useMfaEnrollVerify()

  const [step, setStep] = useState<Step>(1)
  const [currentPassword, setCurrentPassword] = useState('')
  const [code, setCode] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [qrUri, setQrUri] = useState<string | null>(null)
  const [secret, setSecret] = useState<string | null>(null)
  const [recoveryCodes, setRecoveryCodes] = useState<string[]>([])
  // The step whose button was pressed with its field incomplete: the message stays on that step
  // only, and the buttons are never greyed out.
  const [attempted, setAttempted] = useState<Step | null>(null)

  const handleStep1 = async (e: React.FormEvent) => {
    e.preventDefault()
    if (enrollInit.isPending) return
    if (!currentPassword) {
      setAttempted(1)
      return
    }
    setError(null)
    try {
      const data = await enrollInit.mutateAsync({ currentPassword })
      setQrUri(data.qrCodeDataUri)
      setSecret(data.secret)
      setStep(2)
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      if (status === 400) setError(safeBackendMessage(err) ?? t('auth.error'))
      else if (status === 429) setError(t('auth.mfaTooManyAttempts'))
      else setError(formatApiError(err, t))
    }
  }

  const handleStep3 = async (e: React.FormEvent) => {
    e.preventDefault()
    if (locked) return
    if (code.length !== 6) {
      setAttempted(3)
      return
    }
    setLocked(true)
    setError(null)
    try {
      const data = await enrollVerify.mutateAsync({ code })
      setRecoveryCodes(data.recoveryCodes)
      setStep(4)
    } catch (err: unknown) {
      setLocked(false)
      const status = getErrorStatus(err)
      if (status === 400) setError(t('auth.mfaInvalidCode'))
      else setError(formatApiError(err, t))
    }
  }

  if (step === 4) {
    return (
      <RecoveryCodesView
        title={t('settings.mfaEnrollStep4Title')}
        subtitle={t('settings.mfaEnrollStep4Desc')}
        codes={recoveryCodes}
        saveLabel={t('settings.mfaDone')}
        onSaved={close}
      />
    )
  }

  const cancel = (
    <Button label={t('common.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
  )
  const STEPS = {
    1: {
      onSubmit: handleStep1,
      actions: (
        <>
          {cancel}
          <Button
            type="submit"
            label={t('settings.mfaContinue')}
            variant="primary"
            isLoading={enrollInit.isPending}
            className="picsou-touch-hit"
          />
        </>
      ),
    },
    2: {
      onSubmit: (e: React.FormEvent) => {
        e.preventDefault()
        setStep(3)
      },
      actions: (
        <>
          {cancel}
          <Button type="submit" label={t('settings.mfaNext')} variant="primary" className="picsou-touch-hit" />
        </>
      ),
    },
    3: {
      onSubmit: handleStep3,
      actions: (
        <>
          <Button
            label={t('settings.mfaPrevious')}
            variant="secondary"
            isDisabled={locked}
            onClick={() => {
              setError(null)
              setStep(2)
            }}
            className="picsou-touch-hit"
          />
          <Button
            type="submit"
            label={t('settings.mfaConfirm')}
            variant="primary"
            isLoading={locked}
            className="picsou-touch-hit"
          />
        </>
      ),
    },
  }[step]

  return (
    // One form and one layout for the three steps, so moving on keeps the dialog in place and
    // hands the focus to the new step's title (DialogLayout's `step`).
    <form className="contents" noValidate onSubmit={STEPS.onSubmit}>
      <DialogLayout
        title={t(`settings.mfaEnrollStep${step}Title`)}
        subtitle={t(`settings.mfaEnrollStep${step}Desc`)}
        // While the app's code is checked the codes may already be issued: no way out until it answers.
        onClose={locked ? undefined : close}
        error={error}
        step={String(step)}
        footer={<DialogActions>{STEPS.actions}</DialogActions>}
      >
        {step === 1 && (
          <PasswordField
            label={t('settings.currentPassword')}
            value={currentPassword}
            onChange={setCurrentPassword}
            autoFocus
            error={attempted === 1 && !currentPassword ? t('auth.passwordMissing') : undefined}
          />
        )}
        {step === 2 && qrUri && secret && (
          <>
            {/* White under the code in both themes: authenticator apps read dark on light. */}
            <div className="flex justify-center">
              <img
                src={qrUri}
                alt={t('settings.mfaQrAlt')}
                className="size-48 rounded-lg border border-border bg-white p-2 sm:size-56"
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Text type="supporting" color="secondary">{t('settings.mfaEnrollSecretManual')}</Text>
              <code className="block w-full break-all rounded-md border border-border bg-muted/40 p-2 text-center font-mono text-sm">
                {secret}
              </code>
            </div>
          </>
        )}
        {step === 3 && (
          <CodeField
            value={code}
            onChange={setCode}
            autoFocus
            error={attempted === 3 && code.length !== 6 ? t('auth.mfaCodeMissing') : undefined}
          />
        )}
      </DialogLayout>
    </form>
  )
}
