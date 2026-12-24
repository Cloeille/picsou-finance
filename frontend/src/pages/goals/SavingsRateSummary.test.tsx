import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { GoalProgress } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { SavingsRateSummary } = await import('./SavingsRateSummary')

const TODAY = '2026-08-19'

function plan(partial: Partial<GoalProgress> & { id: number }): GoalProgress {
  return {
    name: 'Plan',
    type: 'RECURRING_INVESTMENT',
    createdAt: '2026-01-01T00:00:00Z',
    historyStartMonth: null,
    accounts: [],
    currentTotal: 0,
    targetAmount: null,
    deadline: null,
    percentComplete: null,
    monthlyNeeded: null,
    avgMonthlyContribution: null,
    surplus: null,
    monthsLeft: 0,
    isOnTrack: true,
    monthlyAmount: 400,
    expectedReturn: null,
    startDate: null,
    endDate: null,
    allocations: [],
    ...partial,
  }
}

const noop = () => {}

describe('SavingsRateSummary', () => {
  it('says in one sentence what the running plans put aside and what share of income that is', () => {
    render(
      <SavingsRateSummary
        plans={[plan({ id: 1, monthlyAmount: 400 }), plan({ id: 2, monthlyAmount: 200 })]}
        monthlyNetIncome={3000}
        today={TODAY}
        onOpenSettings={noop}
      />,
    )

    // 600 a month out of 3 000: the amount, rounded to the euro, then the share.
    expect(screen.getByText(/^goals\.savingsRate\.sentence 600\s\u20ac 20\.0\s?%/)).toBeInTheDocument()
  })

  // The comparison lives in the tip at the end of the sentence, not as a verdict: the reader can
  // place their own number against the benchmark, and a coloured "above average" chip overstated
  // how comparable the two figures are.
  it('states the benchmark once, in the tooltip, and passes no verdict', () => {
    render(
      <SavingsRateSummary plans={[plan({ id: 1, monthlyAmount: 600 })]} monthlyNetIncome={3000} today={TODAY} onOpenSettings={noop} />,
    )

    // The benchmark text itself is portalled on hover, so what is assertable here is that the
    // affordance exists and that the sentence states no verdict of its own.
    expect(screen.getByLabelText('goals.savingsRate.benchmarkLabel')).toBeInTheDocument()
    expect(screen.queryByText(/savingsRate\.(above|below)/)).not.toBeInTheDocument()
  })

  // A plan is a record the member keeps; one that has not started or has ended is still on the
  // page but is not money going out this month.
  it('counts only the plans running this month', () => {
    render(
      <SavingsRateSummary
        plans={[
          plan({ id: 1, monthlyAmount: 300 }),
          plan({ id: 2, monthlyAmount: 900, startDate: '2027-01-01' }),
          plan({ id: 3, monthlyAmount: 900, endDate: '2026-01-01' }),
        ]}
        monthlyNetIncome={3000}
        today={TODAY}
        onOpenSettings={noop}
      />,
    )

    expect(screen.getByText(/^goals\.savingsRate\.sentence 300\s\u20ac 10\.0\s?%/)).toBeInTheDocument()
  })

  // Inventing a denominator would be worse than saying nothing: the figure would look like a
  // measurement and be an artefact.
  it('asks for an income instead of showing a rate it cannot compute', () => {
    const onOpenSettings = vi.fn()
    render(
      <SavingsRateSummary plans={[plan({ id: 1 })]} monthlyNetIncome={null} today={TODAY} onOpenSettings={onOpenSettings} />,
    )

    expect(screen.getByText(/^goals\.savingsRate\.sentenceNoIncome 400\s\u20ac$/)).toBeInTheDocument()
    expect(screen.queryByText(/%/)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'goals.savingsRate.setIncome' }))
    expect(onOpenSettings).toHaveBeenCalled()
  })

  it('renders nothing when no plan is paying in', () => {
    const { container } = render(
      <SavingsRateSummary
        plans={[plan({ id: 1, monthlyAmount: 500, endDate: '2026-01-01' })]}
        monthlyNetIncome={3000}
        today={TODAY}
        onOpenSettings={noop}
      />,
    )

    expect(container).toBeEmptyDOMElement()
  })
})
