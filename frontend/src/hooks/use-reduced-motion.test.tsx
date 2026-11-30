import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useReducedMotion } from './use-reduced-motion'

describe('useReducedMotion', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('returns false when prefers-reduced-motion does not match', () => {
    vi.stubGlobal(
      'matchMedia',
      vi.fn().mockImplementation((query: string) => ({
        matches: false,
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      })),
    )

    const { result } = renderHook(() => useReducedMotion())
    expect(result.current).toBe(false)
  })

  it('returns true when prefers-reduced-motion matches and tracks live changes', () => {
    let matches = true
    const listeners = new Set<() => void>()
    vi.stubGlobal(
      'matchMedia',
      vi.fn().mockImplementation((query: string) => ({
        get matches() {
          return matches
        },
        media: query,
        addEventListener: (_event: string, listener: () => void) => listeners.add(listener),
        removeEventListener: (_event: string, listener: () => void) => listeners.delete(listener),
      })),
    )

    const { result, unmount } = renderHook(() => useReducedMotion())
    expect(result.current).toBe(true)
    expect(listeners.size).toBe(1)

    act(() => {
      matches = false
      for (const listener of listeners) listener()
    })
    expect(result.current).toBe(false)

    unmount()
    expect(listeners.size).toBe(0)
  })

  it('returns false safely when window.matchMedia is unavailable', () => {
    vi.stubGlobal('matchMedia', undefined)

    const { result } = renderHook(() => useReducedMotion())
    expect(result.current).toBe(false)
  })
})
