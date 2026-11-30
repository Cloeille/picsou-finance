import { useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useVerifyMfa } from '@/features/mfa/hooks'
import { useAppStore } from '@/stores/app-store'
import { safeRedirect, isOAuthAuthorizeRedirect } from '@/lib/utils'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { Button } from '@/components/ui/button'
import { AlertBanner } from '@/components/shared/AlertBanner'
import { BackLink } from '@/components/shared/BackLink'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Card, CardContent, CardHeader, CardTitle, CardDescription } from '@/components/ui/card'
import { CircleNotch } from '@phosphor-icons/react'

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

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setError(null)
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
        setError(t('auth.mfaInvalidCode'))
      } else {
        setError(formatApiError(err, t, 'auth.mfaGenericError'))
      }
    }
  }

  const codeInputId = 'mfa-code'
  const codePattern = isRecoveryCode ? undefined : '\\d{6}'
  const codeMaxLength = isRecoveryCode ? 16 : 6
  const codeInputMode = isRecoveryCode ? 'text' : 'numeric'

  return (
    <div className="flex min-h-dvh items-center justify-center bg-background px-4 py-10">
      <div className="mx-auto flex w-full max-w-md flex-col gap-4">
        <div>
          <BackLink to="/login" ignoreState />
        </div>
        <Card className="rounded-xl border border-border/60 py-7 ring-0 sm:py-8">
          <CardHeader className="items-center gap-1.5 px-6 text-center sm:px-8">
            <CardTitle className="text-2xl font-semibold tracking-tight sm:text-3xl">
              {t('auth.mfaTitle')}
            </CardTitle>
            <CardDescription className="text-sm leading-relaxed">
              {isRecoveryCode ? t('auth.mfaRecoveryLabel') : t('auth.mfaDesc')}
            </CardDescription>
          </CardHeader>

          <CardContent className="px-6 sm:px-8">
            <form onSubmit={handleSubmit} className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor={codeInputId} className="text-sm font-semibold">
                  {isRecoveryCode ? t('auth.mfaRecoveryLabel') : t('auth.mfaCodeLabel')}
                </Label>
                <Input
                  id={codeInputId}
                  type="text"
                  inputMode={codeInputMode}
                  pattern={codePattern}
                  maxLength={codeMaxLength}
                  value={code}
                  onChange={e => setCode(e.target.value)}
                  autoComplete="one-time-code"
                  autoFocus
                  required
                  placeholder={isRecoveryCode ? '12345678' : '123456'}
                  className="h-10 rounded-lg px-3.5 text-center font-mono text-base"
                />
              </div>

              <button
                type="button"
                onClick={() => {
                  setIsRecoveryCode(v => !v)
                  setCode('')
                  setError(null)
                }}
                className="text-xs font-medium text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              >
                {isRecoveryCode ? t('auth.mfaUseTotp') : t('auth.mfaUseRecovery')}
              </button>

              <div className="flex items-start gap-2.5 pt-0.5">
                <input
                  id="trustDevice"
                  type="checkbox"
                  checked={trustDevice}
                  onChange={e => setTrustDevice(e.target.checked)}
                  className="mt-0.5 size-4 shrink-0 rounded accent-primary"
                />
                <div className="flex flex-col gap-0.5">
                  <Label htmlFor="trustDevice" className="cursor-pointer text-sm font-medium leading-snug">
                    {t('auth.mfaTrustDevice')}
                  </Label>
                  <p className="text-sm text-muted-foreground">{t('auth.mfaTrustDeviceDesc')}</p>
                </div>
              </div>

              {error && (
                <AlertBanner variant="prominent" role="alert">{error}</AlertBanner>
              )}

              <Button
                type="submit"
                disabled={verify.isPending || code.length === 0}
                className="mt-1 h-10 w-full rounded-lg text-sm font-medium"
              >
                {verify.isPending && <CircleNotch className="size-4 animate-spin" />}
                {verify.isPending ? t('auth.mfaVerifying') : t('auth.mfaVerifyButton')}
              </Button>
            </form>
          </CardContent>
        </Card>
      </div>
    </div>
  )
}
