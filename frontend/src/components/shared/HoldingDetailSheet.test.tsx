import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { useState, type ReactNode } from 'react'
import type { PortfolioLine } from '@/features/accounts/hooks'
import type { HoldingResponse } from '@/types/api'
import { POSITIVE_AMOUNT_CLASS } from '@/lib/money'

// A fixed day: these tests must not change result with the calendar.
const NOW = new Date('2026-06-15T10:00:00')
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
})
afterEach(() => {
  vi.useRealTimers()
})

const { priceHistory, priceIntraday, isMobileMock } = vi.hoisted(() => ({
  priceHistory: vi.fn(),
  priceIntraday: vi.fn(),
  isMobileMock: vi.fn(() => false),
}))

vi.mock('@/hooks/use-mobile', () => ({
  useIsMobile: () => isMobileMock(),
}))

vi.mock('@/features/accounts/api', () => ({
  accountsApi: {
    priceHistory,
    priceIntraday,
    securityInsight: vi.fn().mockResolvedValue(null),
  },
  realEstateApi: {},
}))

vi.mock('recharts', async (importOriginal) => {
  const { getNiceTickValues } = await importOriginal<typeof import('recharts')>()
  const Empty = () => null
  return {
    getNiceTickValues,
    ResponsiveContainer: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
    AreaChart: ({ children }: { children?: ReactNode }) => <div data-testid="area-chart">{children}</div>,
    Area: Empty,
    Line: Empty,
    Legend: Empty,
    CartesianGrid: Empty,
    ReferenceLine: Empty,
    XAxis: Empty,
    YAxis: Empty,
    Tooltip: Empty,
  }
})

vi.mock('@/components/shared/HoldingInsightSection', () => ({
  HoldingInsightSection: () => null,
}))

vi.mock('@/components/shared/HoldingPriceAliasField', () => ({
  HoldingPriceAliasField: () => <div data-testid="price-alias-field" />,
}))

vi.mock('@/pages/analysis/HoldingClassificationModal', () => ({
  HoldingClassificationModal: () => null,
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({
    amount: (value: number) => `${value} EUR`,
    tick: (value: number) => String(value),
    quantity: (value: string) => value,
  }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const { HoldingDetailSheet } = await import('./HoldingDetailSheet')
const { holdingToPortfolioLine } = await import('@/features/accounts/hooks')

function recentDate(daysAgo: number): string {
  const date = new Date(NOW.getTime() - daysAgo * 86_400_000)
  return date.toISOString().slice(0, 10)
}

function makeLine(overrides: Partial<PortfolioLine> = {}): PortfolioLine {
  return {
    id: '1-MULYF',
    name: 'Amundi Euro Stoxx Banks',
    ticker: 'MULYF',
    isin: 'LU1829219390',
    quantity: 80,
    accountId: 1,
    accountName: 'PEA',
    accountType: 'PEA',
    accountColor: '#2563eb',
    valueEur: 352.8,
    costBasisEur: 304.8,
    averageBuyIn: 3.81,
    quoteCurrency: 'EUR',
    pnlEur: 48,
    pnlPercent: 15.75,
    priceUpdatedAt: '2026-01-14T08:00:00Z',
    ...overrides,
  }
}

function renderSheet(line: PortfolioLine, initialEntry = '/', onClose = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return {
    onClose,
    ...render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[initialEntry]}>
          <HoldingDetailSheet line={line} onClose={onClose} />
        </MemoryRouter>
      </QueryClientProvider>,
    ),
  }
}

describe('HoldingDetailSheet', () => {
  beforeEach(() => {
    isMobileMock.mockReturnValue(false)
    priceHistory.mockReset()
    priceIntraday.mockReset()
    priceHistory.mockResolvedValue([
      { date: recentDate(2), priceEur: 4.3 },
      { date: recentDate(1), priceEur: 4.41 },
    ])
    priceIntraday.mockResolvedValue([])
  })

  it('offers the price alias only on PEA and securities lines, whose history follows it', async () => {
    const pea = renderSheet(makeLine())
    expect(await screen.findByTestId('price-alias-field')).toBeInTheDocument()
    pea.unmount()
    renderSheet(makeLine({ accountType: 'CRYPTO' }))
    await waitFor(() => document.querySelector('[data-slot="sheet-content"]'))
    expect(screen.queryByTestId('price-alias-field')).toBeNull()
  })

  it('opens as a right-side large drawer on desktop and bottom sheet on mobile', async () => {
    const first = renderSheet(makeLine())
    const desktopContent = await waitFor(() => document.querySelector('[data-slot="sheet-content"]') as HTMLElement)
    expect(desktopContent).toHaveAttribute('data-side', 'right')
    expect(desktopContent.className).toContain('sm:max-w-2xl')
    expect(desktopContent.className).not.toContain('95vw')
    first.unmount()

    isMobileMock.mockReturnValue(true)
    renderSheet(makeLine())
    const mobileContent = await waitFor(() => document.querySelector('[data-slot="sheet-content"]') as HTMLElement)
    expect(mobileContent).toHaveAttribute('data-side', 'bottom')
  })

  it('gives the focus back to the row that opened it, as its callers mount it with no trigger', async () => {
    function Harness() {
      const [open, setOpen] = useState(false)
      return (
        <>
          <button type="button" onClick={() => setOpen(true)}>
            row
          </button>
          {open && <HoldingDetailSheet line={makeLine()} onClose={() => setOpen(false)} />}
        </>
      )
    }
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <Harness />
        </MemoryRouter>
      </QueryClientProvider>,
    )
    const row = screen.getByRole('button', { name: 'row' })
    row.focus()
    fireEvent.click(row)
    const sheet = await screen.findByRole('dialog')
    await waitFor(() => expect(sheet).toContainElement(document.activeElement as HTMLElement))

    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'Escape' })

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    await waitFor(() => expect(row).toHaveFocus())
  })

  it('links to the holding account from outside that account and shows plain text on the account page itself', async () => {
    const onClose = vi.fn()
    const fromDashboard = renderSheet(makeLine({ accountId: 1, accountName: 'PEA' }), '/', onClose)
    const link = await screen.findByRole('link', { name: 'PEA' })
    expect(link).toHaveAttribute('href', '/accounts/1')
    fireEvent.click(link)
    expect(onClose).toHaveBeenCalledTimes(1)
    fromDashboard.unmount()

    renderSheet(makeLine({ accountId: 1, accountName: 'PEA' }), '/accounts/1/')
    expect(screen.queryByRole('link', { name: 'PEA' })).not.toBeInTheDocument()
    expect(screen.getByText('PEA')).toBeInTheDocument()
  })

  it('requests price history by ISIN when present, and falls back to ticker otherwise', async () => {
    const first = renderSheet(makeLine({ isin: 'LU1829219390', ticker: 'MULYF' }))
    await waitFor(() => expect(priceHistory).toHaveBeenCalledWith('LU1829219390', 12))
    first.unmount()

    priceHistory.mockClear()
    renderSheet(makeLine({ id: '1-AAPL', name: 'Apple', isin: null, ticker: 'AAPL' }))
    await waitFor(() => expect(priceHistory).toHaveBeenCalledWith('AAPL', 12))
  })

  it('keeps the time-range selector visible after switching to 24H with an empty series', async () => {
    renderSheet(makeLine())

    const range24H = await screen.findByRole('button', { name: 'dashboard.ranges.24H' })
    fireEvent.click(range24H)

    await waitFor(() => expect(priceIntraday).toHaveBeenCalledWith('LU1829219390'))
    expect(await screen.findByText('dashboard.marketsClosed')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'dashboard.ranges.24H' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'dashboard.ranges.1Y' })).toBeInTheDocument()
  })

  it('shows the signed colored PnL in position mode without the visible gain/loss label', async () => {
    renderSheet(makeLine({ pnlEur: 48 }))

    const positionButton = await screen.findByRole('button', { name: 'holdings.myPosition' })
    fireEvent.click(positionButton)

    expect(screen.queryByText('holdings.pnl')).not.toBeInTheDocument()
    expect(screen.getByText('dashboard.portfolioPerformance')).toHaveClass('sr-only')
    const pnlNode = screen.getByText((_content, element) =>
      element?.tagName === 'SPAN' && element.textContent === '+48 EUR',
    )
    expect(pnlNode).toHaveClass(POSITIVE_AMOUNT_CLASS)
  })

  it('maps an account holding row to a PortfolioLine and never multiplies a non-EUR quote as EUR', () => {
    const eurHolding: HoldingResponse = {
      ticker: 'CW8',
      isin: 'LU1681043599',
      name: null,
      logoUrl: null,
      quantity: 3,
      averageBuyIn: 450,
      currentPrice: 500,
      quoteCurrency: 'EUR',
      currentValueEur: null,
      costBasisEur: 1350,
      pnlEur: 150,
      pnlPercent: 11.1,
      priceUpdatedAt: '2026-01-14T08:00:00Z',
      priceAsOf: null,
      priceStale: false,
    }
    const account = { id: 7, name: 'My PEA', type: 'PEA' as const, color: '#0B6B4F' }
    expect(holdingToPortfolioLine(eurHolding, account)).toMatchObject({
      id: '7-CW8',
      name: 'CW8',
      ticker: 'CW8',
      isin: 'LU1681043599',
      accountId: 7,
      accountName: 'My PEA',
      accountType: 'PEA',
      valueEur: 1500,
    })

    const usdHolding: HoldingResponse = {
      ...eurHolding,
      ticker: 'AAPL',
      quoteCurrency: 'USD',
      currentValueEur: null,
    }
    expect(holdingToPortfolioLine(usdHolding, account).valueEur).toBe(0)
  })

  it('guards against zero quantity when computing unit price', async () => {
    renderSheet(makeLine({ quantity: 0, valueEur: 100 }))
    expect(await screen.findByText('0 EUR')).toBeInTheDocument()
  })

  it('computes price evolution over the selected 7D and YTD window rather than the full backend response', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-06-15T12:00:00Z'))
    try {
      // Backend returns 1 month of points for 7D (down from 200 -> 100 earlier, then UP 100 -> 120 in last 7 days).
      priceHistory.mockImplementation((_ticker: string, months: number) => {
        if (months === 1) {
          return Promise.resolve([
            { date: '2026-05-16', priceEur: 200 },
            { date: '2026-06-10', priceEur: 100 },
            { date: '2026-06-15', priceEur: 120 },
          ])
        }
        // For YTD (months = 6 in June), backend includes prior-year Dec point (50 -> 100 -> 125).
        return Promise.resolve([
          { date: '2025-12-20', priceEur: 50 },
          { date: '2026-01-05', priceEur: 100 },
          { date: '2026-06-15', priceEur: 125 },
        ])
      })

      renderSheet(makeLine())

      fireEvent.click(await screen.findByRole('button', { name: 'dashboard.ranges.7D' }))
      // Last 7 days: 100 -> 120 = +20,0% (unfiltered 1M would be 200 -> 120 = -40,0%).
      expect(await screen.findByText(/\+20[.,]0%/)).toBeInTheDocument()
      expect(screen.queryByText(/-40[.,]0%/)).not.toBeInTheDocument()

      fireEvent.click(screen.getByRole('button', { name: 'dashboard.ranges.YTD' }))
      // YTD since Jan 1: 100 -> 125 = +25,0% (unfiltered would be 50 -> 125 = +150,0%).
      expect(await screen.findByText(/\+25[.,]0%/)).toBeInTheDocument()
      expect(screen.queryByText(/\+150[.,]0%/)).not.toBeInTheDocument()
    } finally {
      vi.useRealTimers()
    }
  })
})
