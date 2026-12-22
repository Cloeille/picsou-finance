import { useState } from 'react'
import { Outlet } from 'react-router'
import { AppShell } from '@astryxdesign/core/AppShell'
import { useMediaQuery } from '@astryxdesign/core/hooks'
import { LinkProvider } from '@astryxdesign/core/Link'
import { TopNav } from '@astryxdesign/core/TopNav'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { PicsouWordmark } from '@/components/shared/PicsouWordmark'
import { AppSidebar } from './AppSidebar'
import { MobileBottomNav } from './MobileBottomNav'
import { useHideAmountsShortcut } from '@/hooks/use-hide-amounts-shortcut'
import { PrivacyToggle } from './PrivacyToggle'
import { RouterLink } from './RouterLink'
import { DegradedModeBanner } from '@/components/shared/DegradedModeBanner'
import { DesktopUpdateBanner } from '@/components/shared/DesktopUpdateBanner'
import { TelemetryRuntime } from '@/components/shared/TelemetryRuntime'
import { InstanceStatusDialog } from '@/components/shared/InstanceStatusDialog'
import { TelemetryConsentDialog } from '@/components/shared/TelemetryConsentDialog'
import { useProfileStore } from '@/stores/profile-store'

/**
 * The app frame: Astryx's AppShell with the menu at the side from 1024 px. Below that, a top bar
 * keeps the logo and the privacy eye in reach, and the tab bar's More button opens the same menu
 * as a drawer. A tablet gets the phone's frame: a 260 px menu would leave its pages too little
 * room.
 *
 * AppShell owns the skip link and the main landmark, and its main region is the only element
 * that scrolls: the document never does, so the frame cannot slide (e2e/app-shell-scroll).
 */
export function AppLayout() {
  const { t } = useTranslation()
  const [menuOpen, setMenuOpen] = useState(false)
  const activeMemberId = useProfileStore((s) => s.activeMemberId)
  // AppShell's own switch point (`breakpoint: 'lg'`): the top bar exists only without the menu.
  const compact = useMediaQuery('(width < 1024px)')
  useHideAmountsShortcut()

  return (
    <LinkProvider component={RouterLink}>
      <AppShell
        variant="surface"
        sideNav={<AppSidebar />}
        topNav={compact ? (
          <TopNav
            label={t('nav.topBar')}
            className="px-4 md:px-6"
            heading={<Link to="/" className="block rounded-md"><PicsouWordmark className="h-6" /></Link>}
            endContent={<PrivacyToggle />}
          />
        ) : undefined}
        banner={<DegradedModeBanner />}
        mobileNav={{ breakpoint: 'lg', hasToggle: false, isOpen: menuOpen, onOpenChange: setMenuOpen }}
      >
        {/* `relative`: the containing block of absolutely positioned content (sr-only labels and
            tables). Without it they are placed against the window and, below the fold, stretch
            the document, which then scrolls too. Below 1024 px the 5rem bottom padding holds the
            fixed tab bar (57 px) and leaves the last card at least 16 px above it, plus the
            safe area (e2e/mobile-layout). The sides add the safe area to their gutter as
            AppShell does around the top bar: a phone held sideways keeps the page clear of its
            camera cutout and in line with the logo. */}
        <div className="relative mx-auto flex min-h-full w-full max-w-7xl flex-col pt-4 pr-[calc(1rem+env(safe-area-inset-right))] pb-[calc(5rem+env(safe-area-inset-bottom))] pl-[calc(1rem+env(safe-area-inset-left))] md:pr-[calc(1.5rem+env(safe-area-inset-right))] md:pl-[calc(1.5rem+env(safe-area-inset-left))] lg:px-8 lg:pt-6 lg:pb-8">
          <DesktopUpdateBanner />
          {/* Another profile gets a page of its own: a draft, or the figures a list keeps while it
              loads the next ones, belong to the member they were read for. */}
          <Outlet key={activeMemberId ?? 'own'} />
        </div>
      </AppShell>
      <MobileBottomNav menuOpen={menuOpen} onOpenMenu={() => setMenuOpen(true)} />
      <TelemetryRuntime />
      <TelemetryConsentDialog />
      <InstanceStatusDialog />
    </LinkProvider>
  )
}
