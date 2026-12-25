import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { CrowdfundingLoansSection } from './CrowdfundingLoansSection'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import type { CrowdfundingLoan } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { count?: number }) => (opts?.count != null ? `${key}:${opts.count}` : key),
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

vi.mock('./UpcomingInstalmentsCard', () => ({
  UpcomingInstalmentsCard: ({ onSelectLoan }: { onSelectLoan: (id: number) => void }) => (
    <button type="button" onClick={() => onSelectLoan(7)}>upcoming</button>
  ),
}))
vi.mock('./LoanSheet', () => ({
  LoanSheet: ({ loanId, open }: { loanId: number | null; open: boolean }) => (
    <div data-testid="loan-sheet">{open ? loanId : 'closed'}</div>
  ),
}))

vi.mock('@/features/accounts/hooks', () => ({
  useManualLoanMutations: () => ({ create: { mutateAsync: vi.fn(), isPending: false } }),
}))
vi.mock('./ManualLoanDialog', () => ({
  ManualLoanDialog: ({ open }: { open: boolean }) => <div data-testid="manual-loan-dialog">{open ? 'open' : 'closed'}</div>,
}))

function loan(partial: Partial<CrowdfundingLoan>): CrowdfundingLoan {
  return {
    id: 1, provider: 'PREMIERE_BRIQUE', product: 'OPERATION', name: 'Projet Alpha', status: 'Finalisée',
    ratePercent: 10.5, investedEur: 1000, capitalRepaidEur: 400, remainingEur: 600, interestEur: 55,
    bonusEur: 5, penaltyEur: 0, gainEur: 55, gainPercent: 5.5, repaid: false, late: false,
    lastSyncedAt: '2026-01-15T10:00:00Z', ticker: `LPB-OPERATION-${partial.id ?? 1}`, ...partial,
  }
}

const repaid = (partial: Partial<CrowdfundingLoan>) =>
  loan({ repaid: true, remainingEur: 0, capitalRepaidEur: 1000, status: 'Remboursée', ...partial })

/** The running loans' table. */
const table = () => within(screen.getByRole('table'))

describe('CrowdfundingLoansSection', () => {
  it('lists a running loan with its rate, its amounts and its gain', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({})]} />)

    const row = within(table().getByText('Projet Alpha').closest('tr')!)
    // Our state, never the platform's raw status.
    expect(row.getByText('crowdfunding.state.ONGOING')).toBeInTheDocument()
    expect(row.queryByText('Finalisée')).not.toBeInTheDocument()
    expect(row.getByText('10.50%')).toBeInTheDocument()
    expect(row.getByText(/1,000\.00/)).toBeInTheDocument()
    expect(row.getByText(/400\.00/)).toBeInTheDocument()
    expect(row.getByText(/600\.00/)).toBeInTheDocument()
    expect(row.getByText(/\+.*55\.00/)).toBeInTheDocument()
    expect(row.getByText('+5.5%')).toBeInTheDocument()
    expect(screen.queryByText('crowdfunding.finished.title')).not.toBeInTheDocument()
  })

  it('flags a late loan on its row and counts the late loans in the header', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({ late: true }), loan({ id: 2, name: 'Projet Beta' })]} />)

    expect(screen.getByText('crowdfunding.lateCount:1')).toBeInTheDocument()
    expect(within(table().getByText('Projet Alpha').closest('tr')!).getByText('crowdfunding.state.LATE')).toBeInTheDocument()
    expect(within(table().getByText('Projet Beta').closest('tr')!).queryByText('crowdfunding.state.LATE')).not.toBeInTheDocument()
  })

  it('puts the biggest outstanding capital first', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[
      loan({ id: 1, name: 'Petit', remainingEur: 100 }),
      loan({ id: 2, name: 'Gros', remainingEur: 900 }),
    ]} />)

    // The cell also holds the platform mark's fallback initials: read the name itself.
    const names = table().getAllByRole('row').slice(1).map(row => ['Gros', 'Petit'].find(n => row.textContent?.includes(n)))
    expect(names).toEqual(['Gros', 'Petit'])
  })

  it('sorts a loan with no known rate last, whichever way the rate column points', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[
      loan({ id: 1, name: 'Sans taux', ratePercent: undefined }),
      loan({ id: 2, name: 'Taux connu', ratePercent: 9.75 }),
    ]} />)
    const order = () => within(screen.getAllByRole('table')[0]).getAllByRole('row').slice(1)
      .map(row => ['Taux connu', 'Sans taux'].find(n => row.textContent?.includes(n)))

    fireEvent.click(within(screen.getAllByRole('table')[0]).getByRole('button', { name: /crowdfunding\.rate/ }))
    expect(order()).toEqual(['Taux connu', 'Sans taux'])
    fireEvent.click(within(screen.getAllByRole('table')[0]).getByRole('button', { name: /crowdfunding\.rate/ }))
    expect(order()).toEqual(['Taux connu', 'Sans taux'])
  })

  it('moves a repaid loan to the finished card and totals what the finished loans made', () => {
    const { container } = render(<CrowdfundingLoansSection accountId={3} loans={[
      loan({}),
      repaid({ id: 2, name: 'Projet Rendu', interestEur: 120, realizedEur: 120 }),
      repaid({ id: 3, name: 'Projet Tardif', interestEur: 30, realizedEur: 30 }),
    ]} />)

    const [running, finished] = screen.getAllByRole('table')
    expect(within(running).queryByText('Projet Rendu')).not.toBeInTheDocument()
    expect(within(finished).getByText('Projet Rendu')).toBeInTheDocument()
    const total = screen.getByTestId('finished-total')
    expect(total).toHaveTextContent(/\+.*150\.00/)
    expect(total.className).toContain(POSITIVE_AMOUNT_CLASS.split(' ')[0])
    expect(container.querySelector(`.${NEGATIVE_AMOUNT_CLASS}`)).toBeFalsy()
  })

  it('shows a loss in red when a finished loan gave back less than was invested', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[
      repaid({ capitalRepaidEur: 600, interestEur: 50, realizedEur: -350 }),
    ]} />)

    const total = screen.getByTestId('finished-total')
    expect(total).toHaveTextContent(/-.*350\.00/)
    expect(total.className).toContain(NEGATIVE_AMOUNT_CLASS)
  })

  it('writes the gross-of-tax note once, whichever cards are shown', () => {
    const { unmount } = render(<CrowdfundingLoansSection accountId={3} loans={[loan({}), repaid({ id: 2 })]} />)
    expect(screen.getAllByText('crowdfunding.grossNote')).toHaveLength(1)
    unmount()

    render(<CrowdfundingLoansSection accountId={3} loans={[repaid({ id: 2 })]} />)
    expect(screen.getAllByText('crowdfunding.grossNote')).toHaveLength(1)
    expect(screen.queryByText('crowdfunding.positions.title')).not.toBeInTheDocument()
  })

  it('shows a loan from a platform without status or rate: our state, and a dash for the rate', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({ status: undefined, ratePercent: undefined, nextDueOn: undefined })]} />)
    const row = within(table().getByText('Projet Alpha').closest('tr')!)
    expect(row.getByText('crowdfunding.state.ONGOING')).toBeInTheDocument()
    expect(row.getAllByText('\u2014')).toHaveLength(1)
  })

  it('lists a subscription in collection among the positions, with what was put in and dashes', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({})]}
      collecting={[{ ticker: 'LPB-SUB-77', name: 'Le Cabas', valueEur: 250 }]} />)
    const row = table().getByText('Le Cabas').closest('tr')!
    expect(within(row).getByText('crowdfunding.state.COLLECTING')).toBeInTheDocument()
    expect(within(row).getByText(/250\.00/)).toBeInTheDocument()
    // Rate, repaid, outstanding, interest, gain, gain %: nothing yet.
    expect(within(row).getAllByText('\u2014')).toHaveLength(6)
    expect(within(row).queryByText(/LPB-SUB/)).not.toBeInTheDocument()
    // No loan to open yet.
    expect(row).not.toHaveAttribute('tabindex')
  })

  it("lists a running loan only when the account holds its line", () => {
    render(<CrowdfundingLoansSection accountId={3} lineTickers={new Set(['LPB-OPERATION-1'])} loans={[
      loan({ id: 1 }),
      loan({ id: 2, name: 'Projet Disparu', late: true }),
    ]} />)
    expect(table().getByText('Projet Alpha')).toBeInTheDocument()
    expect(table().queryByText('Projet Disparu')).not.toBeInTheDocument()
    expect(screen.queryByText(/crowdfunding\.lateCount/)).not.toBeInTheDocument()
  })

  it('keeps every loan after an import without details, marked with the date of its data', () => {
    // The lines are current, the details lag behind: nothing is left out.
    render(<CrowdfundingLoansSection accountId={3} lineTickers={new Set(['LPB-OPERATION-1', 'LPB-OPERATION-2'])} loans={[
      loan({ id: 1, stale: true, lastSyncedAt: '2026-12-01T10:00:00Z' }),
      loan({ id: 2, name: 'Projet Beta', stale: true, lastSyncedAt: '2026-12-01T10:00:00Z' }),
    ]} />)
    expect(table().getByText('Projet Alpha')).toBeInTheDocument()
    expect(table().getByText('Projet Beta')).toBeInTheDocument()
    expect(table().getAllByText(/crowdfunding\.staleSince/)).toHaveLength(2)
  })

  it('lists every running loan before the lines are read', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({ id: 1, ticker: undefined }), loan({ id: 2, name: 'Projet Beta' })]} />)
    expect(table().getByText('Projet Alpha')).toBeInTheDocument()
    expect(table().getByText('Projet Beta')).toBeInTheDocument()
  })

  it('shows a dash for a finished loan without a realized amount, and for the total it leaves unknown', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[
      repaid({ id: 2, name: 'Projet Rendu', realizedEur: 120 }),
      repaid({ id: 3, name: 'Projet Inconnu', realizedEur: undefined }),
    ]} />)
    const row = screen.getByText('Projet Inconnu').closest('tr')!
    expect(within(row).getAllByText('\u2014').length).toBeGreaterThanOrEqual(1)
    expect(screen.getByTestId('finished-total')).toHaveTextContent('\u2014')
    expect(screen.getByTestId('finished-total')).not.toHaveTextContent(/120\.00/)
  })

  it('shows a total that adds up to 0 as 0, never as a loss from a float residue', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[
      repaid({ id: 2, name: 'Projet Un', realizedEur: 0.3 }),
      repaid({ id: 3, name: 'Projet Deux', realizedEur: -0.1 }),
      repaid({ id: 4, name: 'Projet Trois', realizedEur: -0.2 }),
    ]} />)
    const total = screen.getByTestId('finished-total')
    expect(total).toHaveTextContent(/0\.00/)
    expect(total).not.toHaveTextContent('-')
    expect(total.className).not.toContain(NEGATIVE_AMOUNT_CLASS.split(' ')[0])
    // Neither a gain nor a loss: no arrow.
    expect(total.querySelector('svg')).toBeNull()
  })

  it('renders nothing without loans', () => {
    const { container } = render(<CrowdfundingLoansSection accountId={3} loans={[]} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('opens the loan sheet from a position, a finished loan or an instalment', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[loan({}), repaid({ id: 2, name: 'Projet Rendu' })]} />)
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('closed')

    // The name is a button for a keyboard and a screen reader; the whole row for a pointer.
    fireEvent.click(within(screen.getAllByRole('table')[0]).getByRole('button', { name: 'Projet Alpha' }))
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('1')

    fireEvent.click(within(screen.getAllByRole('table')[1]).getByRole('button', { name: 'Projet Rendu' }))
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('2')

    fireEvent.click(within(screen.getAllByRole('table')[0]).getByText('crowdfunding.state.ONGOING').closest('tr')!)
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('1')

    fireEvent.click(screen.getByText('upcoming'))
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('7')
  })

  it('shows no upcoming instalments once every loan is repaid', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[repaid({})]} />)
    expect(screen.queryByText('upcoming')).not.toBeInTheDocument()
  })

  it('offers to record a first loan in an account no connector imports into', () => {
    render(<CrowdfundingLoansSection accountId={3} loans={[]} canRecord />)
    expect(screen.getByText('crowdfunding.manual.emptyHint')).toBeInTheDocument()
    expect(screen.getByTestId('manual-loan-dialog')).toHaveTextContent('closed')
    fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.manual.add' }))
    expect(screen.getByTestId('manual-loan-dialog')).toHaveTextContent('open')
  })

  it('offers to record another loan beside the running ones, and never in an imported account', () => {
    const manual = loan({ provider: 'MANUAL', ticker: undefined })
    const { unmount } = render(<CrowdfundingLoansSection accountId={3} loans={[manual]} canRecord />)
    fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.manual.add' }))
    expect(screen.getByTestId('manual-loan-dialog')).toHaveTextContent('open')
    unmount()

    render(<CrowdfundingLoansSection accountId={3} loans={[loan({})]} />)
    expect(screen.queryByRole('button', { name: 'crowdfunding.manual.add' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('manual-loan-dialog')).not.toBeInTheDocument()
  })
})
