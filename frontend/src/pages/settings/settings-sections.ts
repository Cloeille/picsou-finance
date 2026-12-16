import {
  ArrowsClockwise,
  Bank,
  HardDrives,
  type Icon as PhosphorIcon,
  PaintBrush,
  PlugsConnected,
  Pulse,
  ShieldCheck,
  Sparkle,
  UserCircle,
  UsersThree,
  Wallet,
} from '@phosphor-icons/react'

/** A member's own settings, then an administrator's, each at `/settings?tab=<id>`. */
export type SettingsSectionId =
  | 'appearance'
  | 'profile'
  | 'security'
  | 'sync'
  | 'budget'
  | 'api'
  | 'system'
  | 'members'
  | 'integrations'
  | 'ai'
  | 'diagnostics'

export interface SettingsSection {
  id: SettingsSectionId
  labelKey: string
  icon: PhosphorIcon
  /** Administration's sections come under their own heading, for administrators only. */
  admin: boolean
}

// The order a member reads them in: how Picsou looks, who they are, how their account is kept
// safe, then their data, and last the instance's own settings.
export const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  { id: 'appearance', labelKey: 'settings.tabs.appearance', icon: PaintBrush, admin: false },
  { id: 'profile', labelKey: 'settings.tabs.profile', icon: UserCircle, admin: false },
  { id: 'security', labelKey: 'settings.tabs.security', icon: ShieldCheck, admin: false },
  { id: 'sync', labelKey: 'settings.tabs.sync', icon: ArrowsClockwise, admin: false },
  { id: 'budget', labelKey: 'settings.tabs.budget', icon: Wallet, admin: false },
  { id: 'api', labelKey: 'settings.tabs.api', icon: PlugsConnected, admin: false },
  { id: 'system', labelKey: 'settings.tabs.system', icon: HardDrives, admin: false },
  { id: 'members', labelKey: 'admin.tabs.members', icon: UsersThree, admin: true },
  { id: 'integrations', labelKey: 'admin.tabs.integrations', icon: Bank, admin: true },
  { id: 'ai', labelKey: 'admin.tabs.ai', icon: Sparkle, admin: true },
  { id: 'diagnostics', labelKey: 'admin.tabs.system', icon: Pulse, admin: true },
]

export interface SectionAccess {
  /** Advanced mode, which the web app is always in: the desktop app hides the jargon until asked. */
  isAdvancedMode: boolean
  isAdmin: boolean
  /**
   * The desktop app without its password lock. Its sign-in methods, two-factor and devices then
   * have nothing to act on, so Security holds only the lock, an administrator's to set.
   */
  desktopUnlocked?: boolean
}

/**
 * The sections this member may open: Applications and Administration wait for advanced mode, and
 * Security, on the desktop app without its lock, is left out for a member who could not set it.
 */
export function visibleSections(access: SectionAccess): SettingsSection[] {
  return SETTINGS_SECTIONS.filter((section) => {
    if (section.admin) return access.isAdmin && access.isAdvancedMode
    if (section.id === 'api') return access.isAdvancedMode
    if (section.id === 'security') return !access.desktopUnlocked || access.isAdmin || access.isAdvancedMode
    return true
  })
}

/** The re-authentications an export asks for: they return to Space and system, where it is. */
const EXPORT_RESUMES = new Set(['export', 'archive'])

/**
 * The section an address asks for, if this member may open it; null when it names none, which a
 * phone shows as the list of sections and a wider screen as Appearance. A return from a sign-in
 * provider or from a re-authentication lands on the section that started it, which reads its
 * parameters: Space and system for an export, Security otherwise.
 */
export function requestedSection(params: URLSearchParams, access: SectionAccess): SettingsSectionId | null {
  const raw = params.get('tab')
  const visible = visibleSections(access)
  const found = visible.find((section) => section.id === raw)
  if (found) return found.id
  if (EXPORT_RESUMES.has(params.get('resume') ?? '')) return 'system'
  if (params.has('resume') || params.has('sso') || params.has('ssoError')) return 'security'
  return null
}

/** Administration's former tabs, by their `?tab=` value, and the section each became. */
const ADMIN_TAB_SECTIONS: Record<string, SettingsSectionId> = {
  members: 'members',
  integrations: 'integrations',
  ai: 'ai',
  system: 'diagnostics',
}

/** Where a link to the former Administration page lands now: `/admin?tab=ai` opens the AI section. */
export function adminRedirectTarget(params: URLSearchParams): string {
  const section = ADMIN_TAB_SECTIONS[params.get('tab') ?? ''] ?? 'members'
  return settingsPath(section)
}

export function settingsPath(section: SettingsSectionId): string {
  return `/settings?tab=${section}`
}
