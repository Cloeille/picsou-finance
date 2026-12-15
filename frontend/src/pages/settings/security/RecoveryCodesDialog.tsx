import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from '@/components/ui/dialog'
import { SecurityDialog, type RecoveryCodeControls } from './SecurityDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { CircleNotch } from '@phosphor-icons/react'
import { useRegenerateRecoveryCodes } from '@/features/mfa/hooks'
import { RecoveryCodesView } from './RecoveryCodesView'
import { formatApiError, safeBackendMessage, getErrorStatus } from '@/lib/errors'

export function RecoveryCodesDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange} className="sm:max-w-md max-h-[90vh] overflow-y-auto">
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

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (locked) return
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

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t('settings.mfaRegenerateTitle')}</DialogTitle>
        <DialogDescription>{t('settings.mfaRegenerateDesc')}</DialogDescription>
      </DialogHeader>

      {!generated && (
        <form onSubmit={handleSubmit} className="space-y-4">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="regen-pw">{t('settings.currentPassword')}</Label>
            <Input
              id="regen-pw"
              type="password"
              value={currentPassword}
              onChange={e => setCurrentPassword(e.target.value)}
              autoComplete="current-password"
              required
              autoFocus
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="regen-code">{t('auth.mfaCodeLabel')}</Label>
            <Input
              id="regen-code"
              type="text"
              inputMode="numeric"
              pattern="\d{6}"
              maxLength={6}
              value={code}
              onChange={e => setCode(e.target.value)}
              autoComplete="one-time-code"
              required
              placeholder="123456"
              className="text-center text-lg tracking-widest font-mono"
            />
          </div>

          {error && <p className="text-sm text-destructive">{error}</p>}

          <DialogFooter className="flex-col-reverse sm:flex-row gap-2">
            <Button type="button" variant="ghost" disabled={locked} onClick={close}>
              {t('settings.mfaCancel')}
            </Button>
            <Button type="submit" disabled={locked || code.length !== 6}>
              {locked && <CircleNotch size={14} className="animate-spin" />}
              {t('settings.mfaRegenerate')}
            </Button>
          </DialogFooter>
        </form>
      )}

      {generated && (
        <RecoveryCodesView
          codes={generated}
          saveLabel={t('settings.mfaDone')}
          onSaved={close}
        />
      )}
    </>
  )
}
