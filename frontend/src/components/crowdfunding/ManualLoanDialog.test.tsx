import '@testing-library/jest-dom/vitest'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import type { CrowdfundingLoanDetail } from '@/types/api'
import { chooseSelectorOption } from '@/test/astryx-selector'
import { ManualLoanDialog } from './ManualLoanDialog'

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
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en', language: 'en' } }),
}))

// A running bullet loan: nothing paid yet, so the loan's own bonusEur is 0.
const LOAN: CrowdfundingLoanDetail = {
  id: 30, provider: 'MANUAL', product: 'OPERATION', name: 'Prêt synthétique', ratePercent: 10,
  collectedOn: '2026-01-15', maturityOn: '2027-01-15', investedEur: 1000, capitalRepaidEur: 0,
  remainingEur: 1000, interestEur: 0, bonusEur: 0, penaltyEur: 0, gainEur: 0, repaid: false, late: false,
  lastSyncedAt: '2026-01-15T10:00:00Z',
  instalments: [
    { number: 1, status: 'SCHEDULED', paid: false, overdue: false, dueOn: '2027-01-15',
      amountEur: 1120, capitalEur: 1000, interestEur: 120, bonusEur: 20, extended: false },
  ],
}

describe('ManualLoanDialog', () => {
  it('keeps the bonus still owed when a loan is only renamed', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<ManualLoanDialog open onOpenChange={() => {}} initial={LOAN} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText(/^crowdfunding\.manual\.fields\.name/), { target: { value: 'Renommé' } })
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith({
      name: 'Renommé', investedEur: 1000, ratePercent: 10, startOn: '2026-01-15', maturityOn: '2027-01-15',
      repayment: 'BULLET', bonusEur: 20,
    })
  })

  it('reopens a loan paying monthly interest as such, never as an amortising one', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    const line = { status: 'SCHEDULED', paid: false, overdue: false, interestEur: 1.93, capitalEur: 0, extended: false }
    const loan: CrowdfundingLoanDetail = {
      ...LOAN, investedEur: 100, ratePercent: 23.1, maturityOn: '2026-04-15',
      instalments: [
        { ...line, number: 1, dueOn: '2026-02-15', amountEur: 1.93 },
        { ...line, number: 2, dueOn: '2026-03-15', amountEur: 1.93 },
        { ...line, number: 3, dueOn: '2026-04-15', amountEur: 101.93, capitalEur: 100 },
      ],
    }
    render(<ManualLoanDialog open onOpenChange={() => {}} initial={loan} onSubmit={onSubmit} />)

    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ repayment: 'MONTHLY_INTEREST' }))
  })

  it('sends the repayment chosen in a list, whose labels a phone shows whole', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<ManualLoanDialog open onOpenChange={() => {}} initial={LOAN} onSubmit={onSubmit} />)

    await chooseSelectorOption(
      () => screen.getByRole('combobox', { name: /crowdfunding\.manual\.fields\.repayment/ }),
      'crowdfunding.manual.repayment.MONTHLY',
    )
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ repayment: 'MONTHLY' }))
  })
})
