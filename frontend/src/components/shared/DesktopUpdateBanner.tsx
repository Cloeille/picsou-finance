import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { DownloadSimple } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { useAppStore } from '@/stores/app-store'
import { useDesktopUpdateBridge, useDesktopUpdateStore } from '@/stores/desktop-update-store'

export function DesktopUpdateBanner() {
  useDesktopUpdateBridge()

  const { t } = useTranslation()
  const enabled = useDesktopUpdateStore((s) => s.enabled)
  const availableVersion = useDesktopUpdateStore((s) => s.availableVersion)
  const checking = useDesktopUpdateStore((s) => s.checking)
  const installing = useDesktopUpdateStore((s) => s.installing)
  const installUpdate = useDesktopUpdateStore((s) => s.installUpdate)
  const dismissedVersion = useAppStore((s) => s.dismissedDesktopUpdateVersion)
  const setDismissedVersion = useAppStore((s) => s.setDismissedDesktopUpdateVersion)

  if (!enabled || !availableVersion || dismissedVersion === availableVersion) {
    return null
  }

  return (
    // role=status: the banner appears while the member reads a page, on the updater's event.
    // Keyed by version so a dismissal Astryx keeps inside it never hides a newer release.
    <div role="status" className="mb-4">
      <Banner
        key={availableVersion}
        status="info"
        icon={<Icon icon={DownloadSimple} />}
        title={t('desktop.update.bannerTitle', { version: availableVersion })}
        endContent={(
          <Button
            type="button"
            label={installing ? t('desktop.update.installing') : t('desktop.update.install')}
            // Primary, as it always was: a secondary button's grey fill vanishes on the
            // banner's grey wash, and installing is the one thing this banner offers.
            variant="primary"
            size="sm"
            isLoading={installing}
            isDisabled={installing || checking}
            onClick={() => void installUpdate()}
          />
        )}
        // Closing while the installer runs would hide the only sign that it is running.
        isDismissable={!installing}
        dismissLabel={t('common.close')}
        onDismiss={() => setDismissedVersion(availableVersion)}
      />
    </div>
  )
}
