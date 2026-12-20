import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import type { Account, RealEstateMetadata } from '@/types/api'
import { PropertyDetailSection } from './PropertyDetailSection'
import { escapeRegExp } from '@/test/escape-regexp'

const { updateMetadata } = vi.hoisted(() => ({ updateMetadata: vi.fn() }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/accounts/hooks', () => ({
  useRealEstateSummary: () => ({ data: undefined }),
  useUpdateRealEstateMetadata: () => ({ mutateAsync: updateMetadata, isPending: false }),
}))

vi.mock('@/features/geocoding/hooks', () => ({
  useAddressSearch: () => ({ data: [], isFetching: false }),
}))

// The cards around the description have their own tests.
vi.mock('./PropertyValuationCard', () => ({ PropertyValuationCard: () => null }))
vi.mock('./PropertyFinancingCard', () => ({ PropertyFinancingCard: () => null }))
vi.mock('./OwnershipEditor', () => ({ OwnershipEditor: () => null }))

function metadata(overrides: Partial<RealEstateMetadata> = {}): RealEstateMetadata {
  return {
    purchasePrice: 320000, purchaseDate: '2023-06-01', agencyFees: 9000, notaryFees: 24800,
    worksCost: null, costBasis: 353800, propertyType: 'APARTMENT', propertyKind: 'APARTMENT',
    category: 'RENTAL', description: null, address: '12 rue de la République', postalCode: '33000',
    city: 'Bordeaux', country: 'FR', inseeCode: '33063', latitude: null, longitude: null,
    geocodeScore: null, geocodedAt: null, surfaceArea: 62.5, landArea: null, constructionYear: 1994,
    rooms: 3, bedrooms: 2, bathrooms: 1, floorNumber: 2, floorsTotal: 5, hasElevator: true,
    garageCount: 0, parkingCount: 1, hasGarden: false, hasTerrace: false, hasBalcony: true,
    energyClass: 'D', valuationMode: 'ESTIMATED', lastValuedAt: null, rentalIncome: 850,
    ...overrides,
  }
}

function account(realEstate: RealEstateMetadata | undefined): Account {
  return {
    id: 11, name: 'Example flat', type: 'REAL_ESTATE', currency: 'EUR', currentBalance: 360000,
    currentBalanceEur: 360000, isOwner: true, realEstate,
  } as Account
}

const field = (label: string) => screen.getByRole('textbox', { name: new RegExp(`^${escapeRegExp(label)}`) })
const openEdit = () => fireEvent.click(screen.getByRole('button', { name: 'property.details.edit' }))

beforeEach(() => {
  updateMetadata.mockReset().mockResolvedValue({})
})

describe('PropertyDetailSection', () => {
  it('edits the description in a dialog that opens on what was saved, figures as the member writes them', () => {
    render(<PropertyDetailSection account={account(metadata())} />)

    openEdit()

    expect(screen.getByRole('heading', { name: 'property.form.editTitle' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'property.kind.APARTMENT' })).toBeChecked()
    expect(field('property.form.surfaceArea')).toHaveValue('62,5')
    expect(field('property.form.floorNumber')).toHaveValue('2')
    expect(screen.getByRole('checkbox', { name: 'property.form.hasElevator' })).toBeChecked()
  })

  it('saves what changed, and leaves out the fields of a kind the property no longer is', async () => {
    render(<PropertyDetailSection account={account(metadata())} />)
    openEdit()

    fireEvent.change(field('property.form.rooms'), { target: { value: '4' } })
    fireEvent.click(screen.getByRole('radio', { name: 'property.kind.HOUSE' }))
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(updateMetadata).toHaveBeenCalledWith({
      id: 11,
      data: expect.objectContaining({
        propertyType: 'HOUSE', rooms: 4, surfaceArea: 62.5, rentalIncome: 850,
        // A house has no floor or lift: what the flat held is not sent.
        floorNumber: null, floorsTotal: null, hasElevator: null,
      }),
    }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })

  it('sends back a kind the server could not read, until the member picks one', async () => {
    render(<PropertyDetailSection account={account(metadata({ propertyType: 'Duplex', propertyKind: null }))} />)
    openEdit()

    expect(screen.queryByRole('radio', { checked: true })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(updateMetadata).toHaveBeenCalledWith({
      id: 11, data: expect.objectContaining({ propertyType: 'Duplex' }),
    }))
  })

  it('asks for the address and area of a flat valued automatically, not of one valued by hand', async () => {
    render(<PropertyDetailSection account={account(metadata({ address: null, surfaceArea: null }))} />)
    openEdit()

    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    expect(await within(screen.getByRole('dialog')).findByText('property.validation.addressRequired')).toBeInTheDocument()
    expect(updateMetadata).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('checkbox', { name: 'property.form.autoValuation' }))
    // Valued by hand, the address is no longer asked for: its error goes with it.
    expect(within(screen.getByRole('dialog')).queryByText('property.validation.addressRequired')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    await waitFor(() => expect(updateMetadata).toHaveBeenCalledWith({
      id: 11, data: expect.objectContaining({ valuationMode: 'MANUAL', address: null, surfaceArea: null }),
    }))
  })

  it('says a refused save in the dialog and keeps what was typed', async () => {
    updateMetadata.mockRejectedValueOnce({ response: { status: 400, data: { message: 'Description refused.' } } })
    render(<PropertyDetailSection account={account(metadata())} />)
    openEdit()
    fireEvent.change(field('property.form.rooms'), { target: { value: '4' } })

    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect((await screen.findByText('Description refused.')).closest('[role="alert"]')).not.toBeNull()
    expect(field('property.form.rooms')).toHaveValue('4')
  })

  it('offers to describe a property that has no description yet, in the same dialog', () => {
    render(<PropertyDetailSection account={account(undefined)} />)
    expect(screen.getByRole('heading', { name: 'property.details.title' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'property.form.createTitle' }))

    expect(screen.getByRole('heading', { name: 'property.form.createTitle' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'property.kind.HOUSE' })).not.toBeChecked()
  })
})
