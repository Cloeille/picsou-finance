import { useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { formatApiError } from '@/lib/errors'
import { Confetti } from './components/Confetti'
import { SetupHeader } from './components/SetupHeader'
import { INTEGRATION_LOGOS } from './components/IntegrationLogos'
import { useCompleteSetup, useSetupStatus } from '@/features/setup/hooks'
import { useSetupFlowStore, type IntegrationKey } from '@/stores/setup-flow-store'
import { consumeSetupCredentials } from '@/stores/setup-credentials'
import { authApi } from '@/features/auth/api'
import { useAuthStore } from '@/stores/auth-store'

type AutoLoginState = 'idle' | 'attempting' | 'success' | 'failed'

/**
 * Final screen. On mount:
 *   1. POST /api/setup/complete to flip setup.state to COMPLETE
 *   2. Immediately attempt auto-login with the in-memory credentials
 *      stashed by SetupStepAdmin (cleared here — one-shot consumption),
 *      or, without them, through the session the SSO callback opened
 *   3. Show the confetti + "Open my dashboard" CTA
 *
 * Auto-login is best-effort: if the /login call or the session probe
 * rejects, the CTA falls back to routing the user to /login manually.
 * setup.state is COMPLETE then, so the app behaves normally from here.
 * A failed /complete is the one dead end: setup is still open, and the
 * sign-in page would only send the user back here. It says why and offers
 * to try again instead.
 */
export function SetupStepComplete() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const complete = useCompleteSetup()
  const status = useSetupStatus()
  const { refetch: refetchStatus } = status
  const loginIntoStore = useAuthStore((s) => s.login)

  const displayName = useSetupFlowStore((s) => s.adminDisplayName)
  const completed = useSetupFlowStore((s) => s.completedIntegrations)
  const resetFlow = useSetupFlowStore((s) => s.reset)

  const [autoLogin, setAutoLogin] = useState<AutoLoginState>('idle')
  const [completeError, setCompleteError] = useState<unknown>(null)
  const ranOnce = useRef(false)

  const run = useCallback(async () => {
    setCompleteError(null)
    try {
      await complete.mutateAsync()
    } catch (err) {
      // If /complete failed because setup was already complete (410), the
      // user probably finished in another tab — proceed to auto-login
      // anyway. Any other failure leaves setup open: said below, with a retry.
      const statusCode = (err as { response?: { status?: number } })?.response?.status
      if (statusCode !== 410) {
        setCompleteError(err)
        return
      }
      // Another tab finished setup — refresh the cached status so RequireSetup
      // doesn't bounce back to /setup even if auto-login falls back to /login.
      void refetchStatus()
    }

    // No stashed password (SSO admin, or a reload mid-wizard): the session the SSO callback
    // opened may still be there. Probing it before /complete resolves would answer 503.
    const creds = consumeSetupCredentials()
    setAutoLogin('attempting')
    try {
      const user = creds ? await authApi.login(creds.username, creds.password) : await authApi.refresh()
      loginIntoStore(user)
      // Make sure RequireSetup sees fresh status on dashboard nav.
      await refetchStatus()
      setAutoLogin('success')
    } catch {
      setAutoLogin('failed')
    }
  }, [complete, loginIntoStore, refetchStatus])

  useEffect(() => {
    if (ranOnce.current) return
    ranOnce.current = true
    void run()
  }, [run])

  /**
   * On leaving this screen we clear the in-memory wizard state so a second
   * visit to /setup (e.g. an admin wiping the DB and re-running setup)
   * starts from a blank slate, not a half-filled session.
   */
  const goToDashboard = () => {
    resetFlow()
    navigate('/', { replace: true })
  }

  const goToLogin = () => {
    resetFlow()
    navigate('/login', { replace: true })
  }

  const integrationList: IntegrationKey[] = completed

  // Setup is still open: no confetti, no summary, only what failed and a retry.
  if (completeError != null) {
    return (
      <div className="mx-auto flex w-full max-w-md flex-col gap-6">
        <SetupHeader title={t('setup.complete.failed')}>{formatApiError(completeError, t)}</SetupHeader>
        <Button label={t('common.retry')} variant="primary" onClick={() => void run()} className="w-full" />
      </div>
    )
  }

  return (
    <div className="relative">
      {/* The confetti container is absolutely positioned so it never pushes
          content around. The parent is relative so pieces anchor correctly.
          It bursts once setup is closed, not while /complete may still fail. */}
      {autoLogin !== 'idle' && <Confetti />}

      <div className="relative mx-auto flex w-full max-w-md flex-col gap-6">
        <SetupHeader title={t('setup.complete.title')}>
          {displayName ? t('setup.complete.subtitle', { name: displayName }) : null}
        </SetupHeader>

        {integrationList.length > 0 ? (
          <Card padding={4}>
            <div className="flex flex-col gap-3">
              <Text weight="medium">{t('setup.complete.summaryTitle')}</Text>
              <ul className="flex flex-col gap-2.5">
                {integrationList.map((key) => {
                  const BrandLogo = INTEGRATION_LOGOS[key]
                  return (
                    <li key={key} className="flex items-center gap-3">
                      {BrandLogo && <BrandLogo className="size-5 shrink-0 text-foreground" />}
                      <Text className="min-w-0 flex-1 truncate">{t(`setup.integrations.cards.${key}.title`)}</Text>
                    </li>
                  )
                })}
              </ul>
            </div>
          </Card>
        ) : (
          <Text color="secondary" className="text-center">
            {t('setup.complete.noIntegrations')}
          </Text>
        )}

        {(complete.isPending || autoLogin === 'attempting') && (
          <div role="status" className="flex items-center justify-center gap-2">
            <Spinner size="sm" />
            <Text color="secondary">
              {complete.isPending ? t('setup.complete.completing') : t('setup.complete.loggingIn')}
            </Text>
          </div>
        )}

        {autoLogin === 'success' ? (
          <Button label={t('setup.complete.cta')} variant="primary" onClick={goToDashboard} className="w-full" />
        ) : autoLogin === 'failed' ? (
          <Button label={t('setup.complete.loginFallback')} variant="primary" onClick={goToLogin} className="w-full" />
        ) : null}
      </div>
    </div>
  )
}
