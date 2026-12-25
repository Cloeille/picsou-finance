import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { useState } from 'react'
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

const { priceHistory, priceIntraday, securityInsight, isMobileMock } = vi.hoisted(() => ({
  priceHistory: vi.fn(),
  priceIntraday: vi.fn(),
  securityInsight: vi.fn(),
  isMobileMock: vi.fn(() => false),
}))

vi.mock('@/hooks/use-mobile', () => ({
  useIsMobile: () => isMobileMock(),
}))

vi.mock('@/features/accounts/api', () => ({
  accountsApi: {
    priceHistory,
    priceIntraday,
    securityInsight,
  },
  realEstateApi: {},
}))

// The chart is drawn elsewhere; here, what the panel hands it is what matters.
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: ({ points, label, planLabel }: { points: { t: number; total: number; plan?: number }[]; label: string; planLabel?: string }) => (
    <div data-testid="value-chart" data-label={label} data-plan-label={planLabel ?? ''} data-points={JSON.stringify(points)} />
  ),
}))

vi.mock('@/components/shared/HoldingInsightSection', () => ({
  HoldingInsightSection: () => null,
}))

vi.mock('@/components/shared/HoldingPriceAliasField', () => ({
  HoldingPriceAliasField: () => <div data-testid="price-alias-field" />,
}))

vi.mock('@/pages/analysis/HoldingClassificationModal', () => ({
  HoldingClassificationModal: ({ open }: { open: boolean }) => (open ? <div data-testid="classification" /> : null),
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
    t: (key: string, values?: { target?: string }) => (values?.target ? `${key}:${values.target}` : key),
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

/** The chart's points, as the panel handed them over. */
function chartPoints() {
  return JSON.parse(screen.getByTestId('value-chart').dataset.points ?? '[]') as { t: number; total: number; plan?: number }[]
}

/** Opens the folded corrections at the bottom of the panel. */
async function openAdvanced() {
  fireEvent.click(await screen.findByRole('button', { name: 'holdings.advanced' }))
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
    securityInsight.mockReset()
    securityInsight.mockResolvedValue({})
  })

  it('shows the units entered by hand without requesting a price for a private fund', async () => {
    renderSheet(makeLine({ ticker: 'GES-A1B2C3D4E5F6A1B2C3D4E5F6', isin: null, quantity: 3, averageBuyIn: 8 }))
    expect(await screen.findByText('holdings.totalValue')).toBeInTheDocument()
    expect(screen.getByText('holdings.quantity').closest('dt')?.nextElementSibling).toHaveTextContent(/^3$/)
    expect(screen.queryByText(/GES-/)).not.toBeInTheDocument()
    expect(priceHistory).not.toHaveBeenCalled()
    expect(securityInsight).not.toHaveBeenCalled()
  })

  it('shows the reported Groupama total without inventing units or looking up the internal identifier', async () => {
    renderSheet(makeLine({ ticker: 'GES-A1B2C3D4E5F6A1B2C3D4E5F6', isin: null, accountType: 'EMPLOYEE_SAVINGS', quantity: 0, averageBuyIn: null }))
    expect(await screen.findByText('holdings.totalValue')).toBeInTheDocument()
    expect(screen.queryByText('holdings.unitPrice')).not.toBeInTheDocument()
    expect(screen.queryByText(/GES-A1B2C3D4E5F6A1B2C3D4E5F6/)).not.toBeInTheDocument()
    expect(screen.queryByText('holdings.chartShows')).not.toBeInTheDocument()
    expect(screen.getByText('holdings.quantity').closest('dt')?.nextElementSibling).toHaveTextContent(/^—$/)
    expect(priceHistory).not.toHaveBeenCalled()
    expect(securityInsight).not.toHaveBeenCalled()
  })

  it('opens at the side from 768 px and from the bottom on a phone, named after the line', async () => {
    const first = renderSheet(makeLine())
    const drawer = await screen.findByRole('dialog', { name: 'Amundi Euro Stoxx Banks' })
    expect(drawer).toHaveClass('astryx-drawer')
    first.unmount()

    isMobileMock.mockReturnValue(true)
    renderSheet(makeLine())
    await screen.findByRole('radiogroup', { name: 'dashboard.period' })
    expect(document.querySelector('.astryx-bottom-sheet')).toBeInTheDocument()
    expect(document.querySelector('.astryx-drawer')).not.toBeInTheDocument()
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
    await screen.findByRole('dialog')
    // jsdom has no focus trap to move the focus in, so it is moved by hand, as a click would.
    const close = screen.getByRole('button', { name: /close|fermer/i })
    close.focus()
    expect(close).toHaveFocus()

    fireEvent.click(close)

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
    await screen.findByRole('dialog')
    expect(screen.queryByRole('link', { name: 'PEA' })).not.toBeInTheDocument()
    expect(screen.getByText('PEA')).toBeInTheDocument()
  })

  it('requests price history by ISIN when present, and falls back to ticker otherwise', async () => {
    const first = renderSheet(makeLine({ isin: 'LU1829219390', ticker: 'MULYF' }))
    await waitFor(() => expect(priceHistory).toHaveBeenCalledWith('LU1829219390', 12, { accountId: 1, ticker: 'MULYF' }))
    first.unmount()

    priceHistory.mockClear()
    renderSheet(makeLine({ id: '1-AAPL', name: 'Apple', isin: null, ticker: 'AAPL' }))
    await waitFor(() => expect(priceHistory).toHaveBeenCalledWith('AAPL', 12, { accountId: 1, ticker: 'AAPL' }))
  })

  it('keeps the curve but skips a period change between two different price sources', async () => {
    priceHistory.mockResolvedValue([
      { date: recentDate(2), priceEur: 180, followed: 'FR0000120073' },
      { date: recentDate(1), priceEur: 200 },
    ])
    renderSheet(makeLine())
    await screen.findByTestId('value-chart')
    expect(screen.queryByText(/holdings\.periodChange\./)).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('radio', { name: 'holdings.myPosition' }))
    expect(screen.queryByText(/holdings\.periodChange\./)).not.toBeInTheDocument()
  })

  it('names the instrument whose price a followed line draws, under the curve, in both modes', async () => {
    priceHistory.mockResolvedValue([
      { date: recentDate(3), priceEur: 180, followed: 'FR0000120073' },
      { date: recentDate(2), priceEur: 181 },
      { date: recentDate(1), priceEur: 182, followed: 'FR0000120073' },
    ])
    renderSheet(makeLine({ isin: 'FR0014010OO5', ticker: 'FR0014010OO5' }))

    expect(await screen.findByText('holdings.followedPrice:FR0000120073')).toBeInTheDocument()
    expect(chartPoints().map((p) => p.total)).toEqual([180, 181, 182])
    fireEvent.click(screen.getByRole('radio', { name: 'holdings.myPosition' }))
    expect(screen.getByText('holdings.followedPrice:FR0000120073')).toBeInTheDocument()
  })

  it('says nothing of another price when the curve is the line\'s own, nor without a curve', async () => {
    const own = renderSheet(makeLine())
    await screen.findByTestId('value-chart')
    expect(screen.queryByText(/holdings\.followedPrice/)).not.toBeInTheDocument()
    own.unmount()

    // One borrowed reading draws no curve: nothing to attribute.
    priceHistory.mockResolvedValue([{ date: recentDate(1), priceEur: 182, followed: 'FR0000120073' }])
    renderSheet(makeLine())
    expect(await screen.findByText('dashboard.noHistoryForRange')).toBeInTheDocument()
    expect(screen.queryByText(/holdings\.followedPrice/)).not.toBeInTheDocument()
  })

  it('offers seven periods, the year to date named after the year, in short marks on a phone', async () => {
    const desktop = renderSheet(makeLine())
    const periods = await screen.findByRole('radiogroup', { name: 'dashboard.period' })
    expect(within(periods).getAllByRole('radio').map((r) => r.textContent)).toEqual([
      'holdings.ranges.24H', 'holdings.ranges.7D', 'holdings.ranges.1M', 'holdings.ranges.3M',
      '2026', 'holdings.ranges.1Y', 'holdings.ranges.ALL',
    ])
    desktop.unmount()

    isMobileMock.mockReturnValue(true)
    renderSheet(makeLine())
    const short = await screen.findByRole('radiogroup', { name: 'dashboard.period' })
    expect(within(short).getAllByRole('radio').map((r) => r.textContent)).toEqual([
      'holdings.rangesShort.24H', 'holdings.rangesShort.7D', 'holdings.rangesShort.1M', 'holdings.rangesShort.3M',
      '2026', 'holdings.rangesShort.1Y', 'holdings.rangesShort.ALL',
    ])
  })

  it('says the markets are closed when the last 24 hours have no price, and keeps the periods', async () => {
    renderSheet(makeLine())

    fireEvent.click(await screen.findByRole('radio', { name: 'holdings.ranges.24H' }))

    await waitFor(() => expect(priceIntraday).toHaveBeenCalledWith('LU1829219390', { accountId: 1, ticker: 'MULYF' }))
    expect(await screen.findByText('dashboard.marketsClosed')).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'holdings.ranges.1Y' })).toBeInTheDocument()
  })

  it("draws one share's price, or the whole line beside what went in", async () => {
    renderSheet(makeLine({ quantity: 80, valueEur: 352.8, costBasisEur: 304.8 }))

    await screen.findByTestId('value-chart')
    expect(screen.getByText('holdings.unitPrice')).toBeInTheDocument()
    expect(screen.getByText('4.41 EUR')).toBeInTheDocument()
    expect(chartPoints().map((p) => p.total)).toEqual([4.3, 4.41])

    fireEvent.click(screen.getByRole('radio', { name: 'holdings.myPosition' }))
    expect(screen.getByText('holdings.totalValue')).toBeInTheDocument()
    expect(screen.getByText('352.8 EUR')).toBeInTheDocument()
    const points = chartPoints()
    expect(points.map((p) => Math.round(p.total * 100) / 100)).toEqual([344, 352.8])
    expect(points.every((p) => p.plan === 304.8)).toBe(true)
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-plan-label', 'holdings.capitalInvested')
  })

  it('shows the unrealised gain once, signed and coloured, with its share under it', async () => {
    renderSheet(makeLine({ pnlEur: 48, pnlPercent: 15.75 }))

    const gain = await screen.findByText('+48 EUR')
    expect(gain.parentElement).toHaveClass(POSITIVE_AMOUNT_CLASS)
    expect(screen.getAllByText('+48 EUR')).toHaveLength(1)
    expect(screen.getByText('accounts.unrealisedGain')).toBeInTheDocument()
    expect(screen.getByText(/\+15[.,]8/)).toBeInTheDocument()
  })

  it("names the security's kind among the facts, once the sources know it", async () => {
    securityInsight.mockResolvedValue({ ticker: 'MULYF', assetType: 'ETF', composition: null })
    renderSheet(makeLine())
    expect(await screen.findByText('holdings.insight.assetTypes.ETF')).toBeInTheDocument()
    expect(screen.getByText('holdings.kind')).toBeInTheDocument()
  })

  it('asks the insight for the line shown and names the instrument it borrowed the kind from', async () => {
    securityInsight.mockResolvedValue({ ticker: 'MULYF', assetType: 'STOCK', composition: null, followed: 'FR0000120073' })
    renderSheet(makeLine())
    expect(await screen.findByText('holdings.kindFollowed:FR0000120073')).toBeInTheDocument()
    expect(securityInsight).toHaveBeenCalledWith('MULYF', expect.anything(), { accountId: 1, ticker: 'MULYF' })
  })

  it('keeps the price alias and the classification behind "Advanced", the alias only on PEA and securities lines', async () => {
    const pea = renderSheet(makeLine())
    const advanced = await screen.findByRole('button', { name: 'holdings.advanced' })
    expect(advanced).toHaveAttribute('aria-expanded', 'false')
    await openAdvanced()
    expect(advanced).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByTestId('price-alias-field')).toBeInTheDocument()
    pea.unmount()

    renderSheet(makeLine({ accountType: 'CRYPTO' }))
    await openAdvanced()
    expect(screen.queryByTestId('price-alias-field')).toBeNull()
    expect(screen.getByRole('button', { name: 'analysis.classification.action' })).toBeInTheDocument()
  })

  it('opens the classification over the panel, which stays open beneath', async () => {
    renderSheet(makeLine())
    await openAdvanced()

    fireEvent.click(screen.getByRole('button', { name: 'analysis.classification.action' }))

    expect(screen.getByTestId('classification')).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'Amundi Euro Stoxx Banks' })).toBeInTheDocument()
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

  it('computes the change over the chosen 7 days and year to date, not over all the history sent back', async () => {
    // A month of points for 7 days: down from 200 to 100 earlier, then up from 100 to 120 within
    // the last 7 days.
    priceHistory.mockImplementation((_ticker: string, months: number) => {
      if (months === 1) {
        return Promise.resolve([
          { date: '2026-05-16', priceEur: 200 },
          { date: '2026-06-10', priceEur: 100 },
          { date: '2026-06-15', priceEur: 120 },
        ])
      }
      // For the year to date (6 months in June), the answer starts in the December before:
      // 50, then 100, then 125.
      return Promise.resolve([
        { date: '2025-12-20', priceEur: 50 },
        { date: '2026-01-05', priceEur: 100 },
        { date: '2026-06-15', priceEur: 125 },
      ])
    })

    renderSheet(makeLine())

    fireEvent.click(await screen.findByRole('radio', { name: 'holdings.ranges.7D' }))
    // 100 to 120 is +20 %; the whole month, 200 to 120, would be -40 %.
    expect(await screen.findByText(/\+20[.,]0/)).toBeInTheDocument()
    expect(screen.getByText('holdings.periodChange.7D')).toBeInTheDocument()
    expect(screen.queryByText(/-40[.,]0/)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('radio', { name: '2026' }))
    // 100 to 125 is +25 %; from December, 50 to 125, would be +150 %.
    expect(await screen.findByText(/\+25[.,]0/)).toBeInTheDocument()
    expect(screen.getByText('holdings.periodChange.YTD')).toBeInTheDocument()
    expect(screen.queryByText(/\+150[.,]0/)).not.toBeInTheDocument()
  })
})
