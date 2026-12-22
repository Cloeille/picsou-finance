/**
 * The settings sections' ids and addresses, without their icons. The app's sidebar and other
 * pages link here: importing `settings-sections.ts` for a path would put every section's icon in
 * the first load, since the sidebar is part of it.
 */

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

export function settingsPath(section: SettingsSectionId): string {
  return `/settings?tab=${section}`
}
