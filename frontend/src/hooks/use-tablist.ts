import { useId, type KeyboardEvent } from 'react'

interface UseTablistOptions<T extends string> {
  ids: readonly T[]
  activeId: T
  onChange: (id: T) => void
  orientation?: 'horizontal' | 'vertical'
  panelId?: string
}

/** WAI-ARIA APG Tabs roving tabIndex, arrow/Home/End navigation, and tab/tabpanel id wiring. */
export function useTablist<T extends string>({
  ids, activeId, onChange, orientation = 'horizontal', panelId,
}: UseTablistOptions<T>) {
  const baseId = useId()
  const focusableId = ids.includes(activeId) ? activeId : ids[0]
  const getTabId = (id: T) => `${baseId}-tab-${id}`
  const getPanelId = (id: T) => panelId ?? `${baseId}-panel-${id}`

  function handleKeyDown(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (ids.length === 0) return
    const [nextKey, prevKey] = orientation === 'vertical' ? ['ArrowDown', 'ArrowUp'] : ['ArrowRight', 'ArrowLeft']
    const nextIndex =
      event.key === nextKey ? (index + 1) % ids.length
      : event.key === prevKey ? (index - 1 + ids.length) % ids.length
      : event.key === 'Home' ? 0
      : event.key === 'End' ? ids.length - 1
      : null
    if (nextIndex === null) return
    event.preventDefault()
    const nextId = ids[nextIndex]
    onChange(nextId)
    document.getElementById(getTabId(nextId))?.focus()
  }

  return {
    getTabId,
    getPanelId,
    getTabProps: (id: T, index: number) => ({
      id: getTabId(id),
      tabIndex: focusableId === id ? 0 : -1,
      'aria-selected': activeId === id,
      // Only the active panel is mounted, so only its tab can point at it.
      'aria-controls': activeId === id ? getPanelId(id) : undefined,
      onClick: () => onChange(id),
      onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => handleKeyDown(event, index),
    }),
    getPanelProps: (id: T = activeId) => ({
      role: 'tabpanel' as const,
      id: getPanelId(id),
      'aria-labelledby': getTabId(id),
      // APG: a panel that may hold no focusable content stays reachable with Tab.
      tabIndex: 0,
    }),
  }
}
