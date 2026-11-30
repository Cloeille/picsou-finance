import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { initiateMutate } = vi.hoisted(() => ({ initiateMutate: vi.fn() }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (k: string) => k }) }))
vi.mock('@/components/sync/InstitutionSearch', () => ({
  InstitutionSearch: ({ onConnect }: { onConnect: (id: string, name: string) => void }) => (
    <button type="button" onClick={() => onConnect('BANK_A::FR', 'Bank A')}>connect-bank</button>
  ),
}))
vi.mock('@/features/sync/hooks', () => ({
  useInitiateBankSync: () => ({ mutate: initiateMutate, isPending: false }),
  useAddCryptoExchange: () => ({ mutate: vi.fn(), isPending: false }),
  useAddCryptoWallet: () => ({ mutate: vi.fn(), isPending: false }),
  useInitiateTrAuth: () => ({ mutate: vi.fn(), isPending: false }),
  useCompleteTrAuth: () => ({ mutate: vi.fn(), isPending: false }),
}))

const { BankWizard } = await import('./AddAccountWizards')

describe('BankWizard OAuth redirect scheme guard', () => {
  const originalLocation = window.location
  let assignedHref: string | null = null

  beforeEach(() => {
    initiateMutate.mockReset(); assignedHref = null
    Object.defineProperty(window, 'location', {
      configurable: true, writable: true,
      value: { ...originalLocation, get href() { return assignedHref ?? 'http://localhost/' }, set href(v: string) { assignedHref = v } },
    })
  })
  afterEach(() => { Object.defineProperty(window, 'location', { configurable: true, writable: true, value: originalLocation }) })

  it('refuses non-HTTP authLink and navigates on https:', async () => {
    initiateMutate
      .mockImplementationOnce((_a, opts: { onSuccess: (d: { authLink: string }) => void }) => opts.onSuccess({ authLink: 'javascript:alert(1)' }))
      .mockImplementationOnce((_a, opts: { onSuccess: (d: { authLink: string }) => void }) => opts.onSuccess({ authLink: 'https://bank.example/auth?s=1' }))
    render(<MemoryRouter><BankWizard onDone={vi.fn()} onBack={vi.fn()} /></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'connect-bank' }))
    expect(await screen.findByText('sync.banks.initiateError')).toBeInTheDocument()
    expect(assignedHref).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'connect-bank' }))
    await waitFor(() => expect(assignedHref).toBe('https://bank.example/auth?s=1'))
  })
})
