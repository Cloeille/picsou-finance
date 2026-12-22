import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import type { Account, AccountType } from '@/types/api'
import { SHOWN } from '@/test/visible-text'

const mutate = vi.fn()
const isPending = { value: false }

vi.mock('@/features/export/hooks', () => ({
  useExportAccountsXlsx: () => ({ mutate, isPending: isPending.value }),
}))

const toastSuccess = vi.fn()
const toastError = vi.fn()
vi.mock('sonner', () => ({ toast: { success: toastSuccess, error: toastError } }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && typeof opts === 'object' ? `${key}:${Object.values(opts).join(',')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { ExportAccountsModal } = await import('./ExportAccountsModal')

function account(id: number, name: string, type: AccountType = 'PEA'): Account {
  return {
    id,
    name,
    type,
    provider: null,
    currency: 'EUR',
    currentBalance: 1000,
    currentBalanceEur: 1000,
    lastSyncedAt: null,
    isManual: true,
    color: '#6366f1',
    ticker: null,
    logoUrl: null,
    logoKey: null,
    createdAt: '2026-01-01T00:00:00Z',
  } as Account
}

const ACCOUNTS = [account(1, 'PEA Bourso'), account(2, 'Livret A', 'LIVRET_A')]

function renderModal(accounts = ACCOUNTS) {
  return render(<ExportAccountsModal open onOpenChange={vi.fn()} accounts={accounts} />)
}

/** One account's checkbox, by its name. */
function box(name: string) {
  return screen.getByRole('checkbox', { name })
}

function submitButton() {
  return screen.getByRole('button', { name: 'accounts.export.submit' })
}

describe('ExportAccountsModal', () => {
  beforeEach(() => {
    mutate.mockReset()
    toastSuccess.mockReset()
    toastError.mockReset()
    isPending.value = false
  })

  it('files every account under its group, as the Accounts page does, all selected', () => {
    renderModal([...ACCOUNTS, account(3, 'Compte joint', 'CHECKING')])

    // Everyday money first, then savings, then investments.
    expect(screen.getAllByText(/^accounts\.filters\./).map((label) => label.textContent)).toEqual([
      'accounts.filters.CHECKING',
      'accounts.filters.SAVINGS',
      'accounts.filters.STOCKS',
    ])
    for (const name of ['Compte joint', 'Livret A', 'PEA Bourso']) expect(box(name)).toBeChecked()
    expect(screen.getByText('accounts.export.selected:3')).toBeInTheDocument()
  })

  it('unticking one account keeps the other in the payload', () => {
    renderModal()
    fireEvent.click(box('Livret A'))

    fireEvent.click(submitButton())

    expect(mutate.mock.calls[0][0].accountIds).toEqual([1])
  })

  it('sends the localized column labels alongside the ids', () => {
    renderModal()
    fireEvent.click(submitButton())

    const payload = mutate.mock.calls[0][0]
    expect(payload.accountIds).toEqual([1, 2])
    // The backend has no message bundle -- the wording has to travel with the request.
    expect(payload.labels.quantity).toBe('export.sheet.quantity')
    expect(payload.labels.amortization).toBe('export.sheet.amortization')
  })

  it('clears and restores the whole selection from one box', () => {
    renderModal()
    const all = box('accounts.export.all')

    fireEvent.click(all)
    expect(screen.getByText('accounts.export.selected:0')).toBeInTheDocument()
    // Never greyed out: pressed with nothing ticked, it says why and exports nothing.
    expect(submitButton()).not.toHaveAttribute('aria-disabled')
    fireEvent.click(submitButton())
    expect(screen.getByText('accounts.export.noneSelected')).toBeInTheDocument()
    expect(mutate).not.toHaveBeenCalled()

    fireEvent.click(all)
    expect(screen.getByText('accounts.export.selected:2')).toBeInTheDocument()
    expect(screen.queryByText('accounts.export.noneSelected', SHOWN)).not.toBeInTheDocument()
  })

  it('shows a partial selection as such and completes it first', () => {
    renderModal()
    fireEvent.click(box('Livret A'))

    const all = box('accounts.export.all')
    // The native mixed state, which screen readers announce as such.
    expect((all as HTMLInputElement).indeterminate).toBe(true)
    fireEvent.click(all)
    expect(screen.getByText('accounts.export.selected:2')).toBeInTheDocument()
  })

  it('says a failure in the window, which keeps the selection', async () => {
    mutate.mockImplementation((_payload, opts) => opts.onError({ response: { status: 400, data: { message: 'Too many accounts.' } } }))
    renderModal()
    fireEvent.click(box('Livret A'))

    fireEvent.click(submitButton())

    expect((await screen.findByText('Too many accounts.')).closest('[role="alert"]')).not.toBeNull()
    expect(toastError).not.toHaveBeenCalled()
    expect(box('Livret A')).not.toBeChecked()
  })

  it('closes on success and names the downloaded file', () => {
    const onOpenChange = vi.fn()
    mutate.mockImplementation((_payload, opts) =>
      opts.onSuccess({ filename: 'picsou-comptes-20260818-120000.xlsx' })
    )
    render(<ExportAccountsModal open onOpenChange={onOpenChange} accounts={ACCOUNTS} />)

    fireEvent.click(submitButton())

    expect(toastSuccess).toHaveBeenCalledWith(
      'accounts.export.success:picsou-comptes-20260818-120000.xlsx'
    )
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })

  it('shows an empty state instead of an export button with nothing to export', () => {
    renderModal([])

    expect(screen.getByText('accounts.export.empty')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /accounts.export.submit/ })).not.toBeInTheDocument()
  })
})
