import '@testing-library/jest-dom/vitest'
import { act } from 'react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import type { BudgetSettings, CategorizationRule, Category } from '@/types/api'
import { ManageTab } from './ManageTab'

const mocks = vi.hoisted(() => ({
  updateSettings: { mutate: vi.fn(), isPending: false },
  createRule: { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false, error: null as unknown },
  updateRule: { mutate: vi.fn(), isPending: false, error: null as unknown },
  deleteRule: { mutateAsync: vi.fn(), isPending: false },
  createCategory: { mutate: vi.fn(), isPending: false, error: null as unknown },
  updateCategory: { mutate: vi.fn(), isPending: false, error: null as unknown },
  archive: { mutateAsync: vi.fn(), isPending: false },
  unarchive: { mutateAsync: vi.fn(), isPending: false },
  toast: { success: vi.fn(), error: vi.fn() },
}))

const state = vi.hoisted(() => ({
  rules: [] as CategorizationRule[],
  categories: [] as Category[],
  settings: undefined as BudgetSettings | undefined,
  settingsLoading: false,
}))

// Each key shows what it was given, so a test reads which names and counts reached the sentence.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}(${Object.values(opts).map(String).join('|')})` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('sonner', () => ({ toast: mocks.toast }))
vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => ({ data: state.settings, isLoading: state.settingsLoading, isError: false, refetch: vi.fn() }),
  useUpdateBudgetSettings: () => mocks.updateSettings,
  useCategories: () => ({ data: state.categories, isLoading: false, isError: false, refetch: vi.fn() }),
  useCreateCategory: () => mocks.createCategory,
  useUpdateCategory: () => mocks.updateCategory,
  useArchiveCategory: () => mocks.archive,
  useUnarchiveCategory: () => mocks.unarchive,
  useRules: () => ({ data: state.rules, isLoading: false, isError: false, refetch: vi.fn() }),
  useCreateRule: () => mocks.createRule,
  useUpdateRule: () => mocks.updateRule,
  useDeleteRule: () => mocks.deleteRule,
}))

const category = (over: Partial<Category> & Pick<Category, 'id' | 'name'>): Category => ({
  kind: 'EXPENSE', color: '#22c55e', icon: null, isDefault: true, archived: false, sortOrder: over.id, parentId: null, ...over,
})

const GROCERIES = category({ id: 2, name: 'Groceries' })
const BAKERY = category({ id: 3, name: 'Bakery', parentId: 2 })
const TRANSPORT = category({ id: 4, name: 'Transport', sortOrder: 1 })
const SALARY = category({ id: 6, name: 'Salary', kind: 'INCOME' })
const OLD_HOBBY = category({ id: 9, name: 'Old hobby', archived: true })

const SAMPLE_RULE: CategorizationRule = {
  id: 17, matchType: 'COUNTERPARTY', pattern: 'ACME MARKET', categoryId: 2, categoryName: 'Groceries', priority: 3, source: 'USER',
}

const SETTINGS: BudgetSettings = {
  cycleStartDay: 5,
  logoFetchEnabled: false,
  aiAvailable: true,
  aiMode: 'AUTO_HIGH_CONFIDENCE',
  aiConfidenceThreshold: 80,
  currentCycleStart: '2026-12-05',
  currentCycleEnd: '2027-01-04',
}

beforeAll(() => {
  // jsdom has no matchMedia, which Astryx asks to choose between a menu and a bottom sheet.
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
  // The kind's SegmentedControl measures its items to place the selection.
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver
})

beforeEach(() => {
  useAuthStore.setState({ user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' }, isAuthenticated: true })
  useAppStore.setState({ desktopMode: false, advancedMode: false, dateFormat: 'iso' })
  state.rules = [SAMPLE_RULE]
  state.categories = [GROCERIES, BAKERY, TRANSPORT, SALARY]
  state.settings = SETTINGS
  state.settingsLoading = false
  mocks.updateSettings = { mutate: vi.fn(), isPending: false }
  mocks.createRule = { mutate: vi.fn(), mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false, error: null }
  mocks.updateRule = { mutate: vi.fn(), isPending: false, error: null }
  mocks.deleteRule = { mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false }
  mocks.createCategory = { mutate: vi.fn(), isPending: false, error: null }
  mocks.updateCategory = { mutate: vi.fn(), isPending: false, error: null }
  mocks.archive = { mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false }
  mocks.unarchive = { mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false }
  mocks.toast.success.mockReset()
  mocks.toast.error.mockReset()
  Element.prototype.scrollIntoView = vi.fn()
})

function renderTab(initialEntry = '/settings?tab=budget') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <ManageTab />
    </MemoryRouter>,
  )
}

async function chooseAction(name: string, action: string) {
  const trigger = screen.getByRole('button', { name: `common.actionsFor(${name})` })
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false })
  fireEvent.click(trigger)
  fireEvent.click(await screen.findByRole('menuitem', { name: action }))
}

const submit = (label: string) => fireEvent.click(screen.getByRole('button', { name: label }))

describe('ManageTab, budget preferences', () => {
  it('names the budget month under way beside the pay day, and saves a new day with the rest kept', async () => {
    renderTab()
    expect(screen.getByText('budget.settings.cycleDescription(05-12-2026|04-01-2027)')).toBeInTheDocument()

    await chooseSelectorOption(() => screen.getByRole('combobox', { name: /budget\.settings\.cycleTitle/ }), '25')
    expect(mocks.updateSettings.mutate).toHaveBeenCalledWith(
      { cycleStartDay: 25, logoFetchEnabled: false, aiMode: 'AUTO_HIGH_CONFIDENCE', aiConfidenceThreshold: 80 },
      expect.anything(),
    )
  })

  it('turns the logos on while keeping the other preferences, the switch described by its hint', () => {
    renderTab()
    const toggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(toggle).not.toBeChecked()
    expect(toggle).toHaveAccessibleDescription('budget.settings.logoHint')

    fireEvent.click(toggle)
    expect(mocks.updateSettings.mutate).toHaveBeenCalledWith(
      { cycleStartDay: 5, logoFetchEnabled: true, aiMode: 'AUTO_HIGH_CONFIDENCE', aiConfidenceThreshold: 80 },
      expect.anything(),
    )
  })

  // Each save sends every preference: a second one sent before the first lands could undo it.
  it('holds the controls while a save is under way, and says so when one is refused', () => {
    mocks.updateSettings.isPending = true
    const { unmount } = renderTab()
    const pending = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    // Astryx keeps a held switch focusable, marked rather than disabled.
    expect(pending).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(pending)
    expect(mocks.updateSettings.mutate).not.toHaveBeenCalled()
    unmount()

    mocks.updateSettings.isPending = false
    mocks.updateSettings.mutate.mockImplementation((_data, opts?: { onError?: (e: Error) => void }) => opts?.onError?.(new Error('refused')))
    renderTab()
    fireEvent.click(screen.getByRole('switch', { name: 'budget.settings.logoTitle' }))
    expect(mocks.toast.error).toHaveBeenCalledTimes(1)
  })

  // A second, per-member AI switch used to have to be turned on before "Automate" offered anything.
  it('has no AI switch, and explains each AI behaviour in its menu', async () => {
    renderTab()
    expect(screen.getAllByRole('switch')).toHaveLength(1)
    expect(screen.getByText('budget.settings.aiAvailableHint')).toBeInTheDocument()

    const list = within(await openSelector(() => screen.getByRole('combobox', { name: /budget\.settings\.aiModeLabel/ })))
    expect(list.getByRole('option', { name: /budget\.settings\.aiModeOption\.SUGGEST/ })).toHaveTextContent('budget.settings.aiModeHint.SUGGEST')
    expect(list.getByRole('option', { name: /budget\.settings\.aiModeOption\.AUTO_ALL/ })).toHaveTextContent('budget.settings.aiModeHint.AUTO_ALL')
  })

  it('offers the confidence threshold when the AI applies what it is sure of, and saves it on release', () => {
    renderTab()
    const slider = screen.getByRole('slider', { name: /budget\.settings\.aiThresholdLabel/ })
    expect(slider).toHaveAttribute('aria-valuenow', '80')
    fireEvent.keyDown(slider, { key: 'ArrowRight' })
    fireEvent.keyUp(slider, { key: 'ArrowRight' })
    expect(mocks.updateSettings.mutate).toHaveBeenCalledWith(
      expect.objectContaining({ aiMode: 'AUTO_HIGH_CONFIDENCE', aiConfidenceThreshold: 85 }),
      expect.anything(),
    )
  })

  it('leaves the threshold out when the AI only suggests', () => {
    state.settings = { ...SETTINGS, aiMode: 'SUGGEST' }
    renderTab()
    expect(screen.queryByRole('slider')).toBeNull()
  })

  it('points an admin at the AI configuration when no provider is set, and tells a member to ask', () => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    state.settings = { ...SETTINGS, aiAvailable: false }
    const { unmount } = renderTab()
    expect(screen.getByText('budget.settings.aiMissingAdmin')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'budget.categorize.configureAi' })).toBeInTheDocument()
    expect(screen.queryByRole('combobox', { name: /budget\.settings\.aiModeLabel/ })).toBeNull()
    unmount()

    useAuthStore.setState({ user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' }, isAuthenticated: true })
    renderTab()
    expect(screen.getByText('budget.settings.aiMissingMember')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'budget.categorize.configureAi' })).toBeNull()
  })
})

describe('ManageTab, categorization rules', () => {
  it('shows a rule written in capitals as a name, with how it matches and its category', () => {
    renderTab()
    expect(screen.getByText('Acme market')).toBeInTheDocument()
    expect(screen.queryByText('ACME MARKET')).toBeNull()
    expect(screen.getByText('budget.rule.match.counterparty · Groceries')).toBeInTheDocument()
    expect(screen.getByText('budget.rule.summary(1)')).toBeInTheDocument()
  })

  it('names each missing field under it rather than greying out the button', () => {
    renderTab()
    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.add' }))
    submit('budget.rule.confirm')
    expect(mocks.createRule.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.rule.patternRequired')).toBeInTheDocument()
    expect(screen.getByText('budget.rule.categoryRequired')).toBeInTheDocument()
  })

  it('creates a rule on a keyword, each criterion explained, the multi-word ones left to the review', async () => {
    renderTab()
    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.add' }))
    const dialog = within(screen.getByRole('dialog'))
    expect(dialog.getAllByRole('radio')).toHaveLength(2)
    expect(dialog.getByText('budget.rule.matchHint.keyword')).toBeInTheDocument()

    fireEvent.change(dialog.getByLabelText(/^budget\.rule\.pattern/), { target: { value: '  Netflix  ' } })
    fireEvent.click(dialog.getByRole('radio', { name: /budget\.rule\.match\.keyword/ }))
    await chooseSelectorOption(() => dialog.getByRole('button', { name: /budget\.rule\.category/ }), /^Transport/)
    submit('budget.rule.confirm')
    expect(mocks.createRule.mutate).toHaveBeenCalledWith({ matchType: 'KEYWORD', pattern: 'Netflix', categoryId: 4 }, expect.anything())
  })

  it('edits a rule from its menu, starting from the text as saved', async () => {
    renderTab()
    await chooseAction('Acme market', 'common.edit')
    const dialog = within(await screen.findByRole('dialog'))
    expect(dialog.getByRole('heading', { name: 'budget.rule.edit' })).toBeInTheDocument()
    const pattern = dialog.getByLabelText(/^budget\.rule\.pattern/)
    expect(pattern).toHaveValue('ACME MARKET')
    expect(dialog.getByRole('radio', { name: /budget\.rule\.match\.counterparty/ })).toBeChecked()

    fireEvent.change(pattern, { target: { value: 'ALPHA TRANSIT' } })
    await chooseSelectorOption(() => dialog.getByRole('button', { name: /budget\.rule\.category/ }), /^Transport/)
    submit('common.save')
    expect(mocks.updateRule.mutate).toHaveBeenCalledWith(
      { id: 17, data: { matchType: 'COUNTERPARTY', pattern: 'ALPHA TRANSIT', categoryId: 4 } },
      expect.objectContaining({ onSuccess: expect.any(Function) }),
    )
  })

  it('keeps the criterion of a multi-word rule, and the archived category it files into', async () => {
    state.categories = [GROCERIES, TRANSPORT, OLD_HOBBY]
    state.rules = [{ ...SAMPLE_RULE, id: 42, matchType: 'KEYWORDS_ALL', pattern: 'METRO PASS', categoryId: 9, categoryName: 'Old hobby', source: 'AUTO' }]
    renderTab()
    await chooseAction('Metro pass', 'common.edit')
    const dialog = within(await screen.findByRole('dialog'))
    expect(dialog.getAllByRole('radio')).toHaveLength(3)
    expect(dialog.getByRole('radio', { name: /budget\.rule\.match\.keywords_all/ })).toBeChecked()
    expect(dialog.getByRole('button', { name: /budget\.rule\.category/ })).toHaveTextContent('Old hobby')
  })

  it('deletes at once and offers to undo, which writes the rule again with its priority', async () => {
    renderTab()
    await chooseAction('Acme market', 'common.delete')
    await waitFor(() => expect(mocks.toast.success).toHaveBeenCalled())
    expect(mocks.deleteRule.mutateAsync).toHaveBeenCalledWith(17)
    const [message, options] = mocks.toast.success.mock.calls[0]
    expect(message).toBe('budget.rule.deleted(Acme market)')
    expect(options.action.label).toBe('common.undo')

    await act(async () => options.action.onClick())
    expect(mocks.createRule.mutateAsync).toHaveBeenCalledWith({ matchType: 'COUNTERPARTY', pattern: 'ACME MARKET', categoryId: 2, priority: 3 })
  })

  it('says so when the deletion fails, and offers nothing to undo', async () => {
    mocks.deleteRule.mutateAsync.mockRejectedValue(new Error('Server error'))
    renderTab()
    await chooseAction('Acme market', 'common.delete')
    await waitFor(() => expect(mocks.toast.error).toHaveBeenCalled())
    expect(mocks.toast.success).not.toHaveBeenCalled()
  })

  it('scrolls the rules card into view when arriving with the #rules hash', () => {
    renderTab('/settings?tab=budget#rules')
    expect(document.getElementById('rules')).not.toBeNull()
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({ block: 'start' })
  })

  it('waits for the preferences above to load before scrolling to the rules', () => {
    state.settingsLoading = true
    const view = renderTab('/settings?tab=budget#rules')
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled()

    state.settingsLoading = false
    view.rerender(<MemoryRouter initialEntries={['/settings?tab=budget#rules']}><ManageTab /></MemoryRouter>)
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledTimes(1)
  })

  it('does not scroll when arriving without the #rules hash', () => {
    renderTab()
    expect(document.getElementById('rules')).not.toBeNull()
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled()
  })
})

describe('ManageTab, categories', () => {
  it('groups the categories by kind, spending first, each parent followed by its sub-categories', () => {
    renderTab()
    const groups = screen.getAllByText(/^budget\.categorize\.(expense|income|transfer)Group$/).map((el) => el.textContent)
    expect(groups).toEqual(['budget.categorize.expenseGroup', 'budget.categorize.incomeGroup'])
    const menus = screen.getAllByRole('button', { name: /^common\.actionsFor\((Transport|Groceries|Bakery|Salary)\)$/ })
    expect(menus.map((b) => b.getAttribute('aria-label'))).toEqual([
      'common.actionsFor(Transport)', 'common.actionsFor(Groceries)', 'common.actionsFor(Bakery)', 'common.actionsFor(Salary)',
    ])
  })

  it('archives at once, saying the sub-categories go along, and Undo restores it', async () => {
    renderTab()
    await chooseAction('Groceries', 'budget.category.archive')
    await waitFor(() => expect(mocks.toast.success).toHaveBeenCalled())
    expect(mocks.archive.mutateAsync).toHaveBeenCalledWith(2)
    const [message, options] = mocks.toast.success.mock.calls[0]
    expect(message).toBe('budget.category.archivedWithChildren(Groceries|1)')

    await act(async () => options.action.onClick())
    expect(mocks.unarchive.mutateAsync).toHaveBeenCalledWith(2)
  })

  it('folds the archived categories away at the end, where each can be restored', async () => {
    state.categories = [GROCERIES, OLD_HOBBY]
    renderTab()
    const fold = screen.getByRole('button', { name: 'budget.category.archivedCount(1)' })
    expect(fold).toHaveAttribute('aria-expanded', 'false')
    fireEvent.click(fold)
    await chooseAction('Old hobby', 'budget.category.unarchive')
    await waitFor(() => expect(mocks.toast.success).toHaveBeenCalledWith('budget.category.restored(Old hobby)'))
    expect(mocks.unarchive.mutateAsync).toHaveBeenCalledWith(9)
  })

  it('asks for a name, then creates the category with its kind, its parent and the first colour', async () => {
    renderTab()
    fireEvent.click(screen.getByRole('button', { name: 'budget.category.add' }))
    submit('budget.category.create')
    expect(mocks.createCategory.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.category.nameRequired')).toBeInTheDocument()

    const dialog = within(screen.getByRole('dialog'))
    fireEvent.change(dialog.getByLabelText(/^budget\.category\.name/), { target: { value: ' Bonus ' } })
    fireEvent.click(dialog.getByRole('radio', { name: 'budget.kind.income' }))
    // A parent shares the kind: only the income categories are offered.
    const parents = within(await openSelector(() => dialog.getByRole('combobox', { name: /budget\.category\.parent/ })))
    expect(parents.getAllByRole('option').map((o) => o.textContent)).toEqual(['budget.category.parentNone', 'Salary'])
    fireEvent.click(parents.getByRole('option', { name: 'Salary' }))
    submit('budget.category.create')
    expect(mocks.createCategory.mutate).toHaveBeenCalledWith(
      { name: 'Bonus', kind: 'INCOME', color: '#6366f1', parentId: 6 },
      expect.anything(),
    )
  })

  it('keeps the kind of a category being edited, and a parent of others at the top', async () => {
    renderTab()
    await chooseAction('Groceries', 'common.edit')
    const dialog = within(await screen.findByRole('dialog'))
    expect(dialog.getByRole('heading', { name: 'budget.category.edit' })).toBeInTheDocument()
    expect(dialog.getByLabelText(/^budget\.category\.name/)).toHaveValue('Groceries')
    expect(dialog.getByRole('radio', { name: 'budget.kind.expense' })).toBeChecked()
    expect(dialog.getByRole('radio', { name: 'budget.kind.income' })).toHaveAttribute('aria-disabled', 'true')
    expect(dialog.getByText('budget.category.kindLocked')).toBeInTheDocument()
    expect(dialog.getByText('budget.category.parentLocked')).toBeInTheDocument()
  })
})
