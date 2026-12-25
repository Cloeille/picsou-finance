import { useSyncExternalStore } from 'react'
import { useTranslation } from 'react-i18next'
import { Tooltip } from '@astryxdesign/core/Tooltip'
import { formatDate, formatSince } from '@/lib/utils'

interface PriceFreshnessDotProps {
  priceUpdatedAt: string | null
  /**
   * The day the displayed price is for, set only when it is the last price we managed to
   * record rather than a live quote (backend: `priceStale` + `priceAsOf`).
   *
   * When the price provider is unreachable or rate-limiting us, the value shown is a real
   * number from a real day — just not today's. Marking it here is what lets the tables keep
   * displaying a figure instead of a dash: the alternative, blanking the line, made an
   * untouched account read as an 85% loss because its largest positions had no price.
   */
  staleAsOf?: string | null
  /** A price can be stale even when the import carried no quote date. */
  stale?: boolean
}

// Strictly greater than the holdings/portfolio refetchInterval (2 min) plus
// tick + network latency, so the dot doesn't flicker to stale right before
// each scheduled refetch lands.
const LIVE_THRESHOLD_MS = 3 * 60 * 1000
const TICK_MS = 30 * 1000

// Single shared 30s clock for all mounted live freshness dots: avoids spawning one interval
// per holding row and tears down automatically when the last live dot unmounts.
const clockListeners = new Set<() => void>()
let clockNow: number | null = null
let clockTimer: ReturnType<typeof setInterval> | null = null

function subscribeClock(listener: () => void): () => void {
  if (clockListeners.size === 0) {
    if (clockNow === null) clockNow = Date.now()
    clockTimer = setInterval(() => {
      clockNow = Date.now()
      for (const notify of clockListeners) notify()
    }, TICK_MS)
  }
  clockListeners.add(listener)
  return () => {
    clockListeners.delete(listener)
    if (clockListeners.size === 0) {
      if (clockTimer !== null) {
        clearInterval(clockTimer)
        clockTimer = null
      }
      clockNow = null
    }
  }
}

function getClockSnapshot(): number {
  if (clockNow === null) clockNow = Date.now()
  return clockNow
}

/**
 * The label is also the element's accessible name: a bare coloured dot conveys nothing to a
 * screen reader, and the tooltip that explains it only exists once the pointer is over it.
 * Astryx's tooltip, not Radix's: `ui/tooltip.tsx` is in the first load for the root
 * `TooltipProvider`, and a use of its `Tooltip` anywhere keeps that shared module whole, bringing
 * Radix's tooltip (its layer, focus and presence code) into the first load with it.
 *
 * Live is the emerald of the theme; anything older is its grey "warning" ink, not amber: the
 * One Voice Rule (DESIGN.md) keeps emerald the only saturated colour, and an old price is a
 * fact to note, not an alarm.
 */
function Dot({ live, label }: { live: boolean; label: string }) {
  return (
    <Tooltip content={label}>
      <span
        role="img"
        aria-label={label}
        className={`size-1.5 shrink-0 rounded-full ${live ? 'bg-[var(--color-icon-success)]' : 'bg-[var(--color-icon-warning)]'}`}
      />
    </Tooltip>
  )
}

function LiveFreshnessDot({ priceUpdatedAt }: { priceUpdatedAt: string }) {
  const { t } = useTranslation()
  const now = useSyncExternalStore(subscribeClock, getClockSnapshot)

  const age = now - new Date(priceUpdatedAt).getTime()
  if (age < LIVE_THRESHOLD_MS) {
    return <Dot live label={t('accounts.priceLive')} />
  }

  return <Dot live={false} label={t('accounts.priceStale', { time: formatSince(priceUpdatedAt, t) })} />
}

export function PriceFreshnessDot({ priceUpdatedAt, staleAsOf = null, stale = false }: PriceFreshnessDotProps) {
  const { t } = useTranslation()

  // Checked first, and independently of priceUpdatedAt: those are different facts. The latter
  // says when the position was last synced, this one says the price on screen is not today's.
  // A position synced a minute ago can still be valued from yesterday's price.
  if (staleAsOf) {
    return <Dot live={false} label={t('accounts.priceAsOf', { date: formatDate(staleAsOf) })} />
  }

  if (stale) return <Dot live={false} label={t('accounts.lastImportedPrice')} />
  if (!priceUpdatedAt) return null

  return <LiveFreshnessDot priceUpdatedAt={priceUpdatedAt} />
}
