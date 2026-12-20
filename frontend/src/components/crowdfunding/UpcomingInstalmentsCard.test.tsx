import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { UpcomingInstalmentsCard } from './UpcomingInstalmentsCard'
import type { CrowdfundingLoan, UpcomingCrowdfundingInstalment } from '@/types/api'

let query: { data?: unknown; isLoading: boolean; isError: boolean }
const upcoming = vi.fn<(accountId: number, months: number, enabled?: boolean) => typeof query>(() => query)

vi.mock('@/features/accounts/hooks', () => ({
  useUpcomingInstalments: (accountId: number, months: number, enabled?: boolean) => upcoming(accountId, months, enabled),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => (opts ? `${key}:${Object.values(opts).join(',')}` : key),
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

function instalment(partial: Partial<UpcomingCrowdfundingInstalment>): UpcomingCrowdfundingInstalment {
  return {
    loanId: 1, name: 'Projet Alpha', product: 'OPERATION', number: 2, status: 'Programmée', paid: false,
    overdue: false, dueOn: '2027-02-01', amountEur: 10, capitalEur: 0, interestEur: 10, extended: false, ...partial,
  }
}

function loan(partial: Partial<CrowdfundingLoan>): CrowdfundingLoan {
  return {
    id: 1, provider: 'PREMIERE_BRIQUE', product: 'OPERATION', name: 'Projet Alpha', status: 'Finalisée',
    investedEur: 1000, capitalRepaidEur: 0, remainingEur: 1000, interestEur: 0, bonusEur: 0, penaltyEur: 0,
    gainEur: 0, repaid: false, late: false, nextDueOn: '2027-02-01', lastSyncedAt: '2026-12-14T10:00:00Z', ...partial,
  }
}

const running = [loan({ id: 1 }), loan({ id: 2, name: 'Projet Beta', product: 'RENTAL' })]
/** The instalments listed, each row's text. */
const rows = () => [...document.querySelectorAll('[data-upcoming-list] li')] as HTMLElement[]

beforeEach(() => {
  upcoming.mockClear()
  try { localStorage.clear() } catch { /* no storage */ }
})

describe('UpcomingInstalmentsCard', () => {
  it('lists each instalment, with what it pays, when, and its interest', () => {
    query = { isLoading: false, isError: false, data: [
      instalment({ amountEur: 12.5, interestEur: 12.5 }),
      instalment({ loanId: 2, name: 'Projet Beta', product: 'RENTAL', number: 9, interestEur: 7.5, capitalEur: 500, amountEur: 507.5 }),
      instalment({ loanId: 1, number: 3, extended: true, amountEur: 20, interestEur: 20 }),
    ] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)

    // The default period is 3 months; the header totals what is due and its interest.
    expect(upcoming).toHaveBeenLastCalledWith(3, 3, true)
    expect(screen.getByText('crowdfunding.upcoming.overMonths:3', { exact: false })).toHaveTextContent(/^\D*540\.00/)
    expect(screen.getAllByText(/crowdfunding\.upcoming\.ofWhich/)[0]).toHaveTextContent(/ofWhich\D*40\.00\D*interestUnit/)
    const listed = rows()
    expect(listed).toHaveLength(3)
    expect(listed[1]).toHaveTextContent('crowdfunding.product.RENTAL')
    expect(listed[1]).toHaveTextContent(/507\.50/)
    expect(listed[1]).toHaveTextContent(/7\.50/)
    expect(listed[2]).toHaveTextContent('crowdfunding.upcoming.extended')
    expect(listed[2]).not.toHaveTextContent('crowdfunding.product.OPERATION')
    expect(screen.queryByText(/estimated|estimé/i)).not.toBeInTheDocument()
  })

  it('shows the next four, the rest on demand', () => {
    query = { isLoading: false, isError: false, data: Array.from({ length: 6 }, (_, i) => instalment({ number: i + 1 })) }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)
    expect(rows()).toHaveLength(4)
    fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.upcoming.showMore:2' }))
    expect(rows()).toHaveLength(6)
  })

  it('never shows a zero instalment, nor an overdue one, among what is to come', () => {
    query = { isLoading: false, isError: false, data: [
      instalment({ name: 'Projet In Fine', amountEur: 0, interestEur: 0 }),
      instalment({ name: 'Projet Retard', overdue: true, amountEur: 30 }),
      instalment({ interestEur: 10 }),
    ] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)

    expect(rows()).toHaveLength(1)
    expect(screen.queryByText('Projet In Fine')).not.toBeInTheDocument()
    expect(screen.queryByText('Projet Retard')).not.toBeInTheDocument()
    expect(screen.getByText('crowdfunding.upcoming.overMonths:3', { exact: false })).toHaveTextContent(/^\D*10\.00/)
  })

  it('leaves out the instalments of a loan that is not among the positions', () => {
    query = { isLoading: false, isError: false, data: [
      instalment({ amountEur: 12.5, interestEur: 12.5 }),
      // Its line is gone: repaid on the platform, not yet for the import.
      instalment({ loanId: 9, name: 'Projet Ancien', amountEur: 300, capitalEur: 290, interestEur: 10 }),
    ] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)

    expect(rows()).toHaveLength(1)
    expect(screen.queryByText('Projet Ancien')).not.toBeInTheDocument()
    expect(screen.getByText('crowdfunding.upcoming.overMonths:3', { exact: false })).toHaveTextContent(/^\D*12\.50/)
  })

  it('gives no total when an amount in it is unknown, nor interest when one is missing', () => {
    query = { isLoading: false, isError: false, data: [
      instalment({ name: 'Projet Connu', amountEur: 100, capitalEur: 90, interestEur: 10 }),
      instalment({ loanId: 1, name: 'Projet Sans Montant', amountEur: undefined, capitalEur: undefined, interestEur: undefined }),
    ] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)
    expect(screen.getByText('crowdfunding.upcoming.overMonths:3', { exact: false })).toHaveTextContent('\u2014')
    expect(screen.getByText('crowdfunding.upcoming.overMonths:3', { exact: false })).not.toHaveTextContent(/100\.00/)
    expect(screen.queryAllByText('crowdfunding.upcoming.ofWhich', { exact: false })).toHaveLength(1)
  })

  it('keeps an instalment the platform gave no amount for, its sum shown as unknown', () => {
    query = { isLoading: false, isError: false, data: [
      instalment({ name: 'Projet Sans Montant', amountEur: undefined, capitalEur: undefined, interestEur: undefined }),
    ] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)
    const [row] = rows()
    expect(row).toHaveTextContent('Projet Sans Montant')
    expect(row).toHaveTextContent('\u2014')
    // Its split is unknown too: never "of which 0 € interest".
    expect(row).not.toHaveTextContent('crowdfunding.upcoming.ofWhich')
  })

  it('widens the period on demand, asks for it, and remembers it', () => {
    query = { isLoading: false, isError: false, data: [instalment({})] }
    const { unmount } = render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)

    fireEvent.click(screen.getByText('crowdfunding.upcoming.months:6'))
    expect(upcoming).toHaveBeenLastCalledWith(3, 6, true)
    unmount()

    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)
    expect(upcoming).toHaveBeenLastCalledWith(3, 6, true)
  })

  it('says nothing is due on the period and offers the next one', () => {
    query = { isLoading: false, isError: false, data: [instalment({ amountEur: 0, interestEur: 0 })] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={vi.fn()} />)

    expect(screen.getByText('crowdfunding.upcoming.emptyMonths:3')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'crowdfunding.upcoming.widen:6' }))
    expect(upcoming).toHaveBeenLastCalledWith(3, 6, true)
  })

  it('lists the late loans apart, longest late first, and opens one', () => {
    const onSelectLoan = vi.fn()
    query = { isLoading: false, isError: false, data: [instalment({ loanId: 3, name: 'Projet Gamma' })] }
    const loans = [
      loan({ id: 2, name: 'Projet Beta', late: true, lateSince: '2025-01-01', overdueCount: 0 }),
      loan({ id: 1, name: 'Projet Alpha', late: true, lateSince: '2024-03-01', overdueCount: 2 }),
      loan({ id: 3, name: 'Projet Gamma' }),
    ]
    render(<UpcomingInstalmentsCard accountId={3} loans={loans} onSelectLoan={onSelectLoan} />)

    const late = screen.getByRole('region', { name: 'crowdfunding.upcoming.lateLoans:2' })
    const lines = within(late).getAllByRole('listitem')
    expect(lines.map(line => line.textContent)).toEqual([
      'Projet Alphacrowdfunding.upcoming.unpaidSince:2,March 2024',
      'Projet Betacrowdfunding.upcoming.lateSince:January 2025',
    ])
    expect(rows()).toHaveLength(1)
    fireEvent.click(within(lines[1]).getByText('Projet Beta'))
    expect(onSelectLoan).toHaveBeenCalledWith(2)
  })

  it('puts what is to come first, and the late loans below, five of them then the rest on demand', () => {
    query = { isLoading: false, isError: false, data: [instalment({})] }
    const loans = Array.from({ length: 7 }, (_, i) =>
      loan({ id: 10 + i, name: `Retard ${i + 1}`, late: true, lateSince: `2025-0${i + 1}-01`, overdueCount: 1 }))
    render(<UpcomingInstalmentsCard accountId={3} loans={[...running, ...loans]} onSelectLoan={vi.fn()} />)

    const late = screen.getByRole('region', { name: 'crowdfunding.upcoming.lateLoans:7' })
    const period = screen.getByText('crowdfunding.upcoming.months:3')
    expect(period.compareDocumentPosition(late) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(rows()[0].compareDocumentPosition(late) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()

    expect(within(late).getAllByText(/^Retard \d$/)).toHaveLength(5)
    fireEvent.click(within(late).getByRole('button', { name: 'crowdfunding.upcoming.showAll:7' }))
    expect(within(late).getAllByText(/^Retard \d$/)).toHaveLength(7)
  })

  it('keeps the late loans when the instalments cannot be read', () => {
    query = { isLoading: false, isError: true }
    render(<UpcomingInstalmentsCard accountId={3} loans={[loan({ late: true, lateSince: '2025-01-01', overdueCount: 0 })]} onSelectLoan={vi.fn()} />)
    expect(screen.getByRole('region', { name: 'crowdfunding.upcoming.lateLoans:1' })).toBeInTheDocument()
    expect(screen.getByText('crowdfunding.upcoming.error')).toBeInTheDocument()
  })

  it('opens a loan from its instalment', () => {
    const onSelectLoan = vi.fn()
    query = { isLoading: false, isError: false, data: [instalment({ loanId: 2, name: 'Projet Beta' })] }
    render(<UpcomingInstalmentsCard accountId={3} loans={running} onSelectLoan={onSelectLoan} />)
    fireEvent.click(within(rows()[0]).getByText('Projet Beta'))
    expect(onSelectLoan).toHaveBeenCalledWith(2)
  })

  it('shows no card for a platform that publishes no schedule and has nothing late', () => {
    query = { isLoading: false, isError: false, data: [] }
    const { container } = render(
      <UpcomingInstalmentsCard accountId={3} loans={[loan({ nextDueOn: undefined })]} onSelectLoan={vi.fn()} />,
    )
    expect(container).toBeEmptyDOMElement()
    // Nor does it ask for instalments it would not show.
    expect(upcoming).toHaveBeenLastCalledWith(3, 3, false)
  })
})
