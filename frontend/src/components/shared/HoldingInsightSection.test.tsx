import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { render, screen, fireEvent } from '@testing-library/react'
import { HoldingInsightSection } from './HoldingInsightSection'
import type { SecurityInsight } from '@/types/api'

const useSecurityInsight = vi.fn()

vi.mock('@/features/accounts/hooks', () => ({
  useSecurityInsight: (...args: unknown[]) => useSecurityInsight(...args),
}))

// Minimal i18n stub: translate the namespaced keys this component looks up,
// otherwise fall back to the provided default string (mirrors t(key, raw)).
// The second arg is only a fallback when it is a string — t(key, {opts}) keeps returning the key.
const TEST_LABELS: Record<string, string> = {
  'holdings.insight.countryNames.US': 'United States',
  'holdings.insight.countryNames.JP': 'Japan',
  'holdings.insight.sectorNames.technology': 'Technology',
  'holdings.insight.sectorNames.financial_services': 'Financial Services',
}
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, fallback?: unknown) =>
      TEST_LABELS[key] ?? (typeof fallback === 'string' ? fallback : key),
  }),
}))

function mockInsight(data: SecurityInsight | Record<string, never> | undefined, isLoading = false) {
  useSecurityInsight.mockReturnValue({ data, isLoading })
}

const etfComposition: SecurityInsight = {
  ticker: 'IWDA',
  assetType: 'ETF',
  composition: {
    companies: [{ label: 'Apple', percent: 5.1 }, { label: 'Microsoft', percent: 4.4 }],
    countries: [{ label: 'US', percent: 70.8 }, { label: 'JP', percent: 6.0 }],
    sectors: [{ label: 'technology', percent: 24.1 }, { label: 'financial_services', percent: 16.4 }],
    source: 'iShares',
    asOf: '2026-05-31',
  },
}

describe('HoldingInsightSection', () => {
  it('renders the three composition bars for an ETF', () => {
    mockInsight(etfComposition)
    const { container } = render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)

    // Three PartitionBar instances — one per breakdown (companies/countries/sectors).
    expect(container.querySelectorAll('[data-slot="partition-bar"]')).toHaveLength(3)
    expect(screen.getByText('holdings.insight.companies')).toBeInTheDocument()
    expect(screen.getByText('holdings.insight.countries')).toBeInTheDocument()
    expect(screen.getByText('holdings.insight.sectors')).toBeInTheDocument()
    expect(screen.getByText('Apple')).toBeInTheDocument()
    expect(screen.getByText('United States')).toBeInTheDocument()
    expect(screen.getByText('Technology')).toBeInTheDocument()
    expect(screen.getByText('holdings.insight.title')).toBeInTheDocument()
  })

  it("names the followed instrument when the composition is its own", () => {
    mockInsight({ ...etfComposition, followed: 'IE00B4L5Y983' })
    render(<HoldingInsightSection ticker="LINE" name="Line" open line={{ accountId: 1, ticker: 'LINE' }} />)
    expect(screen.getByText('holdings.insight.followed')).toBeInTheDocument()
    expect(useSecurityInsight).toHaveBeenLastCalledWith('LINE', 'Line', true, { accountId: 1, ticker: 'LINE' })
  })

  it('names the followed instrument even when it has no composition', () => {
    mockInsight({ ticker: 'LINE', assetType: 'ETF', composition: null, followed: 'IE00B4L5Y983' })
    render(<HoldingInsightSection ticker="LINE" name="Line" open />)
    expect(screen.getByText('holdings.insight.followed')).toBeInTheDocument()
  })

  it('adds an "others" remainder segment when slices sum below 100%', () => {
    mockInsight(etfComposition)
    render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)
    // companies sum to 9.5% → an "Autres" remainder is expected.
    expect(screen.getAllByText('holdings.insight.others').length).toBeGreaterThan(0)
  })

  it('toggles between the line and block composition views', () => {
    mockInsight(etfComposition)
    const { container } = render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)

    // Default is the "line" view: three bars with CSS palette colors on segments & swatches.
    expect(container.querySelectorAll('[data-slot="partition-bar"]')).toHaveLength(3)
    expect(container.querySelectorAll('[data-slot="composition-blocks"]')).toHaveLength(0)
    expect(screen.getByText('United States')).toBeInTheDocument()
    const firstSegment = container.querySelector('[data-slot="partition-bar-segment"]') as HTMLElement | null
    expect(firstSegment?.style.backgroundColor).toBe('var(--slice-1)')
    const usLegendSwatch = screen.getByText('United States').closest('li')!.querySelector('span[aria-hidden]') as HTMLElement | null
    expect(usLegendSwatch?.style.backgroundColor).toBe('var(--slice-1)')

    // Switch to the "block" view — three wrapping card grids instead of crushed single-row bars.
    fireEvent.click(screen.getByRole('radio', { name: 'holdings.insight.viewBlock' }))
    expect(container.querySelectorAll('[data-slot="partition-bar"]')).toHaveLength(0)
    expect(container.querySelectorAll('[data-slot="composition-blocks"]')).toHaveLength(3)
    expect(screen.getByText('United States')).toBeInTheDocument()
    expect(screen.getByText('Apple')).toBeInTheDocument()
    expect(screen.getByText('Technology')).toBeInTheDocument()

    // Each block shows a proportional fill matching its percentage and CSS palette color.
    const usCard = screen.getByText('United States').closest('li')!
    const fill = usCard.querySelector('[style*="width"]') as HTMLElement | null
    expect(fill?.style.width).toBe('70.8%')
    expect(fill?.style.backgroundColor).toBe('var(--slice-1)')

    // Toggling back returns to the line view.
    fireEvent.click(screen.getByRole('radio', { name: 'holdings.insight.viewLine' }))
    expect(container.querySelectorAll('[data-slot="partition-bar"]')).toHaveLength(3)
    expect(container.querySelectorAll('[data-slot="composition-blocks"]')).toHaveLength(0)
  })

  it('clamps out-of-range block percentages and omits fill bars for non-positive slices and tiny remainders', () => {
    mockInsight({
      ticker: 'EDGE',
      assetType: 'ETF',
      composition: {
        companies: [
          { label: 'Overweight', percent: 120 },
          { label: 'ZeroSlice', percent: 0 },
        ],
        countries: [{ label: 'US', percent: 99.6 }],
        sectors: [],
        source: null,
        asOf: null,
      },
    })
    render(<HoldingInsightSection ticker="EDGE" name="Edge ETF" open />)
    fireEvent.click(screen.getByRole('radio', { name: 'holdings.insight.viewBlock' }))

    const overCard = screen.getByText('Overweight').closest('li')!
    const overFill = overCard.querySelector('[style*="width"]') as HTMLElement | null
    expect(overFill?.style.width).toBe('100%')

    const zeroCard = screen.getByText('ZeroSlice').closest('li')!
    expect(zeroCard.querySelector('[style*="width"]')).toBeNull()

    // 99.6% leaves 0.4% (<= 0.5%) so no "Others" card should be added.
    expect(screen.queryByText('holdings.insight.others')).not.toBeInTheDocument()
  })

  it("shows nothing for a share, whose kind is one of the position's facts", () => {
    mockInsight({ ticker: 'AAPL', assetType: 'STOCK', composition: null })
    const { container } = render(<HoldingInsightSection ticker="AAPL" name="Apple Inc." open />)
    expect(container).toBeEmptyDOMElement()
  })

  it('shows an unavailable note for an ETF without composition', () => {
    mockInsight({ ticker: 'XYZ', assetType: 'ETF', composition: null })
    render(<HoldingInsightSection ticker="XYZ" name="Some ETF" open />)
    expect(screen.getByText('holdings.insight.unavailable')).toBeInTheDocument()
  })

  it('renders nothing when the response is empty (unknown ticker / demo fallback)', () => {
    mockInsight({})
    const { container } = render(<HoldingInsightSection ticker="ZZZ" name="Mystery" open />)
    expect(container).toBeEmptyDOMElement()
  })

  it('shows nothing while it loads: most lines are shares, and a placeholder would only make the panel jump', () => {
    mockInsight(undefined, true)
    const { container } = render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)
    expect(container).toBeEmptyDOMElement()
  })
})
