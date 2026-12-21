import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { useTestEnableBanking } from '@/features/setup/hooks'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { formatApiError } from '@/lib/errors'
import { SetupHeader } from '../../components/SetupHeader'
import { nextIntegrationRoute } from '../navigation'
import { EBStepActions, EBSubstepShell } from './EBSubstepShell'

type TestState =
  | { phase: 'idle' | 'running' | 'ok' }
  | { phase: 'ko'; code: string }
  | { phase: 'ko'; error: unknown }

// The codes the backend names, each with what to fix; anything else reads as unknown.
const KNOWN_CODES = new Set([
  'invalid_application_id',
  'invalid_key_id',
  'public_key_not_uploaded',
  'redirect_uri_mismatch',
  'network',
])

/**
 * One request to Enable Banking with the stored application and key. A success marks the service
 * done but waits for Continue, so the person reads that it worked; a failure says what to fix and
 * keeps the test one click away.
 */
export function EBStep5Test({ onBack }: { onBack: () => void }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const test = useTestEnableBanking()
  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const markDone = useSetupFlowStore((s) => s.markIntegrationDone)
  const updateEbDraft = useSetupFlowStore((s) => s.updateEbDraft)

  const [state, setState] = useState<TestState>({ phase: 'idle' })
  const { phase } = state

  const run = () => {
    setState({ phase: 'running' })
    test.mutate(undefined, {
      onSuccess: (result) => {
        if (result.ok) {
          setState({ phase: 'ok' })
          updateEbDraft({ tested: true })
          markDone('enablebanking')
        } else {
          setState({ phase: 'ko', code: result.code })
        }
      },
      onError: (err) => setState({ phase: 'ko', error: err }),
    })
  }

  const failureMessage = state.phase !== 'ko'
    ? null
    : 'error' in state
      ? formatApiError(state.error, t)
      : t(KNOWN_CODES.has(state.code)
        ? `setup.enablebanking.test.hints.${state.code}`
        : 'setup.enablebanking.test.hints.unknown')

  return (
    <EBSubstepShell current={5} total={5}>
      <SetupHeader title={t('setup.enablebanking.test.title')}>{t('setup.enablebanking.test.body')}</SetupHeader>

      {(phase === 'idle' || phase === 'running') && (
        <Banner
          status="info"
          title={t('setup.enablebanking.redirect.activationTitle')}
          description={t('setup.enablebanking.test.activationNotice')}
        />
      )}
      {phase === 'ok' && (
        <Banner
          status="success"
          role="status"
          title={t('setup.enablebanking.test.success')}
          description={t('setup.enablebanking.test.successBody')}
        />
      )}
      {phase === 'ko' && (
        <Banner status="error" role="alert" title={t('setup.enablebanking.test.failed')} description={failureMessage} />
      )}

      <EBStepActions>
        <Button label={t('setup.enablebanking.back')} variant="secondary" isDisabled={phase === 'running'} onClick={onBack} />
        {phase === 'ok' ? (
          <Button
            label={t('setup.enablebanking.continue')}
            variant="primary"
            onClick={() => navigate(nextIntegrationRoute('enablebanking', selected))}
          />
        ) : (
          <Button
            label={t(phase === 'ko' ? 'setup.enablebanking.test.retry' : 'setup.enablebanking.test.run')}
            variant="primary"
            isLoading={phase === 'running'}
            onClick={run}
          />
        )}
      </EBStepActions>
    </EBSubstepShell>
  )
}
