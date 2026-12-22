import { useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useVerifyMfa } from '@/features/mfa/hooks'
import { useAppStore } from '@/stores/app-store'
import { safeRedirect, isOAuthAuthorizeRedirect } from '@/lib/utils'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Link } from '@astryxdesign/core/Link'
import { CodeField, FieldToggle } from '@/components/shared/AuthFields'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

/**
 * Second step of the MFA login flow. Reached only after `/auth/login`
 * returned `mfaRequired:true`; relies on the mfa_challenge HttpOnly cookie
 * the server set on that response. No `from`-state validation here — the
 * server enforces the challenge cookie's existence and freshness.
 */
export function MfaChallengePage() {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const verify = useVerifyMfa()
  const navigate = useNavigate()
  const [searchParams] = useSearchParams()
  const redirect = safeRedirect(searchParams.get('redirect'))
  const rememberMeFromUrl = searchParams.get('rememberMe') === '1'

  const [code, setCode] = useState('')
  const [isRecoveryCode, setIsRecoveryCode] = useState(false)
  // Trust-device checkbox: pre-checked iff the user ticked "Remember Me" on the
  // login form. Asking again here would be redundant, but they can opt out
  // before submitting the second factor.
  const [trustDevice, setTrustDevice] = useState(rememberMeFromUrl)
  const [error, setError] = useState<string | null>(null)
  // A refused code is the field's own problem, said under it; the rest goes in a banner.
  const [codeError, setCodeError] = useState<string | null>(null)
  // Set by a press of Verify: a missing or short code then says so under the field, not before.
  const [submitted, setSubmitted] = useState(false)
  const codeIncomplete = isRecoveryCode ? code.trim() === '' : code.length !== 6

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitted(true)
    setError(null)
    setCodeError(null)
    if (codeIncomplete || verify.isPending) return
    try {
      await verify.mutateAsync({ code, isRecoveryCode, trustDevice })
      // A /oauth2/ target (native app login) is server-handled — full-navigate to resume the
      // OAuth flow; any other target is an in-app SPA route.
      if (isOAuthAuthorizeRedirect(redirect)) window.location.assign(redirect)
      else navigate(redirect, { replace: true })
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      const ax = err as { response?: unknown; message?: string }
      if (!ax.response) {
        setError(desktopMode ? t('auth.networkErrorDesktop') : t('auth.networkError'))
      } else if (status === 401) {
        // Most likely the mfa_challenge cookie expired (default 5 minutes)
        // or the user lingered on this page. Send them back to /login.
        setError(t('auth.mfaSessionExpired'))
        setTimeout(() => navigate('/login', { replace: true }), 1500)
      } else if (status === 429) {
        setError(t('auth.mfaTooManyAttempts'))
      } else if (status === 400) {
        setCodeError(t('auth.mfaInvalidCode'))
      } else {
        setError(formatApiError(err, t, 'auth.mfaGenericError'))
      }
    }
  }

  return (
    <PublicPage>
      <PublicCard
        title={t('auth.mfaTitle')}
        subtitle={isRecoveryCode ? t('auth.mfaRecoveryDesc') : t('auth.mfaDesc')}
      >
        <form noValidate onSubmit={handleSubmit} className="flex flex-col gap-5">
          <div className="flex flex-col gap-2">
            {/* Keyed: the field changes kind, so it starts empty rather than with the other's text. */}
            <CodeField
              key={String(isRecoveryCode)}
              value={code}
              onChange={(value) => {
                setCode(value)
                setCodeError(null)
              }}
              recovery={isRecoveryCode}
              autoFocus
              error={
                submitted && codeIncomplete
                  ? isRecoveryCode ? t('auth.mfaRecoveryMissing') : t('auth.mfaCodeMissing')
                  : codeError ?? undefined
              }
            />
            <FieldToggle
              label={isRecoveryCode ? t('auth.mfaUseTotp') : t('auth.mfaUseRecovery')}
              onClick={() => {
                setIsRecoveryCode(v => !v)
                setCode('')
                setSubmitted(false)
                setCodeError(null)
                setError(null)
              }}
            />
          </div>
          <CheckboxInput
            label={t('auth.mfaTrustDevice')}
            description={t('auth.mfaTrustDeviceDesc')}
            value={trustDevice}
            onChange={setTrustDevice}
          />

          {error && <Banner role="alert" status="error" title={error} />}

          <Button
            type="submit"
            label={t('auth.mfaVerifyButton')}
            variant="primary"
            isLoading={verify.isPending}
            className="w-full"
          />
        </form>
        {/* Always the sign-in page, never where the member came from: the challenge is spent there. */}
        <span className="self-center">
          <Link href="/login" isStandalone type="supporting">{t('auth.mfaBackToLogin')}</Link>
        </span>
      </PublicCard>
    </PublicPage>
  )
}
