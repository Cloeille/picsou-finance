import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Card } from '@astryxdesign/core/Card'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { useUpdateTelemetry } from '@/features/admin/hooks'
import { shutdownTelemetry } from '@/lib/telemetry'
import type { TelemetrySettings } from '@/types/api'

/**
 * Settings → Diagnostics: the instance-wide consent to anonymous crash reports and usage counts.
 * The switch saves as it moves; it cannot move while no report server is configured, since the
 * server refuses a consent with nowhere to send.
 */
export function TelemetrySection({ settings }: { settings: TelemetrySettings }) {
  const { t } = useTranslation()
  const update = useUpdateTelemetry()
  const hintId = useId()

  // The switch shows the new position while the change travels and stays busy until the
  // settings come back (the mutation awaits their refetch), then settles on what was saved:
  // a refused change falls back on its own.
  async function onToggle(enabled: boolean) {
    try {
      await update.mutateAsync(enabled)
      // Stop reporting right now rather than waiting for the config refetch.
      if (!enabled) shutdownTelemetry()
    } catch {
      toast.error(t('telemetry.section.error'))
    }
  }

  return (
    <Card padding={5}>
      <CardHeader title={t('telemetry.section.title')} help={t('telemetry.section.description')} />
      <div className="flex flex-col gap-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('telemetry.section.toggle')}</Text>
            <Text id={hintId} type="supporting" color="secondary">
              {settings.available ? t('telemetry.section.toggleHint') : t('telemetry.section.unavailable')}
            </Text>
          </div>
          <Switch
            label={t('telemetry.section.toggle')}
            isLabelHidden
            aria-describedby={hintId}
            value={settings.available && settings.consent === 'ENABLED'}
            isDisabled={!settings.available}
            changeAction={onToggle}
          />
        </div>
        <Text type="supporting" color="secondary" className="border-t border-border pt-4">
          {t('telemetry.section.privacy')}
        </Text>
      </div>
    </Card>
  )
}
