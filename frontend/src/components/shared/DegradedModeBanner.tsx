import { Banner } from '@astryxdesign/core/Banner'
import { useTranslation } from 'react-i18next'
import { useAppStore } from '@/stores/app-store'
import { useConnectivityStore } from '@/stores/connectivity-store'

/**
 * Gate: render the banner only while we're genuinely offline. When the
 * connection comes back this returns null, which unmounts the banner and
 * discards the dismissal Astryx keeps inside it — so the next outage shows a
 * fresh banner without any effect or render-phase state reset.
 */
export function DegradedModeBanner() {
  const { isConnected, isChecking } = useConnectivityStore()

  if (isConnected || isChecking) return null

  return <OfflineBanner />
}

function OfflineBanner() {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)

  // A lost connection is a failure, the one case the palette keeps red for. The title says what
  // stopped answering; the description what that means for the figures on screen.
  return (
    <Banner
      status="error"
      container="section"
      title={desktopMode ? t('error.degradedModeDesktop') : t('error.degradedMode')}
      description={t('error.degradedModeHint')}
      isDismissable
      dismissLabel={t('common.close')}
    />
  )
}
