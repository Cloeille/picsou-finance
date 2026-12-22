import type { Location } from 'react-router'
import { safeRedirect } from '@/lib/utils'

export interface BackNavigationState {
  from?: string
}

/**
 * Capture the current route so a sub-page's Back control can return to the
 * caller when entered outside its default logical parent.
 */
export function buildBackState(
  location: Pick<Location, 'pathname' | 'search'>,
): BackNavigationState {
  return { from: `${location.pathname}${location.search}` }
}

/**
 * Resolve where a sub-page Back link should navigate.
 *
 * Uses `location.state.from` only when it is a validated internal relative
 * path (starts with `/`, never `//`, `/\`, or control characters) that differs
 * from the current path; otherwise falls back to the explicit logical parent.
 */
export function resolveBackTarget(
  fallback: string,
  state: unknown,
  currentPath?: string,
): string {
  const rawFrom =
    state && typeof state === 'object' && 'from' in state
      ? (state as { from?: unknown }).from
      : null
  if (typeof rawFrom !== 'string') return fallback
  const candidate = safeRedirect(rawFrom, fallback)
  if (currentPath && candidate === currentPath) return fallback
  return candidate
}
