import '@testing-library/jest-dom/vitest'
import type { ReactElement } from 'react'
import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { TooltipProvider } from '@/components/ui/tooltip'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
  }),
}))

vi.mock('@/lib/utils', async (importOriginal) => ({
  ...await importOriginal<typeof import('@/lib/utils')>(),
  formatDate: (value: string) => value,
  formatTimeAgo: (value: string) => value,
}))

const { PriceFreshnessDot } = await import('./PriceFreshnessDot')

const NOW = new Date('2026-08-19T12:00:00Z')
const renderInTooltip = (ui: ReactElement) => render(<TooltipProvider>{ui}</TooltipProvider>)

describe('PriceFreshnessDot', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(NOW)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('marks a recently synced bank fallback amber when its NAV date is old', () => {
    renderInTooltip(
      <PriceFreshnessDot
        priceUpdatedAt={new Date(NOW.getTime() - 60_000).toISOString()}
        staleAsOf="2026-08-18"
      />,
    )

    expect(screen.getByRole('img', { name: 'accounts.priceAsOf 2026-08-18' }))
      .toHaveClass('bg-amber-500')
    expect(screen.queryByRole('img', { name: 'accounts.priceLive' })).not.toBeInTheDocument()
  })

  it('marks a recent price live when no stale backend date is present', () => {
    renderInTooltip(
      <PriceFreshnessDot
        priceUpdatedAt={new Date(NOW.getTime() - 60_000).toISOString()}
        staleAsOf={null}
      />,
    )

    expect(screen.getByRole('img', { name: 'accounts.priceLive' })).toHaveClass('bg-emerald-500')
  })

  it('shares a single 30s interval across multiple live dots and flips them stale together', () => {
    const setIntervalSpy = vi.spyOn(globalThis, 'setInterval')
    const updatedAt = new Date(NOW.getTime() - 60_000).toISOString()

    const { unmount } = renderInTooltip(
      <>
        <PriceFreshnessDot priceUpdatedAt={updatedAt} />
        <PriceFreshnessDot priceUpdatedAt={updatedAt} />
        <PriceFreshnessDot priceUpdatedAt={updatedAt} />
      </>,
    )

    expect(setIntervalSpy).toHaveBeenCalledTimes(1)
    expect(screen.getAllByRole('img', { name: 'accounts.priceLive' })).toHaveLength(3)

    act(() => { vi.advanceTimersByTime(3 * 60 * 1000) })

    expect(screen.queryByRole('img', { name: 'accounts.priceLive' })).not.toBeInTheDocument()
    expect(screen.getAllByRole('img', { name: `accounts.priceStale ${updatedAt}` })).toHaveLength(3)

    unmount()
    expect(vi.getTimerCount()).toBe(0)
  })

  it('does not start any interval when staleAsOf is set or priceUpdatedAt is null', () => {
    const setIntervalSpy = vi.spyOn(globalThis, 'setInterval')
    renderInTooltip(
      <>
        <PriceFreshnessDot priceUpdatedAt={null} />
        <PriceFreshnessDot priceUpdatedAt={NOW.toISOString()} staleAsOf="2026-08-18" />
      </>,
    )
    expect(setIntervalSpy).not.toHaveBeenCalled()
  })
})
