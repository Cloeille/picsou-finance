import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { AddPropertyModal } from './AddPropertyModal'
import { escapeRegExp } from '@/test/escape-regexp'

const { createAccount, updateMetadata, refreshValuation, navigate } = vi.hoisted(() => ({
  createAccount: vi.fn(),
  updateMetadata: vi.fn(),
  refreshValuation: vi.fn(),
  navigate: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('react-router', () => ({
  useNavigate: () => navigate,
}))

vi.mock('@/features/accounts/hooks', () => ({
  useCreateAccount: () => ({ mutateAsync: createAccount, isPending: false }),
  useUpdateRealEstateMetadata: () => ({ mutateAsync: updateMetadata, isPending: false }),
  useRefreshValuation: () => ({ mutate: refreshValuation }),
}))

// The national base's answer for any address typed: its label carries postcode and town.
vi.mock('@/features/geocoding/hooks', () => ({
  useAddressSearch: (query: string, enabled: boolean) => ({
    data: enabled && query.trim().length >= 3
      ? [{ label: '12 Rue de la République 33000 Bordeaux', score: 0.9, postcode: '33000', city: 'Bordeaux',
          inseeCode: '33063', latitude: null, longitude: null }]
      : [],
    isFetching: false,
  }),
}))

const field = (label: string) => screen.getByRole('textbox', { name: new RegExp(`^${escapeRegExp(label)}`) })
const next = () => fireEvent.click(screen.getByRole('button', { name: 'common.next' }))
const kind = (name: string) => fireEvent.click(screen.getByRole('radio', { name }))
const dialog = () => screen.getByRole('dialog')

function stepOne(kindName = 'property.kind.HOUSE') {
  kind(kindName)
  fireEvent.change(field('property.add.name'), { target: { value: 'Example house' } })
  next()
}

beforeEach(() => {
  createAccount.mockReset().mockResolvedValue({ id: 31 })
  updateMetadata.mockReset().mockResolvedValue({})
  refreshValuation.mockReset()
  navigate.mockReset()
})

describe('AddPropertyModal', () => {
  it('asks for the kind and the name before moving on, and says what is missing', async () => {
    render(<AddPropertyModal open onOpenChange={() => {}} />)

    next()

    expect(await within(dialog()).findByText('property.validation.kindRequired')).toBeInTheDocument()
    expect(field('property.add.name')).toHaveAttribute('aria-invalid', 'true')
    // Still the first step: its fields are on screen, the address is not.
    expect(screen.queryByRole('combobox', { name: /property\.form\.street/ })).toBeNull()
    expect(createAccount).not.toHaveBeenCalled()
  })

  it('asks a house for its address and living area, which the estimate needs', async () => {
    render(<AddPropertyModal open onOpenChange={() => {}} />)
    stepOne()

    next()

    expect(await within(dialog()).findByText('property.validation.addressRequired')).toBeInTheDocument()
    expect(within(dialog()).getByText('property.validation.surfaceRequired')).toBeInTheDocument()
  })

  it('lets a plot of land go on without them: it has no price per m²', async () => {
    render(<AddPropertyModal open onOpenChange={() => {}} />)
    stepOne('property.kind.LAND')
    expect(screen.queryByRole('textbox', { name: /property\.form\.landArea/ })).toBeNull()

    next()

    expect(await screen.findByRole('textbox', { name: /^property\.form\.purchasePrice/ })).toBeInTheDocument()
  })

  it('refuses a count with decimals, which the server keeps as a whole number', async () => {
    render(<AddPropertyModal open onOpenChange={() => {}} />)
    stepOne()
    fireEvent.change(field('property.form.surfaceArea'), { target: { value: '95,5' } })
    fireEvent.change(field('property.form.rooms'), { target: { value: '2,5' } })

    next()

    expect(await within(dialog()).findByText('property.validation.wholeNumber')).toBeInTheDocument()
    expect(field('property.form.rooms')).toHaveAttribute('aria-invalid', 'true')
    expect(field('property.form.surfaceArea')).not.toHaveAttribute('aria-invalid', 'true')
  })

  it('creates the property from what it cost, keeps the street apart from the town, and estimates it', async () => {
    render(<AddPropertyModal open onOpenChange={() => {}} />)
    stepOne()

    const address = screen.getByRole('combobox', { name: /^property\.form\.street/ })
    fireEvent.change(address, { target: { value: '12 rue de la' } })
    fireEvent.click(await screen.findByRole('option', { name: /12 Rue de la République/ }))
    expect(address).toHaveValue('12 Rue de la République')
    expect(field('property.form.postalCode')).toHaveValue('33000')
    expect(field('property.form.city')).toHaveValue('Bordeaux')
    fireEvent.change(field('property.form.surfaceArea'), { target: { value: '95,5' } })
    next()

    fireEvent.change(await screen.findByRole('textbox', { name: /^property\.form\.purchasePrice/ }), { target: { value: '320000' } })
    fireEvent.change(field('property.form.notaryFees'), { target: { value: '24800' } })
    fireEvent.click(screen.getByRole('button', { name: 'property.add.submit' }))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/accounts/31'))
    expect(createAccount).toHaveBeenCalledWith(expect.objectContaining({
      name: 'Example house', type: 'REAL_ESTATE', currentBalance: 344800, isManual: true,
    }))
    expect(updateMetadata).toHaveBeenCalledWith({
      id: 31,
      data: expect.objectContaining({
        propertyType: 'HOUSE', address: '12 Rue de la République', postalCode: '33000', city: 'Bordeaux',
        surfaceArea: 95.5, purchasePrice: 320000, notaryFees: 24800, valuationMode: 'ESTIMATED',
      }),
    })
    expect(refreshValuation).toHaveBeenCalledWith(31)
  })

  it('says a refused description in the dialog, and a retry completes the same property', async () => {
    updateMetadata.mockRejectedValueOnce({ response: { status: 400, data: { message: 'Description refused.' } } })
    render(<AddPropertyModal open onOpenChange={() => {}} />)
    stepOne('property.kind.PARKING')
    next()
    fireEvent.change(await screen.findByRole('textbox', { name: /^property\.form\.purchasePrice/ }), { target: { value: '20000' } })

    fireEvent.click(screen.getByRole('button', { name: 'property.add.submit' }))
    expect((await within(dialog()).findByText('Description refused.')).closest('[role="alert"]')).not.toBeNull()
    expect(navigate).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'property.add.submit' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/accounts/31'))
    expect(createAccount).toHaveBeenCalledTimes(1)
    // A parking space has no price per m²: no estimate is asked for.
    expect(refreshValuation).not.toHaveBeenCalled()
  })
})
