import '@testing-library/jest-dom/vitest'
import { describe, it, expect, beforeEach, vi } from 'vitest'
import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { CategorizeTab } from './CategorizeTab'
import { chooseSelectOption } from '@/test/radix-select'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import type { AiJobStatus } from '@/types/api'

const mocks = vi.hoisted(() => ({
  startAiMutate: vi.fn(),
  categorizeMutate: vi.fn(),
  usePreviewRule: vi.fn(),
  invalidateQueries: vi.fn(),
  recategorizeMutate: vi.fn(),
  toastSuccess: vi.fn(),
  toastInfo: vi.fn(),
}))

vi.mock('sonner', () => ({
  toast: Object.assign((...args: unknown[]) => mocks.toastInfo(...args), {
    success: (...args: unknown[]) => mocks.toastSuccess(...args),
    error: vi.fn(),
  }),
}))

const state = vi.hoisted(() => ({
  settings: { aiAvailable: false } as { aiAvailable: boolean },
  txs: [] as unknown[],
  categories: [] as unknown[],
  aiData: null as AiJobStatus | null,
}))

vi.mock('@tanstack/react-query', () => ({
  useQueryClient: () => ({ invalidateQueries: mocks.invalidateQueries }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value}</span>,
}))

vi.mock('@/features/budget/hooks', () => ({
  useUncategorized: () => ({ data: state.txs, isLoading: false, isError: false, refetch: vi.fn() }),
  useCategories: () => ({ data: state.categories }),
  useBudgetSettings: () => ({ data: state.settings }),
  useRecategorize: () => ({ mutate: mocks.recategorizeMutate, isPending: false }),
  useCategorizeAiStatus: () => ({ data: state.aiData }),
  useStartCategorizeAi: () => ({ mutate: mocks.startAiMutate, isPending: false }),
  useCategorize: () => ({ mutate: mocks.categorizeMutate, isPending: false }),
  usePreviewRule: (...args: unknown[]) => mocks.usePreviewRule(...args),
  useMerchantLogoUrl: () => () => null,
}))

const TRANSPORT = {
  id: 4, name: 'Transport', kind: 'EXPENSE', color: null, icon: null,
  isDefault: true, archived: false, sortOrder: 3, parentId: null,
}

function tx(overrides: Record<string, unknown> = {}) {
  return {
    id: 9002, date: '2026-06-20', description: 'SNCF VOYAGEURS', amount: -68, type: null,
    category: null, nativeCurrency: 'EUR', createdAt: '2026-06-20', isManual: false,
    txType: 'WITHDRAWAL', ticker: null, quantity: null, pricePerUnit: null,
    categoryId: null, categoryName: null, counterparty: 'SNCF VOYAGEURS',
    merchantLabel: 'SNCF', merchantBrandId: null,
    aiSuggestedCategoryId: null, aiConfidence: null,
    ...overrides,
  }
}

function aiJob(overrides: Partial<AiJobStatus> = {}): AiJobStatus {
  return {
    running: false, processed: 0, total: 0,
    applied: 0, suggested: 0, done: false, error: null,
    ...overrides,
  }
}

function openAutomateMenu() {
  fireEvent.pointerDown(screen.getByRole('button', { name: 'budget.categorize.automate' }), {
    button: 0,
    ctrlKey: false,
  })
}

function LocationProbe() {
  const { pathname, search, hash } = useLocation()
  return <div data-testid="location">{`${pathname}${search}${hash}`}</div>
}

function renderTab() {
  return render(
    <MemoryRouter>
      <CategorizeTab />
    </MemoryRouter>,
  )
}

function renderTabWithRoutes() {
  return render(
    <MemoryRouter initialEntries={['/budget/transactions?show=toReview']}>
      <Routes>
        <Route path="/budget/transactions" element={<CategorizeTab />} />
        <Route path="/settings" element={<LocationProbe />} />
        <Route path="/admin" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('CategorizeTab — AI suggestions', () => {
  beforeEach(() => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    state.settings = { aiAvailable: false }
    state.txs = []
    state.categories = [TRANSPORT]
    state.aiData = null
    mocks.startAiMutate.mockReset()
    mocks.invalidateQueries.mockReset()
  })

  it('leaves rows clean without AI suggestion tags even when a suggestion exists', () => {
    state.txs = [tx({ aiSuggestedCategoryId: 4, aiConfidence: 92 })]
    renderTab()

    expect(screen.getByRole('combobox')).toHaveAttribute('data-value', '')
    expect(screen.queryByText('budget.categorize.aiSuggested')).not.toBeInTheDocument()
  })

  it('does not preselect or show a chip when there is no suggestion', () => {
    state.txs = [tx()]
    renderTab()

    expect(screen.getByRole('combobox')).toHaveAttribute('data-value', '')
    expect(screen.queryByText('budget.categorize.aiSuggested')).not.toBeInTheDocument()
  })

  // There used to be a member switch on top of the provider: configuring an AI was not enough,
  // and the menu offered nothing until a second setting elsewhere was turned on.
  it('offers "Categorize with AI" as soon as a provider is configured, with no switch to turn on', async () => {
    state.txs = [tx()]
    useAppStore.setState({ desktopMode: false, advancedMode: true })

    const { rerender } = renderTab()
    openAutomateMenu()
    expect(await screen.findByRole('menuitem', { name: 'budget.categorize.recategorize' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'budget.categorize.categorizeAi' })).not.toBeInTheDocument()
    // No provider: Configure AI instead of a run action that could only abstain.
    expect(screen.getByRole('menuitem', { name: 'budget.categorize.configureAi' })).toBeInTheDocument()

    state.settings = { aiAvailable: true }
    rerender(<MemoryRouter><CategorizeTab /></MemoryRouter>)
    expect(await screen.findByRole('menuitem', { name: 'budget.categorize.categorizeAi' })).toBeInTheDocument()
  })

  // A run that categorizes nothing changed nothing on screen, so the click looked dead.
  it('says what Recategorize did, including when no rule matched', async () => {
    state.txs = [tx()]
    renderTab()
    openAutomateMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'budget.categorize.recategorize' }))

    const [, options] = mocks.recategorizeMutate.mock.calls.at(-1) as [unknown, { onSuccess: (r: { categorized: number }) => void }]
    options.onSuccess({ categorized: 0 })
    expect(mocks.toastInfo).toHaveBeenCalledWith('budget.categorize.recategorizedNone')
    options.onSuccess({ categorized: 3 })
    expect(mocks.toastSuccess).toHaveBeenCalledWith('budget.categorize.recategorized')
  })

  it('cleans raw English Trade Republic titles and strips UUIDs/IBANs in French', () => {
    state.txs = [
      tx({ id: 1, merchantLabel: 'Incoming Transfer From De Montclair (fr76000000000000000000000000)', amount: 200 }),
      tx({ id: 2, merchantLabel: 'Outgoing Transfer For Camille De Montclair', amount: -28.67 }),
      tx({ id: 3, merchantLabel: 'Interest Payment For Payout Collection 00000000-0000-7000-8000-000000000001', amount: 0.2 }),
      tx({ id: 4, merchantLabel: '00000000-0000-4000-8000-000000000002', amount: -222.25 }),
    ]
    renderTab()

    expect(screen.getByText('Virement entrant de De Montclair')).toBeInTheDocument()
    expect(screen.getByText('Virement sortant vers Camille De Montclair')).toBeInTheDocument()
    expect(screen.getByText("Versement d'intérêts")).toBeInTheDocument()
    expect(screen.getByText('Opération sans libellé')).toBeInTheDocument()
  })
})

describe('CategorizeTab — AI progress + resume', () => {
  beforeEach(() => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    state.settings = { aiAvailable: true }
    state.txs = []
    state.categories = []
    state.aiData = null
    mocks.startAiMutate.mockReset()
    mocks.invalidateQueries.mockReset()
  })

  it('shows the progress label and disables the button while the job is running', () => {
    state.aiData = aiJob({ running: true, processed: 3, total: 10 })
    renderTab()

    const btn = screen.getByRole('button', { name: /budget\.categorize\.aiProgress/i })
    expect(btn).toBeDisabled()
  })

  it('calls startAi.mutate when the AI menu action is clicked (not running)', async () => {
    state.aiData = aiJob({ running: false })
    renderTab()

    openAutomateMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'budget.categorize.categorizeAi' }))
    expect(mocks.startAiMutate).toHaveBeenCalledTimes(1)
  })

  it('invalidates budget + dashboard queries when the job transitions from running to done', async () => {
    state.aiData = aiJob({ running: true, processed: 5, total: 5 })
    const { rerender } = renderTab()

    state.aiData = aiJob({ running: false, processed: 5, total: 5, applied: 3, suggested: 2, done: true })
    rerender(<MemoryRouter><CategorizeTab /></MemoryRouter>)

    await waitFor(() => {
      expect(mocks.invalidateQueries).toHaveBeenCalledWith({ queryKey: ['budget'] })
      expect(mocks.invalidateQueries).toHaveBeenCalledWith({ queryKey: ['dashboard'] })
    })
    expect(screen.queryByText('budget.categorize.aiDone')).not.toBeInTheDocument()
  })
})

describe('CategorizeTab — Desktop advanced mode prompt', () => {
  beforeEach(() => {
    useAuthStore.setState({
      user: { username: 'camille', role: 'ADMIN', memberId: 1, displayName: 'Camille' },
      isAuthenticated: true,
    })
    useAppStore.setState({ desktopMode: true, advancedMode: false })
    state.settings = { aiAvailable: false }
    state.txs = [tx()]
    state.categories = [TRANSPORT]
    state.aiData = null
  })

  it('offers to enable advanced mode on Desktop when admin AI is not set up, then enables it and navigates to /admin?tab=ai', async () => {
    renderTabWithRoutes()
    openAutomateMenu()

    const item = await screen.findByRole('menuitem', { name: /budget\.categorize\.enableAdvancedMode/ })
    expect(item).toBeInTheDocument()
    expect(item).toHaveTextContent('budget.categorize.enableAdvancedModeHint')
    expect(screen.queryByRole('menuitem', { name: 'budget.categorize.configureAi' })).not.toBeInTheDocument()

    fireEvent.click(item)

    expect(useAppStore.getState().advancedMode).toBe(true)
    expect(await screen.findByTestId('location')).toHaveTextContent('/admin?tab=ai')
  })

  it('offers the AI action instead of the advanced mode prompt once a provider is set up', async () => {
    state.settings = { aiAvailable: true }
    renderTab()
    openAutomateMenu()

    expect(await screen.findByRole('menuitem', { name: 'budget.categorize.categorizeAi' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /budget\.categorize\.enableAdvancedMode/ })).not.toBeInTheDocument()
  })

  it('shows Configure AI instead of the advanced mode prompt when advanced mode is on', async () => {
    useAppStore.setState({ desktopMode: true, advancedMode: true })
    renderTab()
    openAutomateMenu()

    expect(await screen.findByRole('menuitem', { name: 'budget.categorize.configureAi' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /budget\.categorize\.enableAdvancedMode/ })).not.toBeInTheDocument()
  })

  it('hides the advanced mode prompt for non-admin members', async () => {
    useAuthStore.setState({
      user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' },
      isAuthenticated: true,
    })
    renderTab()
    openAutomateMenu()

    expect(await screen.findByRole('menuitem', { name: 'budget.categorize.recategorize' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /budget\.categorize\.enableAdvancedMode/ })).not.toBeInTheDocument()
  })
})

describe('CategorizeTab — Manage rules shortcut', () => {
  beforeEach(() => {
    useAuthStore.setState({
      user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' },
      isAuthenticated: true,
    })
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    state.settings = { aiAvailable: false }
    state.txs = [tx()]
    state.categories = [TRANSPORT]
    state.aiData = null
  })

  it('places Manage rules right after Recategorize for every member and opens the rules in the Budget section of Settings', async () => {
    renderTabWithRoutes()
    openAutomateMenu()

    const items = await screen.findAllByRole('menuitem')
    expect(items.map((el) => el.textContent)).toEqual([
      'budget.categorize.recategorize',
      'budget.categorize.manageRules',
    ])

    fireEvent.click(screen.getByRole('menuitem', { name: 'budget.categorize.manageRules' }))

    expect(await screen.findByTestId('location')).toHaveTextContent('/settings?tab=budget#rules')
  })
})

describe('CategorizeTab — RuleWordPicker integration', () => {
  beforeEach(() => {
    useAuthStore.setState({
      user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' },
      isAuthenticated: true,
    })
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    state.settings = { aiAvailable: false }
    state.txs = [tx({ id: 9002, merchantLabel: 'SNCF Voyageurs' })]
    state.categories = [TRANSPORT]
    state.aiData = null
    mocks.categorizeMutate.mockReset()
    mocks.usePreviewRule.mockReset()
  })

  it('mounts RuleWordPicker only when open and submits only the matching preview ids on assign', async () => {
    mocks.usePreviewRule.mockImplementation((matchType: string, pattern: string) => {
      if (!pattern) return { data: undefined, isPending: true, isFetching: false, isError: false }
      const transactions =
        matchType === 'KEYWORDS_ANY' && pattern === 'sncf voyageurs'
          ? [
              { id: 9002, label: 'SNCF Voyageurs', date: '2026-06-20', amount: -68, currentCategoryName: null },
              { id: 9010, label: 'Voyageurs du Monde', date: '2026-06-18', amount: -120, currentCategoryName: null },
            ]
          : [{ id: 9002, label: 'SNCF Voyageurs', date: '2026-06-20', amount: -68, currentCategoryName: null }]
      return {
        data: { matchCount: transactions.length, transactions },
        isPending: false,
        isFetching: false,
        isError: false,
      }
    })

    renderTab()
    expect(mocks.usePreviewRule).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'budget.categorize.createRule' }))
    expect(mocks.usePreviewRule).toHaveBeenCalledWith('KEYWORDS_ALL', 'sncf voyageurs')

    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.matchAny' }))
    expect(await screen.findByText('Voyageurs du Monde')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.createRule' }))

    chooseSelectOption(screen.getByRole('combobox', { name: 'budget.categorize.selectCategory' }), 'Transport')
    fireEvent.click(screen.getByRole('button', { name: 'budget.categorize.assign' }))

    expect(mocks.categorizeMutate).toHaveBeenCalledWith(
      {
        id: 9002,
        data: {
          categoryId: 4,
          createRule: true,
          rulePattern: 'sncf voyageurs',
          ruleMatchType: 'KEYWORDS_ANY',
          applyToTransactionIds: [9002, 9010],
        },
      },
      expect.any(Object),
    )
  })

  it('truncates long rule patterns inside the active-rule badge without hiding the match count', async () => {
    const longLabel = 'Very Long Synthetic Merchant Statement Reference Number Alpha Beta Gamma Delta'
    state.txs = [tx({ id: 9003, merchantLabel: longLabel })]
    mocks.usePreviewRule.mockReturnValue({
      data: {
        matchCount: 2,
        transactions: [
          { id: 9003, label: longLabel, date: '2026-06-20', amount: -50, currentCategoryName: null },
          { id: 9004, label: longLabel, date: '2026-05-20', amount: -50, currentCategoryName: null },
        ],
      },
      isPending: false,
      isFetching: false,
      isError: false,
    })

    renderTab()
    fireEvent.click(screen.getByRole('button', { name: 'budget.categorize.createRule' }))
    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.createRule' }))

    const badge = (await screen.findByText('budget.rule.ruleActive')).closest('[data-slot="badge"]')
    expect(badge).not.toBeNull()
    expect(badge).toHaveClass('max-w-full', 'min-w-0', 'shrink')
    expect(screen.getByText('budget.rule.ruleActive')).toHaveClass('truncate')
    expect(screen.getByText('(+2)')).toHaveClass('shrink-0')
  })

  it('attaches a single window resize listener regardless of row count and scopes hoisted rule picker per row', async () => {
    const addSpy = vi.spyOn(window, 'addEventListener')
    state.txs = [
      tx({ id: 9101, merchantLabel: 'Alpha Bakery' }),
      tx({ id: 9102, merchantLabel: 'Beta Cinema' }),
      tx({ id: 9103, merchantLabel: 'Gamma Transit' }),
      tx({ id: 9104, merchantLabel: 'Delta Market' }),
      tx({ id: 9105, merchantLabel: 'Epsilon Books' }),
    ]
    mocks.usePreviewRule.mockReturnValue({
      data: { matchCount: 0, transactions: [] },
      isPending: false,
      isFetching: false,
      isError: false,
    })

    try {
      renderTab()
      const resizeAdds = addSpy.mock.calls.filter(([event]) => event === 'resize')
      expect(resizeAdds).toHaveLength(1)

      // Open rule picker specifically for row 2 ("Beta Cinema") and confirm.
      const ruleButtons = screen.getAllByRole('button', { name: 'budget.categorize.createRule' })
      fireEvent.click(ruleButtons[1])
      expect(mocks.usePreviewRule).toHaveBeenCalledWith('KEYWORDS_ALL', 'beta cinema')
      fireEvent.click(screen.getByRole('button', { name: 'budget.rule.createRule' }))

      // Only row 2 gets the active-rule badge; other rows stay untouched.
      expect(await screen.findAllByText('budget.rule.ruleActive')).toHaveLength(1)
    } finally {
      addSpy.mockRestore()
    }
  })
})
