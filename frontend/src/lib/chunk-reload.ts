import { lazy, type ComponentType } from 'react'

const RELOAD_KEY = 'picsou:chunk-reload-attempted'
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
 * Reloads the page at most once per current URL when a stale lazy chunk fails to load, preventing
 * an infinite reload loop if the server is genuinely unreachable.
 */
export function reloadOnceOnChunkError(
  reload: () => void = () => window.location.reload(),
): boolean {
  try {
    const marker = window.location.pathname + window.location.search
    if (window.sessionStorage.getItem(RELOAD_KEY) === marker) {
      return false
    }
    window.sessionStorage.setItem(RELOAD_KEY, marker)
  } catch {
    // sessionStorage unavailable (private mode / restricted WebView): still attempt reload once.
  }
  reload()
  return true
}

// Only a real navigation can recover a stale chunk. A speculative import must
// neither reload the tab nor clear the one-reload guard for the current URL.
export function clearChunkReloadMarker() {
  try {
    window.sessionStorage.removeItem(RELOAD_KEY)
  } catch {
    // Storage may be unavailable in a restricted webview.
  }
}

export function retryChunkError(error: unknown): boolean {
  return isChunkLoadError(error) && reloadOnceOnChunkError()
}

/**
 * Drop-in `React.lazy` wrapper that triggers a clean single reload when a lazy route chunk vanished
 * after an app/SPA update instead of crashing into a blank "Unexpected Application Error!" screen.
 */
// Matches React.lazy's own generic signature (`ComponentType<any>`).
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function lazyWithRetry<T extends ComponentType<any>>(
  factory: () => Promise<{ default: T }>,
) {
  return lazy(async () => {
    try {
      const mod = await factory()
      clearChunkReloadMarker()
      return mod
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
