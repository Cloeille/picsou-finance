import { useState } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { TextInput } from '@astryxdesign/core/TextInput'
import { ImportArchiveEntry } from './components/ImportArchiveEntry'
import { SetupHeader } from './components/SetupHeader'
import { useDesktopQuickStart } from '@/features/setup/hooks'
import { formatApiError } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'

interface DesktopWelcomeStepProps {
  legacyPostgresDetected?: boolean
}

/**
 * The whole setup of the desktop app, in one screen: the app signs its single member in by
 * itself, so there is no account, security or integration step. An optional name, then the
 * dashboard; restoring an archive from another install stays one click away below.
 */
export function DesktopWelcomeStep({ legacyPostgresDetected }: DesktopWelcomeStepProps = {}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const storeLegacyPostgresDetected = useAppStore((s) => s.legacyPostgresDetected)
  const showLegacyPostgresNotice = desktopMode && (legacyPostgresDetected ?? storeLegacyPostgresDetected)
  const [displayName, setDisplayName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const quickStart = useDesktopQuickStart()

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    if (quickStart.isPending) return
    setError(null)
    try {
      await quickStart.mutateAsync({ displayName: displayName.trim() || undefined })
      navigate('/', { replace: true })
    } catch (err: unknown) {
      setError(formatApiError(err, t, 'desktop.onboarding.error'))
    }
  }

  return (
    <div className="mx-auto flex w-full max-w-md animate-hello-in flex-col gap-8">
      <SetupHeader title={t('desktop.onboarding.title')}>{t('desktop.onboarding.subtitle')}</SetupHeader>

      {showLegacyPostgresNotice && (
        <Banner
          status="info"
          role="status"
          title={t('desktop.onboarding.legacyPostgresTitle')}
          description={t('desktop.onboarding.legacyPostgresBody')}
        />
      )}

      <form onSubmit={handleSubmit} className="flex flex-col gap-5" noValidate>
        <TextInput
          // Astryx's field names no `maxLength` but hands its other props to the <input>.
          {...({ maxLength: 80 } as Record<string, unknown>)}
          label={t('desktop.onboarding.nameLabel')}
          isOptional
          placeholder={t('desktop.onboarding.namePlaceholder')}
          value={displayName}
          onChange={setDisplayName}
          hasAutoFocus
          width="100%"
        />

        {error && <Banner status="error" role="alert" title={error} />}

        <Button
          type="submit"
          label={t('desktop.onboarding.cta')}
          variant="primary"
          isLoading={quickStart.isPending}
          className="w-full"
        />
      </form>

      <div className="flex justify-center">
        <ImportArchiveEntry />
      </div>
    </div>
  )
}
