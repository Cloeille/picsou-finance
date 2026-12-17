import { Bank, ChartPieSlice, GearSix, House, Target, UsersThree, Wallet } from '@phosphor-icons/react'
import type { Icon } from '@phosphor-icons/react'

export interface NavEntry {
  path: string
  icon: Icon
  labelKey: string
}

/**
 * The app's destinations, in the order a household opens them: the budget comes before goals and
 * analysis. The menu, the phone's tab bar and its drawer all read this list, so a route is never
 * reachable from one and missing from another.
 */
export const NAV_ITEMS = [
  { path: '/', icon: House, labelKey: 'nav.dashboard' },
  { path: '/accounts', icon: Bank, labelKey: 'nav.accounts' },
  { path: '/budget', icon: Wallet, labelKey: 'nav.budget' },
  { path: '/goals', icon: Target, labelKey: 'nav.goals' },
  { path: '/analysis', icon: ChartPieSlice, labelKey: 'nav.analysis' },
] as const satisfies readonly NavEntry[]

/** The household group, below the destinations: shared view and settings. */
export const HOUSEHOLD_NAV_ITEMS = [
  { path: '/family', icon: UsersThree, labelKey: 'nav.family' },
  { path: '/settings', icon: GearSix, labelKey: 'nav.settings' },
] as const satisfies readonly NavEntry[]

/** The phone's tab bar: the four daily destinations. The rest is one tap away in its menu. */
export const TAB_BAR_ITEMS = NAV_ITEMS.slice(0, 4)

/** Whether `pathname` is inside the destination at `path`. The home page matches itself only. */
export function isNavActive(path: string, pathname: string): boolean {
  if (path === '/') return pathname === '/'
  return pathname === path || pathname.startsWith(`${path}/`)
}
