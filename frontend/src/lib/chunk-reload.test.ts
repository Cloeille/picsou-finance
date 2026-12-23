import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  installChunkReloadListener,
  isChunkLoadError,
  reloadOnceOnChunkError,
  runSpeculativePrefetch,
} from './chunk-reload'

describe('chunk-reload', () => {
  beforeEach(() => {
    window.sessionStorage.clear()
  })

  it('recognizes WebKit, Chromium, Firefox, and Vite CSS preload errors', () => {
    expect(isChunkLoadError(new TypeError('Importing a module script failed.'))).toBe(true)
    expect(isChunkLoadError(new TypeError('Failed to fetch dynamically imported module: /assets/Foo.js'))).toBe(true)
    expect(isChunkLoadError(new Error('error loading dynamically imported module'))).toBe(true)
    expect(isChunkLoadError(new Error('Unable to preload CSS for /assets/Foo.css'))).toBe(true)
    expect(isChunkLoadError(new Error('Ordinary runtime error'))).toBe(false)
  })

  it('reloads at most once for the same location to avoid infinite loops', () => {
    const reload = vi.fn()
    expect(reloadOnceOnChunkError(reload)).toBe(true)
    expect(reload).toHaveBeenCalledTimes(1)
    expect(reloadOnceOnChunkError(reload)).toBe(false)
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it('leaves the failure to the crash screen when nothing can remember the reload', () => {
    const reload = vi.fn()
    const storage = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('denied', 'SecurityError')
    })
    try {
      expect(reloadOnceOnChunkError(reload)).toBe(false)
      expect(reload).not.toHaveBeenCalled()
    } finally {
      storage.mockRestore()
    }
  })

  it('does not reload on vite:preloadError while a speculative prefetch is in flight, and reloads otherwise', async () => {
    const reload = vi.fn()
    const cleanup = installChunkReloadListener(reload)
    try {
      await expect(
        runSpeculativePrefetch(async () => {
          const speculativeEvent = new Event('vite:preloadError', { cancelable: true })
          window.dispatchEvent(speculativeEvent)
          expect(speculativeEvent.defaultPrevented).toBe(false)
          throw new Error('Failed to fetch dynamically imported module')
        }),
      ).rejects.toThrow('Failed to fetch dynamically imported module')
      expect(reload).not.toHaveBeenCalled()

      const navEvent = new Event('vite:preloadError', { cancelable: true })
      window.dispatchEvent(navEvent)
      expect(navEvent.defaultPrevented).toBe(true)
      expect(reload).toHaveBeenCalledTimes(1)
    } finally {
      cleanup()
    }
  })
})
