import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen, waitFor, fireEvent } from '@testing-library/react'
import { PropertyValuationCard } from './PropertyValuationCard'
import type { PropertyValuation, RealEstateMetadata } from '@/types/api'

// A date passed to a translation is printed after its key, so the tests can read it.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { date?: string }) => (opts?.date ? `${key} ${opts.date}` : key),
    i18n: { language: 'fr', resolvedLanguage: 'fr' },
  }),
}))

// The applied estimate is announced in a toast: the value it moved is the page's own figure.
const { toast } = vi.hoisted(() => ({ toast: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

/** A fact's value: each is a `dt` holding its name, then the `dd` holding its value. */
const value = (label: string) => screen.getByText(label).closest('dt')?.nextElementSibling

const mutate = vi.fn()
vi.mock('@/features/accounts/hooks', () => ({
  useRefreshValuation: () => ({
    mutate,
    isPending: false,
    isError: false,
    error: null,
  }),
}))

function metadata(overrides: Partial<RealEstateMetadata> = {}): RealEstateMetadata {
  return {
    purchasePrice: 300000, purchaseDate: null, agencyFees: null, notaryFees: null,
    worksCost: null, costBasis: 300000, propertyType: 'HOUSE', propertyKind: 'HOUSE',
    category: null,
    description: null, address: null, postalCode: null, city: null, country: 'FR',
    inseeCode: '33063', latitude: null, longitude: null, geocodeScore: null,
    geocodedAt: null, surfaceArea: 100, landArea: null, constructionYear: null,
    rooms: null, bedrooms: null, bathrooms: null, floorNumber: null, floorsTotal: null,
    hasElevator: null, garageCount: 0, parkingCount: 0, hasGarden: false,
    hasTerrace: false, hasBalcony: false, energyClass: null,
    valuationMode: 'ESTIMATED', lastValuedAt: null, rentalIncome: 0,
    ...overrides,
  }
}

function result(overrides: Partial<PropertyValuation> = {}): PropertyValuation {
  return {
    status: 'OK', mode: 'ESTIMATED', appliedToBalance: true,
    estimatedValue: 420000, lowValue: 380000, highValue: 470000,
    pricePerSqm: 4200, sampleSize: 1048, confidence: 'HIGH', sourceYear: 2025,
    provider: 'CEREMA_DV3F', scale: 'communes', valuedAt: '2026-08-01',
    reindexRatio: null, adjustments: [],
    ...overrides,
  }
}

/** Drives the refresh button and feeds a canned outcome back through the mutation callback. */
async function refreshWith(outcome: PropertyValuation) {
  mutate.mockImplementation((_id: number, opts: { onSuccess: (r: PropertyValuation) => void }) => {
    opts.onSuccess(outcome)
  })
  fireEvent.click(screen.getByRole('button', { name: /property\.valuation\.(refresh|estimateNow)/ }))
}

describe('PropertyValuationCard', () => {
  beforeEach(() => {
    mutate.mockReset()
    toast.mockReset()
  })

  it('says a property just added has no estimate yet, and offers the first one', () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata()} confidence={null} />)

    expect(screen.getByText('property.valuation.never')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'property.valuation.estimateNow' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'property.valuation.refresh' })).not.toBeInTheDocument()
  })

  it('says when the value was last estimated and how reliably, without repeating it', () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata({ lastValuedAt: '2026-12-01' })} confidence="MEDIUM" />)

    // The value is the page's figure, above this card: here only how it was obtained.
    // Two facts, one a line, each named once.
    expect(value('property.valuation.lastValuedLabel')).toHaveTextContent(/\d/)
    expect(value('property.valuation.confidenceLabel')).toHaveTextContent('property.valuation.confidenceLevel.MEDIUM')
    expect(screen.queryByText(/412/)).not.toBeInTheDocument()
  })

  it('announces an applied estimate instead of showing the new value a second time', async () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata()} confidence={null} />)

    await refreshWith(result())

    // Applied, the estimate is now the value at the head of the page.
    await waitFor(() => {
      expect(toast).toHaveBeenCalledWith('property.valuation.applied')
    })
    expect(screen.queryByText('property.valuation.estimate')).not.toBeInTheDocument()
    expect(value('property.valuation.rangeLabel')).toHaveTextContent(/\d/)
    expect(value('property.valuation.confidenceLabel')).toHaveTextContent('property.valuation.confidenceLevel.HIGH')
  })

  it('shows an estimate it did not apply, to compare with the value', async () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata()} confidence={null} />)

    await refreshWith(result({ appliedToBalance: false }))

    await waitFor(() => {
      expect(screen.getByText('property.valuation.estimate')).toBeInTheDocument()
    })
    expect(screen.queryByText('property.valuation.applied')).not.toBeInTheDocument()
  })

  it('explains an uncovered area instead of showing a number', async () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata()} confidence={null} />)

    await refreshWith(result({ status: 'UNSUPPORTED_AREA', estimatedValue: null }))

    // Alsace-Moselle and Mayotte have no DVF data at all. A plausible-looking figure there
    // would be worse than none, so the card must say why rather than render an estimate.
    await waitFor(() => {
      expect(screen.getByText('property.valuation.status.UNSUPPORTED_AREA')).toBeInTheDocument()
    })
    expect(screen.getByText('property.valuation.status.UNSUPPORTED_AREA_hint')).toBeInTheDocument()
    expect(screen.queryByText('property.valuation.estimate')).not.toBeInTheDocument()
  })

  it('reports a missing living area rather than failing silently', async () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata({ surfaceArea: null })} confidence={null} />)

    await refreshWith(result({ status: 'INCOMPLETE_DATA', estimatedValue: null }))

    await waitFor(() => {
      expect(screen.getByText('property.valuation.status.INCOMPLETE_DATA')).toBeInTheDocument()
    })
  })

  it('flags manual mode and says the estimate was not applied', async () => {
    render(
      <PropertyValuationCard
        accountId={8}
        metadata={metadata({ valuationMode: 'MANUAL' })}
        confidence={null}
      />,
    )

    expect(screen.getByText('property.valuation.manualMode')).toBeInTheDocument()

    await refreshWith(result({ mode: 'MANUAL', appliedToBalance: false }))

    // The estimate is still computed and shown, so the user can compare -- it just did not
    // touch the balance they locked.
    await waitFor(() => {
      expect(screen.getByText('property.valuation.manualNotApplied')).toBeInTheDocument()
    })
    expect(screen.getByText('property.valuation.estimate')).toBeInTheDocument()
  })

  it('discloses the applied coefficients on demand', async () => {
    render(<PropertyValuationCard accountId={8} metadata={metadata()} confidence={null} />)

    await refreshWith(result({
      adjustments: [
        { code: 'GARDEN', factor: 0.02, sqm: null, amount: 8080 },
        { code: 'GARAGE', factor: null, sqm: 12, amount: 50400 },
      ],
    }))

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /property.valuation.method/ })).toBeInTheDocument()
    })
    fireEvent.click(screen.getByRole('button', { name: /property.valuation.method/ }))

    // These are declared heuristics, not a fitted model, so the disclaimer is part of the
    // contract rather than decoration.
    expect(screen.getByText('property.valuation.methodDisclaimer')).toBeInTheDocument()
    expect(screen.getByText('property.adjustments.GARDEN')).toBeInTheDocument()
    expect(screen.getByText('+2,0 %')).toBeInTheDocument()
    expect(screen.getByText('+12 m²')).toBeInTheDocument()
  })
})
