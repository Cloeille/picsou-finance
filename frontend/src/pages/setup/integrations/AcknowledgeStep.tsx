import type { ComponentType } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Text } from '@astryxdesign/core/Text'
import type { AcknowledgedIntegration } from '@/features/setup/api'
import { useAcknowledgeIntegration } from '@/features/setup/hooks'
import { formatApiError } from '@/lib/errors'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { SetupHeader } from '../components/SetupHeader'
import { nextIntegrationRoute } from './navigation'

interface AcknowledgeStepProps {
  integration: AcknowledgedIntegration
  logo: ComponentType<{ className?: string }>
  /** The `setup.<copy>` keys: title, body, tip, cta, skip. */
  copy: string
  /**
   * Whether a failed acknowledgement keeps the member on the step. Connectors whose account
   * form only appears once acknowledged must; for the others it is best effort, since the
   * account can also be connected from Accounts afterwards.
   */
  blocksOnError?: boolean
}

/**
 * A connector the member signs in to later, from Accounts: the step only says how that will go,
 * then turns the connector on (or not) and moves to the next service ticked on the picker.
 */
export function AcknowledgeStep({ integration, logo: Logo, copy, blocksOnError = false }: AcknowledgeStepProps) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const ack = useAcknowledgeIntegration()
  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const markDone = useSetupFlowStore((s) => s.markIntegrationDone)

  const moveOn = () => navigate(nextIntegrationRoute(integration, selected))

  const proceed = async () => {
    try {
      await ack.mutateAsync(integration)
    } catch {
      // Said under the text, with the button still there to retry.
      if (blocksOnError) return
    }
    markDone(integration)
    moveOn()
  }

  return (
    <div className="mx-auto flex w-full max-w-md flex-col gap-6">
      <div className="flex flex-col items-center gap-4">
        <Logo className="size-9 text-foreground" />
        <SetupHeader title={t(`setup.${copy}.title`)}>{t(`setup.${copy}.body`)}</SetupHeader>
      </div>

      <Text color="secondary" className="text-center">
        {t(`setup.${copy}.tip`)}
      </Text>

      {blocksOnError && ack.isError && <Banner status="error" role="alert" title={formatApiError(ack.error, t)} />}

      <div className="flex flex-col gap-3">
        <Button label={t(`setup.${copy}.cta`)} variant="primary" isLoading={ack.isPending} onClick={() => void proceed()} className="w-full" />
        <Button label={t(`setup.${copy}.skip`)} variant="secondary" isDisabled={ack.isPending} onClick={moveOn} className="w-full" />
      </div>
    </div>
  )
}
