import { useTranslation } from 'react-i18next'
import { Link } from '@astryxdesign/core/Link'
import { TextInput } from '@astryxdesign/core/TextInput'

interface PasswordFieldProps {
  label: string
  value: string
  onChange: (value: string) => void
  /** `off` for a secret that is not an account password, such as an archive passphrase. */
  autoComplete?: 'current-password' | 'new-password' | 'off'
  autoFocus?: boolean
  maxLength?: number
  /** A line under the label, such as the length a new password needs. */
  description?: string
  error?: string
  /** Shown in clear, by a switch the caller draws for its fields together. */
  revealed?: boolean
  /** For a caller that moves the cursor here once the field above is filled for the member. */
  ref?: React.Ref<HTMLInputElement>
}

/** A password the member types to prove who they are, or a new one. */
export function PasswordField({
  label,
  value,
  onChange,
  autoComplete = 'current-password',
  autoFocus,
  maxLength,
  description,
  error,
  revealed = false,
  ref,
}: PasswordFieldProps) {
  return (
    <TextInput
      ref={ref}
      // Astryx's field names no `maxLength` but hands its other props to the <input>.
      {...(maxLength ? ({ maxLength } as Record<string, unknown>) : {})}
      type={revealed ? 'text' : 'password'}
      label={label}
      description={description}
      value={value}
      onChange={onChange}
      autoComplete={autoComplete}
      autoCapitalize="none"
      hasSpellCheck={false}
      hasAutoFocus={autoFocus}
      status={error ? { type: 'error', message: error } : undefined}
    />
  )
}

interface CodeFieldProps {
  value: string
  onChange: (value: string) => void
  /** A recovery code rather than the six digits of the authenticator app. */
  recovery?: boolean
  autoFocus?: boolean
  error?: string
}

/**
 * The code of the authenticator app: six digits, anything else dropped as it is typed or pasted,
 * so a code copied with a space still fits. A recovery code is taken as typed. No placeholder:
 * a sample code in the field reads as one already typed.
 */
export function CodeField({ value, onChange, recovery = false, autoFocus, error }: CodeFieldProps) {
  const { t } = useTranslation()
  return (
    <TextInput
      label={recovery ? t('auth.mfaRecoveryLabel') : t('auth.mfaCodeLabel')}
      value={value}
      onChange={(raw) => onChange(recovery ? raw.slice(0, 16) : raw.replace(/\D/g, '').slice(0, 6))}
      inputMode={recovery ? 'text' : 'numeric'}
      autoComplete="one-time-code"
      autoCapitalize="none"
      hasSpellCheck={false}
      hasAutoFocus={autoFocus}
      status={error ? { type: 'error', message: error } : undefined}
    />
  )
}

/**
 * A switch under the fields (show the password, use a recovery code instead), written as a link so
 * it starts on the fields' left edge instead of a button's padding further in. Its words say what
 * a press does, so it carries no pressed state.
 */
export function FieldToggle({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <span className="self-start">
      <Link isStandalone type="supporting" onClick={onClick} className="picsou-touch-hit relative">
        {label}
      </Link>
    </span>
  )
}
