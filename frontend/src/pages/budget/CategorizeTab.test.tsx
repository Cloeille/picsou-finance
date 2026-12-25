import '@testing-library/jest-dom/vitest'
import { describe, it, expect, beforeEach, vi } from 'vitest'
import { act, render, screen, fireEvent, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { CategorizeTab } from './CategorizeTab'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import type { AiJobStatus } from '@/types/api'

const mocks = vi.hoisted(() => ({
  startAiMutate: vi.fn(),
  categorizeMutate: vi.fn(),
  categorizeMany: vi.fn(),
  toastError: vi.fn(),
  usePreviewRule: vi.fn(),
  invalidateQueries: vi.fn(),
  recategorizeMutate: vi.fn(),
  toastSuccess: vi.fn(),
  toastInfo: vi.fn(),
}))

vi.mock('sonner', () => ({
  toast: Object.assign((...args: unknown[]) => mocks.toastInfo(...args), {
    success: (...args: unknown[]) => mocks.toastSuccess(...args),
    error: (...args: unknown[]) => mocks.toastError(...args),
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
  useCategorizeMany: () => ({ mutateAsync: mocks.categorizeMany }),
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
  fireEvent.click(screen.getByRole('button', { name: 'budget.categorize.automate' }))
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
      </Routes>
    </MemoryRouter>,
  )
}

const BAKERY = tx({ id: 9003, date: '2026-06-18', merchantLabel: 'Boulangerie du Coin', counterparty: null, amount: -8.4 })

type ToastOptions = {
  duration: number
  cancel: { label: string; onClick: () => void }
  action: { label: string; onClick: () => void }
}

function rowOf(name: string) {
  return screen.getByText(name).closest('li') as HTMLElement
}

/** Chooses a category the way a member does: the light control first, then the Selector it mounts. */
async function file(name: string, category: string) {
  const row = rowOf(name)
  fireEvent.click(within(row).getByRole('button', { name: /budget\.operations\.categoryOf/ }))
  const trigger = within(row).getByRole('button', { name: /budget\.operations\.categoryOf/ })
  const listbox = document.getElementById(trigger.getAttribute('aria-controls') ?? '') as HTMLElement
  await act(async () => {
    fireEvent.click(within(listbox).getByRole('option', { name: category }))
  })
}

function lastFiledNotice(): [string, ToastOptions] {
  return mocks.toastSuccess.mock.calls.at(-1) as [string, ToastOptions]
}

function resetEach() {
  useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
  useAppStore.setState({ desktopMode: false, advancedMode: false })
  state.settings = { aiAvailable: false }
  state.txs = []
  state.categories = [TRANSPORT]
  state.aiData = null
  for (const mock of Object.values(mocks)) mock.mockReset()
  mocks.categorizeMany.mockResolvedValue(undefined)
}

describe('CategorizeTab — one gesture', () => {
  beforeEach(resetEach)

  it('files a row as soon as its category is chosen: it leaves, and the notice offers Undo and a rule', async () => {
    state.txs = [tx(), BAKERY]
    renderTab()
    await file('SNCF', 'Transport')

    expect(mocks.categorizeMany).toHaveBeenCalledWith([{ id: 9002, categoryId: 4 }])
    expect(screen.queryByText('SNCF')).not.toBeInTheDocument()
    expect(screen.getByText('Boulangerie du Coin')).toBeInTheDocument()

    const [message, options] = lastFiledNotice()
    expect(message).toBe('budget.operations.filed')
    expect(options.duration).toBe(10_000)
    expect(options.action.label).toBe('common.undo')
    // The rule comes after the choice, in the notice, never as a step before it.
    expect(options.cancel.label).toBe('budget.categorize.createRule')
    expect(screen.queryByRole('button', { name: 'budget.categorize.createRule' })).not.toBeInTheDocument()
  })

  it('puts the row back, with no category, when Undo is pressed', async () => {
    state.txs = [tx(), BAKERY]
    renderTab()
    await file('SNCF', 'Transport')
    const [, options] = lastFiledNotice()

    await act(async () => options.action.onClick())
    expect(mocks.categorizeMany).toHaveBeenLastCalledWith([{ id: 9002, categoryId: null }])
    expect(screen.getByText('SNCF')).toBeInTheDocument()
    expect(mocks.toastSuccess).toHaveBeenLastCalledWith('budget.operations.undone')
  })

  it('shows the row again and says so when filing fails', async () => {
    state.txs = [tx()]
    mocks.categorizeMany.mockRejectedValue(new Error('offline'))
    renderTab()
    await file('SNCF', 'Transport')

    expect(screen.getByText('SNCF')).toBeInTheDocument()
    expect(mocks.toastError).toHaveBeenCalled()
    expect(mocks.toastSuccess).not.toHaveBeenCalled()
  })

  it('hands the focus to the next row once the one filed has left', async () => {
    state.txs = [tx(), BAKERY]
    renderTab()
    await file('SNCF', 'Transport')

    // Without this the focus falls back to the page and a keyboard member starts over from the top.
    expect(document.activeElement?.closest('[data-tx]')).toHaveAttribute('data-tx', '9003')
    expect(document.activeElement).toHaveAttribute('aria-haspopup', 'listbox')
  })

  it('learns the rule offered by the notice from the words chosen, for the category just picked', async () => {
    state.txs = [tx({ merchantLabel: 'SNCF Voyageurs' })]
    mocks.usePreviewRule.mockImplementation((matchType: string, pattern: string) => {
      if (!pattern) return { data: undefined, isPending: true, isFetching: false, isError: false }
      const transactions = matchType === 'KEYWORDS_ANY'
        ? [
            { id: 9002, label: 'SNCF Voyageurs', date: '2026-06-20', amount: -68, nativeCurrency: 'EUR', currentCategoryName: 'Transport' },
            { id: 9010, label: 'Voyageurs du Monde', date: '2026-06-18', amount: -120, nativeCurrency: 'EUR', currentCategoryName: null },
          ]
        : [{ id: 9002, label: 'SNCF Voyageurs', date: '2026-06-20', amount: -68, nativeCurrency: 'EUR', currentCategoryName: 'Transport' }]
      return { data: { matchCount: transactions.length, transactions }, isPending: false, isFetching: false, isError: false }
    })
    renderTab()
    expect(mocks.usePreviewRule).not.toHaveBeenCalled()

    await file('SNCF Voyageurs', 'Transport')
    const [, options] = lastFiledNotice()
    act(() => options.cancel.onClick())

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByText('budget.categorize.ruleHint')).toBeInTheDocument()
    expect(mocks.usePreviewRule).toHaveBeenCalledWith('KEYWORDS_ALL', 'sncf voyageurs')
    fireEvent.click(within(dialog).getByRole('radio', { name: 'budget.rule.matchAny' }))
    expect(await within(dialog).findByRole('checkbox', { name: /Voyageurs du Monde/ })).toBeChecked()
    fireEvent.click(within(dialog).getByRole('button', { name: 'budget.rule.confirm' }))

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
    const [, handlers] = mocks.categorizeMutate.mock.calls[0] as [unknown, { onSuccess: () => void }]
    act(() => handlers.onSuccess())
    expect(mocks.toastSuccess).toHaveBeenLastCalledWith('budget.categorize.ruleCreated')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('never preselects a category nor tags a row with an AI suggestion', () => {
    state.txs = [tx({ aiSuggestedCategoryId: 4, aiConfidence: 92 })]
    renderTab()

    expect(within(rowOf('SNCF')).getByRole('button', { name: /budget\.operations\.categoryOf/ }))
      .toHaveTextContent('budget.categorize.selectCategory')
    expect(screen.queryByText('budget.categorize.aiSuggested')).not.toBeInTheDocument()
  })

  it('says the list is clear once nothing is left to classify', async () => {
    state.txs = [tx()]
    renderTab()
    await file('SNCF', 'Transport')

    expect(screen.getByText('budget.categorize.empty')).toBeInTheDocument()
    expect(screen.getByText('budget.categorize.emptyHint')).toBeInTheDocument()
  })

  it('offers a search only past a handful of rows', () => {
    state.txs = [tx({ id: 1 }), tx({ id: 2 }), tx({ id: 3 })]
    const { unmount } = renderTab()
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument()
    unmount()

    state.txs = [1, 2, 3, 4, 5].map((id) => tx({ id, merchantLabel: `Shop ${id}` }))
    renderTab()
    expect(screen.getByRole('searchbox')).toBeInTheDocument()
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'shop 4' } })
    expect(screen.getByText('Shop 4')).toBeInTheDocument()
    expect(screen.queryByText('Shop 2')).not.toBeInTheDocument()
  })

  it('hands the focus to the first operation left once the rule dialog closes', async () => {
    state.txs = [tx(), tx({ id: 9003, merchantLabel: 'Boulangerie', counterparty: 'BOULANGERIE' })]
    mocks.usePreviewRule.mockReturnValue({ data: undefined, isPending: true, isFetching: false, isError: false })
    renderTab()
    await file('SNCF', 'Transport')
    const [, options] = lastFiledNotice()

    // The notice's button holds the focus when it opens the dialog, then leaves with the notice.
    const notice = document.createElement('button')
    document.body.append(notice)
    notice.focus()
    act(() => options.cancel.onClick())
    notice.remove()
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'common.cancel' }))

    await waitFor(() => expect(document.activeElement?.closest('[data-tx]')).toHaveAttribute('data-tx', '9003'))
    expect(document.activeElement).toHaveAttribute('aria-haspopup', 'listbox')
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

describe('CategorizeTab — Automate menu', () => {
  beforeEach(resetEach)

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

  it('shows the progress in place of the menu, busy and unavailable, while the job is running', () => {
    state.aiData = aiJob({ running: true, processed: 3, total: 10 })
    renderTab()

    // Astryx keeps a loading button focusable and says it is busy rather than disabling it.
    const btn = screen.getByRole('button', { name: /budget\.categorize\.aiProgress/i })
    expect(btn).toHaveAttribute('aria-busy', 'true')
    expect(btn).toHaveAttribute('aria-disabled', 'true')
    expect(screen.queryByRole('button', { name: 'budget.categorize.automate' })).not.toBeInTheDocument()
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

  it('offers to enable advanced mode on Desktop when admin AI is not set up, then enables it and opens the AI section of Settings', async () => {
    renderTabWithRoutes()
    openAutomateMenu()

    const item = await screen.findByRole('menuitem', { name: /budget\.categorize\.enableAdvancedMode/ })
    expect(item).toBeInTheDocument()
    expect(item).toHaveTextContent('budget.categorize.enableAdvancedModeHint')
    expect(screen.queryByRole('menuitem', { name: 'budget.categorize.configureAi' })).not.toBeInTheDocument()

    fireEvent.click(item)

    expect(useAppStore.getState().advancedMode).toBe(true)
    expect(await screen.findByTestId('location')).toHaveTextContent('/settings?tab=ai')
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
