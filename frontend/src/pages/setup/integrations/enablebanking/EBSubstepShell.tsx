import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { nextIntegrationRoute } from '../navigation'

interface EBSubstepShellProps {
  current: number
  total: number
  children: ReactNode
}

/**
 * The frame of every Enable Banking step: where the person is among the five, a bar that fills
 * with them, and a way past Enable Banking that changes nothing on the server.
 */
export function EBSubstepShell({ current, total, children }: EBSubstepShellProps) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const position = t('setup.enablebanking.substep', { current, total })

  return (
    <div className="mx-auto flex w-full max-w-xl flex-col gap-6">
      <div className="flex flex-col gap-2">
        {/* The skip button names the service, so the step count can stay short and the button
            keeps its whole label on a phone. */}
        <div className="flex items-center justify-between gap-4">
          <Text color="secondary" weight="medium">{t('setup.enablebanking.substepShort', { current, total })}</Text>
          <Button
            label={t('setup.enablebanking.skip')}
            variant="ghost"
            size="sm"
            onClick={() => navigate(nextIntegrationRoute('enablebanking', selected))}
            className="shrink-0"
          />
        </div>
        <ProgressBar label={position} isLabelHidden value={current} max={total} />
      </div>
      {children}
    </div>
  )
}

/** Back on the left, the step's one primary action on the right; stacked, primary first, on a phone. */
export function EBStepActions({ children }: { children: ReactNode }) {
  return <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-between">{children}</div>
}
