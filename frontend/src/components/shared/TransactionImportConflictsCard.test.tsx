import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { Transaction, TransactionImportConflict } from '@/types/api'

const resolve = vi.hoisted(() => ({
  mutateAsync: vi.fn(),
  isPending: false,
}))
const toast = vi.hoisted(() => ({ success: vi.fn() }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number) => `${value} EUR` }),
}))
vi.mock('@/features/accounts/hooks', () => ({
  useResolveTransactionConflict: () => resolve,
}))
vi.mock('sonner', () => ({ toast }))

const { TransactionImportConflictsCard } = await import('./TransactionImportConflictsCard')

function tx(overrides: Partial<Transaction> = {}): Transaction {
  return {
    id: 10,
    accountId: 42,
    accountName: 'CCP',
    date: '2026-11-01',
    description: 'EXISTING',
    amount: -10,
    type: null,
    category: null,
    categoryId: 7,
    categoryName: 'Food',
    nativeCurrency: 'EUR',
    isManual: false,
    ticker: null,
    name: null,
    quantity: null,
    pricePerUnit: null,
    fees: null,
    budgetNeutral: false,
    ...overrides,
  }
}

function conflict(overrides: Partial<TransactionImportConflict> = {}): TransactionImportConflict {
  return {
    id: 1,
    date: '2026-11-01',
    description: 'INCOMING',
    amount: -10,
    nativeCurrency: 'EUR',
    candidateTransactionIds: [10],
    ...overrides,
  }
}

describe('TransactionImportConflictsCard', () => {
  it('resolves a single candidate as the same movement and shows its Budget category', async () => {
    resolve.mutateAsync.mockReset().mockResolvedValue(undefined)
    toast.success.mockReset()
    render(
      <TransactionImportConflictsCard
        accountId={42}
        conflicts={[conflict()]}
        transactions={[tx()]}
      />,
    )
    expect(screen.getAllByText(/Food/).length).toBeGreaterThan(0)
    const same = screen.getByRole('button', { name: 'transactions.conflicts.same' })
    expect(same).toBeEnabled()
    fireEvent.click(same)
    await waitFor(() =>
      expect(resolve.mutateAsync).toHaveBeenCalledWith({
        conflictId: 1,
        data: { resolution: 'MERGE', keepId: 10 },
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'transactions.conflicts.same' })).toHaveAttribute('aria-disabled', 'true'),
    )
    expect(screen.getByRole('button', { name: 'transactions.conflicts.distinct' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('keeps DISTINCT available and MERGE disabled until candidate details load', async () => {
    resolve.mutateAsync.mockReset().mockResolvedValue(undefined)
    render(
      <TransactionImportConflictsCard
        accountId={42}
        conflicts={[conflict()]}
        transactions={[]}
      />,
    )
    expect(screen.getByRole('button', { name: 'transactions.conflicts.same' })).toHaveAttribute('aria-disabled', 'true')
    const distinct = screen.getByRole('button', { name: 'transactions.conflicts.distinct' })
    expect(distinct).toBeEnabled()
    fireEvent.click(distinct)
    await waitFor(() =>
      expect(resolve.mutateAsync).toHaveBeenCalledWith({
        conflictId: 1,
        data: { resolution: 'DISTINCT' },
      }),
    )
  })

  it('keeps a line as distinct even when no candidate exists', async () => {
    resolve.mutateAsync.mockReset().mockResolvedValue(undefined)
    render(
      <TransactionImportConflictsCard
        accountId={42}
        conflicts={[conflict({ candidateTransactionIds: [] })]}
        transactions={[]}
      />,
    )
    expect(screen.getByRole('button', { name: 'transactions.conflicts.same' })).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(screen.getByRole('button', { name: 'transactions.conflicts.distinct' }))
    await waitFor(() =>
      expect(resolve.mutateAsync).toHaveBeenCalledWith({
        conflictId: 1,
        data: { resolution: 'DISTINCT' },
      }),
    )
  })

  it('does not substitute a new candidate when the previously selected row disappears', () => {
    resolve.mutateAsync.mockReset().mockResolvedValue(undefined)
    const { rerender } = render(
      <TransactionImportConflictsCard
        accountId={42}
        conflicts={[conflict({ candidateTransactionIds: [10] })]}
        transactions={[tx()]}
      />,
    )
    expect(screen.getByRole('button', { name: 'transactions.conflicts.same' })).toBeEnabled()
    rerender(
      <TransactionImportConflictsCard
        accountId={42}
        conflicts={[conflict({ candidateTransactionIds: [11] })]}
        transactions={[tx({ id: 11 })]}
      />,
    )
    expect(screen.getByRole('button', { name: 'transactions.conflicts.same' })).toHaveAttribute('aria-disabled', 'true')
  })
})
