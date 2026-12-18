import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useSearchParams } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { TextInput } from '@astryxdesign/core/TextInput'
import { cn } from '@/lib/utils'
import { formatSsoApiError, ssoErrorMessage } from '@/features/sso/errors'
import { setupAdminSchema } from '@/features/setup/schemas'
import { useSetupStatus, useSubmitAdmin } from '@/features/setup/hooks'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { stashSetupCredentials } from '@/stores/setup-credentials'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { SetupAdminSso } from './SetupAdminSso'
import { SetupHeader } from './components/SetupHeader'

/**
 * The colours a member's avatar can take, stored as hex in the member's row. Six, named for a
 * screen reader: more would only slow down a step meant to be quick.
 */
const AVATAR_SWATCHES = [
  { hex: '#6366f1', name: 'indigo' },
  { hex: '#ec4899', name: 'pink' },
  { hex: '#10b981', name: 'emerald' },
  { hex: '#f59e0b', name: 'amber' },
  { hex: '#ef4444', name: 'red' },
  { hex: '#3b82f6', name: 'blue' },
] as const

/** A rough strength, as advice only: the server's rule is the eight characters the schema asks. */
function scorePassword(pw: string): 0 | 1 | 2 | 3 | 4 {
  let score = 0
  if (pw.length >= 10) score++
  if (pw.length >= 14) score++
  if (/[a-z]/.test(pw) && /[A-Z]/.test(pw)) score++
  if (/\d/.test(pw) && /[^a-zA-Z0-9]/.test(pw)) score++
  return Math.min(score, 4) as 0 | 1 | 2 | 3 | 4
}

const STRENGTH_KEY: Record<0 | 1 | 2 | 3 | 4, string> = {
  0: 'setup.admin.strength.weak',
  1: 'setup.admin.strength.weak',
  2: 'setup.admin.strength.fair',
  3: 'setup.admin.strength.good',
  4: 'setup.admin.strength.strong',
}

/** With an SSO admin group configured, the server refuses the password form: only SSO is offered. */
export function SetupStepAdmin() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const { data: status } = useSetupStatus()
  const sso = status?.sso
  const ssoError = searchParams.get('ssoError')

  return (
    <div className="mx-auto flex w-full max-w-md flex-col gap-8">
      <SetupHeader title={t('setup.admin.title')}>{t('setup.admin.subtitle')}</SetupHeader>
      {ssoError && <Banner role="alert" status="error" title={ssoErrorMessage(t, ssoError)} />}
      {sso?.adminBootstrap ? <SetupAdminSso sso={sso} /> : <AdminPasswordForm />}
    </div>
  )
}

function AdminPasswordForm() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const setAdminDisplayName = useSetupFlowStore((s) => s.setAdminDisplayName)
  const submitAdmin = useSubmitAdmin()

  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [displayName, setDisplayName] = useState('')
  // A default picked once at mount: the lazy initializer keeps Math.random() out of render.
  const [avatarColor, setAvatarColor] = useState(
    () => AVATAR_SWATCHES[Math.floor(Math.random() * AVATAR_SWATCHES.length)].hex,
  )
  const [showPassword, setShowPassword] = useState(false)
  // Set by a press of Create: each field then says under itself what keeps it from being sent.
  const [submitted, setSubmitted] = useState(false)

  const parsed = setupAdminSchema.safeParse({ username, password, displayName, avatarColor })
  const fieldError = (field: 'username' | 'password') => {
    if (!submitted || parsed.success) return undefined
    const issue = parsed.error.issues.find((i) => i.path[0] === field)
    return issue ? t(issue.message) : undefined
  }
  const score = scorePassword(password)

  // `mutate`, not `mutateAsync`: a refusal shows through `submitAdmin.error`.
  const onSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitted(true)
    if (!parsed.success) {
      // The focus goes to the first field that says what is wrong, once it has rendered.
      const form = e.currentTarget as HTMLFormElement
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    if (submitAdmin.isPending) return
    const name = parsed.data.displayName?.trim() || parsed.data.username
    submitAdmin.mutate(
      { username: parsed.data.username, password: parsed.data.password, displayName: name, avatarColor },
      {
        onSuccess: () => {
          setAdminDisplayName(name)
          stashSetupCredentials(parsed.data.username, parsed.data.password)
          navigate('/setup/security')
        },
      },
    )
  }

  return (
    <form onSubmit={onSubmit} className="flex flex-col gap-5" noValidate>
      <TextInput
        label={t('setup.admin.username')}
        description={t('setup.admin.usernameHint')}
        value={username}
        onChange={setUsername}
        autoComplete="username"
        autoCapitalize="none"
        hasSpellCheck={false}
        hasAutoFocus
        status={fieldError('username') ? { type: 'error', message: fieldError('username')! } : undefined}
      />

      <div className="flex flex-col gap-2">
        <PasswordField
          label={t('setup.admin.password')}
          // Empty, the field says what it needs; typed, how strong the password is.
          description={password ? t(STRENGTH_KEY[score]) : t('setup.admin.passwordHint')}
          value={password}
          onChange={setPassword}
          autoComplete="new-password"
          revealed={showPassword}
          error={fieldError('password')}
        />
        {password && (
          <div className="flex gap-1" aria-hidden="true">
            {[0, 1, 2, 3].map((i) => (
              <span
                key={i}
                className={cn('h-1 flex-1 rounded-full transition-colors', i < Math.max(score, 1) ? 'bg-primary' : 'bg-muted')}
              />
            ))}
          </div>
        )}
        <FieldToggle
          label={showPassword ? t('setup.admin.hidePassword') : t('setup.admin.showPassword')}
          onClick={() => setShowPassword((v) => !v)}
        />
      </div>

      <TextInput
        label={t('setup.admin.displayName')}
        description={t('setup.admin.displayNameHint')}
        value={displayName}
        onChange={setDisplayName}
        autoComplete="name"
        isOptional
      />

      {/* Native radios, so the arrow keys move between colours; each swatch rings its own focus. */}
      <fieldset className="flex flex-col gap-3">
        <legend className="mb-3 text-sm font-medium">{t('setup.admin.avatarColor')}</legend>
        <div className="flex flex-wrap gap-3">
          {AVATAR_SWATCHES.map(({ hex, name }) => {
            const active = avatarColor === hex
            return (
              <label
                key={hex}
                className={cn(
                  'size-9 cursor-pointer rounded-full border-2 transition-[border-color,box-shadow]',
                  'has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
                  active ? 'border-background ring-2 ring-foreground' : 'border-transparent',
                )}
                style={{ backgroundColor: hex }}
              >
                <input
                  type="radio"
                  name="avatar-color"
                  value={hex}
                  checked={active}
                  onChange={() => setAvatarColor(hex)}
                  aria-label={t(`setup.admin.colors.${name}`)}
                  className="sr-only"
                />
              </label>
            )
          })}
        </div>
      </fieldset>

      {submitAdmin.error && (
        <Banner role="alert" status="error" title={formatSsoApiError(submitAdmin.error, t, 'setup.admin.submitError')} />
      )}

      <Button type="submit" label={t('setup.admin.cta')} variant="primary" isLoading={submitAdmin.isPending} className="mt-1 w-full" />
    </form>
  )
}
