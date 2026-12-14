import { Outlet } from 'react-router'
import { useTranslation } from 'react-i18next'
import { AppSidebar } from './AppSidebar'
import { MobileBottomNav } from './MobileBottomNav'
import { DegradedModeBanner } from '@/components/shared/DegradedModeBanner'
import { DesktopUpdateBanner } from '@/components/shared/DesktopUpdateBanner'
import { TelemetryRuntime } from '@/components/shared/TelemetryRuntime'
import { InstanceStatusDialog } from '@/components/shared/InstanceStatusDialog'
import { TelemetryConsentDialog } from '@/components/shared/TelemetryConsentDialog'

export function AppLayout() {
  const { t } = useTranslation()
  return (
    <div className="flex h-screen md:p-4 md:gap-4">
      {/* Keyboard skip-link: first focusable element, jumps past the nav straight to <main>. */}
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-md focus:bg-background focus:px-4 focus:py-2 focus:text-sm focus:font-medium focus:shadow-md focus:outline-none focus:ring-2 focus:ring-ring"
      >
        {t('common.skipToContent')}
      </a>
      <AppSidebar />
      <main id="main-content" tabIndex={-1}
        className="flex min-w-0 flex-1 flex-col overflow-hidden pb-[calc(5rem+env(safe-area-inset-bottom))] outline-none md:pb-0">
        <DegradedModeBanner />
        {/* Mobile: main stops where the fixed bottom nav starts (64px bar + bottom-4 + safe area);
            the p-4 gutter matches the nav's inset-x-4 and keeps the last card off its edge.
            This is the only element that scrolls the page. `relative` makes it the containing
            block of absolutely positioned content (sr-only labels and tables): without it they
            are placed against the window and, below the fold, stretch the document, which then
            scrolls too (e2e/app-shell-scroll.spec.ts). tabIndex={-1} lets a click on the content
            focus this element rather than <main>, which does not scroll, so the arrow, Page and
            space keys scroll the page: with no scrollbar drawn, they are the keyboard's only way. */}
        <div tabIndex={-1}
          className="relative flex flex-1 flex-col overflow-auto p-4 outline-none md:px-6 md:py-[var(--main-content-pad-y)] lg:px-8">
          <div className="mx-auto flex w-full max-w-7xl flex-1 flex-col">
            <DesktopUpdateBanner />
            <Outlet />
          </div>
        </div>
      </main>
      <MobileBottomNav />
      <TelemetryRuntime />
      <TelemetryConsentDialog />
      <InstanceStatusDialog />
    </div>
  )
}
