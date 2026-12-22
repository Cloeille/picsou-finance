import { useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { BoursoBankLogo } from '../components/IntegrationLogos'
import { SetupHeader } from '../components/SetupHeader'
import { useBoursoBankHealth } from '@/features/setup/hooks'
import { useAppStore } from '@/stores/app-store'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { nextIntegrationRoute } from './navigation'

type Phase = 'checking' | 'ok' | 'ko'

/**
 * Auto-pings the sidecar on mount. The backend flips the enabled flag on
 * success, so we only need to mark the integration done in the local store
 * and route forward. On failure we stay on this screen so the user can
 * start the container and retry without losing wizard position.
 */
export function SetupStepBoursoBank() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const health = useBoursoBankHealth()
  // Pull out the referentially-stable mutate fn so the check callback can
  // depend on it directly — depending on `health.mutate` makes exhaustive-deps
  // ask for the whole (unstable) mutation object instead.
  const { mutate: probeHealth } = health
  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const markDone = useSetupFlowStore((s) => s.markIntegrationDone)

  const [phase, setPhase] = useState<Phase>('checking')
  const [detail, setDetail] = useState<string | null>(null)

  // Fire the health probe. State only changes inside the async mutation
  // callbacks (allowed in effects) — not synchronously in the effect body.
  const check = useCallback(() => {
    probeHealth(undefined, {
      onSuccess: (result) => {
        if (result.ok) {
          setPhase('ok')
          markDone('boursobank')
        } else {
          setPhase('ko')
          // An empty hint would leave the banner with a title and nothing to do: fall back to ours.
          setDetail(result.hint || null)
        }
      },
      onError: () => {
        setPhase('ko')
        setDetail(null)
      },
    })
  }, [probeHealth, markDone])

  // Retry button: reset the visible state, then re-probe.
  const run = () => {
    setPhase('checking')
    setDetail(null)
    check()
  }

  useEffect(() => {
    check()
  }, [check])

  const proceed = () => navigate(nextIntegrationRoute('boursobank', selected))

  return (
    <div className="mx-auto flex w-full max-w-md flex-col gap-6">
      <div className="flex flex-col items-center gap-4">
        <BoursoBankLogo className="size-9 text-foreground" />
        <SetupHeader title={t('setup.bourso.title')}>{t('setup.bourso.body')}</SetupHeader>
      </div>

      {phase === 'checking' && (
        <div role="status" className="flex items-center justify-center gap-2">
          <Spinner size="sm" />
          <Text color="secondary">{t('setup.bourso.pinging')}</Text>
        </div>
      )}

      {phase === 'ok' && <Banner status="success" role="status" title={t('setup.bourso.ok')} />}

      {phase === 'ko' && (
        <Banner
          status="error"
          role="alert"
          title={t('setup.bourso.downTitle')}
          description={detail ?? (desktopMode ? t('setup.bourso.downHintDesktop') : t('setup.bourso.downHint'))}
        />
      )}

      <div className="flex flex-col gap-3">
        {phase === 'ko' ? (
          <Button label={t('setup.bourso.retry')} variant="primary" isLoading={health.isPending} onClick={run} className="w-full" />
        ) : (
          <Button
            label={t('setup.bourso.continue')}
            variant="primary"
            isLoading={phase === 'checking'}
            onClick={proceed}
            className="w-full"
          />
        )}
        <Button label={t('setup.bourso.skip')} variant="secondary" onClick={proceed} className="w-full" />
      </div>
    </div>
  )
}
