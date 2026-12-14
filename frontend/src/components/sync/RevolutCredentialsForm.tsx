import { useTranslation } from 'react-i18next'
import { ConnectorField, ConnectorSubmit } from './ConnectorControls'
import { Label } from '@/components/ui/label'
import { Checkbox } from '@/components/ui/checkbox'
import { Card, CardContent } from '@/components/ui/card'
import { InputOTP, InputOTPGroup } from '@/components/ui/input-otp'
import { MaskedOTPSlot } from '@/components/sync/MaskedOTPSlot'
import { Lock } from '@phosphor-icons/react'

export interface RevolutCredentials {
  phoneNumber: string
  passcode: string
  remember: boolean
}

interface RevolutCredentialsFormProps {
  value: RevolutCredentials
  onChange: (value: RevolutCredentials) => void
  onSubmit: (e: React.FormEvent) => void
  busy: boolean
  /** `page`: Sync tab (card, plain passcode input). `modal`: add-account wizard (masked OTP passcode). */
  variant: 'page' | 'modal'
}

export function RevolutCredentialsForm({ value, onChange, onSubmit, busy, variant }: RevolutCredentialsFormProps) {
  const { t } = useTranslation()
  const modal = variant === 'modal'

  const fields = (
    <>
      <ConnectorField
        id="revolut-phone" kind="phone" label={t('sync.revolut.phone')} placeholder="+33..."
        value={value.phoneNumber} onChange={phoneNumber => onChange({ ...value, phoneNumber })}
        disabled={busy} autoFocus={modal}
      />

      {modal ? (
        <div className="space-y-2">
          <Label htmlFor="revolut-passcode">
            <Lock className="size-4 inline-block mr-1" />
            {t('sync.revolut.passcode')}
          </Label>
          <InputOTP
            id="revolut-passcode"
            maxLength={6}
            value={value.passcode}
            onChange={(passcode) => onChange({ ...value, passcode })}
            disabled={busy}
          >
            <InputOTPGroup>
              {[0, 1, 2, 3, 4, 5].map((i) => (
                <MaskedOTPSlot key={i} index={i} />
              ))}
            </InputOTPGroup>
          </InputOTP>
        </div>
      ) : (
        <ConnectorField
          id="revolut-passcode" kind="password" format="digits" label={t('sync.revolut.passcode')}
          maxLength={6} value={value.passcode} onChange={passcode => onChange({ ...value, passcode })}
          disabled={busy}
        />
      )}

      <label className="flex items-center gap-2 cursor-pointer">
        <Checkbox
          checked={value.remember}
          onCheckedChange={(checked) => onChange({ ...value, remember: checked === true })}
          disabled={busy}
        />
        <span className="text-sm text-muted-foreground">{t('sync.revolut.remember')}</span>
      </label>

      <ConnectorSubmit busy={busy} label={t('sync.revolut.sync')} busyLabel={t('sync.revolut.syncing')} layout="full" />
    </>
  )

  return (
    <form onSubmit={onSubmit} className="space-y-4">
      {modal ? fields : (
        <Card size="sm">
          <CardContent className="space-y-4">{fields}</CardContent>
        </Card>
      )}
    </form>
  )
}
