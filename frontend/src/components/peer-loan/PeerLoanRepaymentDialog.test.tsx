import '@testing-library/jest-dom/vitest'
import { afterEach, beforeAll, describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import type { PeerLoanRepayment } from '@/types/api'
import { PeerLoanRepaymentDialog } from './PeerLoanRepaymentDialog'

beforeAll(() => {
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
})

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    // The values a key carries are part of what it says: the account named, the amount left.
    t: (key: string, values?: Record<string, unknown>) =>
      values && Object.keys(values).length ? `${key} ${JSON.stringify(values)}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

describe('PeerLoanRepaymentDialog default local date', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllEnvs()
  })

  it.each([
    ['Europe/Paris', '2026-06-14T22:30:00Z', '2026-06-15'],
    ['America/New_York', '2026-06-15T02:30:00Z', '2026-06-14'],
  ])('defaults paidOn to the local calendar date in %s', async (tz, instant, expectedDate) => {
    vi.stubEnv('TZ', tz)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(instant))

    const onSubmit = vi.fn()
    const props = { onOpenChange: () => {}, accruedInterest: 0, remainingDue: 1000, onSubmit }
    // The dialog seeds its fields on the closed -> open transition.
    const view = render(<PeerLoanRepaymentDialog open={false} {...props} />)
    view.rerender(<PeerLoanRepaymentDialog open {...props} />)

    fireEvent.change(screen.getByLabelText(/^peerLoan\.fields\.amount/), { target: { value: '100' } })
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ paidOn: expectedDate }))
  })
})

const repayment: PeerLoanRepayment = {
  id: 7,
  paidOn: '2026-03-01',
  amount: 12.5,
  kind: 'PRINCIPAL',
  note: 'Mars',
  hasCashLeg: true,
  cashLegOwned: true,
} as PeerLoanRepayment

describe('PeerLoanRepaymentDialog form', () => {
  const base = { onOpenChange: () => {}, accruedInterest: 0, remainingDue: 1000 }

  it('opens an edit on the row, its amount in the member\'s notation', () => {
    render(<PeerLoanRepaymentDialog open {...base} initial={repayment} onSubmit={vi.fn()} />)

    expect(screen.getByLabelText(/^peerLoan\.fields\.amount/)).toHaveValue('12,5')
    expect(screen.getByLabelText(/^peerLoan\.fields\.note/)).toHaveValue('Mars')
  })

  it('names the account the money comes back to', () => {
    render(<PeerLoanRepaymentDialog open {...base} linkedAccountName="Compte courant" onSubmit={vi.fn()} />)

    expect(screen.getByRole('checkbox', { name: /peerLoan\.cashLeg\.into .*Compte courant/ })).toBeChecked()
  })

  it('marks a missing amount on its field and sends nothing', async () => {
    const onSubmit = vi.fn()
    render(<PeerLoanRepaymentDialog open {...base} onSubmit={onSubmit} />)

    fireEvent.click(screen.getByText('common.save'))

    expect(await screen.findByText('peerLoan.validation.amount')).toBeInTheDocument()
    expect(screen.getByLabelText(/^peerLoan\.fields\.amount/)).toHaveAttribute('aria-invalid', 'true')
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('says a refused save in the dialog, which stays open', async () => {
    const onSubmit = vi.fn().mockRejectedValue({ response: { status: 400, data: { message: 'A repayment cannot exceed 10 EUR.' } } })
    render(<PeerLoanRepaymentDialog open {...base} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText(/^peerLoan\.fields\.amount/), { target: { value: '100' } })
    fireEvent.click(screen.getByText('common.save'))

    // Announced at once, under the fields.
    expect((await screen.findByText('A repayment cannot exceed 10 EUR.')).closest('[role="alert"]')).not.toBeNull()
    expect(screen.getByRole('heading', { name: 'peerLoan.addRepayment' })).toBeInTheDocument()
  })
})
