import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { SimulationSection } from './SimulationSection'
import type { GoalProgress, WealthPyramid } from '@/types/api'
import { AMOUNT_MASK, NEGATIVE_AMOUNT_CLASS } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { escapeRegExp } from '@/test/escape-regexp'

const fact = (id: string) => document.querySelector(`[data-fact="${id}"]`)

const expenses = vi.hoisted(() => ({ value: 2000 as number | null }))
const plan = vi.hoisted(() => ({ monthly: 1000 }))
vi.mock('@/features/analysis/hooks', () => ({
  useProjection: () => ({
    data: { monthlyInflowEur: plan.monthly, scenarios: [{ key: 'REFERENCE', annualPercent: 0, riskyDelta: 0, points: [] }] },
  }),
  useAllocationTargets: () => ({ data: { monthlyEssentialExpenses: expenses.value } }),
}))

const netWorth = vi.hoisted(() => ({ value: 112000 }))
vi.mock('@/features/dashboard/hooks', () => ({
  useDashboard: () => ({ data: { totalNetWorth: netWorth.value } }),
}))

const goal = (overrides: Partial<GoalProgress>): GoalProgress => ({
  id: 1, name: 'Apport', type: 'SAVINGS_TARGET', createdAt: '2026-01-01T00:00:00Z', historyStartMonth: null,
  accounts: [{ id: 2, type: 'PEA', currentBalanceEur: 100000 } as GoalProgress['accounts'][number]],
  currentTotal: 100000, targetAmount: 120000, deadline: '2030-01-01', percentComplete: 83, monthlyNeeded: 500,
  avgMonthlyContribution: 1000, surplus: 500, monthsLeft: 37, isOnTrack: true, monthlyAmount: null,
  expectedReturn: null, startDate: null, endDate: null, allocations: [],
  ...overrides,
})
const goalsQuery = vi.hoisted(() => ({
  isError: false,
  keepsData: false,
  refetch: (() => {}) as () => void,
  data: [] as GoalProgress[],
}))
vi.mock('@/features/goals/hooks', () => ({
  useGoals: () => (goalsQuery.isError
    ? { data: goalsQuery.keepsData ? goalsQuery.data : undefined, isError: true, refetch: goalsQuery.refetch }
    : { data: goalsQuery.data, isError: false, refetch: goalsQuery.refetch }),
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

const scenarioPicker = () => screen.getByRole('combobox', { name: /analysis\.simulation\.title/ })
const choose = (preset: string) => chooseSelectorOption(scenarioPicker, new RegExp(`analysis\\.simulation\\.presets\\.${preset}`))
const shockField = (cls: string) =>
  screen.getByRole('textbox', { name: new RegExp(`custom\\.shock:analysis\\.simulation\\.shortClasses\\.${cls}`) })

describe('SimulationSection', () => {
  beforeEach(() => {
    expenses.value = 2000
    plan.monthly = 1000
    netWorth.value = 112000
    goalsQuery.isError = false
    goalsQuery.keepsData = false
    goalsQuery.data = [goal({})]
    useAppStore.setState({ hideAmounts: false })
  })

  it('keeps its result when a refresh fails, and says so', () => {
    goalsQuery.isError = true
    goalsQuery.keepsData = true
    render(<SimulationSection pyramid={pyramid} />)
    expect(screen.getByText('common.refreshFailed')).toBeInTheDocument()
    expect(screen.queryByText('analysis.error')).not.toBeInTheDocument()
  })

  it('offers a retry instead of reporting no goals when the goals fail to load', () => {
    goalsQuery.isError = true
    goalsQuery.refetch = vi.fn()
    render(<SimulationSection pyramid={pyramid} />)

    expect(screen.getByText('analysis.error')).toBeInTheDocument()
    expect(screen.queryByText('analysis.simulation.noGoals')).not.toBeInTheDocument()
    expect(fact('after')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(goalsQuery.refetch).toHaveBeenCalledOnce()
  })

  it('opens on the net worth the dashboard shows, and carries what a shock does not move over unchanged', () => {
    // The pyramid counts 112 000; the dashboard nets 10 000 of other debts out of it.
    netWorth.value = 102000
    render(<SimulationSection pyramid={pyramid} />)

    // 20 000 lost on the equities, out of the dashboard's 102 000: −19.6 %, not −17.9 %.
    expect(fact('before')).toHaveTextContent(/102,000$/)
    expect(fact('after')).toHaveTextContent(/82,000-\D*20,000 \([-−]19\.6%\)$/)
    const rest = screen.getByText('analysis.simulation.rows.rest').closest('tr')!
    // The same 10 000 owed before and after, with no change line and no colour: a debt is not a loss.
    expect(within(rest).getAllByText(/10,000/).length).toBeGreaterThan(0)
    expect(rest.querySelector(`.${NEGATIVE_AMOUNT_CLASS}`)).toBeNull()
  })

  it('leaves the rest out when the dashboard and the pyramid agree', () => {
    render(<SimulationSection pyramid={pyramid} />)

    expect(screen.queryByText('analysis.simulation.rows.rest')).not.toBeInTheDocument()
  })

  it('says how long the net worth takes to come back, and what that rests on', () => {
    render(<SimulationSection pyramid={pyramid} />)

    // 20 000 to rebuild at 1 000 a month and no return: a year and eight months. The duration is
    // the row's figure; what it rests on is behind its info icon.
    expect(fact('recovery')).toHaveTextContent(/duration\.years:1,analysis\.simulation\.duration\.months:8$/)
    expect(
      screen.getByText(
        /^analysis\.simulation\.recovery\.savings:\D*1,000,0\.0%,analysis\.simulation\.duration\.both:analysis\.simulation\.duration\.years:1,analysis\.simulation\.duration\.months:8$/,
      ),
    ).toBeInTheDocument()
  })

  it('says the net worth would not come back when nothing is saved and nothing earned', () => {
    plan.monthly = 0
    render(<SimulationSection pyramid={pyramid} />)

    expect(screen.getByText('analysis.simulation.recovery.never:50')).toBeInTheDocument()
  })

  it('shows the equity crash by account, coloured as a loss on the change only', () => {
    render(<SimulationSection pyramid={pyramid} />)
    fireEvent.click(screen.getByRole('radio', { name: 'analysis.simulation.byAccount' }))

    const pea = screen.getByText('PEA').closest('tr')!
    expect(within(pea).getAllByText(/100,000/).length).toBeGreaterThan(0)
    expect(within(pea).getByText(/^\u20ac80,000$/)).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(within(pea).getByText(/20,000/)).toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('names the goal the crash pushes back, and by how long', () => {
    render(<SimulationSection pyramid={pyramid} />)

    const apport = screen.getByText('Apport').closest('li')!
    // 20 000 lost on the PEA, rebuilt at the goal's pace of 1 000 a month.
    expect(within(apport).getByText('analysis.simulation.slip:20')).toBeInTheDocument()
    expect(within(apport).getByText(/^analysis\.simulation\.goalStatus\.slipped:/)).toBeInTheDocument()
  })

  it('says a goal already reached is due again rather than "still expected this month"', () => {
    goalsQuery.data = [goal({ currentTotal: 100000, targetAmount: 90000 })]
    render(<SimulationSection pyramid={pyramid} />)

    const apport = screen.getByText('Apport').closest('li')!
    expect(within(apport).getByText(/^analysis\.simulation\.goalStatus\.reachedAgain:/)).toBeInTheDocument()
  })

  it('says so when the scenario leaves the net worth unchanged', () => {
    // No equity: the default equity crash moves nothing.
    netWorth.value = 12000
    render(<SimulationSection pyramid={{ ...pyramid, tiers: [] }} />)

    expect(screen.getByText(/^analysis\.simulation\.unchanged:\D*12,000$/)).toBeInTheDocument()
    expect(screen.queryByText(/analysis\.simulation\.recovery/)).not.toBeInTheDocument()
  })

  it('says what each preset does in the list and once chosen', async () => {
    render(<SimulationSection pyramid={pyramid} />)

    const list = await openSelector(scenarioPicker)
    const crisis = within(list).getByRole('option', { name: /analysis\.simulation\.presets\.like2008/ })
    expect(crisis).toHaveTextContent(/shockPart\.EQUITY:[-\u2212]50%.*shockPart\.REAL_ESTATE:[-\u2212]15%.*shockPart\.CRYPTO:[-\u2212]70%/)
    fireEvent.click(crisis)

    expect(screen.getByText(/^analysis\.simulation\.applied:analysis\.simulation\.shockPart\.EQUITY:[-\u2212]50%/)).toBeInTheDocument()
  })

  it('asks for the expenses instead of showing a loss of income with no impact', async () => {
    expenses.value = null
    const configure = vi.fn()
    render(<SimulationSection pyramid={pyramid} onConfigureExpenses={configure} />)
    await choose('incomeLoss')

    expect(screen.getByText('analysis.simulation.expensesMissing')).toBeInTheDocument()
    expect(fact('after')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'analysis.simulation.configureExpenses' }))
    expect(configure).toHaveBeenCalledOnce()
  })

  it('counts the months without income in each table, last, so both read down to the total', async () => {
    render(<SimulationSection pyramid={pyramid} />)
    await choose('incomeLoss')

    const byClass = screen.getAllByRole('row').at(-1)!
    expect(byClass).toHaveTextContent('analysis.simulation.rows.incomeLoss')
    fireEvent.click(screen.getByRole('radio', { name: 'analysis.simulation.byAccount' }))
    expect(screen.getAllByRole('row').at(-1)).toHaveTextContent('analysis.simulation.rows.incomeLoss')
  })

  it('treats an explicit custom expenses of zero as stated, not missing', async () => {
    render(<SimulationSection pyramid={pyramid} />)
    await choose('custom')
    fireEvent.change(screen.getByRole('textbox', { name: /custom\.incomeLossMonths/ }), { target: { value: '3' } })
    fireEvent.change(screen.getByRole('textbox', { name: /custom\.monthlyExpenses/ }), { target: { value: '0' } })

    expect(screen.queryByText('analysis.simulation.expensesMissing')).not.toBeInTheDocument()
    // Zero expenses, whatever was detected: the months without income cost nothing.
    expect(screen.getByText(/^analysis\.simulation\.unchanged:/)).toBeInTheDocument()
  })

  it('still asks for the expenses on a custom loss of income when the field is empty and none are detected', async () => {
    expenses.value = null
    render(<SimulationSection pyramid={pyramid} />)
    await choose('custom')
    fireEvent.change(screen.getByRole('textbox', { name: /custom\.incomeLossMonths/ }), { target: { value: '3' } })

    expect(screen.getByText('analysis.simulation.expensesMissing')).toBeInTheDocument()
  })

  it('runs a custom scenario, and says under the field what is wrong rather than showing half a result', async () => {
    render(<SimulationSection pyramid={pyramid} />)
    await choose('custom')
    expect(screen.getByText('analysis.simulation.appliedNone')).toBeInTheDocument()

    fireEvent.change(shockField('EQUITY'), { target: { value: '-50' } })
    expect(fact('before')).toHaveTextContent(/112,000$/)
    expect(fact('after')).toHaveTextContent(/62,000/)

    fireEvent.change(shockField('EQUITY'), { target: { value: '-150' } })
    expect(shockField('EQUITY')).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText('analysis.simulation.custom.shockInvalid')).toBeInTheDocument()
    expect(screen.getByText('analysis.simulation.custom.invalid')).toBeInTheDocument()
    expect(fact('after')).toBeNull()
    expect(screen.queryByText('analysis.simulation.detailTitle')).not.toBeInTheDocument()
    // Only the field that is wrong says so.
    expect(shockField('CRYPTO')).not.toHaveAttribute('aria-invalid', 'true')
  })

  it('keeps a signed keypad for shocks and masks the detected amounts in privacy mode', async () => {
    useAppStore.setState({ hideAmounts: true })
    render(<SimulationSection pyramid={pyramid} />)
    await choose('custom')

    expect(shockField('EQUITY')).toHaveAttribute('inputmode', 'text')
    expect(screen.getByRole('textbox', { name: /custom\.incomeLossMonths/ })).toHaveAttribute('inputmode', 'numeric')
    // Both detected figures, the savings and the expenses, masked with their currency kept.
    const masked = escapeRegExp(AMOUNT_MASK)
    expect(screen.getAllByText(new RegExp(`^analysis\\.simulation\\.custom\\.keepHint:\\D*${masked}\\D*$`))).toHaveLength(2)
  })
})
