import '@testing-library/jest-dom/vitest'
import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useConnectivityStore } from '@/stores/connectivity-store'
import { HEALTH_CHECK_EVERY_MS, LONG_AFTER_MS, SLOW_AFTER_MS, SlowLoadingNotice } from './SlowLoadingNotice'

const fetchMock = vi.fn()

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))

describe('SlowLoadingNotice', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.stubGlobal('fetch', fetchMock)
    fetchMock.mockReset().mockResolvedValue({ ok: true })
    useConnectivityStore.setState({ isConnected: true })
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('stays silent on a fast load, then says the page is loading in the same live region', async () => {
    render(<SlowLoadingNotice />)
    const status = screen.getByRole('status')
    await wait(SLOW_AFTER_MS - 1)
    expect(status).toBeEmptyDOMElement()
    await wait(1)
    expect(status).toHaveTextContent('common.slowLoading.slow')
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('says Picsou still answers once its health check did', async () => {
    render(<SlowLoadingNotice />)
    await wait(LONG_AFTER_MS)
    expect(fetchMock).toHaveBeenCalledWith('/actuator/health', expect.anything())
    expect(screen.getByRole('status')).toHaveTextContent('common.slowLoading.longAnswering')
  })

  it('claims nothing about a server that does not answer, nor that it is down', async () => {
    fetchMock.mockRejectedValue(new TypeError('Failed to fetch'))
    render(<SlowLoadingNotice />)
    await wait(LONG_AFTER_MS)
    expect(screen.getByRole('status').textContent).toBe('common.slowLoading.long')
    expect(useConnectivityStore.getState().isConnected).toBe(true)
  })

  it('takes the claim back when the server stops answering later', async () => {
    render(<SlowLoadingNotice />)
    await wait(LONG_AFTER_MS)
    fetchMock.mockResolvedValue({ ok: false })
    await wait(HEALTH_CHECK_EVERY_MS)
    expect(screen.getByRole('status').textContent).toBe('common.slowLoading.long')
  })

  it('checks nothing once the page has loaded', async () => {
    const { unmount } = render(<SlowLoadingNotice />)
    unmount()
    await wait(LONG_AFTER_MS + HEALTH_CHECK_EVERY_MS)
    expect(fetchMock).not.toHaveBeenCalled()
  })
})
