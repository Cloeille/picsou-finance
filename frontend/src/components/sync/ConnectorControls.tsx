import type { ReactNode } from 'react'
import { ArrowsClockwise, DeviceMobile, Lock, ShieldCheck, SignOut, type Icon } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

const FIELD_DEFAULTS = {
  login: { autoComplete: 'username', icon: undefined },
  text: { autoComplete: 'off', icon: undefined },
  password: { autoComplete: 'current-password', icon: Lock },
  otp: { autoComplete: 'one-time-code', icon: ShieldCheck },
  phone: { autoComplete: 'tel', icon: DeviceMobile },
}

interface ConnectorFieldProps {
  id: string
  label: string
  kind: keyof typeof FIELD_DEFAULTS
  icon?: Icon
  format?: 'digits' | 'alphanumeric'
  minLength?: number
  maxLength?: number
  value: string
  onChange: (value: string) => void
  required?: boolean
  disabled?: boolean
  hint?: string
  placeholder?: string
  autoFocus?: boolean
}

/** Numeric identifiers, PINs and OTPs are strings. A leading zero is significant. */
export function ConnectorField({
  id, label, kind, icon, format, minLength, maxLength, value, onChange, required = true, disabled, hint,
  placeholder, autoFocus,
}: ConnectorFieldProps) {
  const digits = kind === 'otp' || format === 'digits'
  const { autoComplete, icon: defaultIcon } = FIELD_DEFAULTS[kind]
  const Icon = icon ?? defaultIcon
  const type = kind === 'password' ? 'password' : kind === 'phone' ? 'tel' : 'text'
  return (
    <div className="space-y-2">
      <Label htmlFor={id}>
        {Icon && <Icon aria-hidden="true" className="mr-1 inline-block size-4" />}
        {label}
      </Label>
      <Input
        id={id}
        type={type}
        placeholder={placeholder}
        autoFocus={autoFocus}
        autoComplete={autoComplete}
        inputMode={digits ? 'numeric' : kind === 'phone' ? 'tel' : 'text'}
        autoCapitalize={format === 'alphanumeric' ? 'characters' : 'none'}
        spellCheck={false}
        required={required}
        disabled={disabled}
        minLength={minLength}
        maxLength={maxLength}
        pattern={digits ? `[0-9]{${minLength ?? 1},${maxLength ?? ''}}` : undefined}
        value={value}
        onChange={event => {
          const raw = event.target.value
          const filtered = digits ? raw.replace(/\D/g, '')
            : format === 'alphanumeric' ? raw.replace(/[^A-Za-z0-9]/g, '') : raw
          onChange(maxLength == null ? filtered : filtered.slice(0, maxLength))
        }}
        aria-describedby={hint ? `${id}-hint` : undefined}
      />
      {hint && <p id={`${id}-hint`} className="text-sm text-muted-foreground">{hint}</p>}
    </div>
  )
}

interface SubmitProps {
  busy: boolean
  disabled?: boolean
  label: string
  busyLabel?: string
  layout?: 'compact' | 'full'
}

export function ConnectorSubmit({ busy, disabled, label, busyLabel = label, layout }: SubmitProps) {
  return (
    <Button
      type="submit" disabled={busy || disabled} aria-busy={busy}
      size={layout === 'compact' ? 'sm' : 'default'} className={layout === 'full' ? 'w-full' : undefined}
    >
      {busy && <ArrowsClockwise aria-hidden="true" className="animate-spin" />}
      {busy ? busyLabel : label}
    </Button>
  )
}

interface SessionActionsProps {
  translationPrefix: string
  syncing: boolean
  disconnecting: boolean
  /** A remembered identifier can be removed even when there is no session to sync. */
  onSync?: () => void
  onDisconnect: () => void
  disconnectLabel?: string
  children?: ReactNode
}

export function ConnectorSessionActions({
  translationPrefix, syncing, disconnecting, onSync, onDisconnect, disconnectLabel, children,
}: SessionActionsProps) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-wrap gap-3">
      {onSync && (
        <Button type="button" onClick={onSync} disabled={syncing || disconnecting} aria-busy={syncing}>
          <ArrowsClockwise aria-hidden="true" className={syncing ? 'animate-spin' : undefined} />
          {t(`${translationPrefix}.${syncing ? 'syncing' : 'sync'}`)}
        </Button>
      )}
      {children}
      <Button type="button" variant="destructive" onClick={onDisconnect} disabled={disconnecting}>
        <SignOut aria-hidden="true" />
        {disconnectLabel ?? t(`${translationPrefix}.clearSession`)}
      </Button>
    </div>
  )
}
