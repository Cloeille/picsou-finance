import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from '@/components/ui/dialog'
import { SecurityDialog } from './SecurityDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { CircleNotch } from '@phosphor-icons/react'
import { useMfaDisable } from '@/features/mfa/hooks'
import { getErrorStatus, getErrorDetail, formatApiError } from '@/lib/errors'

export function MfaDisableDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange} className="sm:max-w-md">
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

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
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
    <>
      <DialogHeader>
        <DialogTitle>{t('settings.mfaDisableTitle')}</DialogTitle>
        <DialogDescription>{t('settings.mfaDisableDesc')}</DialogDescription>
      </DialogHeader>

      <form onSubmit={handleSubmit} className="space-y-4">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="disable-pw">{t('settings.currentPassword')}</Label>
          <Input
            id="disable-pw"
            type="password"
            value={currentPassword}
            onChange={e => setCurrentPassword(e.target.value)}
            autoComplete="current-password"
            required
            autoFocus
          />
        </div>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor="disable-code">
            {isRecoveryCode ? t('auth.mfaRecoveryLabel') : t('auth.mfaCodeLabel')}
          </Label>
          <Input
            id="disable-code"
            type="text"
            inputMode={isRecoveryCode ? 'text' : 'numeric'}
            pattern={isRecoveryCode ? undefined : '\\d{6}'}
            maxLength={isRecoveryCode ? 16 : 6}
            value={code}
            onChange={e => setCode(e.target.value)}
            autoComplete="one-time-code"
            required
            placeholder={isRecoveryCode ? '12345678' : '123456'}
            className="text-center text-lg tracking-widest font-mono"
          />
        </div>

        <button
          type="button"
          onClick={() => {
            setIsRecoveryCode(v => !v)
            setCode('')
            setError(null)
          }}
          className="text-xs text-muted-foreground hover:text-foreground underline-offset-4 hover:underline self-start"
        >
          {isRecoveryCode ? t('auth.mfaUseTotp') : t('auth.mfaUseRecovery')}
        </button>

        {error && <p className="text-sm text-destructive">{error}</p>}

        <DialogFooter className="flex-col-reverse sm:flex-row gap-2">
          <Button type="button" variant="ghost" onClick={close}>
            {t('settings.mfaCancel')}
          </Button>
          <Button type="submit" variant="destructive" disabled={disable.isPending}>
            {disable.isPending && <CircleNotch size={14} className="animate-spin" />}
            {t('settings.mfaDisable')}
          </Button>
        </DialogFooter>
      </form>
    </>
  )
}
