import { Suspense, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useSearchParams } from 'react-router'
import { Card } from '@astryxdesign/core/Card'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { useWidthTier } from '@/hooks/use-width-tier'
import { resolveBackTarget } from '@/lib/back-navigation'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { ManageTab } from '@/pages/budget/ManageTab'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { useWebInstallStore } from '@/stores/web-install-store'
import { InstallPicsouButton } from './InstallPicsouButton'
import { SettingsNav } from './SettingsNav'
import { requestedSection, visibleSections, type SettingsSectionId } from './settings-sections'
import { AccessKeysSection } from './sections/AccessKeysSection'
import { AccountCard } from './sections/AccountCard'
import { AppearanceSection } from './sections/AppearanceSection'
import { ConnectedAppsSection } from './sections/ConnectedAppsSection'
import { ProfileSection } from './sections/ProfileSection'
import { SyncSettingsSection } from './sections/SyncSettingsSection'
import { SystemSection } from './sections/SystemSection'
import { ArchiveExportCard } from './security/ArchiveExportCard'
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
      <CardHeader title={title} hint={hint} />
      {children}
    </Card>
  )
}

/**
 * Settings: a list of sections. Wide, the list stands beside the section shown, Appearance first.
 * Narrower, the list is the page and each section opens on its own, with the way back to the list.
 * A section is `?tab=<id>`, the addresses the former tabs had.
 */
export function SettingsPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const location = useLocation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const installed = useWebInstallStore((s) => s.offer === 'installed')
  // Two columns from 52rem of page: below, the section would be left the width of a phone.
  const [pageRef, tier] = useWidthTier<HTMLDivElement>()
  const wide = tier === 'wide'

  const access = { isAdvancedMode, isAdmin }
  const sections = visibleSections(access)
  const requested = requestedSection(searchParams, access)
  const shown: SettingsSectionId | null = requested ?? (wide ? 'appearance' : null)
  const shownSection = sections.find((section) => section.id === shown)

  const install = !desktopMode && !installed ? <InstallPicsouButton /> : undefined
  // A section on its own page returns where the member came from: the Budget for the AI it linked
  // to, the list of sections otherwise. Every app link carries its origin, the sidebar's included,
  // so the wide layout, which has its list in view, shows no way back at all.
  const backTo = resolveBackTarget('/settings', location.state, `${location.pathname}${location.search}`)

  return (
    <div ref={pageRef}>
      {wide || !shownSection ? (
        <PageHeader title={t('settings.title')} actions={install} />
      ) : (
        <PageHeader
          title={t(shownSection.labelKey)}
          back={{ to: backTo, label: backTo === '/settings' ? t('settings.title') : undefined, ignoreState: true }}
        />
      )}

      {wide ? (
        <div className="grid grid-cols-[13rem_minmax(0,1fr)] items-start gap-8">
          {/* Stays in view beside a long section. */}
          <div className="sticky top-4">
            <SettingsNav sections={sections} current={shown} variant="side" />
          </div>
          {shown && <SectionContent section={shown} label={shownSection ? t(shownSection.labelKey) : ''} />}
        </div>
      ) : shown && shownSection ? (
        <SectionContent section={shown} label={t(shownSection.labelKey)} />
      ) : (
        <SettingsNav sections={sections} current={null} variant="menu" />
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
    // Named by its section, which the list beside it or the title above it shows.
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
          {!desktopMode || desktopLockEnabled || isAdvancedMode ? (
            <SettingsCard title={t('settings.security')} hint={t('settings.securityDescription')}>
              <SecuritySection />
            </SettingsCard>
          ) : (
            // No lock: sign-in methods, two-factor and trusted devices have nothing to act on,
            // but the member's data is still theirs to take out.
            <SettingsCard title={t('settings.exportTitle')} hint={t('settings.exportShortDesc')}>
              <SecuritySection exportOnly />
            </SettingsCard>
          )}
          <ArchiveExportCard />
        </>
      )}

      {section === 'sync' && <SyncSettingsSection isAdmin={isAdmin} />}

      {/* The budget's categories, rules, pay cycle, logos and automatic classification: they
          were a seventh tab of the Budget, apart from every other setting. */}
      {section === 'budget' && <ManageTab />}

      {section === 'api' && (
        <>
          <SettingsCard title={t('accessKeys.sectionTitle')} hint={t('accessKeys.sectionDescription')}>
            <AccessKeysSection />
          </SettingsCard>
          <SettingsCard title={t('connectedApps.sectionTitle')} hint={t('connectedApps.sectionDescription')}>
            <ConnectedAppsSection />
          </SettingsCard>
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
