import { useEffect } from 'react'
import { useAppStore } from '@/stores/app-store'

/**
 * The shortcut: Alt+Shift+H (Option+Shift+H on a Mac). A modifier is required: a bare letter
 * would fire while someone types into a field the shortcut did not foresee (WCAG 2.1.4), and
 * Ctrl or Cmd+Shift+H already opens the history in Firefox. The key is read by its position
 * (`code`), because Option changes the character a Mac types.
 */
function isShortcut(event: KeyboardEvent) {
  return event.code === 'KeyH' && event.altKey && event.shiftKey && !event.ctrlKey && !event.metaKey
}

function isEditable(target: EventTarget | null) {
  return target instanceof HTMLElement
    && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
}

/** Hides or shows every amount from anywhere in the app with the keyboard. */
export function useHideAmountsShortcut() {
  const toggle = useAppStore((s) => s.toggleHideAmounts)
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (!isShortcut(event) || event.repeat || isEditable(event.target)) return
      event.preventDefault()
      toggle()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [toggle])
}
