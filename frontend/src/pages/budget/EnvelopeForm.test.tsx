import '@testing-library/jest-dom/vitest'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { AMOUNT_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import type { Budget, Category } from '@/types/api'
import { EnvelopeForm } from './EnvelopeForm'

const mocks = vi.hoisted(() => ({
  create: { mutate: vi.fn(), isPending: false, error: null as unknown },
  update: { mutate: vi.fn(), isPending: false, error: null as unknown },
}))

const category = (id: number, name: string, parentId: number | null = null): Category => ({
  id, name, kind: 'EXPENSE', color: null, icon: null, isDefault: false, archived: false, sortOrder: id, parentId,
})

const LOISIRS: Budget = {
  id: 2, categoryId: 4, categoryName: 'Loisirs', categoryKind: 'EXPENSE', categoryColor: null, categoryIcon: null,
  monthlyLimit: 137.5, spent: 187.9, remaining: -50.4, percent: 136.65, overBudget: true, rollup: false,
  cycleStart: '2026-12-01', cycleEnd: '2026-12-31',
}
const LOGEMENT_BUDGET: Budget = { ...LOISIRS, id: 3, categoryId: 1, categoryName: 'Logement' }

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { name?: string }) => (opts?.name ? `${key}:${opts.name}` : key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: () => ({
    data: [category(1, 'Logement'), category(2, 'Loyer', 1), category(4, 'Loisirs'), category(5, 'Cinéma', 4)],
  }),
  useBudgets: () => ({ data: [LOGEMENT_BUDGET] }),
  useCreateBudget: () => mocks.create,
  useUpdateBudget: () => mocks.update,
}))

beforeAll(() => {
  // jsdom has no matchMedia, which Astryx asks to choose between a list and a bottom sheet.
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
})

beforeEach(() => {
  useAppStore.setState({ hideAmounts: false })
  mocks.create = { mutate: vi.fn(), isPending: false, error: null }
  mocks.update = { mutate: vi.fn(), isPending: false, error: null }
})

const categorySelector = () => screen.getByRole('button', { name: /budget\.envelope\.category/ })
const capField = () => screen.getByLabelText(/^budget\.envelope\.monthlyLimit/)
const submit = (label: string) => fireEvent.click(screen.getByRole('button', { name: label }))

describe('EnvelopeForm, adding', () => {
  it('names each missing field under it rather than greying out the button', () => {
    render(<EnvelopeForm open onOpenChange={vi.fn()} />)
    submit('budget.envelope.create')
    expect(mocks.create.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.envelope.categoryRequired')).toBeInTheDocument()
    expect(screen.getByText('budget.envelope.limitInvalid')).toBeInTheDocument()
  })

  it('creates the envelope of the category chosen, with the cap as typed', async () => {
    render(<EnvelopeForm open onOpenChange={vi.fn()} />)
    await chooseSelectorOption(categorySelector, /Cinéma/)
    fireEvent.change(capField(), { target: { value: '250,5' } })
    submit('budget.envelope.create')
    expect(mocks.create.mutate).toHaveBeenCalledWith({ categoryId: 5, monthlyLimit: 250.5 }, expect.anything())
  })

  it('refuses a cap of zero, under which every euro would read as overspent', async () => {
    render(<EnvelopeForm open onOpenChange={vi.fn()} />)
    await chooseSelectorOption(categorySelector, /Cinéma/)
    fireEvent.change(capField(), { target: { value: '0' } })
    submit('budget.envelope.create')
    expect(mocks.create.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.envelope.limitInvalid')).toBeInTheDocument()
  })

  it('shows a category the server would refuse greyed out, with the reason', async () => {
    render(<EnvelopeForm open onOpenChange={vi.fn()} />)
    const list = within(await openSelector(categorySelector))
    // Logement has its envelope: it is left out, and its sub-category is already counted in it.
    expect(list.queryByRole('option', { name: /^Logement/ })).toBeNull()
    const loyer = list.getByRole('option', { name: /Loyer/ })
    expect(loyer).toHaveAttribute('aria-disabled', 'true')
    expect(loyer).toHaveTextContent('budget.envelope.inParent:Logement')
  })

  it('shows what the server answered when saving fails', () => {
    mocks.create = { mutate: vi.fn(), isPending: false, error: new Error('Server error') }
    render(<EnvelopeForm open onOpenChange={vi.fn()} />)
    expect(screen.getByText(/Server error|common\.error/)).toBeInTheDocument()
  })
})

describe('EnvelopeForm, editing', () => {
  it('changes the cap only, for the same category', () => {
    render(<EnvelopeForm open onOpenChange={vi.fn()} editing={LOISIRS} />)
    expect(screen.getByText('budget.envelope.editTitle:Loisirs')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /budget\.envelope\.category/ })).toBeNull()
    expect(capField()).toHaveValue('137,5')

    fireEvent.change(capField(), { target: { value: '180' } })
    submit('common.save')
    expect(mocks.update.mutate).toHaveBeenCalledWith(
      { id: 2, data: { categoryId: 4, monthlyLimit: 180 } },
      expect.objectContaining({ onSuccess: expect.any(Function) }),
    )
  })

  it('keeps the saved cap out of sight while amounts are hidden, until the eye reveals it', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<EnvelopeForm open onOpenChange={vi.fn()} editing={LOISIRS} />)
    expect(capField()).toHaveValue(AMOUNT_MASK)
    expect(capField()).toHaveAttribute('readonly')
    expect(screen.getByRole('dialog').innerHTML).not.toContain('137,5')

    fireEvent.click(screen.getByRole('button', { name: 'common.showAmount' }))
    expect(capField()).toHaveValue('137,5')
    expect(useAppStore.getState().hideAmounts).toBe(true)
  })
})
