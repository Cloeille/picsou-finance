import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import type { GoalProgress } from '@/types/api'

// The values are kept in the rendered key, so a sentence is checked with the figures it carries.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' | ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { RecurringPlanCard, SavingsGoalCard } = await import('./GoalCards')

const TODAY = '2026-08-19'

function goal(partial: Partial<GoalProgress>): GoalProgress {
  return {
    id: 1,
    name: 'Voiture',
    type: 'SAVINGS_TARGET',
    createdAt: '2026-01-01T00:00:00Z',
    historyStartMonth: null,
    accounts: [],
    currentTotal: 3241.4,
    targetAmount: 12000,
    deadline: '2028-04-30',
    percentComplete: 27,
    monthlyNeeded: 584.3,
    avgMonthlyContribution: 120,
    surplus: null,
    monthsLeft: 20,
    isOnTrack: true,
    monthlyAmount: null,
    expectedReturn: null,
    startDate: null,
    endDate: null,
    allocations: [],
    ...partial,
  }
}

function renderSavings(partial: Partial<GoalProgress>) {
  return render(
    <MemoryRouter>
      <SavingsGoalCard goal={goal(partial)} today={TODAY} detailTo="/goals/1" detailState={null} menu={null} />
    </MemoryRouter>,
  )
}

const EUR = '\\s\\u20ac'
const fact = (id: string) => document.querySelector(`[data-fact="${id}"]`)

describe('SavingsGoalCard', () => {
  it('says how much is left by which month, and how much that is a month, in whole euros', () => {
    renderSavings({})

    expect(screen.getByText(new RegExp(`^3\\s241${EUR}$`))).toBeInTheDocument()
    expect(screen.getByText(new RegExp(`^goals\\.card\\.of 12\\s000${EUR}$`))).toBeInTheDocument()
    expect(fact('monthly')).toHaveTextContent(new RegExp(`^goals\\.card\\.monthlyUntil avril 2028584${EUR}$`))
    expect(fact('pace')).toHaveTextContent(new RegExp(`^goals\\.card\\.pace120${EUR}$`))
    expect(screen.getByText('goals.card.state.onTrack')).toBeInTheDocument()
  })

  // The dot repeats the state in colour; the word is what says it, for every reader.
  it('names a delay in words', () => {
    renderSavings({ isOnTrack: false })

    expect(screen.getByText('goals.card.state.late')).toBeInTheDocument()
    expect(screen.queryByText('goals.card.state.onTrack')).not.toBeInTheDocument()
  })

  it('says a deadline has gone by, with what was still missing then', () => {
    renderSavings({ deadline: '2026-05-31', isOnTrack: true })

    expect(screen.getByText('goals.card.state.late')).toBeInTheDocument()
    expect(screen.getByText(new RegExp(`^goals\\.card\\.overdue mai 2026 \\| 8\\s759${EUR}$`))).toBeInTheDocument()
  })

  it('says nothing about pace once the goal is reached, and how far past the target it went', () => {
    renderSavings({ currentTotal: 12400, percentComplete: 103 })

    expect(screen.getByText('goals.card.state.reached')).toBeInTheDocument()
    expect(screen.getByText(new RegExp(`^goals\\.card\\.reachedOver 400${EUR}$`))).toBeInTheDocument()
    expect(screen.queryByText(/goals\.card\.pace/)).not.toBeInTheDocument()
    // The bar stops at full: a goal past its target is complete, not more than complete.
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100')
  })

  it('says when nothing went in lately, and nothing at all while there is no history', () => {
    const { unmount } = renderSavings({ avgMonthlyContribution: 0 })
    expect(screen.getByText('goals.card.paceNone')).toBeInTheDocument()
    unmount()

    renderSavings({ avgMonthlyContribution: null })
    expect(screen.queryByText(/goals\.card\.pace/)).not.toBeInTheDocument()
  })

  it('claims no state and no month for a goal without a deadline', () => {
    renderSavings({ deadline: null, monthlyNeeded: null })

    expect(screen.queryByText(/goals\.card\.state/)).not.toBeInTheDocument()
    expect(fact('remaining')).toHaveTextContent(new RegExp(`^goals\\.card\\.remainingNoDeadline8\\s759${EUR}$`))
  })

  it('opens the goal from its name, the whole card being the link target', () => {
    renderSavings({})

    expect(screen.getByRole('link', { name: 'Voiture' })).toHaveAttribute('href', '/goals/1')
  })
})

const plan = (partial: Partial<GoalProgress>) =>
  goal({
    name: 'PEA mensuel',
    type: 'RECURRING_INVESTMENT',
    targetAmount: null,
    deadline: null,
    percentComplete: null,
    monthlyNeeded: null,
    avgMonthlyContribution: null,
    currentTotal: 18417.5,
    monthlyAmount: 300,
    accounts: [{ id: 2, name: 'PEA Synthetic', type: 'PEA', color: '#6366f1', currentBalanceEur: 18417.5 } as GoalProgress['accounts'][number]],
    ...partial,
  })

describe('RecurringPlanCard', () => {
  it('leads with the monthly amount and the account it goes into', () => {
    render(<RecurringPlanCard goal={plan({})} status="active" schedule={null} menu={null} />)

    expect(screen.getByText(new RegExp(`^300${EUR}$`))).toBeInTheDocument()
    expect(screen.getByText('goals.card.perMonth')).toBeInTheDocument()
    expect(screen.getByText(new RegExp(`^goals\\.card\\.onAccount PEA Synthetic \\| 18\\s418${EUR}$`))).toBeInTheDocument()
    // A running plan needs no badge: only one that has not started or has ended is flagged.
    expect(screen.queryByText(/goals\.planStatus/)).not.toBeInTheDocument()
  })

  it('shows how far through its schedule a dated plan is, as a bar labelled in words', () => {
    render(
      <RecurringPlanCard
        goal={plan({ startDate: '2026-01-01', endDate: '2026-12-31' })}
        status="active"
        schedule={{ current: 8, total: 12 }}
        menu={null}
      />,
    )

    const bar = screen.getByRole('progressbar', { name: 'goals.card.scheduleUntil 8 | 12 | décembre 2026' })
    expect(bar).toHaveAttribute('aria-valuenow', '8')
    expect(bar).toHaveAttribute('aria-valuemax', '12')
  })

  it('says until when an open-start plan runs, and when an upcoming one starts', () => {
    const { unmount } = render(
      <RecurringPlanCard goal={plan({ endDate: '2027-03-31' })} status="active" schedule={null} menu={null} />,
    )
    expect(screen.getByText('goals.card.untilMonth mars 2027')).toBeInTheDocument()
    unmount()

    render(<RecurringPlanCard goal={plan({ startDate: '2027-01-01' })} status="upcoming" schedule={null} menu={null} />)
    expect(screen.getByText('goals.planStatus.upcoming')).toBeInTheDocument()
    expect(screen.getByText(/^goals\.startsOn /)).toBeInTheDocument()
  })

  it('lists the split behind a fold, with each share and what is left unallocated', () => {
    render(
      <RecurringPlanCard
        goal={plan({
          allocations: [
            { ticker: 'AAPL', name: 'Apple Inc.', monthlyAmount: 150 },
            { ticker: 'MSFT', name: 'Microsoft Corp.', monthlyAmount: 100 },
          ] as GoalProgress['allocations'],
        })}
        status="active"
        schedule={null}
        menu={null}
      />,
    )

    fireEvent.click(screen.getByText('goals.allocation.title'))
    expect(screen.getByText('AAPL')).toBeInTheDocument()
    expect(screen.getByText(/^50\s?%$/)).toBeInTheDocument()
    expect(screen.getByText(/^33\s?%$/)).toBeInTheDocument()
    expect(screen.getByText('goals.allocation.unallocated')).toBeInTheDocument()
    expect(screen.getByText(new RegExp(`^50${EUR}$`))).toBeInTheDocument()
  })

  it('never prints the key of an unlisted line its account no longer holds', () => {
    render(
      <RecurringPlanCard
        goal={plan({
          allocations: [
            { ticker: 'UNLISTED-0A1B2C3D4E5F6071', name: null, monthlyAmount: 150 },
          ] as GoalProgress['allocations'],
        })}
        status="active"
        schedule={null}
        menu={null}
      />,
    )

    fireEvent.click(screen.getByText('goals.allocation.title'))
    expect(screen.getByText('goals.allocation.unlistedLine')).toBeInTheDocument()
    expect(screen.queryByText(/UNLISTED-/)).not.toBeInTheDocument()
  })
})
