import { useEffect, useMemo, type ComponentType, type SVGProps } from 'react'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { Avatar } from '@astryxdesign/core/Avatar'
import {
  DropdownMenu,
  DropdownMenuDivider,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
} from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { SideNav, SideNavItem, SideNavSection } from '@astryxdesign/core/SideNav'
import { CaretUpDown, Shield, SignOut, UserCircle } from '@phosphor-icons/react'
import type { Icon as PhosphorIcon } from '@phosphor-icons/react'
import { readAsNewProfile } from '@/features/family/profile-switch'
import { useFamilyMembers } from '@/features/family/hooks'
import { selectSwitchableMembers } from '@/features/family/members'
import { useLogout } from '@/features/auth/hooks'
import { isChristmasSeason } from '@/lib/christmas'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, selectQuietDemo, useAppStore } from '@/stores/app-store'
import { useProfileStore } from '@/stores/profile-store'
import { ChristmasTree } from '@/components/christmas/ChristmasTree'
import { PicsouWordmark } from '@/components/shared/PicsouWordmark'
import { settingsPath } from '@/pages/settings/settings-paths'
import { HOUSEHOLD_NAV_ITEMS, NAV_ITEMS, isNavActive, type NavEntry } from './sidebar-nav-items'
import { PrivacyToggle } from './PrivacyToggle'
import { SidebarWhatsNewCard } from './SidebarWhatsNewCard'

// Phosphor draws a filled variant of each glyph, which marks the current page. Astryx's Icon
// takes a component, so each filled glyph is wrapped once, here, rather than on every render.
const filledGlyphs = new Map<PhosphorIcon, ComponentType<SVGProps<SVGSVGElement>>>()
function filled(glyph: PhosphorIcon) {
  let wrapped = filledGlyphs.get(glyph)
  if (!wrapped) {
    const Glyph = glyph
    wrapped = (props) => <Glyph weight="fill" {...props} />
    filledGlyphs.set(glyph, wrapped)
  }
  return wrapped
}

function NavRows({ items }: { items: readonly NavEntry[] }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  return items.map((item) => (
    <SideNavItem
      key={item.path}
      label={t(item.labelKey)}
      href={item.path}
      icon={<Icon icon={item.icon} />}
      selectedIcon={<Icon icon={filled(item.icon)} />}
      isSelected={isNavActive(item, pathname)}
    />
  ))
}

/**
 * The account row: who is signed in, or which family profile an admin is looking at, and the
 * actions that belong to the session rather than to a page (profile, administration, sign out).
 * The connections moved into Accounts, which they are about.
 * The switcher stays visible for admins so a managed-profile override can never stay hidden.
 */
function AccountMenu() {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const user = useAuthStore((s) => s.user)
  const demoMode = useAppStore((s) => s.demoMode)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const profilePhotos = useAppStore((s) => s.profilePhotos)
  const activeMemberId = useProfileStore((s) => s.activeMemberId)
  const setActiveMember = useProfileStore((s) => s.setActiveMember)
  const logoutMutation = useLogout()

  // `/family/members` is admin-only: a member would be sent to the 403 page. The published demo
  // keeps the switcher closed; the everything-on demo opens it on its managed profile.
  const quietDemo = useAppStore(selectQuietDemo)
  const canSwitchProfile = !quietDemo && user?.role === 'ADMIN'
  const showAdmin = user?.role === 'ADMIN' && isAdvancedMode
  // The desktop app without its lock has no session to end.
  const showLogout = !desktopMode || desktopLockEnabled
  const { data: familyMembers, isSuccess: familyMembersLoaded } = useFamilyMembers({ enabled: canSwitchProfile })
  const switchableMembers = useMemo(() => selectSwitchableMembers(familyMembers ?? []), [familyMembers])
  const activeMember = switchableMembers.find((member) => member.id === activeMemberId)

  const ownName = demoMode ? 'Demo' : user?.displayName ?? ''
  const activeName = activeMember?.displayName ?? (activeMemberId ? t('nav.unknownProfile') : ownName)
  const activeDescription = activeMemberId
    ? t('nav.managedProfile')
    : user?.role === 'ADMIN' || demoMode ? t('family.settings.memberAdmin') : t('nav.account')
  const ownPhoto = profilePhotos[user?.memberId != null ? String(user.memberId) : 'self']
  const activePhoto = activeMemberId != null ? profilePhotos[String(activeMemberId)] : ownPhoto

  // A profile that was deleted, or that got its own login, can no longer be impersonated.
  useEffect(() => {
    if (!canSwitchProfile || !familyMembersLoaded || activeMemberId == null) return
    if (!switchableMembers.some((member) => member.id === activeMemberId)) {
      setActiveMember(null)
      readAsNewProfile(queryClient)
    }
  }, [canSwitchProfile, familyMembersLoaded, activeMemberId, switchableMembers, setActiveMember, queryClient])

  function switchProfile(value: string) {
    const nextMemberId = value === 'own' ? null : Number(value.replace('member-', ''))
    if (nextMemberId !== null && !Number.isFinite(nextMemberId)) return
    if (nextMemberId === activeMemberId) return
    setActiveMember(nextMemberId)
    readAsNewProfile(queryClient)
  }

  const showSwitcher = canSwitchProfile && (switchableMembers.length > 0 || activeMemberId != null)

  return (
    <DropdownMenu
      placement="above"
      menuWidth={240}
      renderTrigger={(props) => (
        <button
          type="button"
          {...props}
          aria-label={t('nav.account')}
          className="flex min-h-11 min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-muted"
        >
          <Avatar name={activeName} src={activePhoto} size={32} shape="rounded" tooltip={false} />
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="truncate text-sm font-semibold">{activeName}</span>
            <span className="truncate text-xs text-muted-foreground">{activeDescription}</span>
          </span>
          <CaretUpDown className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        </button>
      )}
    >
      {showSwitcher && (
        <>
          <DropdownMenuRadioGroup
            label={t('nav.switchProfile')}
            value={activeMemberId == null ? 'own' : `member-${activeMemberId}`}
            onChange={switchProfile}
          >
            <DropdownMenuRadioItem value="own" label={ownName} description={t('nav.account')} />
            {switchableMembers.map((member) => (
              <DropdownMenuRadioItem
                key={member.id}
                value={`member-${member.id}`}
                label={member.displayName}
                description={t('nav.managedProfile')}
              />
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuDivider />
        </>
      )}
      {/* Always there, so the menu is never empty: a desktop app without its lock has no
          session to end, and a member has no profile to switch or instance to administer. */}
      <DropdownMenuItem label={t('settings.tabs.profile')} icon={<Icon icon={UserCircle} />} href="/settings?tab=profile" />
      {showAdmin && (
        <DropdownMenuItem label={t('nav.admin')} icon={<Icon icon={Shield} />} href={settingsPath('members')} />
      )}
      {showLogout && (
        <>
          <DropdownMenuDivider />
          <DropdownMenuItem
            label={t('settings.logout')}
            icon={<Icon icon={SignOut} />}
            isDisabled={logoutMutation.isPending}
            onClick={() => logoutMutation.mutate()}
          />
        </>
      )}
    </DropdownMenu>
  )
}

/**
 * The menu: the app's destinations, then the household group (family, settings). On a phone,
 * AppShell moves this same component into the drawer that the tab bar's More button opens.
 * The sync state is not repeated here: the sync button carries it, and a failure is reported
 * where it can be fixed.
 */
export function AppSidebar() {
  const { t } = useTranslation()
  const christmas = useAppStore((s) => s.christmasMode) !== 'off' && isChristmasSeason(new Date())
  return (
    <SideNav
      header={
        // From 1024 px the menu stands beside the page: 16 px more above the wordmark sets it on
        // the page title's line (the page starts 24 px down, the menu 8), and 2 px less under
        // it brings the first item level with the top of the first card. The drawer of smaller
        // screens has no page beside it and keeps its own spacing.
        <Link to="/" className="block w-fit rounded-md px-2 pt-1 pb-3 lg:pt-5 lg:pb-2.5">
          <PicsouWordmark className="h-7" />
        </Link>
      }
      footer={
        <div className="flex flex-col gap-2">
          {/* One block, whose last margin is the card's own: as the card collapses, the tree
              comes down onto the account row in one move, without a gap left to jump at the end. */}
          <div className="-mb-2 flex flex-col">
            {christmas && <ChristmasTree />}
            <SidebarWhatsNewCard />
          </div>
          <div className="flex items-center gap-1">
            <AccountMenu />
            {/* Below 1024 px the top bar carries the eye, and this footer sits in the drawer. */}
            <span className="max-lg:hidden">
              <PrivacyToggle />
            </span>
          </div>
        </div>
      }
    >
      <SideNavSection title={t('nav.main')} isHeaderHidden>
        <NavRows items={NAV_ITEMS} />
      </SideNavSection>
      <SideNavSection title={t('nav.household')}>
        <NavRows items={HOUSEHOLD_NAV_ITEMS} />
      </SideNavSection>
    </SideNav>
  )
}
