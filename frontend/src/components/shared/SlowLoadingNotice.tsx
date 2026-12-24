import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Text } from '@astryxdesign/core/Text'
import { answersHealthCheck } from '@/lib/server-health'
import { useAppStore } from '@/stores/app-store'

export const SLOW_AFTER_MS = 3_000
export const LONG_AFTER_MS = 10_000
export const HEALTH_CHECK_EVERY_MS = 15_000

type Wait = 'short' | 'slow' | 'long' | 'longAnswering'

/**
 * Says that a page is still loading once its placeholders have pulsed for a few seconds, which
 * alone reads as a server that stopped. Later it says the wait is unusual, and that Picsou still
 * answers only while its health check does. A failed check only takes that back: it may be waiting
 * behind the page's own slow requests, so it is no proof that the server is down.
 *
 * Render it beside the placeholders, outside any `aria-busy`, whose changes a screen reader may
 * hold back. It counts from its mount, and its live region is there, empty, from the start, since
 * only what changes inside one is announced. Put it in one block with the placeholders, not as a
 * child of a spaced list, and key it on what is loading where that can change in place.
 */
export function SlowLoadingNotice() {
  const { t } = useTranslation()
  const demoMode = useAppStore((s) => s.demoMode)
  const [wait, setWait] = useState<Wait>('short')

  useEffect(() => {
    let unmounted = false
    let healthTimer: ReturnType<typeof setInterval> | undefined

    const checkHealth = async () => {
      const answers = await answersHealthCheck()
      if (unmounted) return
      setWait(answers ? 'longAnswering' : 'long')
    }

    const slowTimer = setTimeout(() => setWait('slow'), SLOW_AFTER_MS)
    const longTimer = setTimeout(() => {
      setWait('long')
      // The demo has no server to ask.
      if (demoMode) return
      void checkHealth()
      healthTimer = setInterval(() => void checkHealth(), HEALTH_CHECK_EVERY_MS)
    }, LONG_AFTER_MS)

    return () => {
      unmounted = true
      clearTimeout(slowTimer)
      clearTimeout(longTimer)
      clearInterval(healthTimer)
    }
  }, [demoMode])

  return (
    <div role="status">
      {/* The space under the line comes with it: before, the placeholders sit where the figures will. */}
      {wait !== 'short' && <div className="pb-4"><Text color="secondary">{t(`common.slowLoading.${wait}`)}</Text></div>}
    </div>
  )
}
