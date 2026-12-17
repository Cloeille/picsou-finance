import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

/** Mutable so each test can seed what the institution catalog answers. */
const { institutionSearch, bankCountries } = vi.hoisted(() => ({
  institutionSearch: { current: { data: undefined as unknown } },
  bankCountries: { current: { data: ['FR'] as string[] | undefined, isError: false, isSuccess: true } },
}))

vi.mock('@/features/sync/hooks', () => ({
  useSearchInstitutions: () => institutionSearch.current,
  useBankCountries: () => bankCountries.current,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { BankPicker } = await import('./BankPicker')

const CREDIT_AGRICOLE = {
  id: 'Crédit Agricole::FR::personal',
  name: 'Crédit Agricole',
  bic: null,
  logoUrl: 'https://cdn.example/ca.png',
  country: 'FR',
  psuType: 'personal',
}

describe('BankPicker', () => {
  it('reports the picked bank with the catalog id the backend resolves its logo from', () => {
    institutionSearch.current = { data: [CREDIT_AGRICOLE] }
    const onChange = vi.fn()
    render(<BankPicker label="accounts.provider" value="crédit" onChange={onChange} />)

    // The list only arms on a keystroke, so a freshly opened form shows no suggestions.
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'crédit a' } })
    fireEvent.click(screen.getByRole('button', { name: /Crédit Agricole/ }))

    expect(onChange).toHaveBeenLastCalledWith('Crédit Agricole', 'Crédit Agricole::FR::personal')
  })

  it('drops the institution id as soon as the name is edited', () => {
    // Otherwise the account saves under one bank's name and another bank's logo.
    institutionSearch.current = { data: [CREDIT_AGRICOLE] }
    const onChange = vi.fn()
    render(<BankPicker label="accounts.provider" value="Crédit Agricole" onChange={onChange} />)

    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Crédit Agricole Pro' } })

    expect(onChange).toHaveBeenCalledWith('Crédit Agricole Pro', undefined)
  })

  it('stays a plain text field when no catalog is available', () => {
    // Enable Banking unconfigured, or a bank it does not list: the name is still editable.
    institutionSearch.current = { data: undefined }
    const onChange = vi.fn()
    render(<BankPicker label="accounts.provider" value="" onChange={onChange} />)

    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Ma banque locale' } })

    expect(onChange).toHaveBeenCalledWith('Ma banque locale', undefined)
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })

  it('closes the suggestions once a bank is picked', () => {
    institutionSearch.current = { data: [CREDIT_AGRICOLE] }
    render(<BankPicker label="accounts.provider" value="crédit" onChange={vi.fn()} />)

    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'crédit a' } })
    expect(screen.getByRole('list')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /Crédit Agricole/ }))
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })

  it('hides the country picker and shows no error when Enable Banking countries fail to load', () => {
    bankCountries.current = { data: undefined, isError: true, isSuccess: false }
    institutionSearch.current = { data: undefined }
    render(<BankPicker label="accounts.provider" value="Trade Republic" onChange={vi.fn()} />)

    expect(screen.getByRole('textbox')).toHaveValue('Trade Republic')
    expect(screen.queryByRole('combobox')).not.toBeInTheDocument()
    expect(screen.queryByText('sync.banks.countriesLoadError')).not.toBeInTheDocument()
  })

  it.each(['ASSURANCE_VIE', 'PER'] as const)(
    'offers French insurers on focus for %s even when Enable Banking is unavailable',
    (accountType) => {
      institutionSearch.current = { data: undefined }
      const onChange = vi.fn()
      render(<BankPicker label="accounts.provider" value="" accountType={accountType} onChange={onChange} />)

      fireEvent.focus(screen.getByRole('textbox'))

      expect(screen.getByRole('button', { name: /CNP Assurances/ })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: /Suravenir/ })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: /Groupama/ })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: /Abeille Assurances/ })).toBeInTheDocument()
      expect(screen.getByRole('list').querySelector('img')).not.toBeInTheDocument()

      fireEvent.click(screen.getByRole('button', { name: /Suravenir/ }))
      expect(onChange).toHaveBeenLastCalledWith('Suravenir', undefined)
      expect(screen.queryByRole('list')).not.toBeInTheDocument()
    },
  )

  it('filters insurers accent-insensitively and deduplicates matching catalog entries', () => {
    institutionSearch.current = {
      data: [
        { id: 'AXA::FR::personal', name: 'AXA', bic: null, logoUrl: 'https://cdn.example/axa.png', country: 'FR', psuType: 'personal' },
        { id: 'AXA Banque::FR::personal', name: 'AXA Banque', bic: null, logoUrl: 'https://cdn.example/axab.png', country: 'FR', psuType: 'personal' },
      ],
    }
    render(<BankPicker label="accounts.provider" value="axa" accountType="ASSURANCE_VIE" onChange={vi.fn()} />)

    fireEvent.focus(screen.getByRole('textbox'))

    // One row each, the insurer marked as such and the bank by its country.
    const rows = screen.getAllByRole('listitem')
    expect(rows.map((row) => within(row).getByRole('button').textContent)).toEqual(['AXA', 'AXA Banque'])
    expect(rows.map((row) => row.textContent)).toEqual(['AXAaccounts.insurerBadge', 'AXA BanqueFR'])
  })

  it('does not suggest French insurers for checking accounts', () => {
    institutionSearch.current = { data: undefined }
    render(<BankPicker label="accounts.provider" value="" accountType="CHECKING" onChange={vi.fn()} />)

    fireEvent.focus(screen.getByRole('textbox'))
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })
})
