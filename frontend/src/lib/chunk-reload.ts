import { lazy, type ComponentType } from 'react'

const RELOAD_KEY = 'picsou:chunk-reload-attempted'
/** Longer than a browser waits for a file (5 minutes): a reload that ends in the same failure is a loop. */
const RELOAD_AGAIN_MS = 10 * 60_000
let speculativePrefetchCount = 0
/** For a moment after a reload was asked, the page is on its way out: a failure deserves no error screen. */
const LEAVING_MS = 10_000
let leavingSince = -Infinity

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
 * Reloads the page when a lazy chunk fails to load, unless it did so in the last minutes: the caller
 * then lets the error reach the crash screen. Another chunk that loads does not re-arm it: a page whose
 * own chunk loads while a nested one keeps failing would reload forever (#1402). Time does, so that a tab
 * left open recovers from the next update too.
 */
export function reloadOnceOnChunkError(
  reload: () => void = () => window.location.reload(),
): boolean {
  try {
    const now = Date.now()
    if (now - Number(window.sessionStorage.getItem(RELOAD_KEY)) < RELOAD_AGAIN_MS) return false
    window.sessionStorage.setItem(RELOAD_KEY, String(now))
  } catch {
    // Without storage (private mode, restricted WebView) nothing would stop a loop.
    return false
  }
  leavingSince = Date.now()
  reload()
  return true
}

/**
 * Whether the page is reloading, now or already, so that the caller keeps its loading state. The error
 * may then be anything: Vite's import helper resolves to `undefined` once `vite:preloadError` is
 * prevented, and reading a page's export from it throws a plain TypeError.
 */
export function retryChunkError(error: unknown): boolean {
  // Not for good: a reload the member stops, or that never leaves the page, must not hide what fails next.
  const leaving = Date.now() - leavingSince < LEAVING_MS
  return leaving || (isChunkLoadError(error) && reloadOnceOnChunkError())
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
