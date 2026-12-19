import { useTranslation } from 'react-i18next'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { ConnectorField, ConnectorSubmit } from './ConnectorControls'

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
  /** `modal`: add-account wizard, where the phone field takes the focus. `page`: Sync tab. */
  variant: 'page' | 'modal'
}

/**
 * The phone and the app's six-digit passcode. One masked field in both places: the passcode is
 * a password, and it reads as one rather than as a code sent by text.
 */
export function RevolutCredentialsForm({ value, onChange, onSubmit, busy, variant }: RevolutCredentialsFormProps) {
  const { t } = useTranslation()
  return (
    <form onSubmit={onSubmit} className="flex flex-col gap-4">
      <ConnectorField
        id="revolut-phone" kind="phone" label={t('sync.revolut.phone')} placeholder="+33..."
        value={value.phoneNumber} onChange={phoneNumber => onChange({ ...value, phoneNumber })}
        disabled={busy} autoFocus={variant === 'modal'}
      />
      <ConnectorField
        id="revolut-passcode" kind="password" format="digits" label={t('sync.revolut.passcode')}
        maxLength={6} value={value.passcode} onChange={passcode => onChange({ ...value, passcode })}
        disabled={busy}
      />
      <CheckboxInput
        id="revolut-remember"
        label={t('sync.revolut.remember')}
        value={value.remember}
        onChange={(remember) => onChange({ ...value, remember })}
        isDisabled={busy}
      />
      <ConnectorSubmit busy={busy} label={t('sync.revolut.sync')} busyLabel={t('sync.revolut.syncing')} layout="full" />
    </form>
  )
}
