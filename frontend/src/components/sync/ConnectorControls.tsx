import { Children, useEffect, useRef, type ReactNode } from 'react'
import {
  ArrowsClockwise, DeviceMobile, EnvelopeSimple, Key, Lock, ShieldCheck, SignOut, type Icon as PhosphorIcon,
} from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { useNativeFieldError } from '@/hooks/use-native-field-error'
import { POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import { cn } from '@/lib/utils'

const FIELD_DEFAULTS = {
  login: { autoComplete: 'username', icon: undefined },
  text: { autoComplete: 'off', icon: undefined },
  password: { autoComplete: 'current-password', icon: Lock },
  otp: { autoComplete: 'one-time-code', icon: ShieldCheck },
  phone: { autoComplete: 'tel', icon: DeviceMobile },
  email: { autoComplete: 'username', icon: EnvelopeSimple },
  // An API token is a secret the browser must not offer to save as a password.
  token: { autoComplete: 'off', icon: Key },
}

interface ConnectorFieldProps {
  id: string
  label: string
  kind: keyof typeof FIELD_DEFAULTS
  icon?: PhosphorIcon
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
  /** A password shown in clear, for an eye button beside the field that the caller draws. */
  revealed?: boolean
  /** A message the caller's own check gives, under the field; the browser's checks give theirs. */
  error?: string
}

/** Numeric identifiers, PINs and OTPs are strings. A leading zero is significant. */
export function ConnectorField({
  id, label, kind, icon, format, minLength, maxLength, value, onChange, required = true, disabled, hint,
  placeholder, autoFocus, revealed = false, error,
}: ConnectorFieldProps) {
  const { t } = useTranslation()
  const digits = kind === 'otp' || format === 'digits'
  const inputRef = useRef<HTMLInputElement>(null)
  // What the browser's checks found when the form was sent, said under the field.
  const invalid = useNativeFieldError((validity) =>
    validity.valueMissing || validity.customError
      ? t('sync.field.missing')
      : digits && minLength != null && minLength === maxLength
        ? t('sync.field.digitsExact', { digits: minLength })
        : digits && minLength != null && maxLength != null
          ? t('sync.field.digitsRange', { min: minLength, max: maxLength })
          : t('sync.field.invalid'),
  )
  const blank = required && value !== '' && value.trim() === ''
  // Spaces alone pass the browser's `required`; they are as empty as no text to the bank.
  useEffect(() => {
    inputRef.current?.setCustomValidity(blank ? t('sync.field.missing') : '')
  }, [blank, t])
  const message = error ?? invalid.message
  const { autoComplete, icon: defaultIcon } = FIELD_DEFAULTS[kind]
  const FieldIcon = icon ?? defaultIcon
  const secret = kind === 'password' || kind === 'token'
  const type = secret ? (revealed ? 'text' : 'password')
    : kind === 'phone' ? 'tel' : kind === 'email' ? 'email' : 'text'
  // Astryx's field names no native constraint, but hands its other props to the <input>: the
  // browser still checks a form that does not opt out with noValidate, as it did before.
  const constraints: Record<string, unknown> = {
    required,
    minLength,
    maxLength,
    pattern: digits ? `[0-9]{${minLength ?? 1},${maxLength ?? ''}}` : undefined,
  }
  return (
    <TextInput
      {...constraints}
      ref={inputRef}
      {...invalid.fieldProps}
      id={id}
      type={type}
      label={label}
      // A required field carries no marker, as everywhere else: only an optional one says so.
      isOptional={!required}
      description={hint}
      startIcon={FieldIcon ? <Icon icon={FieldIcon} /> : undefined}
      placeholder={placeholder}
      hasAutoFocus={autoFocus}
      autoComplete={autoComplete}
      inputMode={digits ? 'numeric' : kind === 'phone' ? 'tel' : kind === 'email' ? 'email' : 'text'}
      autoCapitalize={format === 'alphanumeric' ? 'characters' : 'none'}
      hasSpellCheck={false}
      isDisabled={disabled}
      value={value}
      status={message ? { type: 'error', message } : undefined}
      onChange={(raw) => {
        const filtered = digits ? raw.replace(/\D/g, '')
          : format === 'alphanumeric' ? raw.replace(/[^A-Za-z0-9]/g, '') : raw
        invalid.clear()
        onChange(maxLength == null ? filtered : filtered.slice(0, maxLength))
      }}
    />
  )
}

interface SubmitProps {
  busy: boolean
  label: string
  busyLabel?: string
  layout?: 'compact' | 'full'
  /** Runs on every press, before the browser checks the fields: for a check of the caller's own,
      such as a list the browser cannot see, to say its message alongside theirs. */
  onPress?: () => void
  /** Only for a state the member cannot fix in the form, such as a read the sign-in waits on. */
  isDisabled?: boolean
}

/**
 * The form's one primary action. While busy its spinner stands in for the words and its name
 * says what is happening, so a screen reader hears "Connecting…" rather than the idle verb.
 * It is never greyed out for a missing entry: pressed, the form's fields say what is missing.
 */
export function ConnectorSubmit({ busy, label, busyLabel = label, layout, onPress, isDisabled }: SubmitProps) {
  return (
    <div className={layout === 'full' ? undefined : 'flex'}>
      <Button
        type="submit"
        label={busy ? busyLabel : label}
        variant="primary"
        size={layout === 'compact' ? 'sm' : 'md'}
        width={layout === 'full' ? '100%' : undefined}
        isLoading={busy}
        isDisabled={isDisabled}
        onClick={onPress}
      />
    </div>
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

/**
 * Syncing is what an open session is for, so it is the primary action; ending the session is a
 * quiet one, confirmed in its own dialog.
 */
export function ConnectorSessionActions({
  translationPrefix, syncing, disconnecting, onSync, onDisconnect, disconnectLabel, children,
}: SessionActionsProps) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-wrap gap-2">
      {onSync && (
        <Button
          type="button"
          label={t(`${translationPrefix}.${syncing ? 'syncing' : 'sync'}`)}
          icon={<Icon icon={ArrowsClockwise} />}
          variant="primary"
          isLoading={syncing}
          isDisabled={disconnecting}
          onClick={onSync}
        />
      )}
      {children}
      <Button
        type="button"
        label={disconnectLabel ?? t(`${translationPrefix}.clearSession`)}
        icon={<Icon icon={SignOut} />}
        variant="secondary"
        isDisabled={disconnecting}
        onClick={onDisconnect}
      />
    </div>
  )
}

interface ConnectorStatusProps {
  /** Whether a session with the bank is open: said in words, the dot only repeats it. */
  connected: boolean
  activeLabel: string
  /** What outranks the open session: a sign-in the bank wants renewed, or a failed sync. */
  attention?: { label: string, severity: 'warning' | 'error' }
  /** What the connector imports, and what it leaves out. */
  scope?: ReactNode
  /** Nobody has run this connector on a real account yet (CONTRIBUTING.md, rule 9). */
  unverified?: boolean
  /** The state of the latest sync, and any note about the session. */
  children?: ReactNode
}

/**
 * The head of a connector panel. No "no session" badge: the sign-in form below already says
 * there is none, and an open session is the one state worth naming.
 */
export function ConnectorStatus({
  connected, activeLabel, attention, scope, unverified = false, children,
}: ConnectorStatusProps) {
  const { t } = useTranslation()
  const state = attention
    ? { variant: attention.severity, label: attention.label }
    : connected ? { variant: 'success' as const, label: activeLabel } : null
  // Nothing to say (no session, no scope, no sync line): no empty block, whose gap in the
  // panel would open a blank band above the sign-in form.
  if (!state && !scope && !unverified && Children.toArray(children).length === 0) return null
  return (
    <div className="flex flex-col gap-1.5">
      {state && (
        <span className="flex items-center gap-1.5">
          <span aria-hidden className="flex">
            <StatusDot variant={state.variant} label={state.label} />
          </span>
          <Text type="supporting" weight="medium">{state.label}</Text>
        </span>
      )}
      {scope && <Text type="supporting" color="secondary">{scope}</Text>}
      {unverified && <ConnectorNote>{t('sync.unverifiedConnector')}</ConnectorNote>}
      {children}
    </div>
  )
}

/** A line under the panel's head: a sync queued or running, done, or a session note. */
export function ConnectorNote({ children, tone = 'secondary' }: { children: ReactNode, tone?: 'secondary' | 'success' }) {
  return (
    // Astryx's text has no success ink: a finished sync takes the green of money coming in.
    <Text type="supporting" color={tone === 'success' ? 'inherit' : 'secondary'} className={tone === 'success' ? POSITIVE_AMOUNT_CLASS : undefined}>
      {children}
    </Text>
  )
}

interface ConnectorWaitingProps {
  /** A phone when the bank waits on its app; a spinner while Picsou itself works. */
  icon?: PhosphorIcon
  title: ReactNode
  hint?: ReactNode
  children?: ReactNode
  action?: ReactNode
}

/** A step that waits on the member or the bank: what to do, how long is left, a way out. */
export function ConnectorWaiting({ icon, title, hint, children, action }: ConnectorWaitingProps) {
  return (
    <div role="status" className="flex items-start gap-3">
      <span className="mt-0.5 flex shrink-0 text-muted-foreground">
        {icon ? <Icon icon={icon} size="md" /> : <Spinner size="sm" aria-hidden="true" />}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Text>{title}</Text>
        {hint && <Text type="supporting" color="secondary">{hint}</Text>}
        {children}
      </div>
      {/* Waiting on the bank's app: the phone says what to do, a spinner that something runs. */}
      {action ? <div className="shrink-0">{action}</div>
        : icon && <span className="mt-0.5 flex shrink-0 text-muted-foreground"><Spinner size="sm" aria-hidden="true" /></span>}
    </div>
  )
}

/** A block of the panel. No box: the panel sits in one already, a dialog or a card. */
export function ConnectorSection({ children, className }: { children: ReactNode, className?: string }) {
  return <div className={cn('flex flex-col gap-4', className)}>{children}</div>
}
