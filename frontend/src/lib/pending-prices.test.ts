import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPendingPricesRetry, PENDING_RETRY_DELAYS_MS } from './pending-prices'

const [FIRST, SECOND, THIRD] = PENDING_RETRY_DELAYS_MS

describe('createPendingPricesRetry', () => {
  beforeEach(() => vi.useFakeTimers())
  afterEach(() => vi.useRealTimers())

  it('asks once for several pending responses, a few seconds later', async () => {
    const refetch = vi.fn().mockResolvedValue(undefined)
    const retry = createPendingPricesRetry(refetch)
    retry.note()
    retry.note()
    expect(refetch).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(FIRST)
    expect(refetch).toHaveBeenCalledTimes(1)
    // The answer carried every price: nothing more to ask.
    await vi.advanceTimersByTimeAsync(THIRD * 5)
    expect(refetch).toHaveBeenCalledTimes(1)
  })

  it('asks three times, less and less often, then leaves the page alone', async () => {
    const refetch = vi.fn(async () => retry.note())
    const retry = createPendingPricesRetry(refetch)
    retry.note()
    await vi.advanceTimersByTimeAsync(FIRST)
    expect(refetch).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(SECOND)
    expect(refetch).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(THIRD - 1)
    expect(refetch).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(1)
    expect(refetch).toHaveBeenCalledTimes(3)
    await vi.advanceTimersByTimeAsync(THIRD * 5)
    expect(refetch).toHaveBeenCalledTimes(3)

    // Another page opened later gets its own retries.
    retry.note()
    await vi.advanceTimersByTimeAsync(FIRST)
    expect(refetch).toHaveBeenCalledTimes(4)
  })

  it('starts again from the short wait for a page opened during a long one', async () => {
    let pending = true
    const refetch = vi.fn(async () => { if (pending) retry.note() })
    const retry = createPendingPricesRetry(refetch)
    retry.note()
    await vi.advanceTimersByTimeAsync(FIRST + SECOND)
    expect(refetch).toHaveBeenCalledTimes(2)
    pending = false
    retry.note()
    await vi.advanceTimersByTimeAsync(FIRST)
    expect(refetch).toHaveBeenCalledTimes(3)
    await vi.advanceTimersByTimeAsync(THIRD * 2)
    expect(refetch).toHaveBeenCalledTimes(3)
  })

  it('still slows down and stops while another view polls', async () => {
    const refetch = vi.fn(async () => retry.note())
    const retry = createPendingPricesRetry(refetch)
    const poll = setInterval(() => retry.note(), 2_000)
    await vi.advanceTimersByTimeAsync(FIRST + SECOND + THIRD)
    clearInterval(poll)
    // The first wait, one restart, then the 15 s step: never a call every few seconds.
    expect(refetch.mock.calls.length).toBeLessThanOrEqual(4)
  })

  it('asks nothing once stopped', async () => {
    const refetch = vi.fn().mockResolvedValue(undefined)
    const retry = createPendingPricesRetry(refetch)
    retry.note()
    retry.stop()
    await vi.advanceTimersByTimeAsync(FIRST * 2)
    expect(refetch).not.toHaveBeenCalled()
  })
})
