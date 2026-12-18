import { useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { Key } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { authApi } from '@/features/auth/api'
import { formatSsoApiError, ssoErrorMessage } from '@/features/sso/errors'
import { useReauth, useSignInMethods } from '@/features/sso/hooks'
import { submitSsoStart } from '@/features/sso/start'
import { useMounted } from '@/hooks/use-mounted'
import { getErrorCode } from '@/lib/errors'
import { restartSsoRevalidation } from '@/lib/sso-revalidate'
import { CodeField, PasswordField } from '@/components/shared/AuthFields'

/** The action a confirmation unlocks. It is also the `resume` value an IdP round trip returns with. */
export type ReauthAction = 'export' | 'archive' | 'remove-password' | 'set-password' | 'link' | `unlink-${number}`

/** The actions on the member's sign-in methods, which Security resumes; the exports resume in Space and system. */
export type CredentialAction = Exclude<ReauthAction, 'export' | 'archive'>

/** The dialog step the confirmation is drawn in: its title and what it says above the fields. */
export interface ReauthFrame {
  title: ReactNode
  subtitle?: ReactNode
  onClose: () => void
  /** Shown above the confirmation: the account being unlinked, a note on what follows. */
  children?: ReactNode
}

interface ReauthPanelProps extends ReauthFrame {
  action: ReauthAction
  onConfirmed: () => void
  /** The final action answered REAUTH_FAILED: the proof expired before it was used. */
  expired?: boolean
}

/**
 * Confirms the user's identity before a credential change or an export, as a step of the dialog
 * that asked. With a password, the password (plus the TOTP code when 2FA is on: the server
 * requires both) mints the proof cookie here. Without one, the proof comes from a forced IdP
 * sign-in, and Settings resumes `action` from the URL on the way back.
 */
export function ReauthPanel({ action, onConfirmed, expired = false, ...frame }: ReauthPanelProps) {
  const { t } = useTranslation()
  const methods = useSignInMethods()

  if (methods.isPending) {
    return (
      <DialogLayout title={frame.title} subtitle={frame.subtitle} onClose={frame.onClose}>
        <div className="flex justify-center py-4">
          <Spinner size="md" />
        </div>
      </DialogLayout>
    )
  }
  if (!methods.data) return <Refusal frame={frame} message={formatSsoApiError(methods.error, t)} />

  const notice = expired ? t('reauth.expired') : null
  if (methods.data.hasPassword) {
    return (
      <PasswordConfirmation
        frame={frame}
        mfaEnabled={methods.data.mfaEnabled}
        notice={notice}
        onConfirmed={onConfirmed}
      />
    )
  }
  if (!methods.data.ssoEnabled) return <Refusal frame={frame} message={ssoErrorMessage(t, 'SSO_DISABLED')} />
  return <ProviderConfirmation frame={frame} action={action} providerName={methods.data.providerName} notice={notice} />
}

/** Nothing can confirm the member's identity: the reason, and a way out. */
function Refusal({ frame, message }: { frame: ReauthFrame; message: string | null }) {
  const { t } = useTranslation()
  return (
    <DialogLayout
      title={frame.title}
      subtitle={frame.subtitle}
      onClose={frame.onClose}
      error={message}
      footer={
        <DialogActions>
          <Button label={t('common.close')} variant="secondary" onClick={frame.onClose} className="picsou-touch-hit" />
        </DialogActions>
      }
    >
      {frame.children}
    </DialogLayout>
  )
}

function PasswordConfirmation({
  frame,
  mfaEnabled,
  notice,
  onConfirmed,
}: {
  frame: ReauthFrame
  mfaEnabled: boolean
  notice: string | null
  onConfirmed: () => void
}) {
  const { t } = useTranslation()
  const reauth = useReauth()
  const [password, setPassword] = useState('')
  const [totpCode, setTotpCode] = useState('')
  const [error, setError] = useState<string | null>(null)
  const ready = password.length > 0 && (!mfaEnabled || totpCode.length === 6)
  // The button is never greyed out: a press says under each field what is missing.
  const [attempted, setAttempted] = useState(false)

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (reauth.isPending) return
    if (!ready) {
      setAttempted(true)
      return
    }
    setError(null)
    try {
      await reauth.mutateAsync(mfaEnabled ? { password, totpCode } : { password })
      onConfirmed()
    } catch (err: unknown) {
      setError(formatSsoApiError(err, t))
    }
  }

  return (
    // `contents`: the form draws no box, so the layout keeps its header and footer in place.
    <form className="contents" noValidate onSubmit={handleSubmit}>
      <DialogLayout
        title={frame.title}
        subtitle={frame.subtitle}
        onClose={frame.onClose}
        error={error ?? notice}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={frame.onClose} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={t('reauth.confirm')}
              variant="primary"
              isLoading={reauth.isPending}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {frame.children}
        <PasswordField
          label={t('settings.currentPassword')}
          value={password}
          onChange={setPassword}
          autoFocus
          error={attempted && !password ? t('auth.passwordMissing') : undefined}
        />
        {mfaEnabled && (
          <CodeField
            value={totpCode}
            onChange={setTotpCode}
            error={attempted && totpCode.length !== 6 ? t('auth.mfaCodeMissing') : undefined}
          />
        )}
      </DialogLayout>
    </form>
  )
}

function ProviderConfirmation({
  frame,
  action,
  providerName,
  notice,
}: {
  frame: ReauthFrame
  action: ReauthAction
  providerName: string
  notice: string | null
}) {
  const { t } = useTranslation()
  const [redirecting, setRedirecting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const mounted = useMounted()

  // Back from the IdP can restore this page from the back/forward cache, spinner included.
  useEffect(() => {
    const onPageShow = (event: PageTransitionEvent) => {
      if (event.persisted) setRedirecting(false)
    }
    window.addEventListener('pageshow', onPageShow)
    return () => window.removeEventListener('pageshow', onPageShow)
  }, [])

  const confirm = async () => {
    setRedirecting(true)
    setError(null)
    try {
      // A fresh access token keeps the start guard and the IdP callback authenticated.
      await authApi.refresh()
      if (mounted.current) submitSsoStart({ intent: 'reauth', redirect: `/settings?resume=${action}` })
    } catch (err: unknown) {
      if (!mounted.current) return
      if (getErrorCode(err) === 'SSO_REVALIDATE') {
        restartSsoRevalidation('/settings')
        return
      }
      setRedirecting(false)
      setError(formatSsoApiError(err, t))
    }
  }

  return (
    <DialogLayout
      title={frame.title}
      subtitle={frame.subtitle}
      onClose={frame.onClose}
      error={error ?? notice}
      footer={
        <DialogActions>
          <Button label={t('common.cancel')} variant="secondary" onClick={frame.onClose} className="picsou-touch-hit" />
          <Button
            label={t('reauth.confirmWith', { provider: providerName })}
            icon={<Icon icon={Key} />}
            variant="primary"
            isLoading={redirecting}
            onClick={() => void confirm()}
            className="picsou-touch-hit"
          />
        </DialogActions>
      }
    >
      {frame.children}
      <Text type="supporting" color="secondary">{t('reauth.ssoHint', { provider: providerName })}</Text>
    </DialogLayout>
  )
}
