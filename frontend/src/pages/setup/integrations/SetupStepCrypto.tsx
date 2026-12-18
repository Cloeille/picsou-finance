import { useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { BitcoinLogo } from '../components/IntegrationLogos'
import { SetupHeader } from '../components/SetupHeader'
import { useGenerateCryptoKey } from '@/features/setup/hooks'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { nextIntegrationRoute } from './navigation'

type Phase = 'idle' | 'running' | 'existed' | 'created' | 'error'

/**
 * The happy path in Docker-land is "key already exists" — the app
 * (SecretBootstrap) creates it at startup before any bean exists, so the
 * backend responds with `existed: true` and we immediately mark the
 * integration done. The UI still shows the idle-then-action flow because
 * bare-metal installs land in the `created: true` branch.
 */
export function SetupStepCrypto() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const gen = useGenerateCryptoKey()
  // Stable mutate fn for the check callback's deps — see the matching note in
  // SetupStepBoursoBank: depending on `gen.mutate` makes exhaustive-deps ask
  // for the whole unstable mutation object.
  const { mutate: generateKey } = gen
  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const markDone = useSetupFlowStore((s) => s.markIntegrationDone)

  // Start in 'running' so the mount probe doesn't need a synchronous
  // setState in its effect — the loader shows immediately either way.
  const [phase, setPhase] = useState<Phase>('running')
  const [keyPath, setKeyPath] = useState<string | null>(null)

  // Fire the idempotent key-generation endpoint. State only changes inside
  // the async mutation callbacks (allowed in effects).
  const check = useCallback(() => {
    generateKey(undefined, {
      onSuccess: (result) => {
        setKeyPath(result.path)
        setPhase(result.existed ? 'existed' : 'created')
        markDone('crypto')
      },
      onError: () => setPhase('error'),
    })
  }, [generateKey, markDone])

  // Retry button: reset the visible state, then re-run.
  const run = () => {
    setPhase('running')
    check()
  }

  /**
   * Auto-fire on mount: most self-hosters land here with the key already
   * created by the app (SecretBootstrap) at startup, so eagerly triggering
   * the idempotent endpoint gives them a single-click "Continue" experience.
   * Bare-metal users will still see the regular success state after ~100ms.
   */
  useEffect(() => {
    check()
  }, [check])

  const proceed = () => navigate(nextIntegrationRoute('crypto', selected))
  const skip = () => navigate(nextIntegrationRoute('crypto', selected))

  const successCopy = phase === 'existed' ? t('setup.crypto.existed') : t('setup.crypto.created')

  return (
    <div className="mx-auto flex w-full max-w-md flex-col gap-6">
      <div className="flex flex-col items-center gap-4">
        <BitcoinLogo className="size-9 text-foreground" />
        <SetupHeader title={t('setup.crypto.title')}>{t('setup.crypto.body')}</SetupHeader>
      </div>

      {(phase === 'idle' || phase === 'running') && (
        <div role="status" className="flex items-center justify-center gap-2">
          <Spinner size="sm" />
          <Text color="secondary">{t('setup.crypto.generating')}</Text>
        </div>
      )}

      {(phase === 'existed' || phase === 'created') && (
        <Banner
          status="success"
          role="status"
          title={successCopy}
          description={
            keyPath ? (
              <>
                {t('common.labelColon', { label: t('setup.crypto.pathLabel') })}{' '}
                <span className="font-mono break-all">{keyPath}</span>
              </>
            ) : undefined
          }
        />
      )}

      {phase === 'error' && (
        <Banner status="error" role="alert" title={t('setup.crypto.errorTitle')} description={t('setup.crypto.error')} />
      )}

      <div className="flex flex-col gap-3">
        {phase === 'error' ? (
          <Button label={t('setup.crypto.generateCta')} variant="primary" isLoading={gen.isPending} onClick={run} className="w-full" />
        ) : (
          <Button
            label={t('setup.crypto.continue')}
            variant="primary"
            isLoading={phase === 'running'}
            onClick={proceed}
            className="w-full"
          />
        )}
        <Button label={t('setup.crypto.skip')} variant="secondary" onClick={skip} className="w-full" />
      </div>
    </div>
  )
}
