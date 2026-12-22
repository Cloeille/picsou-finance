import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { isInsideDesktopShell } from '@/features/desktop/shell'
import { useLoginWithRememberMe } from '@/features/mfa/hooks'
import { useSetupStatus } from '@/features/setup/hooks'
import { ssoErrorMessage } from '@/features/sso/errors'
import { useSsoInfo } from '@/features/sso/hooks'
import { submitSsoStart } from '@/features/sso/start'
import { useAppStore } from '@/stores/app-store'
import { safeRedirect, isOAuthAuthorizeRedirect } from '@/lib/utils'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { consumeSsoRevalidate, rememberSsoPreference, ssoRememberPreference } from '@/lib/sso-revalidate'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Divider } from '@astryxdesign/core/Divider'
import { Icon } from '@astryxdesign/core/Icon'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Key } from '@phosphor-icons/react'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'
import { SsoProgressScreen } from './SsoProgressScreen'

export function LoginPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  // `null` until typed in: the locked desktop app then names its own account.
  const [typedUsername, setUsername] = useState<string | null>(null)
  const [password, setPassword] = useState('')
  const [rememberMe, setRememberMe] = useState(false)
  const [showPw, setShowPw] = useState(false)
  // Set by a press of Sign in: an empty field then says so under itself, not before.
  const [submitted, setSubmitted] = useState(false)
  const [error, setError] = useState<string | null>(() => {
    const ssoError = searchParams.get('ssoError')
    return ssoError ? ssoErrorMessage(t, ssoError) : null
  })
  const [ssoRedirecting, setSsoRedirecting] = useState(false)
  const loginMutation = useLoginWithRememberMe()
  const demoMode = useAppStore(s => s.demoMode)
  const storeDesktopMode = useAppStore(s => s.desktopMode)
  const storeDesktopLockEnabled = useAppStore(s => s.desktopLockEnabled)
  const setupStatus = useSetupStatus(!demoMode)
  const desktopMode =
    setupStatus.data !== undefined ? Boolean(setupStatus.data.desktopMode) : storeDesktopMode
  const desktopLockEnabled =
    setupStatus.data !== undefined
      ? Boolean(setupStatus.data.desktopLockEnabled)
      : storeDesktopLockEnabled
  // Without a password lock nobody can type a password. In a browser the way forward is to turn
  // the lock on in the app; inside the app the automatic sign-in failed and a restart retries it.
  const desktopUnlocked = !demoMode && desktopMode && !desktopLockEnabled
  const insideDesktopShell = isInsideDesktopShell()
  const showDesktopLockNotice = desktopUnlocked && !insideDesktopShell
  const showDesktopRestartNotice = desktopUnlocked && insideDesktopShell
  // Quick start derived the local username from the space name: its owner never chose it, so
  // the form fills it in and only the password is left to type.
  const desktopUsername = setupStatus.data?.desktopUsername
  const username = typedUsername ?? desktopUsername ?? ''
  const passwordInput = useRef<HTMLInputElement>(null)
  // The name can arrive after someone started typing one: their field keeps the cursor.
  const usernameUntouched = typedUsername === null
  useEffect(() => {
    if (desktopUsername && usernameUntouched) passwordInput.current?.focus()
  }, [desktopUsername, usernameUntouched])
  const navigate = useNavigate()
  const redirect = safeRedirect(searchParams.get('redirect'))
  const ssoInfo = useSsoInfo(!demoMode)
  const sso = !demoMode && ssoInfo.data?.enabled ? ssoInfo.data : null
  const ssoSettled = ssoInfo.isSuccess || ssoInfo.isError
  const revalidationHandled = useRef(false)

  const startSso = (remember: boolean) => {
    setSsoRedirecting(true)
    submitSsoStart({ intent: 'login', redirect, rememberMe: remember })
  }

  const handleSsoClick = () => {
    rememberSsoPreference(rememberMe)
    startSso(rememberMe)
  }

  // After an SSO_REVALIDATE refusal, restart the IdP round trip without a click. The one-shot
  // flag is read only once the SSO info has answered; read earlier, it would be spent while
  // the provider is still unknown.
  const restartRevalidation = useEffectEvent(() => {
    if (consumeSsoRevalidate() && sso) startSso(ssoRememberPreference())
  })
  useEffect(() => {
    if (!ssoSettled || revalidationHandled.current) return
    revalidationHandled.current = true
    restartRevalidation()
  }, [ssoSettled])

  // Back from the IdP can restore this page from the back/forward cache, spinner included.
  useEffect(() => {
    const onPageShow = (event: PageTransitionEvent) => {
      if (event.persisted) setSsoRedirecting(false)
    }
    window.addEventListener('pageshow', onPageShow)
    return () => window.removeEventListener('pageshow', onPageShow)
  }, [])

  // A /oauth2/ target is the backend authorize endpoint (native app login) — hand off with a
  // full-page navigation so the server resumes the flow; everything else is an in-app SPA route.
  const finishLogin = (target: string) => {
    if (isOAuthAuthorizeRedirect(target)) window.location.assign(target)
    else navigate(target, { replace: true })
  }

  const usernameMissing = username.trim() === ''
  const passwordMissing = password === ''

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitted(true)
    setError(null)
    if (usernameMissing || passwordMissing || loginMutation.isPending) return
    try {
      const result = await loginMutation.mutateAsync({ username, password, rememberMe })
      if (result.mfaRequired) {
        // Branch off to /login/mfa — the mfa_challenge cookie is now set.
        // Forward both the post-MFA redirect target and the rememberMe flag
        // so the user's preference survives the second hop. (Server-side, the
        // remember_me claim was already encoded into the mfa_challenge JWT —
        // the URL param is purely UI state for the trust-device checkbox.)
        const params = new URLSearchParams()
        if (redirect && redirect !== '/') params.set('redirect', redirect)
        if (rememberMe) params.set('rememberMe', '1')
        const qs = params.toString()
        navigate(`/login/mfa${qs ? `?${qs}` : ''}`)
        return
      }
      finishLogin(redirect)
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      const ax = err as { response?: unknown; message?: string }
      if (!ax.response) {
        setError(desktopMode ? t('auth.networkErrorDesktop') : t('auth.networkError'))
      } else if (status === 401) {
        setError(t('auth.error'))
      } else {
        setError(formatApiError(err, t, 'auth.loginGenericError'))
      }
    }
  }

  if (ssoRedirecting) return <SsoProgressScreen message={t('auth.sso.redirecting')} />

  return (
    <PublicPage>
      {(showDesktopLockNotice || showDesktopRestartNotice) && (
        <Banner
          role="status"
          status="info"
          title={showDesktopRestartNotice ? t('desktop.autologinFailed.title') : t('desktop.oauthLogin.title')}
          description={
            showDesktopRestartNotice ? t('desktop.autologinFailed.description') : t('desktop.oauthLogin.description')
          }
        />
      )}

      <PublicCard title={t('auth.login')} subtitle={t('auth.loginTagline')}>
        {!demoMode && ssoInfo.isError && (
          <Banner
            role="alert"
            status="error"
            title={t('auth.sso.infoError')}
            endContent={
              <Button label={t('common.retry')} variant="secondary" size="sm" onClick={() => void ssoInfo.refetch()} />
            }
          />
        )}
        {sso && (
          <>
            <Button
              label={t('auth.sso.button', { provider: sso.providerName })}
              variant="secondary"
              icon={<Icon icon={Key} />}
              onClick={handleSsoClick}
              className="w-full"
            />
            <Divider label={t('auth.sso.or')} />
          </>
        )}

        <form noValidate onSubmit={handleSubmit} className="flex flex-col gap-5">
          <TextInput
            label={t('auth.username')}
            value={username}
            onChange={setUsername}
            autoComplete="username"
            autoCapitalize="none"
            hasSpellCheck={false}
            status={submitted && usernameMissing ? { type: 'error', message: t('auth.usernameMissing') } : undefined}
          />
          <div className="flex flex-col gap-2">
            <PasswordField
              ref={passwordInput}
              label={t('auth.password')}
              value={password}
              onChange={setPassword}
              revealed={showPw}
              error={submitted && passwordMissing ? t('auth.passwordMissing') : undefined}
            />
            <FieldToggle
              label={showPw ? t('auth.hidePassword') : t('auth.showPassword')}
              onClick={() => setShowPw(v => !v)}
            />
          </div>
          <CheckboxInput
            label={t('auth.rememberMe')}
            description={t('auth.rememberMeDesc')}
            value={rememberMe}
            onChange={setRememberMe}
          />

          {error && <Banner role="alert" status="error" title={error} />}

          <Button
            type="submit"
            label={t('auth.loginButton')}
            variant="primary"
            isLoading={loginMutation.isPending}
            className="w-full"
          />
        </form>
      </PublicCard>
    </PublicPage>
  )
}
