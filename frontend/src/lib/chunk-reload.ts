import { lazy, type ComponentType } from 'react'

const RELOAD_KEY = 'picsou:chunk-reload-attempted'
/** A chunk that fails again this soon after a reload was not stale: reloading does not bring it back. */
const RELOAD_COOLDOWN_MS = 60_000
let speculativePrefetchCount = 0

/**
 * Matches browser-specific dynamic ES module import errors raised after a SPA rebuild replaces
 * hashed chunk filenames on disk (WebKit/Safari, Chromium, Firefox, Vite preload).
 */
export function isChunkLoadError(err: unknown): boolean {
  const msg =
    err instanceof Error
      ? err.message
      : typeof err === 'string'
        ? err
        : ''
  const lower = msg.toLowerCase()
  return (
    lower.includes('importing a module script failed') ||
    lower.includes('failed to fetch dynamically imported module') ||
    lower.includes('error loading dynamically imported module') ||
    lower.includes('unable to preload css') ||
    lower.includes('loading chunk')
  )
}

/**
 * Reloads the page when a stale lazy chunk fails to load, at most once a minute: past that, the
 * caller lets the error reach the crash screen. Only time re-arms it. A chunk that loads proves
 * nothing about the others, and a page whose own chunk loads while a nested one keeps failing used
 * to reload forever (#1402).
 */
export function reloadOnceOnChunkError(
  reload: () => void = () => window.location.reload(),
): boolean {
  try {
    const sinceReload = Date.now() - Number(window.sessionStorage.getItem(RELOAD_KEY))
    if (sinceReload >= 0 && sinceReload < RELOAD_COOLDOWN_MS) return false
    window.sessionStorage.setItem(RELOAD_KEY, String(Date.now()))
  } catch {
    // Without storage (private mode, restricted WebView) nothing would stop a loop.
    return false
  }
  reload()
  return true
}

export function retryChunkError(error: unknown): boolean {
  return isChunkLoadError(error) && reloadOnceOnChunkError()
}

/**
 * Drop-in `React.lazy` wrapper that triggers a clean single reload when a lazy chunk vanished after an
 * app/SPA update, before the failure reaches the crash screen.
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any -- matches React.lazy's own generic signature (ComponentType<any>)
export function lazyWithRetry<T extends ComponentType<any>>(
  factory: () => Promise<{ default: T }>,
) {
  return lazy(async () => {
    try {
      return await factory()
    } catch (err) {
      if (retryChunkError(err)) {
        // Keep Suspense pending while the browser navigates to the fresh index.html.
        return new Promise<{ default: T }>(() => {})
      }
      throw err
    }
  })
}

/**
 * Runs a speculative hover/focus/boot chunk preload without letting Vite's global
 * `vite:preloadError` listener trigger an unprompted page reload on offline/stale-chunk failures.
 * The mounted page or `lazyWithRetry` still handles the rejection on real navigations.
 */
export async function runSpeculativePrefetch<T>(
  loader: () => Promise<T>,
): Promise<T> {
  speculativePrefetchCount += 1
  try {
    return await loader()
  } finally {
    speculativePrefetchCount = Math.max(0, speculativePrefetchCount - 1)
  }
}

/** Registers Vite's `vite:preloadError` listener so preloaded asset mismatches also recover. */
export function installChunkReloadListener(
  reload: () => void = () => window.location.reload(),
): () => void {
  if (typeof window === 'undefined') return () => undefined
  const handler = (event: Event) => {
    if (speculativePrefetchCount > 0) return
    if (reloadOnceOnChunkError(reload)) {
      event.preventDefault()
    }
  }
  window.addEventListener('vite:preloadError', handler)
  return () => window.removeEventListener('vite:preloadError', handler)
}
