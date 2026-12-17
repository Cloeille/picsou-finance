import '@testing-library/jest-dom/vitest'
import { describe, it, expect, beforeEach, vi } from 'vitest'
import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { ManageTab } from './ManageTab'
import { chooseSelectOption } from '@/test/radix-select'
import { useAuthStore } from '@/stores/auth-store'
import { useAppStore } from '@/stores/app-store'
import type { BudgetSettings, CategorizationRule, Category } from '@/types/api'

const mocks = vi.hoisted(() => ({
  updateSettingsMutate: vi.fn(),
  updateSettings: { isPending: false, isError: false },
  createRuleMutate: vi.fn(),
  updateRuleMutate: vi.fn(),
  deleteRuleMutateAsync: vi.fn(),
  archiveCategoryMutate: vi.fn(),
}))

const state = vi.hoisted(() => ({
  rules: [] as CategorizationRule[],
  categories: [] as Category[],
  settings: undefined as BudgetSettings | undefined,
  settingsLoading: false,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params && 'name' in params ? `${key}:${String(params.name)}` : key,
  }),
}))

vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => ({ data: state.settings, isLoading: state.settingsLoading, isError: false, refetch: vi.fn() }),
  useUpdateBudgetSettings: () => ({ mutate: mocks.updateSettingsMutate, ...mocks.updateSettings }),
  useCategories: () => ({ data: state.categories, isLoading: false, isError: false, refetch: vi.fn() }),
  useCreateCategory: () => ({ mutate: vi.fn(), isPending: false }),
  useUpdateCategory: () => ({ mutate: vi.fn(), isPending: false }),
  useArchiveCategory: () => ({ mutate: mocks.archiveCategoryMutate, isPending: false }),
  useUnarchiveCategory: () => ({ mutate: vi.fn(), isPending: false }),
  useRules: () => ({ data: state.rules, isLoading: false, isError: false, refetch: vi.fn() }),
  useCreateRule: () => ({ mutate: mocks.createRuleMutate, isPending: false }),
  useUpdateRule: () => ({ mutate: mocks.updateRuleMutate, isPending: false }),
  useDeleteRule: () => ({ mutateAsync: mocks.deleteRuleMutateAsync, isPending: false }),
}))

const GROCERIES: Category = {
  id: 2, name: 'Groceries', kind: 'EXPENSE', color: '#22c55e', icon: null,
  isDefault: true, archived: false, sortOrder: 1, parentId: null,
}

const TRANSPORT: Category = {
  id: 4, name: 'Transport', kind: 'EXPENSE', color: '#3b82f6', icon: null,
  isDefault: true, archived: false, sortOrder: 2, parentId: null,
}

const SAMPLE_RULE: CategorizationRule = {
  id: 17,
  matchType: 'COUNTERPARTY',
  pattern: 'ACME MARKET',
  categoryId: 2,
  categoryName: 'Groceries',
  priority: 3,
  source: 'USER',
}

function renderTab(initialEntry = '/settings?tab=budget') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <ManageTab />
    </MemoryRouter>,
  )
}

describe('ManageTab — categorization rules', () => {
  beforeEach(() => {
    useAuthStore.setState({
      user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' },
      isAuthenticated: true,
    })
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    state.categories = [GROCERIES, TRANSPORT]
    state.rules = [SAMPLE_RULE]
    state.settingsLoading = false
    mocks.createRuleMutate.mockReset()
    mocks.updateRuleMutate.mockReset()
    mocks.deleteRuleMutateAsync.mockReset().mockResolvedValue(undefined)
    mocks.archiveCategoryMutate.mockReset()
    Element.prototype.scrollIntoView = vi.fn()
  })

  function openMenuFor(name: string) {
    fireEvent.pointerDown(
      screen.getByRole('button', { name: `common.actionsFor:${name}` }),
      { button: 0, ctrlKey: false },
    )
  }

  it('pre-fills the rule form from the actions menu and saves the edited values with the rule id', () => {
    mocks.updateRuleMutate.mockImplementation((_args, opts?: { onSuccess?: () => void }) => {
      opts?.onSuccess?.()
    })

    renderTab()

    openMenuFor('ACME MARKET')
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))

    expect(screen.getByRole('heading', { name: 'budget.rule.edit' })).toBeInTheDocument()
    const matchTrigger = screen.getByLabelText('budget.rule.matchType')
    const patternInput = screen.getByLabelText('budget.rule.pattern')
    const categoryTrigger = screen.getByLabelText('budget.rule.category')

    expect(matchTrigger).toHaveAttribute('data-value', 'COUNTERPARTY')
    expect(patternInput).toHaveValue('ACME MARKET')
    expect(categoryTrigger).toHaveAttribute('data-value', '2')

    chooseSelectOption(matchTrigger, 'KEYWORD')
    fireEvent.change(patternInput, { target: { value: '  ALPHA TRANSIT  ' } })
    chooseSelectOption(categoryTrigger, '4')

    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect(mocks.updateRuleMutate).toHaveBeenCalledTimes(1)
    expect(mocks.updateRuleMutate).toHaveBeenCalledWith(
      {
        id: 17,
        data: {
          matchType: 'KEYWORD',
          pattern: 'ALPHA TRANSIT',
          categoryId: 4,
        },
      },
      expect.objectContaining({ onSuccess: expect.any(Function) }),
    )
    expect(mocks.createRuleMutate).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('restores the empty create form after cancelling an edit', () => {
    renderTab()

    openMenuFor('ACME MARKET')
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))
    expect(screen.getByLabelText('budget.rule.pattern')).toHaveValue('ACME MARKET')

    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'budget.rule.add' }))

    expect(screen.getByRole('heading', { name: 'budget.rule.add' })).toBeInTheDocument()
    expect(screen.getByLabelText('budget.rule.matchType')).toHaveAttribute('data-value', 'COUNTERPARTY')
    expect(screen.getByLabelText('budget.rule.pattern')).toHaveValue('')
    expect(screen.getByLabelText('budget.rule.category')).toHaveAttribute('data-value', '')
  })

  it('pre-fills and edits multi-word rules created from the review picker', () => {
    state.rules = [
      {
        ...SAMPLE_RULE,
        id: 42,
        matchType: 'KEYWORDS_ALL',
        pattern: 'METRO PASS',
        categoryId: 4,
        categoryName: 'Transport',
        source: 'AUTO',
      },
    ]

    renderTab()

    // AUTO rules render cleanly without a noisy "Auto" badge, and truncate long patterns with a title tooltip.
    expect(screen.queryByText('budget.rule.learned')).not.toBeInTheDocument()
    const pattern = screen.getByText('METRO PASS')
    expect(pattern.className).toContain('truncate')
    expect(pattern).toHaveAttribute('title', 'METRO PASS')

    openMenuFor('METRO PASS')
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))

    expect(screen.getByLabelText('budget.rule.matchType')).toHaveAttribute('data-value', 'KEYWORDS_ALL')
    expect(screen.getByLabelText('budget.rule.pattern')).toHaveValue('METRO PASS')
    expect(screen.getByLabelText('budget.rule.category')).toHaveAttribute('data-value', '4')
  })

  it('requires confirmation before deleting a rule from the actions menu and supports archiving categories', async () => {
    renderTab()

    openMenuFor('ACME MARKET')
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))
    expect(mocks.deleteRuleMutateAsync).not.toHaveBeenCalled()
    expect(screen.getByText('budget.rule.deleteTitle')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(mocks.deleteRuleMutateAsync).toHaveBeenCalledWith(17))

    openMenuFor('Groceries')
    fireEvent.click(screen.getByRole('menuitem', { name: 'budget.category.archive' }))
    expect(mocks.archiveCategoryMutate).toHaveBeenCalledWith(2)
  })

  it('scrolls the rules card into view when arriving with the #rules hash', () => {
    renderTab('/settings?tab=budget#rules')

    const rulesCard = document.getElementById('rules')
    expect(rulesCard).not.toBeNull()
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
    renderTab('/settings?tab=budget')

    expect(document.getElementById('rules')).not.toBeNull()
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled()
  })
})

describe('ManageTab AI categorization', () => {
  const settings = (aiAvailable: boolean): BudgetSettings => ({
    cycleStartDay: 1,
    logoFetchEnabled: false,
    aiAvailable,
    aiMode: 'SUGGEST',
    aiConfidenceThreshold: 75,
    currentCycleStart: '2026-01-01',
    currentCycleEnd: '2026-01-31',
  })

  beforeEach(() => {
    state.rules = []
    state.categories = []
    useAppStore.setState({ advancedMode: true })
  })

  // Configuring a provider used to be half the job: a second, per-member switch here had to be
  // turned on before the Automate menu offered anything.
  it('has no AI switch and shows the AI behaviour as soon as a provider is configured', () => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    state.settings = settings(true)
    render(<MemoryRouter><ManageTab /></MemoryRouter>)

    expect(screen.queryByLabelText('budget.settings.aiEnableLabel')).not.toBeInTheDocument()
    expect(screen.getAllByRole('switch')).toHaveLength(1)
    expect(screen.getByText('budget.settings.aiAvailableHint')).toBeInTheDocument()
    expect(screen.getByLabelText('budget.settings.aiModeLabel')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'budget.categorize.aiSettings' })).toBeInTheDocument()
  })

  // The behaviour menu sat in an inset grey panel, offset from the rest of the card, with the
  // threshold squeezed beside it.
  it('stacks the confidence threshold under the behaviour menu, with no inset panel', () => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    state.settings = { ...settings(true), aiMode: 'AUTO_HIGH_CONFIDENCE' }
    render(<MemoryRouter><ManageTab /></MemoryRouter>)

    const mode = screen.getByLabelText('budget.settings.aiModeLabel')
    const threshold = screen.getByLabelText('budget.settings.aiThresholdLabel')
    const group = mode.parentElement!.parentElement!
    expect(group).toContainElement(threshold)
    expect(group.className).not.toMatch(/\bbg-|\bp-\d|grid-cols/)
    expect(mode.compareDocumentPosition(threshold) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('points an admin at the AI configuration when no provider is set', () => {
    useAuthStore.setState({ user: { username: 'alice', role: 'ADMIN', memberId: 1, displayName: 'Alice' }, isAuthenticated: true })
    state.settings = settings(false)
    render(<MemoryRouter><ManageTab /></MemoryRouter>)

    expect(screen.getByText('budget.settings.aiMissingAdmin')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'budget.categorize.configureAi' })).toBeInTheDocument()
    expect(screen.queryByLabelText('budget.settings.aiModeLabel')).not.toBeInTheDocument()
  })

  it('tells a member that the administrator has to add an AI', () => {
    useAuthStore.setState({ user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' }, isAuthenticated: true })
    state.settings = settings(false)
    render(<MemoryRouter><ManageTab /></MemoryRouter>)

    expect(screen.getByText('budget.settings.aiMissingMember')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'budget.categorize.configureAi' })).not.toBeInTheDocument()
  })
})

// The switch used to sit in Appearance as well; it now lives only here, with the other
// budget preferences, so its behaviour is pinned here.
describe('ManageTab brand and bank logos', () => {
  const settings: BudgetSettings = {
    cycleStartDay: 5,
    logoFetchEnabled: false,
    aiAvailable: true,
    aiMode: 'AUTO_HIGH_CONFIDENCE',
    aiConfidenceThreshold: 80,
    currentCycleStart: '2026-01-05',
    currentCycleEnd: '2026-02-04',
  }

  beforeEach(() => {
    useAuthStore.setState({ user: { username: 'sam', role: 'MEMBER', memberId: 2, displayName: 'Sam' }, isAuthenticated: true })
    state.rules = []
    state.categories = []
    state.settings = settings
    mocks.updateSettingsMutate.mockReset()
    mocks.updateSettings.isPending = false
    mocks.updateSettings.isError = false
  })

  it('turns the logos on while keeping the other budget preferences', () => {
    render(<MemoryRouter><ManageTab /></MemoryRouter>)

    const toggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(toggle).toHaveAttribute('aria-checked', 'false')
    expect(toggle).toHaveAccessibleDescription('budget.settings.logoHint')

    fireEvent.click(toggle)
    expect(mocks.updateSettingsMutate).toHaveBeenCalledWith({
      cycleStartDay: 5,
      logoFetchEnabled: true,
      aiMode: 'AUTO_HIGH_CONFIDENCE',
      aiConfidenceThreshold: 80,
    })
  })

  it('locks the switch while saving and says when a save is refused', () => {
    mocks.updateSettings.isPending = true
    const { unmount } = render(<MemoryRouter><ManageTab /></MemoryRouter>)
    const pending = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(pending).toBeDisabled()
    fireEvent.click(pending)
    expect(mocks.updateSettingsMutate).not.toHaveBeenCalled()
    unmount()

    mocks.updateSettings.isPending = false
    mocks.updateSettings.isError = true
    render(<MemoryRouter><ManageTab /></MemoryRouter>)
    expect(screen.getByRole('alert')).toHaveTextContent('common.error')
    expect(screen.getByRole('switch', { name: 'budget.settings.logoTitle' })).not.toBeDisabled()
  })
})
