import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { SimulationSection } from './SimulationSection'
import type { GoalProgress, WealthPyramid } from '@/types/api'
import { AMOUNT_MASK, NEGATIVE_AMOUNT_CLASS } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'

const expenses = vi.hoisted(() => ({ value: 2000 as number | null }))
vi.mock('@/features/analysis/hooks', () => ({
  useProjection: () => ({
    data: { monthlyInflowEur: 1000, scenarios: [{ key: 'REFERENCE', annualPercent: 0, riskyDelta: 0, points: [] }] },
  }),
  useAllocationTargets: () => ({ data: { monthlyEssentialExpenses: expenses.value } }),
}))

const goals: GoalProgress[] = [
  {
    id: 1, name: 'Apport', type: 'SAVINGS_TARGET', createdAt: '2026-01-01T00:00:00Z', historyStartMonth: null,
    accounts: [{ id: 2, type: 'PEA', currentBalanceEur: 100000 } as GoalProgress['accounts'][number]],
    currentTotal: 100000, targetAmount: 120000, deadline: '2030-01-01', percentComplete: 83, monthlyNeeded: 500,
    avgMonthlyContribution: 1000, surplus: 500, monthsLeft: 37, isOnTrack: true, monthlyAmount: null,
    expectedReturn: null, startDate: null, endDate: null, allocations: [],
  },
]
const goalsQuery = vi.hoisted(() => ({ isError: false, refetch: (() => {}) as () => void }))
vi.mock('@/features/goals/hooks', () => ({
  useGoals: () => (goalsQuery.isError
    ? { data: undefined, isError: true, refetch: goalsQuery.refetch }
    : { data: goals, isError: false, refetch: goalsQuery.refetch }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && typeof opts === 'object' ? `${key}:${Object.values(opts).join(',')}` : key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const pyramid: WealthPyramid = {
  totalAssetsEur: 112000,
  allocatableEur: 100000,
  safetyNet: { valueEur: 10000, dailyCashEur: 2000, targetEur: null, coverage: null, excessEur: 0, known: false, score: null },
  tiers: [
    {
      tier: 'EQUITY', valueEur: 100000, actualPercent: 100, targetPercent: 50, targetEur: 0, gapPercent: 0,
      accounts: [{ accountId: 2, name: 'PEA', color: '#000', valueEur: 100000 }],
    },
  ],
  score: { global: null, allocation: null, misplacedPercent: 0, cryptoPenalty: 0, leverageBonus: 0, cryptoTopTenShare: null, loanToValue: null },
  alerts: [],
}

describe('SimulationSection', () => {
  beforeEach(() => {
    expenses.value = 2000
    goalsQuery.isError = false
    useAppStore.setState({ hideAmounts: false })
  })

  it('offers a retry instead of reporting no goals when the goals fail to load', () => {
    goalsQuery.isError = true
    goalsQuery.refetch = vi.fn()
    render(<SimulationSection pyramid={pyramid} />)

    expect(screen.getByText('analysis.error')).toBeInTheDocument()
    expect(screen.queryByText('analysis.simulation.noGoals')).not.toBeInTheDocument()
    expect(screen.queryByText('analysis.simulation.after')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(goalsQuery.refetch).toHaveBeenCalledOnce()
  })

  it('asks for the expenses instead of showing a loss of income with no impact', () => {
    expenses.value = null
    const configure = vi.fn()
    render(<SimulationSection pyramid={pyramid} onConfigureExpenses={configure} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.incomeLoss' }))

    expect(screen.getByText('analysis.simulation.expensesMissing')).toBeInTheDocument()
    expect(screen.queryByText('analysis.simulation.after')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.configureExpenses' }))
    expect(configure).toHaveBeenCalledOnce()
  })

  it('treats an explicit custom expenses of zero as stated, not missing', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))
    fireEvent.change(screen.getByLabelText('analysis.simulation.custom.incomeLossMonths'), { target: { value: '3' } })
    fireEvent.change(screen.getByLabelText('analysis.simulation.custom.monthlyExpenses'), { target: { value: '0' } })

    expect(screen.queryByText('analysis.simulation.expensesMissing')).not.toBeInTheDocument()
    expect(screen.getByText('analysis.simulation.after')).toBeInTheDocument()
    // Zero expenses, whatever was detected: the months without income cost nothing.
    expect(screen.getByTestId('simulation-change')).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('still asks for the expenses on a custom loss of income when the field is empty and none are detected', () => {
    expenses.value = null
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))
    fireEvent.change(screen.getByLabelText('analysis.simulation.custom.incomeLossMonths'), { target: { value: '3' } })

    expect(screen.getByText('analysis.simulation.expensesMissing')).toBeInTheDocument()
    expect(screen.queryByText('analysis.simulation.after')).not.toBeInTheDocument()
  })

  it('shows the equity crash by account and the goal date it moves', () => {
    render(<SimulationSection pyramid={pyramid} />)

    expect(screen.getByRole('button', { name: 'analysis.simulation.presets.equity20' })).toHaveAttribute('aria-pressed', 'true')
    const pea = screen.getAllByText('PEA')[0].closest('div')!
    expect(within(pea).getByText(/100,000/)).toBeInTheDocument()
    expect(within(pea).getByText(/80,000/)).toBeInTheDocument()
    expect(screen.getByText('Apport')).toBeInTheDocument()
    // 20 000 lost on the PEA, rebuilt at the goal's pace of 1 000 a month.
    expect(screen.getByText('Apport').closest('li')).toHaveTextContent('(analysis.simulation.slip:20)')
    // The drop reads like the dashboard's change: arrow, signed amount and share, all in red.
    const change = screen.getByTestId('simulation-change')
    expect(change).toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(change).toHaveTextContent(/[-\u2212]\D20,000\.00/)
    // 20 000 of 112 000: the share sits in parentheses (formatPercent's minus sign is U+2212).
    expect(change).toHaveTextContent(/\([-\u2212]17\.9\s?%\)/)
    // Only the lines the crash moves turn red; the others stay in ink.
    const peaAfter = within(pea).getByText(/80,000/)
    expect(peaAfter).toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(within(pea).getByText(/100,000/)).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('shows no arrow nor colour when the scenario leaves the wealth unchanged', () => {
    // No equity: the default equity crash moves nothing.
    render(<SimulationSection pyramid={{ ...pyramid, tiers: [] }} />)

    const change = screen.getByTestId('simulation-change')
    expect(change.querySelector('svg')).toBeNull()
    expect(change).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('switches preset and counts the months without income as expenses', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.incomeLoss' }))

    // Once by class, once by account: both breakdowns add up to the same total.
    expect(screen.getAllByText('analysis.simulation.rows.incomeLoss')).toHaveLength(2)
  })

  it('runs a custom scenario and hides the result while a field is invalid', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))
    const equity = screen.getByLabelText('analysis.simulation.custom.shock:analysis.simulation.classes.EQUITY')

    fireEvent.change(equity, { target: { value: '-50' } })
    const pea = screen.getAllByText('PEA')[0].closest('div')!
    expect(within(pea).getByText(/50,000/)).toBeInTheDocument()

    fireEvent.change(equity, { target: { value: '-150' } })
    expect(screen.getByRole('alert')).toHaveTextContent('analysis.simulation.custom.invalid')
    expect(screen.queryByText('PEA')).not.toBeInTheDocument()
  })

  it('ties each invalid custom field to the alert that explains it', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))
    const equity = screen.getByLabelText('analysis.simulation.custom.shock:analysis.simulation.classes.EQUITY')
    const months = screen.getByLabelText('analysis.simulation.custom.incomeLossMonths')

    expect(equity).not.toHaveAttribute('aria-describedby')

    fireEvent.change(equity, { target: { value: '-150' } })
    const alert = screen.getByRole('alert')
    expect(alert.id).not.toBe('')
    expect(equity).toHaveAttribute('aria-invalid', 'true')
    expect(equity).toHaveAttribute('aria-describedby', alert.id)
    expect(months).not.toHaveAttribute('aria-describedby')
  })

  it('reads the custom hint in ink and the invalid alert in the destructive colour', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))
    const hint = screen.getByText('analysis.simulation.custom.hint')
    expect(hint).toHaveClass('text-muted-foreground')
    expect(hint).not.toHaveClass('text-destructive')

    fireEvent.change(screen.getByLabelText('analysis.simulation.custom.shock:analysis.simulation.classes.EQUITY'), {
      target: { value: '-150' },
    })
    const alert = screen.getByRole('alert')
    expect(alert).toHaveClass('text-destructive')
    expect(alert).not.toHaveClass('text-muted-foreground')
  })

  it('uses text inputMode on signed shock fields and masks detected placeholders in privacy mode', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))

    expect(
      screen.getByLabelText('analysis.simulation.custom.shock:analysis.simulation.classes.EQUITY'),
    ).toHaveAttribute('inputmode', 'text')
    expect(screen.getByLabelText('analysis.simulation.custom.incomeLossMonths')).toHaveAttribute(
      'inputmode',
      'numeric',
    )
    expect(screen.getByLabelText('analysis.simulation.custom.monthlySavings')).toHaveAttribute(
      'placeholder',
      AMOUNT_MASK,
    )
    expect(screen.getByLabelText('analysis.simulation.custom.monthlyExpenses')).toHaveAttribute(
      'placeholder',
      AMOUNT_MASK,
    )
  })

  it('bottom-aligns custom scenario inputs on every row and waits until 2xl before 5 columns', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.presets.custom' }))

    const shockGrid = screen
      .getByLabelText('analysis.simulation.custom.shock:analysis.simulation.classes.REAL_ESTATE')
      .closest('.grid')
    const assumptionsGrid = screen
      .getByLabelText('analysis.simulation.custom.monthlyExpenses')
      .closest('.grid')

    expect(shockGrid).toHaveClass('items-end', '2xl:grid-cols-5')
    expect(shockGrid).not.toHaveClass('lg:grid-cols-5')
    expect(assumptionsGrid).toHaveClass('items-end')
  })
})
