import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useUpdateTelemetry } from '@/features/admin/hooks'
import { useTelemetryConsentPrompt } from '@/features/telemetry/hooks'
import { useAppStore } from '@/stores/app-store'

const COLLECTED = ['collected1', 'collected2', 'collected3'] as const
const NEVER = ['never1', 'never2', 'never3'] as const

/**
 * One-time opt-in prompt, for ADMIN users only (consent is instance-wide). Shown when the server
 * has a DSN configured and nobody has answered yet — on first launch, and on the update that ships
 * the feature. Dismissing without answering only hides it for this page load; it stays UNSET
 * (= off) and asks again next time.
 */
export function TelemetryConsentDialog() {
  const { t } = useTranslation()
  // Waits for the one-time sidebar prompt so two modals never stack on first launch.
  const { open } = useTelemetryConsentPrompt()
  const dismiss = useAppStore((s) => s.dismissTelemetryConsent)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const update = useUpdateTelemetry()
  // Which answer is being saved, so only that button spins.
  const [choice, setChoice] = useState<boolean | null>(null)
  const [error, setError] = useState<string | null>(null)

  function choose(enabled: boolean) {
    setChoice(enabled)
    setError(null)
    update.mutate(enabled, {
      // Said in the dialog, which stays open for another try; a toast behind it would be missed.
      onError: () => setError(t('telemetry.consent.error')),
    })
  }

  return (
    <Dialog isOpen={open} onOpenChange={(next) => { if (!next) dismiss() }} width={560} padding={6} purpose="info">
      {open && (
        <DialogLayout
          title={t('telemetry.consent.title')}
          onClose={dismiss}
          error={error}
          footer={
            <DialogActions>
              <Button
                label={t('telemetry.consent.decline')}
                variant="secondary"
                isDisabled={update.isPending}
                isLoading={update.isPending && choice === false}
                onClick={() => choose(false)}
                className="picsou-touch-hit"
              />
              <Button
                label={t('telemetry.consent.enable')}
                variant="primary"
                isDisabled={update.isPending}
                isLoading={update.isPending && choice === true}
                onClick={() => choose(true)}
                className="picsou-touch-hit"
              />
            </DialogActions>
          }
        >
          <Text color="secondary">{t('telemetry.consent.intro')}</Text>
          <ConsentList title={t('telemetry.consent.collectedTitle')} items={COLLECTED.map((k) => t(`telemetry.consent.${k}`))} />
          <ConsentList title={t('telemetry.consent.neverTitle')} items={NEVER.map((k) => t(`telemetry.consent.${k}`))} />
          <Text type="supporting" color="secondary">
            {desktopMode ? t('telemetry.consent.tunnelDesktop') : t('telemetry.consent.tunnel')}
          </Text>
        </DialogLayout>
      )}
    </Dialog>
  )
}

function ConsentList({ title, items }: { title: string; items: string[] }) {
  const id = useId()
  return (
    <section aria-labelledby={id} className="flex flex-col gap-1.5">
      <Heading level={3} id={id}>{title}</Heading>
      <ul className="flex list-disc flex-col gap-1 pl-5 marker:text-[var(--color-icon-accent)]">
        {items.map((item) => (
          <li key={item}><Text>{item}</Text></li>
        ))}
      </ul>
    </section>
  )
}
