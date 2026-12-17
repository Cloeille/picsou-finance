import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { CashflowFlowResponse } from '@/types/api'
import { BudgetPeriodProvider } from './BudgetPeriodContext'

const LABELS: Record<string, string> = {
  'budget.flow.diagram': 'Flux du cycle',
  'budget.flow.diagramYtd': "Flux de l'année",
  'budget.flow.breakdown': 'Où part votre argent',
  'budget.period.cycle': 'Cycle',
  'budget.period.ytd': 'Année',
  'budget.flow.includeTransfers': 'Épargne et virements',
  'budget.flow.empty': 'Aucun flux à afficher sur cette période.',
  'budget.flow.inflows': 'Entrées',
  'budget.flow.outflows': 'Répartition du revenu',
  'budget.flow.node.savingsAccount': 'Épargne · {{name}}',
  'budget.flow.node.investmentAccount': 'Investissement · {{name}}',
  'budget.flow.node.withdrawalAccount': 'Retrait · {{name}}',
  'budget.flow.node.unspent': 'Non dépensé',
  'budget.flow.node.addedToBalance': 'Ajouté au solde',
  'budget.flow.node.addedToBalanceHint': 'Inclut les liquidités issues de retraits ou virements.',
  'budget.flow.node.shortfall': 'Pris sur le solde',
}

const hooks = vi.hoisted(() => ({
  useCashflowFlow: vi.fn(),
  useSpendingByCategory: vi.fn(),
  refetchFlow: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { name?: string }) =>
      (LABELS[key] ?? key).replace('{{name}}', opts?.name ?? ''),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/budget/hooks', () => ({
  useCashflowFlow: hooks.useCashflowFlow,
  useSpendingByCategory: hooks.useSpendingByCategory,
}))

vi.stubGlobal(
  'ResizeObserver',
  class {
    private readonly report: ResizeObserverCallback
    constructor(report: ResizeObserverCallback) {
      this.report = report
    }
    observe() {
      this.report([{ contentRect: { width: 960 } } as ResizeObserverEntry], this as never)
    }
    // The Astryx period choice observes its items too.
    unobserve() {}
    disconnect() {}
  },
)

const { SpendingSection } = await import('./SpendingSection')

function renderPage() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={['/budget']}>
        <BudgetPeriodProvider>
          <SpendingSection />
        </BudgetPeriodProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function setFlowData(data: CashflowFlowResponse) {
  hooks.useCashflowFlow.mockReturnValue({
    data,
    isLoading: false,
    isError: false,
    refetch: hooks.refetchFlow,
  })
}

const MULTI_LIVRET_FLOW: CashflowFlowResponse = {
  period: 'CYCLE',
  from: '2026-01-01',
  to: '2026-01-31',
  income: 2400,
  expense: 2550.25,
  net: -150.25,
  saved: 800,
  withdrawn: 1500,
  transferredOut: 0,
  transferredIn: 0,
  nodes: [
    { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
    { key: 'acct:10', label: 'LDDS', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
    { key: '__hub__', label: null, color: null, type: 'HUB' },
    { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
    { key: 'acct:11', label: 'LEP', color: '#22c55e', type: 'SAVINGS', assetClass: 'SAVINGS' },
    { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
  ],
  links: [
    { source: 0, target: 2, value: 2400 },
    { source: 1, target: 2, value: 1500 },
    { source: 2, target: 3, value: 2550.25 },
    { source: 2, target: 4, value: 800 },
    { source: 2, target: 5, value: 549.75 },
  ],
}

const NO_TRANSFERS_FLOW: CashflowFlowResponse = {
  period: 'CYCLE',
  from: '2026-01-01',
  to: '2026-01-31',
  income: 2000,
  expense: 1500,
  net: 500,
  saved: 0,
  withdrawn: 0,
  transferredOut: 0,
  transferredIn: 0,
  nodes: [
    { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
    { key: '__hub__', label: null, color: null, type: 'HUB' },
    { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
    { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
  ],
  links: [
    { source: 0, target: 1, value: 2000 },
    { source: 1, target: 2, value: 1500 },
    { source: 1, target: 3, value: 500 },
  ],
}

const TRANSFERS_ONLY_FLOW: CashflowFlowResponse = {
  period: 'CYCLE',
  from: '2026-01-01',
  to: '2026-01-31',
  income: 0,
  expense: 0,
  net: 0,
  saved: 1000,
  withdrawn: 1000,
  transferredOut: 0,
  transferredIn: 0,
  nodes: [
    { key: 'acct:10', label: 'LDDS', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
    { key: '__hub__', label: null, color: null, type: 'HUB' },
    { key: 'acct:11', label: 'LEP', color: '#22c55e', type: 'SAVINGS', assetClass: 'SAVINGS' },
  ],
  links: [
    { source: 0, target: 1, value: 1000 },
    { source: 1, target: 2, value: 1000 },
  ],
}

describe('SpendingSection savings and transfers toggle', () => {
  beforeEach(() => {
    window.sessionStorage.clear()
    hooks.useCashflowFlow.mockReset()
    hooks.refetchFlow.mockReset()
    hooks.useSpendingByCategory.mockReturnValue({
      data: { period: 'CYCLE', from: '2026-01-01', to: '2026-01-31', totalExpense: 0, categories: [] },
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
  })

  it('hides the switch when the period has no savings or transfer movements', () => {
    setFlowData(NO_TRANSFERS_FLOW)
    renderPage()

    expect(screen.queryByRole('switch', { name: 'Épargne et virements' })).not.toBeInTheDocument()
  })

  it('toggles between the full flow and budget-only projection without refetching', () => {
    setFlowData(MULTI_LIVRET_FLOW)
    const { container } = renderPage()

    const toggle = screen.getByRole('switch', { name: 'Épargne et virements' })
    expect(toggle).toHaveAttribute('aria-checked', 'true')
    expect(container.querySelector('.sr-only table')?.textContent).toContain('Ajouté au solde')
    expect(container.querySelector('.sr-only table')?.textContent).toContain('Retrait · LDDS')
    expect(container.querySelector('.sr-only table')?.textContent).toContain('Épargne · LEP')

    fireEvent.click(toggle)

    expect(toggle).toHaveAttribute('aria-checked', 'false')
    const tableText = container.querySelector('.sr-only table')?.textContent ?? ''
    expect(tableText).toContain('Pris sur le solde')
    expect(tableText).not.toContain('Ajouté au solde')
    expect(tableText).not.toContain('Retrait · LDDS')
    expect(tableText).not.toContain('Épargne · LEP')

    // Client-side projection only: no refetch and query parameters stay untouched.
    expect(hooks.refetchFlow).not.toHaveBeenCalled()
    for (const call of hooks.useCashflowFlow.mock.calls) {
      expect(call).toEqual(['CYCLE', undefined])
    }
  })

  it('keeps the switch visible on a transfers-only period so the user can turn it back on', () => {
    setFlowData(TRANSFERS_ONLY_FLOW)
    const { container } = renderPage()

    const toggle = screen.getByRole('switch', { name: 'Épargne et virements' })
    expect(toggle).toHaveAttribute('aria-checked', 'true')
    expect(container.querySelector('svg')).not.toBeNull()

    fireEvent.click(toggle)

    expect(toggle).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByText('Aucun flux à afficher sur cette période.')).toBeInTheDocument()
    expect(screen.getByRole('switch', { name: 'Épargne et virements' })).toBeInTheDocument()

    fireEvent.click(toggle)

    expect(toggle).toHaveAttribute('aria-checked', 'true')
    expect(screen.queryByText('Aucun flux à afficher sur cette période.')).not.toBeInTheDocument()
    expect(container.querySelector('svg')).not.toBeNull()
  })
})

describe('SpendingSection on the month tab', () => {
  beforeEach(() => {
    window.sessionStorage.clear()
    hooks.useCashflowFlow.mockReset()
    hooks.useSpendingByCategory.mockReturnValue({
      data: { period: 'CYCLE', from: '2026-01-01', to: '2026-01-31', totalExpense: 0, categories: [] },
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
    setFlowData(NO_TRANSFERS_FLOW)
  })

  it('lists where the money goes before the flow diagram', () => {
    renderPage()

    const list = screen.getByText('Où part votre argent')
    const diagram = screen.getByText('Flux du cycle')
    expect(list.compareDocumentPosition(diagram) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    // An empty month keeps the card, and with it the period choice.
    expect(screen.getByText('budget.flow.breakdownEmpty')).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'Année' })).toBeInTheDocument()
  })

  it('switches to the year to date without moving the cycle chosen above', async () => {
    // The navigator above the recap owns the anchor; this choice must leave it where it is.
    window.sessionStorage.setItem('picsou_budget_anchor', '2025-11-20')
    renderPage()

    fireEvent.click(screen.getByRole('radio', { name: 'Année' }))

    expect(await screen.findByText("Flux de l'année")).toBeInTheDocument()
    expect(hooks.useCashflowFlow).toHaveBeenLastCalledWith('YTD', '2025-11-20')
    expect(hooks.useSpendingByCategory).toHaveBeenLastCalledWith('YTD', '2025-11-20')
    expect(window.sessionStorage.getItem('picsou_budget_anchor')).toBe('2025-11-20')
  })
})
