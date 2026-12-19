import '@testing-library/jest-dom/vitest'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { describe, it, expect, vi } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import { BankCountrySelect } from './BankCountrySelect'
import { DEFAULT_BANK_COUNTRY } from '@/features/sync/bank-countries'
import { useBankCountries } from '@/features/sync/hooks'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

// Country names are drawn by Intl; the tests read the codes.
vi.mock('@/lib/utils', async (importOriginal) => ({
  ...await importOriginal<typeof import('@/lib/utils')>(),
  formatCountryName: (code: string) => code,
}))

const trigger = () => screen.getByRole('combobox', { name: 'sync.banks.country' })

/** The country codes the open list offers, in order. */
async function offered(): Promise<string[]> {
  const list = await openSelector(trigger)
  return within(list).getAllByRole('option').map((option) => option.textContent ?? '')
}

vi.mock('@/features/sync/hooks', () => ({
  useBankCountries: vi.fn(),
}))

const mockedUseBankCountries = vi.mocked(useBankCountries)

describe('BankCountrySelect', () => {
  it('falls back to the default country only while loading (no data yet), with no error message', async () => {
    mockedUseBankCountries.mockReturnValue({ data: undefined, isError: false, isSuccess: false } as ReturnType<typeof useBankCountries>)

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={vi.fn()} />)

    expect(screen.queryByText('sync.banks.countriesLoadError')).not.toBeInTheDocument()
    expect(await offered()).toEqual(['FR'])
  })

  it('renders live options with the default country pinned first', async () => {
    mockedUseBankCountries.mockReturnValue({ data: ['DE', 'EE', 'FR'], isError: false, isSuccess: true } as ReturnType<typeof useBankCountries>)

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={vi.fn()} />)

    expect(await offered()).toEqual(['FR', 'DE', 'EE'])
  })

  it('calls onChange when the user picks a different option', async () => {
    mockedUseBankCountries.mockReturnValue({ data: ['DE', 'EE', 'FR'], isError: false, isSuccess: true } as ReturnType<typeof useBankCountries>)
    const onChange = vi.fn()

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={onChange} />)
    await chooseSelectorOption(trigger, 'EE')

    expect(onChange).toHaveBeenCalledWith('EE')
  })

  it('shows a visible error message when the countries request fails with no prior data, without disabling the select', () => {
    mockedUseBankCountries.mockReturnValue({ data: undefined, isError: true, isSuccess: false } as ReturnType<typeof useBankCountries>)

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={vi.fn()} />)

    expect(screen.getByText('sync.banks.countriesLoadError')).toBeInTheDocument()
    expect(trigger()).not.toHaveAttribute('aria-disabled', 'true')
  })

  it('shows the error message when the request succeeds but returns an empty list', () => {
    mockedUseBankCountries.mockReturnValue({ data: [] as string[], isError: false, isSuccess: true } as ReturnType<typeof useBankCountries>)

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={vi.fn()} />)

    expect(screen.getByText('sync.banks.countriesLoadError')).toBeInTheDocument()
  })

  it('does not show the error message when a background refetch fails but prior data is still available', async () => {
    mockedUseBankCountries.mockReturnValue({ data: ['DE', 'EE', 'FR'], isError: true, isSuccess: false } as ReturnType<typeof useBankCountries>)

    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={vi.fn()} />)

    // The full list is still shown — claiming "showing France only" here would be false.
    expect(screen.queryByText('sync.banks.countriesLoadError')).not.toBeInTheDocument()
    expect(await offered()).toHaveLength(3)
  })

  it('snaps to the first available option when the current value is not in the loaded list', () => {
    mockedUseBankCountries.mockReturnValue({ data: ['DE', 'EE'], isError: false, isSuccess: true } as ReturnType<typeof useBankCountries>)
    const onChange = vi.fn()

    // Current value 'FR' isn't in the loaded (non-FR) list — the effect should correct it.
    render(<BankCountrySelect value={DEFAULT_BANK_COUNTRY} onChange={onChange} />)

    expect(onChange).toHaveBeenCalledWith('DE')
  })
})
