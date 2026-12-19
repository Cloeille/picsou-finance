import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { CreatePeerLoanDialog } from './CreatePeerLoanDialog'
import { AssignRepaymentDialog } from './AssignRepaymentDialog'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import type { PeerLoanOpen, Transaction } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) =>
      values && Object.keys(values).length ? `${key} ${JSON.stringify(values)}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

function transaction(amount: number): Transaction {
  return { id: 31, amount, description: 'VIR JANE DOE', merchantLabel: 'Jane Doe' } as Transaction
}

const refusal = { response: { status: 400, data: { message: 'This transaction is already linked.' } } }

describe('CreatePeerLoanDialog', () => {
  it('starts from the label and sends the borrower typed', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    const onOpenChange = vi.fn()
    render(<CreatePeerLoanDialog open onOpenChange={onOpenChange} transaction={transaction(-200)} onSubmit={onSubmit} />)

    const field = screen.getByLabelText(/^peerLoan\.fields\.beneficiary/)
    expect(field).toHaveValue('Jane Doe')
    fireEvent.change(field, { target: { value: '  John Doe ' } })
    fireEvent.click(screen.getByText('peerLoan.fromTransaction.confirm'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledWith({ transactionId: 31, beneficiary: 'John Doe' }))
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false))
  })

  it('marks an empty borrower on its field and sends nothing', async () => {
    const onSubmit = vi.fn()
    render(<CreatePeerLoanDialog open onOpenChange={vi.fn()} transaction={transaction(-200)} onSubmit={onSubmit} />)

    const field = screen.getByLabelText(/^peerLoan\.fields\.beneficiary/)
    fireEvent.change(field, { target: { value: '   ' } })
    fireEvent.click(screen.getByText('peerLoan.fromTransaction.confirm'))

    expect(await screen.findByText('peerLoan.fromTransaction.beneficiaryRequired')).toBeInTheDocument()
    expect(field).toHaveAttribute('aria-invalid', 'true')
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('says a refusal in the dialog, which stays open', async () => {
    const onOpenChange = vi.fn()
    render(
      <CreatePeerLoanDialog open onOpenChange={onOpenChange} transaction={transaction(-200)} onSubmit={vi.fn().mockRejectedValue(refusal)} />,
    )

    fireEvent.click(screen.getByText('peerLoan.fromTransaction.confirm'))

    // Announced at once, under the fields.
    expect((await screen.findByText('This transaction is already linked.')).closest('[role="alert"]')).not.toBeNull()
    expect(onOpenChange).not.toHaveBeenCalled()
  })
})

const loans = [
  { accountId: 16, name: 'Jean', remaining: 1482.48 },
  { accountId: 17, name: 'Sophie', remaining: 1038.85 },
] as PeerLoanOpen[]

describe('AssignRepaymentDialog', () => {
  const loanSelector = () => screen.getByRole('combobox', { name: /peerLoan\.assignRepayment\.loan/ })

  it('lists each open loan with what is still owed on it', async () => {
    render(<AssignRepaymentDialog open onOpenChange={vi.fn()} transaction={transaction(300)} loans={loans} onSubmit={vi.fn()} />)

    const list = await openSelector(loanSelector)
    const options = within(list).getAllByRole('option').map((option) => option.textContent)
    expect(options).toEqual([
      expect.stringMatching(/^Jean.*peerLoan\.assignRepayment\.remaining/),
      expect.stringMatching(/^Sophie.*peerLoan\.assignRepayment\.remaining/),
    ])
  })

  it('sends the transaction to the loan picked', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<AssignRepaymentDialog open onOpenChange={vi.fn()} transaction={transaction(300)} loans={loans} onSubmit={onSubmit} />)

    await chooseSelectorOption(loanSelector, /^Sophie/)
    fireEvent.click(screen.getByText('peerLoan.assignRepayment.confirm'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledWith(17, { transactionId: 31 }))
  })

  it('marks a missing loan on its field and sends nothing', async () => {
    const onSubmit = vi.fn()
    render(<AssignRepaymentDialog open onOpenChange={vi.fn()} transaction={transaction(300)} loans={loans} onSubmit={onSubmit} />)

    fireEvent.click(screen.getByText('peerLoan.assignRepayment.confirm'))

    expect(await screen.findByText('peerLoan.assignRepayment.loanRequired')).toBeInTheDocument()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('says there is no open loan and offers nothing to send', () => {
    render(<AssignRepaymentDialog open onOpenChange={vi.fn()} transaction={transaction(300)} loans={[]} onSubmit={vi.fn()} />)

    expect(screen.getAllByText('peerLoan.assignRepayment.noLoans').length).toBeGreaterThan(0)
    // Astryx keeps a disabled button focusable: aria-disabled, and the click is withheld.
    expect(screen.getByRole('button', { name: 'peerLoan.assignRepayment.confirm' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('says a refusal in the dialog, which stays open', async () => {
    render(
      <AssignRepaymentDialog open onOpenChange={vi.fn()} transaction={transaction(300)} loans={loans} onSubmit={vi.fn().mockRejectedValue(refusal)} />,
    )

    await chooseSelectorOption(loanSelector, /^Jean/)
    fireEvent.click(screen.getByText('peerLoan.assignRepayment.confirm'))

    // Announced at once, under the fields.
    expect((await screen.findByText('This transaction is already linked.')).closest('[role="alert"]')).not.toBeNull()
  })
})
