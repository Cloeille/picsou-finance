import { useEffect, useState } from 'react'
import { type QueryKey, useQueryClient } from '@tanstack/react-query'
import { getErrorDetail } from '@/lib/errors'
import { isLostRequest } from './sidecar-errors'

const LOST_POLL_MS = 3_000
/** Each check is its own bounded read, outside the query cache: a slow one never holds the next. */
const LOST_READ_TIMEOUT_MS = 10_000
/** Reads that may fail once the wait is over: the phone's network comes back after the page does. */
const LOST_LATE_FAILURES = 5

/** No answer from Picsou itself. One it did answer (refused, expired) carries a detail. */
export function isLostConfirmation(error: unknown): boolean {
  return isLostRequest(error) && getErrorDetail(error) === undefined
}

export interface LostConfirmationHandlers {
  onConnected: () => void
  onTimeout: () => void
}

interface LostConfirmation extends LostConfirmationHandlers {
  /** One session status read that gives up after `timeoutMs`. */
  readStatus: (timeoutMs: number) => Promise<{ isActive: boolean }>
  /** The longest the backend can still wait for the member once the request was lost. */
  waitMs: number
  /** Queries the lost answer would have refreshed. */
  refreshes: readonly QueryKey[]
}

/**
 * iOS drops the pending `auth/complete` while the member approves in the bank's app on the same phone,
 * and the backend finishes the login regardless (#1476). The returned function follows the session
 * status instead, until it is active or the wait is over; the attempt itself is spent and never replayed.
 * `waiting` says that the page still shows the waiting screen: leaving it ends the follow-up.
 */
export function useLostConfirmation(waiting: boolean): (lost: LostConfirmation) => void {
  const queryClient = useQueryClient()
  const [watched, setWatched] = useState<(LostConfirmation & { since: number }) | null>(null)
  // The member started over or cancelled: the end of this wait must not touch what they do next.
  if (watched !== null && !waiting) setWatched(null)

  useEffect(() => {
    if (watched === null) return
    let over = false
    let lateFailures = 0
    const check = async () => {
      const status = await watched.readStatus(LOST_READ_TIMEOUT_MS).catch(() => null)
      if (over) return
      // The deadline is read after the answer, so that a page suspended past it still gets one.
      if (!status?.isActive && Date.now() - watched.since < watched.waitMs) return
      if (status === null && ++lateFailures < LOST_LATE_FAILURES) return
      over = true
      setWatched(null)
      if (!status?.isActive) {
        watched.onTimeout()
        return
      }
      for (const queryKey of watched.refreshes) void queryClient.invalidateQueries({ queryKey })
      watched.onConnected()
    }
    const checkWhenVisible = () => {
      if (document.visibilityState === 'visible') void check()
    }
    void check()
    const timer = setInterval(() => void check(), LOST_POLL_MS)
    document.addEventListener('visibilitychange', checkWhenVisible)
    return () => {
      over = true
      clearInterval(timer)
      document.removeEventListener('visibilitychange', checkWhenVisible)
    }
  }, [watched, queryClient])

  return lost => setWatched({ ...lost, since: Date.now() })
}
