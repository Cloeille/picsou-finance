/** Set by the backend on a page read that answered before the price sources did. */
export const PRICES_PENDING_HEADER = 'x-prices-pending'

/** The wait before each retry: soon for a slow source, late enough for one that takes a minute. */
export const PENDING_RETRY_DELAYS_MS = [5_000, 15_000, 60_000] as const

/**
 * Asks again for the figures a slow price source left behind: `refetch` runs a few seconds after
 * the first such response, then again, less and less often, while its own answers still say prices
 * are pending. Several responses at once count as one.
 */
export function createPendingPricesRetry(refetch: () => Promise<unknown>) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let running = false
  let stillPending = false
  let stopped = false
  let retries = 0
  let restarted = false

  const schedule = () => {
    timer = setTimeout(() => void retry(), PENDING_RETRY_DELAYS_MS[retries])
  }

  const retry = async () => {
    timer = undefined
    running = true
    stillPending = false
    retries++
    try {
      await refetch()
    } finally {
      running = false
    }
    if (stopped) return
    if (stillPending && retries < PENDING_RETRY_DELAYS_MS.length) schedule()
    else {
      retries = 0
      restarted = false
    }
  }

  return {
    /** A response said its prices are pending. */
    note() {
      if (stopped) return
      if (running) {
        stillPending = true
        return
      }
      if (timer !== undefined) {
        // A page opened during a long wait gets the short one, once: a view that polls would
        // otherwise start it over without end.
        if (retries === 0 || restarted) return
        clearTimeout(timer)
        retries = 0
        restarted = true
      }
      schedule()
    },
    stop() {
      stopped = true
      clearTimeout(timer)
    },
  }
}
