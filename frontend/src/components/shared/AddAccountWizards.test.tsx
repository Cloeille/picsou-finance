import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { initiateMutate } = vi.hoisted(() => ({ initiateMutate: vi.fn() }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (k: string) => k }) }))
vi.mock('@/components/sync/InstitutionSearch', () => ({
  InstitutionSearch: ({ onConnect }: { onConnect: (id: string, name: string) => void }) => <button type="button" onClick={() => onConnect('BANK_A::FR', 'Bank A')}>connect-bank</button>,
}))
vi.mock('@/features/sync/hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/features/sync/hooks')>()),
  useInitiateBankSync: () => ({ mutate: initiateMutate, isPending: false }),
}))

const { BankWizard } = await import('./AddAccountWizards')
type Picked = Parameters<typeof BankWizard>[0]['institution']

/** The dialog holds the picked bank; this stands in for it. */
function ControlledBankWizard() {
  const [institution, setInstitution] = useState<Picked>(null)
  return <BankWizard institution={institution} onInstitution={setInstitution} onDone={vi.fn()} onBack={vi.fn()} />
}

describe('BankWizard OAuth redirect scheme guard', () => {
  const originalLocation = window.location
  let assignedHref: string | null = null

  beforeEach(() => {
    initiateMutate.mockReset(); assignedHref = null
    Object.defineProperty(window, 'location', { configurable: true, writable: true, value: { ...originalLocation, get href() { return assignedHref ?? 'http://localhost/' }, set href(v: string) { assignedHref = v } } })
  })
  afterEach(() => { Object.defineProperty(window, 'location', { configurable: true, writable: true, value: originalLocation }) })

  it('refuses non-HTTP authLink and navigates on https:', async () => {
    initiateMutate
      .mockImplementationOnce((_a, opts: { onSuccess: (d: { authLink: string }) => void }) => opts.onSuccess({ authLink: 'javascript:alert(1)' }))
      .mockImplementationOnce((_a, opts: { onSuccess: (d: { authLink: string }) => void }) => opts.onSuccess({ authLink: 'https://bank.example/auth?s=1' }))
    render(<MemoryRouter><ControlledBankWizard /></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'connect-bank' }))
    fireEvent.click(screen.getByRole('button', { name: 'addAccount.authorize.continue' }))
    expect(await screen.findByText('sync.banks.initiateError')).toBeInTheDocument()
    expect(assignedHref).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'addAccount.authorize.continue' }))
    await waitFor(() => expect(assignedHref).toBe('https://bank.example/auth?s=1'))
  })

  it('says where the bank leads before asking it for a link, and goes back to the search', () => {
    render(<MemoryRouter><ControlledBankWizard /></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'connect-bank' }))

    // Picking the bank leaves nothing yet: the redirect waits for the member's own go.
    expect(screen.getByText('addAccount.authorize.title')).toBeInTheDocument()
    expect(initiateMutate).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'common.back' }))
    expect(screen.queryByText('addAccount.authorize.title')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'connect-bank' })).toBeVisible()
  })
})
