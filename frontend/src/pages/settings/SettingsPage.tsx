import { Suspense, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useSearchParams } from 'react-router'
import { Card } from '@astryxdesign/core/Card'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { resolveBackTarget } from '@/lib/back-navigation'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { ManageTab } from '@/pages/budget/ManageTab'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { useWebInstallStore } from '@/stores/web-install-store'
import { InstallPicsouButton } from './InstallPicsouButton'
import { SettingsNav } from './SettingsNav'
import type { SettingsSectionId } from './settings-paths'
import { requestedSection, visibleSections } from './settings-sections'
import { AccessKeysSection } from './sections/AccessKeysSection'
import { AccountCard } from './sections/AccountCard'
import { AppearanceSection } from './sections/AppearanceSection'
import { ConnectedAppsSection } from './sections/ConnectedAppsSection'
import { ProfileSection } from './sections/ProfileSection'
import { SyncSettingsSection } from './sections/SyncSettingsSection'
import { SystemSection } from './sections/SystemSection'
import { DesktopLockCard } from './security/DesktopLockCard'
import { SecuritySection } from './security/SecuritySection'

// Administration's sections load apart: most members never open them, and they bring the bank
// connector's, the AI's and the members' screens with them.
const AdminSettingsSection = lazyWithRetry(() =>
  import('@/pages/admin/AdminSettingsSection').then((m) => ({ default: m.AdminSettingsSection })),
)

/** A titled card around a section's block that brings no card of its own yet. */
function SettingsCard({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <Card padding={5}>
      {/* What the section is for, behind the title's info icon rather than a line under it. */}
      <CardHeader title={title} help={hint} />
      {children}
    </Card>
  )
}

/**
 * Settings: the list of sections is the page, and each section opens on a page of its own with the
 * way back to the list, at every width. A list standing beside the section repeated the app's own
 * sidebar: two columns of links side by side. A section is `?tab=<id>`, the addresses the former
 * tabs had.
 */
export function SettingsPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const location = useLocation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const installed = useWebInstallStore((s) => s.offer === 'installed')

  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  const access = { isAdvancedMode, isAdmin, desktopUnlocked: desktopMode && !desktopLockEnabled }
  const sections = visibleSections(access)
  const requested = requestedSection(searchParams, access)
  const shownSection = sections.find((section) => section.id === requested)

  const install = !desktopMode && !installed ? <InstallPicsouButton /> : undefined
  // A section returns where the member came from: the Budget for the AI it linked to, the list of
  // sections otherwise.
  const backTo = resolveBackTarget('/settings', location.state, `${location.pathname}${location.search}`)

  return (
    <div>
      {shownSection ? (
        <>
          <PageHeader
            title={t(shownSection.labelKey)}
            back={{ to: backTo, label: backTo === '/settings' ? t('settings.title') : undefined, ignoreState: true }}
          />
          <SectionContent section={shownSection.id} label={t(shownSection.labelKey)} />
        </>
      ) : (
        <>
          <PageHeader title={t('settings.title')} actions={install} />
          <SettingsNav sections={sections} />
        </>
      )}
    </div>
  )
}

function SectionContent({ section, label }: { section: SettingsSectionId; label: string }) {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')

  return (
    // Named by its section, which the title above it shows.
    <section aria-label={label} className="flex min-w-0 flex-col gap-6">
      {section === 'appearance' && <AppearanceSection />}

      {section === 'profile' && (
        <>
          <AccountCard />
          <SettingsCard title={t('settings.profile.title')} hint={t('settings.profile.description')}>
            <ProfileSection />
          </SettingsCard>
        </>
      )}

      {section === 'security' && (
        <>
          {desktopMode && isAdmin && <DesktopLockCard />}
          {/* No lock: sign-in methods, two-factor and trusted devices have nothing to act on. */}
          {(!desktopMode || desktopLockEnabled || isAdvancedMode) && <SecuritySection />}
        </>
      )}

      {section === 'sync' && <SyncSettingsSection isAdmin={isAdmin} />}

      {/* The budget's categories, rules, pay cycle, logos and automatic classification: they
          were a seventh tab of the Budget, apart from every other setting. */}
      {section === 'budget' && <ManageTab />}

      {section === 'api' && (
        <>
          <AccessKeysSection />
          <ConnectedAppsSection />
        </>
      )}

      {section === 'system' && <SystemSection />}

      {(section === 'members' || section === 'integrations' || section === 'ai' || section === 'diagnostics') && (
        <Suspense fallback={<Skeleton height={240} />}>
          <AdminSettingsSection section={section} />
        </Suspense>
      )}
    </section>
  )
}
