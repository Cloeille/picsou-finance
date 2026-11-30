import { useSyncExternalStore } from 'react'

const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)'

/**
 * Whether the user's OS/browser requests reduced motion (`prefers-reduced-motion: reduce`),
 * re-rendering whenever the preference changes.
 *
 * Use this for JS-driven motion that CSS `@media (prefers-reduced-motion: reduce)` cannot
 * intercept (such as explicit `scrollBy({ behavior: 'smooth' })`). Recharts 3.11+ honours
 * `prefers-reduced-motion` natively when `isAnimationActive` stays at its `'auto'` default.
 */
export function useReducedMotion(): boolean {
  return useSyncExternalStore(subscribe, getSnapshot, () => false)
}

function getSnapshot(): boolean {
  if (typeof window === 'undefined' || !window.matchMedia) return false
  return window.matchMedia(REDUCED_MOTION_QUERY).matches
}

function subscribe(onChange: () => void): () => void {
  if (typeof window === 'undefined' || !window.matchMedia) return () => {}
  const mql = window.matchMedia(REDUCED_MOTION_QUERY)
  mql.addEventListener('change', onChange)
  return () => mql.removeEventListener('change', onChange)
}
