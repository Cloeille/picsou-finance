import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { Account } from '@/types/api'
import { chooseSelectOption } from '@/test/radix-select'
import { useAppStore } from '@/stores/app-store'
import { ScpiDetailSection } from './ScpiDetailSection'

const { mutateAsync, ignoreMutate } = vi.hoisted(() => ({ mutateAsync: vi.fn(), ignoreMutate: vi.fn() }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en' } }),
}))
vi.mock('@/features/accounts/hooks', () => ({
  useUpdateScpiPosition: () => ({ mutateAsync, isPending: false, error: null }),
  useIgnoreScpiFund: () => ({ mutate: ignoreMutate, isPending: false, error: null }),
}))
vi.mock('@/components/shared/DateInput', () => ({
  DateInput: ({ id, value }: { id: string; value: string }) => <input id={id} value={value} readOnly />,
}))

const account: Account = {
  id: 42, name: 'Example SCPI', type: 'SCPI', provider: null, currency: 'EUR',
  currentBalance: 8800, currentBalanceEur: 8800, lastSyncedAt: null, isManual: true,
  color: '#000000', ticker: null, logoUrl: null, logoKey: null, createdAt: '2026-01-01',
  isOwner: true, hidden: false, listPosition: null, listCollapsed: false,
  scpi: {
    isin: 'FR0012345678', managementCompany: 'Example', shareCount: 10,
    subscriptionPriceEur: 1000, withdrawalPriceEur: 880, withdrawalValueEur: 8800,
    dividendPolicy: 'REINVEST', jouissanceDate: '2026-02-01', valuationStatus: 'OK',
    annualDistributionPerShareEur: 12, distributionFrequency: 'QUARTERLY',
    corumFundCode: 'FUND-42', sofidyFundCode: 'DY', louveFundCode: 'aurore',
  },
}

beforeEach(() => {
  mutateAsync.mockReset().mockResolvedValue({})
  useAppStore.getState().setHideAmounts(false)
})

afterEach(() => {
  cleanup()
  useAppStore.getState().setHideAmounts(false)
})

describe('ScpiDetailSection fund links', () => {
  it('shows existing provider links and preserves them when correcting shares', async () => {
    render(<ScpiDetailSection account={account} />)
    expect(screen.getByText('FUND-42')).toBeInTheDocument()
    expect(screen.getByText('DY')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    expect(screen.getByLabelText('scpi.corumFundCode')).toHaveValue('FUND-42')
    expect(screen.getByLabelText('scpi.sofidyFundCode')).toHaveValue('DY')
    fireEvent.change(screen.getByLabelText('scpi.shareCount'), { target: { value: '12' } })
    fireEvent.click(screen.getByRole('button', { name: 'scpi.save' }))
    await waitFor(() => expect(mutateAsync).toHaveBeenCalledWith({
      id: 42,
      data: {
        isin: 'FR0012345678', managementCompany: 'Example', shareCount: 12,
        subscriptionPriceEur: 1000, withdrawalPriceEur: 880,
        dividendPolicy: 'REINVEST', jouissanceDate: '2026-02-01',
        annualDistributionPerShareEur: 12, distributionFrequency: 'QUARTERLY',
        corumFundCode: 'FUND-42', sofidyFundCode: 'DY', louveFundCode: 'aurore',
      },
    }))
  })

  it('links an existing unlinked account without replacing its other position fields', async () => {
    render(<ScpiDetailSection account={{
      ...account, scpi: { ...account.scpi!, corumFundCode: null, sofidyFundCode: null, louveFundCode: null },
    }} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    fireEvent.change(screen.getByLabelText('scpi.corumFundCode'), { target: { value: ' FUND-99 ' } })
    fireEvent.change(screen.getByLabelText('scpi.sofidyFundCode'), { target: { value: ' DY ' } })
    fireEvent.click(screen.getByRole('button', { name: 'scpi.save' }))
    await waitFor(() => expect(mutateAsync).toHaveBeenCalledWith({
      id: 42, data: {
        isin: 'FR0012345678', managementCompany: 'Example', shareCount: 10,
        subscriptionPriceEur: 1000, withdrawalPriceEur: 880,
        dividendPolicy: 'REINVEST', jouissanceDate: '2026-02-01',
        annualDistributionPerShareEur: 12, distributionFrequency: 'QUARTERLY',
        corumFundCode: 'FUND-99', sofidyFundCode: 'DY', louveFundCode: '',
      },
    }))
  })

  it.each(['corumFundCode', 'sofidyFundCode', 'louveFundCode'] as const)('detaches %s with an explicit empty string', async (field) => {
    render(<ScpiDetailSection account={account} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    fireEvent.change(screen.getByLabelText(`scpi.${field}`), { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: 'scpi.save' }))
    await waitFor(() => expect(mutateAsync).toHaveBeenCalledWith({
      id: 42, data: expect.objectContaining({
        corumFundCode: 'FUND-42', sofidyFundCode: 'DY', [field]: '',
      }),
    }))
  })

  it('ignores a linked fund after confirmation, without editing the position', () => {
    ignoreMutate.mockReset()
    render(<ScpiDetailSection account={account} />)
    fireEvent.click(screen.getAllByRole('button', { name: 'scpi.ignoreFund' })[0])
    expect(ignoreMutate).not.toHaveBeenCalled()
    expect(screen.getByText('scpi.ignoreFundConfirm')).toBeInTheDocument()
    const buttons = screen.getAllByRole('button', { name: 'scpi.ignoreFund' })
    fireEvent.click(buttons[buttons.length - 1])
    expect(ignoreMutate).toHaveBeenCalledWith({ provider: 'CORUM', fundCode: 'FUND-42' }, expect.anything())
    expect(mutateAsync).not.toHaveBeenCalled()
  })

  it('shows links without editing controls for a shared read-only account', () => {
    render(<ScpiDetailSection account={{ ...account, isOwner: false }} />)
    expect(screen.getByText('FUND-42')).toBeInTheDocument()
    expect(screen.getByText('DY')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'scpi.editPosition' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'scpi.ignoreFund' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'scpi.save' })).not.toBeInTheDocument()
    expect(mutateAsync).not.toHaveBeenCalled()
  })

  it('starts a new edit from the latest synced position, not stale or cancelled values', () => {
    const { rerender } = render(<ScpiDetailSection account={account} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    fireEvent.change(screen.getByLabelText('scpi.corumFundCode'), { target: { value: 'CANCELLED' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    rerender(<ScpiDetailSection account={{
      ...account, scpi: { ...account.scpi!, corumFundCode: 'FUND-99', shareCount: 12 },
    }} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    expect(screen.getByLabelText('scpi.corumFundCode')).toHaveValue('FUND-99')
    expect(screen.getByLabelText('scpi.shareCount')).toHaveValue('12')
  })

  it('removes an open form when ownership becomes read-only', () => {
    const { rerender } = render(<ScpiDetailSection account={account} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    rerender(<ScpiDetailSection account={{ ...account, isOwner: false }} />)
    expect(screen.queryByRole('button', { name: 'scpi.save' })).not.toBeInTheDocument()
    expect(mutateAsync).not.toHaveBeenCalled()
  })

  it('disables save unless the amount and the frequency are both set or both empty', async () => {
    render(<ScpiDetailSection account={account} />)
    fireEvent.click(screen.getByRole('button', { name: 'scpi.editPosition' }))
    const save = screen.getByRole('button', { name: 'scpi.save' })
    expect(save).not.toHaveAttribute('aria-disabled')
    expect(screen.getByText('scpi.annualDistributionHint')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('scpi.annualDistribution'), { target: { value: '' } })
    // Astryx keeps a disabled button focusable: aria-disabled, and the click is withheld.
    expect(save).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(save)
    expect(mutateAsync).not.toHaveBeenCalled()

    chooseSelectOption(screen.getByLabelText('scpi.distributionFrequency'), '')
    expect(save).not.toHaveAttribute('aria-disabled')
    fireEvent.click(save)
    await waitFor(() => expect(mutateAsync).toHaveBeenCalledWith({
      id: 42,
      data: expect.objectContaining({
        annualDistributionPerShareEur: null,
        distributionFrequency: null,
        dividendPolicy: 'REINVEST',
      }),
    }))
  })

  it('leaves the value to the page and states only what is set', () => {
    render(<ScpiDetailSection account={{
      ...account, scpi: { ...account.scpi!, corumFundCode: null, sofidyFundCode: null, louveFundCode: null },
    }} />)
    // Shares times the withdrawal price is the figure at the head of the page.
    expect(screen.queryByText('scpi.withdrawalValue')).not.toBeInTheDocument()
    expect(screen.queryByText(/8[\s\u202f.,]?800/)).not.toBeInTheDocument()
    // A provider code no sync has set is not a row of dashes.
    expect(screen.queryByText('scpi.corumFundCode')).not.toBeInTheDocument()
    expect(screen.queryByText('—')).not.toBeInTheDocument()
    // The amount carries its unit; the form's "(€)" label is for its input.
    expect(screen.getByText('scpi.annualDistributionPerShare')).toBeInTheDocument()
    // A date as the reader writes it, not the API's ISO string.
    expect(screen.queryByText('2026-02-01')).not.toBeInTheDocument()
    expect(screen.getByText('scpi.jouissanceDate').nextElementSibling).toHaveTextContent(/2026/)
  })

  it('masks share count when privacy mode hides amounts', () => {
    useAppStore.getState().setHideAmounts(true)
    render(<ScpiDetailSection account={account} />)
    const shareTerm = screen.getByText('scpi.shareCount')
    const shareValue = shareTerm.nextElementSibling
    expect(shareValue).toHaveTextContent('*****')
  })
})
