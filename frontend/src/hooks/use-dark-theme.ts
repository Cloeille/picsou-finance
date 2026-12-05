import { useSyncExternalStore } from 'react'

/**
 * Whether the dark palette is showing, re-rendering when it changes.
 *
 * Reads the `.dark` class on `<html>` rather than the stored preference, because that class is
 * the single thing `lib/theme.ts` and `public/theme-init.js` write (including the "system" case
 * following the OS), so this cannot disagree with what the CSS is painting.
 *
 * All mounted consumers share a single module-level `MutationObserver` rather than spawning one
 * per avatar/logo row.
 */
export function useDarkTheme(): boolean {
  return useSyncExternalStore(subscribe, isDark, () => false)
}

const listeners = new Set<() => void>()
let observer: MutationObserver | null = null

function isDark(): boolean {
  return document.documentElement.classList.contains('dark')
}

function subscribe(onChange: () => void): () => void {
  if (listeners.size === 0 && typeof MutationObserver !== 'undefined') {
    observer = new MutationObserver(() => {
      for (const listener of listeners) listener()
    })
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['class'] })
  }
  listeners.add(onChange)
  return () => {
    listeners.delete(onChange)
    if (listeners.size === 0 && observer) {
      observer.disconnect()
      observer = null
    }
  }
}
