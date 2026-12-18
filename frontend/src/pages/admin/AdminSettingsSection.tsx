import { useTranslation } from 'react-i18next'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { ErrorState } from '@/components/shared/ErrorState'
import { useAdminSettings } from '@/features/admin/hooks'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { AiActivitySection } from './sections/AiActivitySection'
import { AiCategorizationSection } from './sections/AiCategorizationSection'
import { BoursoNetworkSection } from './sections/BoursoNetworkSection'
import { EnableBankingDebugSection } from './sections/EnableBankingDebugSection'
import { EnableBankingSection } from './sections/EnableBankingSection'
import { MembersSection } from './sections/MembersSection'
import { SecuritySection } from './sections/SecuritySection'
import { TelemetrySection } from './sections/TelemetrySection'

export type AdminSettingsSectionId = 'members' | 'integrations' | 'ai' | 'diagnostics'

/**
 * One of Administration's sections of Settings, for an administrator: the members and how they
 * sign in, the bank connector, the AI, then diagnostics. They were the tabs of
 * a page of their own, reached from the account menu only.
 */
export function AdminSettingsSection({ section }: { section: AdminSettingsSectionId }) {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const { data, isLoading, isError, refetch } = useAdminSettings()

  if (isLoading) return <Skeleton height={240} />
  if (isError || !data) return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />

  return (
    <div className="flex flex-col gap-6">
      {section === 'members' && (
        <>
          <MembersSection />
          {/* The desktop app has one member and no sign-in policy to set. */}
          {!desktopMode && <SecuritySection settings={data.security} />}
        </>
      )}
      {/* The sync times live in Synchronisation only, beside the sync they set. */}
      {section === 'integrations' && (
        <>
          <EnableBankingSection settings={data.enableBanking} />
          <BoursoNetworkSection settings={data.boursoNetwork} />
        </>
      )}
      {section === 'ai' && (
        <>
          <AiCategorizationSection settings={data.ai} />
          {isAdvancedMode && <AiActivitySection />}
        </>
      )}
      {section === 'diagnostics' && (
        <>
          {isAdvancedMode && <EnableBankingDebugSection />}
          <TelemetrySection settings={data.telemetry} />
        </>
      )}
    </div>
  )
}
