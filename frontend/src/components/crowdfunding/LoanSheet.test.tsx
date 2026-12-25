import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { LoanSheet } from './LoanSheet'
import type { CrowdfundingLoanDetail } from '@/types/api'
import { toLocalIsoDate } from '@/lib/utils'

let loan: CrowdfundingLoanDetail | undefined

const setPaid = vi.fn()
const mutation = (mutateAsync = vi.fn()) => ({ mutateAsync, isPending: false })
vi.mock('@/features/accounts/hooks', () => ({
  useCrowdfundingLoan: () => ({ data: loan, isError: false }),
  useManualLoanMutations: () => ({ create: mutation(), update: mutation(), remove: mutation(), setPaid: mutation(setPaid) }),
}))
vi.mock('@/hooks/use-mobile', () => ({ useIsMobile: () => true }))
vi.mock('./RepaymentsChart', () => ({
  RepaymentsChart: ({ bars }: { bars: { capital: number; gain: number }[] }) => (
    <div data-testid="repayments-chart">{bars.filter(bar => bar.capital || bar.gain).length}</div>
  ),
}))
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: ({ points, stepped }: { points: { t: number; total: number }[]; stepped?: boolean }) => (
    <div
      data-testid="capital-chart"
      data-stepped={String(Boolean(stepped))}
      data-points={JSON.stringify(points.map(p => ({ date: toLocalIsoDate(new Date(p.t)), total: p.total })))}
    >
      {points.length}
    </div>
  ),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => (opts ? `${key}:${Object.values(opts).join(',')}` : key),
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

const DETAIL: CrowdfundingLoanDetail = {
  id: 12, provider: 'PREMIERE_BRIQUE', product: 'OPERATION', name: 'Projet Alpha', status: 'Finalisée',
  ratePercent: 10.5, collectedOn: '2025-01-10', maturityOn: '2027-01-10', investedEur: 1000,
  capitalRepaidEur: 400, remainingEur: 600, interestEur: 55, bonusEur: 5, penaltyEur: 0, gainEur: 55,
  gainPercent: 5.5, repaid: false, late: true, lastSyncedAt: '2026-01-15T10:00:00Z',
  instalments: [
    { number: 1, status: 'Payée', paid: true, overdue: false, dueOn: '2025-11-01', paidOn: '2025-11-01',
      amountEur: 455, capitalOwedBeforeEur: 1000, capitalEur: 400, interestEur: 55, bonusEur: 5, extended: false },
    { number: 2, status: 'Programmée', paid: false, overdue: true, dueOn: '2026-01-01',
      amountEur: 31.5, capitalOwedBeforeEur: 600, capitalEur: 0, interestEur: 31.5, extended: true },
  ],
}

/** The points the chart draws, as dates. */
const points = () => JSON.parse(screen.getByTestId('capital-chart').dataset.points!) as { date: string; total: number }[]

describe('LoanSheet', () => {
  // Today is fixed: the curve ends on it and the periods count back from it.
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-12-15T12:00:00'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows the loan terms, its figures, the capital curve and the whole schedule', () => {
    loan = DETAIL
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)

    expect(screen.getByRole('heading', { name: 'Projet Alpha' })).toBeInTheDocument()
    expect(screen.getByText('10.50%')).toBeInTheDocument()
    expect(screen.getByText(/1\/10\/2027|2027-01-10|10\/01\/2027|Jan 10, 2027/)).toBeInTheDocument()
    expect(screen.getByText('crowdfunding.remaining').nextElementSibling).toHaveTextContent(/600\.00/)
    expect(screen.getByText('crowdfunding.grossNote')).toBeInTheDocument()
    // interestEur already includes the bonus: shown apart, not added to it again.
    const bonus = screen.getByText(/crowdfunding\.sheet\.ofWhichBonus/)
    expect(bonus).toHaveTextContent(/5\.00/)
    expect(bonus).not.toHaveTextContent('crowdfunding.sheet.ofWhichPenalty')
    expect(bonus.parentElement).toHaveTextContent(/55\.00/)
    expect(bonus.parentElement).not.toHaveTextContent(/60\.00/)
    // The holdings' chart, drawn as steps, the past only, one tap away from the repayments.
    fireEvent.click(screen.getByText('crowdfunding.sheet.capitalCurve'))
    const chart = screen.getByTestId('capital-chart')
    // Collection, the paid instalment, today.
    expect(chart).toHaveTextContent('3')
    expect(chart.dataset.stepped).toBe('true')
    // It ends today at what is still owed, never at 0, and shows nothing to come.
    const today = '2026-12-15'
    const points = JSON.parse(chart.dataset.points!) as { date: string; total: number }[]
    expect(points.at(-1)).toEqual({ date: today, total: 600 })
    expect(points.every(point => point.date <= today)).toBe(true)
    // Our words: paid, and the overdue one as the late badge; never the platform's raw status.
    expect(screen.getByText('crowdfunding.instalment.paid')).toBeInTheDocument()
    expect(screen.queryByText('Payée')).not.toBeInTheDocument()
    expect(screen.queryByText('Programmée')).not.toBeInTheDocument()
    expect(screen.queryByText('Finalisée')).not.toBeInTheDocument()
    expect(screen.getByText('crowdfunding.state.LATE')).toBeInTheDocument()
    expect(screen.getByText('crowdfunding.sheet.extended')).toBeInTheDocument()
    // Late on the loan and on its overdue instalment.
    expect(screen.getAllByText('crowdfunding.late')).toHaveLength(2)
  })

  it('shows a past zero instalment as capitalised interest, late loan or not', () => {
    const capitalised = { number: 3, status: 'Programmée', paid: false, overdue: false, dueOn: '2020-06-01',
      amountEur: 0, capitalEur: 0, interestEur: 0, extended: false }
    loan = { ...DETAIL, late: false, instalments: [DETAIL.instalments[0], capitalised] }
    const { unmount } = render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('crowdfunding.sheet.capitalized')).toBeInTheDocument()
    expect(screen.queryByText('Programmée')).not.toBeInTheDocument()
    unmount()

    // On a late loan too: a 0 € line owes nothing, whatever the loan's state.
    loan = { ...DETAIL, late: true, instalments: [DETAIL.instalments[0], capitalised] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('crowdfunding.sheet.capitalized')).toBeInTheDocument()
    expect(screen.queryByText('Programmée')).not.toBeInTheDocument()
  })

  it('shows what an instalment pays from its parts when the platform gives no total', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: 'Payée', paid: true, overdue: false, dueOn: '2025-11-01',
      capitalEur: 100, interestEur: 8, extended: false }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('crowdfunding.instalment.paid').closest('li')).toHaveTextContent(/108\.00/)
  })

  it('shows what a repaid loan realized, a loss after a default, rather than its interest', () => {
    loan = { ...DETAIL, repaid: true, late: false, capitalRepaidEur: 800, remainingEur: 0, interestEur: 50, gainEur: 50,
      gainPercent: 5, realizedEur: -150 }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    const result = screen.getByText('crowdfunding.finished.realized').parentElement!
    expect(result).toHaveTextContent(/-.*150\.00/)
    expect(result).toHaveTextContent('-15.0%')
    expect(screen.queryByText('crowdfunding.gain')).not.toBeInTheDocument()
  })

  it("offers a holding's periods but the day, and starts a short period at what was owed then", () => {
    loan = DETAIL
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    // The periods of a holding's sheet, the year to date named by its year; no day for a loan.
    for (const r of ['7D', '1M', '3M', '1Y', 'ALL']) expect(screen.getByText(`holdings.rangesShort.${r}`)).toBeInTheDocument()
    expect(screen.getByText('2026')).toBeInTheDocument()
    expect(screen.queryByText('holdings.rangesShort.24H')).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('crowdfunding.sheet.capitalCurve'))
    // The whole life by default: from the collection.
    expect(points()[0]).toEqual({ date: '2025-01-10', total: 1000 })

    fireEvent.click(screen.getByText('holdings.rangesShort.1Y'))
    // Paid down to 600 in November 2025: the year opens on 15 December 2025 at 600, not at 0.
    expect(points()[0]).toEqual({ date: '2025-12-15', total: 600 })
  })

  it('charts a loan that has paid nothing yet as what it owes, flat at what was invested', () => {
    loan = { ...DETAIL, capitalRepaidEur: 0, remainingEur: 1000, instalments: [
      { number: 1, status: 'Programmée', paid: false, overdue: true, dueOn: '2026-06-01', amountEur: 1100,
        capitalEur: 1000, interestEur: 100, extended: false },
    ] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(points()).toEqual([{ date: '2025-01-10', total: 1000 }, { date: '2026-12-15', total: 1000 }])
  })

  it("opens the next loan on its whole life, not the previous one's period", () => {
    loan = DETAIL
    const { rerender } = render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    fireEvent.click(screen.getByText('crowdfunding.sheet.capitalCurve'))
    fireEvent.click(screen.getByText('holdings.rangesShort.1Y'))
    expect(points()[0].date).toBe('2025-12-15')

    loan = { ...DETAIL, id: 13, capitalRepaidEur: 0, remainingEur: 1000, instalments: [] }
    rerender(<LoanSheet accountId={3} loanId={13} open onClose={vi.fn()} />)
    // Its whole life again: from its collection, not from a year ago.
    expect(points()[0].date).toBe('2025-01-10')
  })

  it('says a repaid loan\'s result is unknown rather than showing its interest as realized', () => {
    loan = { ...DETAIL, repaid: true, late: false, capitalRepaidEur: 400, remainingEur: 0, realizedEur: undefined }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    const result = screen.getByText('crowdfunding.finished.realized').parentElement!
    expect(result).toHaveTextContent('\u2014')
    expect(result).not.toHaveTextContent(/55\.00/)
  })

  it('keeps the platform\'s word for a line neither paid nor scheduled', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: 'Programmation annulée', paid: false, overdue: false, dueOn: '2027-01-01', extended: false, amountEur: 10 }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('Programmation annulée')).toBeInTheDocument()
    expect(screen.queryByText('crowdfunding.instalment.scheduled')).not.toBeInTheDocument()
  })

  it('reads a line with no status as upcoming, never as capitalised interest', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: '  ', paid: false, overdue: false, dueOn: '2020-01-01', extended: false, amountEur: 0 }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('crowdfunding.instalment.scheduled')).toBeInTheDocument()
    expect(screen.queryByText('crowdfunding.sheet.capitalized')).not.toBeInTheDocument()
  })

  it('never calls a cancelled line capitalised interest, even past due at 0', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: 'Programmation annulée', paid: false, overdue: false, dueOn: '2020-01-01', extended: false, amountEur: 0 }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByText('Programmation annulée')).toBeInTheDocument()
    expect(screen.queryByText('crowdfunding.sheet.capitalized')).not.toBeInTheDocument()
  })

  it('shows an instalment the platform gave no amount for as unknown, never as 0', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: 'Programmée', paid: false, overdue: false, dueOn: '2027-01-01', extended: false }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    const row = screen.getByText('crowdfunding.instalment.scheduled').closest('li')!
    expect(row).toHaveTextContent('\u2014')
    expect(row).not.toHaveTextContent(/0\.00/)
  })

  it('shows a part of an instalment the platform left out as unknown, never as 0', () => {
    loan = { ...DETAIL, instalments: [{ number: 1, status: 'Programmée', paid: false, overdue: false, dueOn: '2027-01-01', extended: false, amountEur: 108, capitalEur: 100 }] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    const row = screen.getByText('crowdfunding.instalment.scheduled').closest('li')!
    expect(row).toHaveTextContent(/108\.00/)
    expect(row).toHaveTextContent(/100\.00 crowdfunding\.upcoming\.capital/)
    expect(row).toHaveTextContent('\u2014 crowdfunding.upcoming.interest')
  })

  it('opens on what the loan paid back once a payment came, its capital owed one tap away', () => {
    loan = DETAIL
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    // One month with a payment so far.
    expect(screen.getByTestId('repayments-chart')).toHaveTextContent('1')
    expect(screen.queryByTestId('capital-chart')).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('crowdfunding.sheet.capitalCurve'))
    expect(screen.getByTestId('capital-chart')).toBeInTheDocument()
  })

  it('opens a loan that has paid nothing yet on what it owes, and the next loan on its own view', () => {
    loan = { ...DETAIL, id: 13, capitalRepaidEur: 0, remainingEur: 1000, instalments: [] }
    const { rerender } = render(<LoanSheet accountId={3} loanId={13} open onClose={vi.fn()} />)
    expect(screen.getByTestId('capital-chart')).toBeInTheDocument()
    expect(screen.queryByTestId('repayments-chart')).not.toBeInTheDocument()

    // Chosen on one loan, the view does not follow to the next: a paying loan opens on its repayments.
    loan = DETAIL
    rerender(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    expect(screen.getByTestId('repayments-chart')).toBeInTheDocument()
  })

  it('does not show a previous loan under the next one while it loads', () => {
    loan = DETAIL
    render(<LoanSheet accountId={3} loanId={13} open onClose={vi.fn()} />)
    expect(screen.queryByText('Projet Alpha')).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'crowdfunding.sheet.title' })).toBeInTheDocument()
  })

  it('is closed without a loan, or once closed', () => {
    loan = undefined
    const { rerender } = render(<LoanSheet accountId={3} loanId={null} open onClose={vi.fn()} />)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()

    loan = DETAIL
    rerender(<LoanSheet accountId={3} loanId={12} open={false} onClose={vi.fn()} />)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('works for a loan without schedule, status or rate', () => {
    loan = { ...DETAIL, status: undefined, ratePercent: undefined, late: false, instalments: [] }
    render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)
    // A funded loan always has its chart: what it owes, flat since its collection.
    expect(screen.getByTestId('capital-chart')).toBeInTheDocument()
    expect(screen.getByText('crowdfunding.sheet.noSchedule')).toBeInTheDocument()
    expect(screen.getAllByText('\u2014').length).toBeGreaterThanOrEqual(1)
  })

  describe('a loan entered by hand', () => {
    const MANUAL: CrowdfundingLoanDetail = {
      id: 30, provider: 'MANUAL', product: 'OPERATION', name: 'Prêt synthétique', ratePercent: 6,
      collectedOn: '2026-10-15', maturityOn: '2027-01-15', investedEur: 300, capitalRepaidEur: 99.01,
      remainingEur: 200.99, interestEur: 1.5, bonusEur: 0, penaltyEur: 0, gainEur: 1.5, repaid: false, late: false,
      lastSyncedAt: '2026-12-15T10:00:00Z', accruedInterestEur: 1.02,
      instalments: [
        { number: 1, status: 'PAID', paid: true, overdue: false, dueOn: '2026-11-15', paidOn: '2026-11-15',
          amountEur: 100.5, capitalEur: 99.01, interestEur: 1.5, extended: false },
        { number: 2, status: 'SCHEDULED', paid: false, overdue: false, dueOn: '2026-12-15',
          amountEur: 100.5, capitalEur: 99.5, interestEur: 1, extended: false },
        { number: 3, status: 'SCHEDULED', paid: false, overdue: false, dueOn: '2027-01-15',
          amountEur: 100.5, capitalEur: 101.49, interestEur: 0.5, extended: false },
      ],
    }
    beforeEach(() => setPaid.mockReset())

    it('shows the interest accrued to date, apart from the account value, and offers to edit or delete it', () => {
      loan = MANUAL
      render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} canRecord />)

      expect(screen.getByText('crowdfunding.manual.accrued').nextElementSibling).toHaveTextContent(/1\.02/)
      expect(screen.getByText('crowdfunding.manual.accruedHint')).toBeInTheDocument()
      // Its own status word reads as ours, never "SCHEDULED".
      expect(screen.queryByText('SCHEDULED')).not.toBeInTheDocument()
      expect(screen.getAllByText('crowdfunding.instalment.scheduled')).toHaveLength(2)
      expect(screen.getByRole('button', { name: 'common.edit' })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'common.delete' })).toBeInTheDocument()
    })

    it('pays early only the first instalment owed, and never unmarks one the platform paid when due', () => {
      loan = MANUAL
      render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} canRecord />)

      // No. 1 fell due on 2026-11-15: paid by the platform, nothing to undo.
      expect(screen.queryByRole('button', { name: 'crowdfunding.manual.markUnpaid' })).not.toBeInTheDocument()
      expect(screen.getAllByRole('button', { name: 'crowdfunding.manual.markPaid' })).toHaveLength(1)
      fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.manual.markPaid' }))
      // No date sent: the server dates it, by its own clock.
      expect(setPaid).toHaveBeenCalledWith({ loanId: 30, number: 2, paid: true })
    })

    it("shows an action's error on its own loan only", async () => {
      loan = MANUAL
      setPaid.mockImplementationOnce(() => Promise.reject({ response: { status: 400, data: { detail: 'Refused' } } }))
      const { rerender } = render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} canRecord />)
      fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.manual.markPaid' }))
      expect(await screen.findByText('Refused')).toBeInTheDocument()

      loan = { ...MANUAL, id: 31 }
      rerender(<LoanSheet accountId={3} loanId={31} open onClose={vi.fn()} canRecord />)
      expect(screen.getByRole('button', { name: 'crowdfunding.manual.markPaid' })).toBeInTheDocument()
      expect(screen.queryByText('Refused')).not.toBeInTheDocument()
    })

    it('offers no change on a loan entered by hand the member may no longer write', () => {
      loan = MANUAL
      render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} />)

      expect(screen.queryByRole('button', { name: 'crowdfunding.manual.markPaid' })).not.toBeInTheDocument()
      expect(screen.queryByRole('button', { name: 'common.edit' })).not.toBeInTheDocument()
    })

    it('offers no undo for a payment due tomorrow: the server may already be on that day', () => {
      loan = { ...MANUAL, instalments: MANUAL.instalments.map(line => line.number === 2 ? { ...line, dueOn: '2026-12-16', paid: true, status: 'PAID', paidOn: '2026-12-15' } : line.number === 1 ? line : line) }
      render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} canRecord />)

      expect(screen.queryByRole('button', { name: 'crowdfunding.manual.markUnpaid' })).not.toBeInTheDocument()
    })

    it('undoes an early payment, the last one paid', () => {
      loan = { ...MANUAL, instalments: MANUAL.instalments.map(line => line.number === 3 ? { ...line, paid: true, status: 'PAID', paidOn: '2026-12-15' } : { ...line, paid: true, status: 'PAID' }) }
      render(<LoanSheet accountId={3} loanId={30} open onClose={vi.fn()} canRecord />)

      const undo = screen.getByRole('button', { name: 'crowdfunding.manual.markUnpaid' })
      // One short word in the narrow row of a phone, the whole sentence in its name.
      expect(undo).toHaveTextContent(/^crowdfunding\.manual\.undo$/)
      fireEvent.click(undo)
      expect(setPaid).toHaveBeenCalledWith({ loanId: 30, number: 3, paid: false })
    })

    it('leaves an imported loan read-only', () => {
      loan = DETAIL
      render(<LoanSheet accountId={3} loanId={12} open onClose={vi.fn()} />)

      expect(screen.queryByText('crowdfunding.manual.accrued')).not.toBeInTheDocument()
      expect(screen.queryByRole('button', { name: /crowdfunding\.manual\.mark/ })).not.toBeInTheDocument()
      expect(screen.queryByRole('button', { name: 'common.delete' })).not.toBeInTheDocument()
    })
  })
})
