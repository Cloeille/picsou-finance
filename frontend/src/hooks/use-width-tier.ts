import { useCallback, useRef, useState } from 'react'

/**
 * How much room a table has: `narrow` below 36rem (a phone), `medium` below 52rem (a tablet, or a
 * laptop beside the sidebar), `wide` above.
 */
export type WidthTier = 'narrow' | 'medium' | 'wide'

const MEDIUM_FROM_PX = 36 * 16
const WIDE_FROM_PX = 52 * 16

export function widthTier(width: number): WidthTier {
  // Zero means "not measured": jsdom has no layout, and a detached element has no box. The full
  // table is the safe answer there, as it was the only one before tiers existed.
  if (width <= 0 || width >= WIDE_FROM_PX) return 'wide'
  return width >= MEDIUM_FROM_PX ? 'medium' : 'narrow'
}

/**
 * The width tier of the element the returned ref is attached to, kept current as it resizes.
 *
 * A table picks its columns from this rather than from CSS container queries: a column hidden by
 * CSS still renders its text, so a figure moved under another one on a phone would be in the
 * document twice, read twice by a screen reader. The ref measures on attach, during the commit,
 * so the first paint already has the right columns.
 */
export function useWidthTier<T extends HTMLElement>(): [(node: T | null) => void, WidthTier] {
  const [tier, setTier] = useState<WidthTier>('wide')
  const observer = useRef<ResizeObserver | null>(null)

  const ref = useCallback((node: T | null) => {
    observer.current?.disconnect()
    observer.current = null
    if (!node) return
    setTier(widthTier(node.getBoundingClientRect().width))
    if (typeof ResizeObserver === 'undefined') return
    observer.current = new ResizeObserver(([entry]) => {
      if (entry) setTier(widthTier(entry.contentRect.width))
    })
    observer.current.observe(node)
  }, [])

  return [ref, tier]
}
