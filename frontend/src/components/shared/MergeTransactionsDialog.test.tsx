import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { chooseSelectorOption } from '@/test/astryx-selector'
import type { Transaction } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number) => `${value} EUR` }),
}))

const { MergeTransactionsDialog } = await import('./MergeTransactionsDialog')

function tx(overrides: Partial<Transaction> = {}): Transaction {
  return {
    id: 1,
    accountId: 1,
    accountName: 'Compte courant',
    date: '2026-11-01',
    description: 'ETIQUETTE TEMPORAIRE',
    amount: -10,
    type: null,
    category: null,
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

describe('MergeTransactionsDialog', () => {
  it('merges the selected duplicate into the kept row by default', async () => {
    const onMerge = vi.fn().mockResolvedValue(undefined)
    render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[tx({ id: 1 }), tx({ id: 2, description: 'ETIQUETTE FINALE' })]}
        onMerge={onMerge}
      />,
    )

    expect(screen.getByText('transactions.merge.title')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'transactions.merge.submit' }))
    await waitFor(() => expect(onMerge).toHaveBeenCalledWith({ keepId: 1, removeId: 2 }))
  })

  it('lets the member keep the newer row and swaps the removed row accordingly', async () => {
    const onMerge = vi.fn().mockResolvedValue(undefined)
    render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[tx({ id: 1 }), tx({ id: 2, description: 'ETIQUETTE FINALE' })]}
        onMerge={onMerge}
      />,
    )

    const dialog = screen.getByRole('dialog')
    await chooseSelectorOption(
      () => within(dialog).getByRole('combobox', { name: /transactions.merge.keep/ }),
      /#2/,
    )
    fireEvent.click(within(dialog).getByRole('button', { name: 'transactions.merge.submit' }))
    await waitFor(() => expect(onMerge).toHaveBeenCalledWith({ keepId: 2, removeId: 1 }))
  })

  it('shows a clear error and stays open when the merge is refused', async () => {
    const onMerge = vi.fn().mockRejectedValue(new Error('refused'))
    render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[tx({ id: 1 }), tx({ id: 2 })]}
        onMerge={onMerge}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'transactions.merge.submit' }))
    await waitFor(() => expect(screen.getByRole('alert')).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'transactions.merge.submit' })).toBeInTheDocument()
  })

  it('renders an empty state when there is no duplicate pair', () => {
    render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[tx({ id: 1 }), tx({ id: 2, isManual: true })]}
        onMerge={vi.fn()}
      />,
    )
    expect(screen.getByText('transactions.merge.empty')).toBeInTheDocument()
  })

  it('shows the Budget category name rather than the bank category text', () => {
    render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[
          tx({ id: 1, category: 'BANK LABEL', categoryId: 7, categoryName: 'Food' }),
          tx({ id: 2, category: 'BANK LABEL 2', categoryId: 8, categoryName: 'Transport' }),
        ]}
        onMerge={vi.fn()}
      />,
    )
    expect(screen.getAllByText(/Food/).length).toBeGreaterThan(0)
    expect(screen.queryByText(/BANK LABEL/)).not.toBeInTheDocument()
  })

  it('clears the selection instead of substituting a remaining candidate after refresh', () => {
    const onMerge = vi.fn().mockResolvedValue(undefined)
    const first = [
      tx({ id: 1, description: 'ONE' }),
      tx({ id: 2, description: 'TWO' }),
      tx({ id: 3, description: 'THREE' }),
    ]
    const { rerender } = render(
      <MergeTransactionsDialog open onOpenChange={vi.fn()} transactions={first} onMerge={onMerge} />,
    )
    rerender(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[first[0], first[2]]}
        onMerge={onMerge}
      />,
    )
    expect(screen.getByText('transactions.merge.selectTwo')).toBeInTheDocument()
    const submit = screen.getByRole('button', { name: 'transactions.merge.submit' })
    expect(submit).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(submit)
    expect(onMerge).not.toHaveBeenCalled()
  })

  it('keeps the group selector available when the selected group disappears', () => {
    const onMerge = vi.fn().mockResolvedValue(undefined)
    const first = [
      tx({ id: 1, amount: -10, description: 'ONE' }),
      tx({ id: 2, amount: -10, description: 'TWO' }),
    ]
    const second = [
      tx({ id: 3, amount: -20, description: 'THREE' }),
      tx({ id: 4, amount: -20, description: 'FOUR' }),
    ]
    const { rerender } = render(
      <MergeTransactionsDialog
        open
        onOpenChange={vi.fn()}
        transactions={[...first, ...second]}
        onMerge={onMerge}
      />,
    )
    rerender(
      <MergeTransactionsDialog open onOpenChange={vi.fn()} transactions={second} onMerge={onMerge} />,
    )
    expect(screen.getByRole('combobox', { name: /transactions.merge.group/ })).toBeInTheDocument()
    expect(screen.getByText('transactions.merge.selectTwo')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'transactions.merge.submit' })).toHaveAttribute('aria-disabled', 'true')
  })
})
