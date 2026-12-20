import '@testing-library/jest-dom/vitest'
import { act, render, screen, fireEvent, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Transaction } from '@/types/api'

let language = 'fr'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: language, language },
  }),
}))

let phone = false
vi.mock('@/hooks/use-mobile', () => ({ useIsMobile: () => phone }))
vi.mock('react-router', () => ({
  useNavigate: () => navigate,
  useLocation: () => ({ pathname: '/budget/transactions', search: '' }),
}))

const navigate = vi.fn()

const { TransactionDetailSheet } = await import('./TransactionDetailSheet')

const LOCALES = {
  fr: 'fr-FR',
  en: 'en-US',
  de: 'de-DE',
  es: 'es-ES',
} as const

const dateOptions = {
  weekday: 'long',
  day: 'numeric',
  month: 'long',
  year: 'numeric',
} as const

function transaction(date: string): Transaction {
  return {
    id: 1,
    date,
    description: 'Synthetic transaction',
    amount: 10,
    type: null,
    category: null,
    nativeCurrency: 'EUR',
    isManual: false,
    txType: null,
    ticker: null,
    name: null,
    quantity: null,
    pricePerUnit: null,
    fees: null,
    budgetNeutral: false,
  }
}

function detail(date: string) {
  return (
    <TransactionDetailSheet
      transaction={transaction(date)}
      open
      onClose={vi.fn()}
    />
  )
}

describe('TransactionDetailSheet date', () => {
  beforeEach(() => {
    language = 'fr'
    // Deliberately disagree with both the app language and jsdom's en-US browser locale.
    document.documentElement.lang = 'it'
  })

  afterEach(() => {
    vi.unstubAllEnvs()
  })

  it('follows every supported app locale when the mounted tree rerenders', () => {
    const date = '2026-10-02'
    const view = render(detail(date))

    for (const [appLanguage, locale] of Object.entries(LOCALES)) {
      language = appLanguage
      view.rerender(detail(date))

      const raw = new Intl.DateTimeFormat(locale, dateOptions)
        .format(new Date(`${date}T00:00:00`))
      const expected = raw.charAt(0).toLocaleUpperCase(locale) + raw.slice(1)
      expect(screen.getByText(expected)).toBeInTheDocument()
    }
  })

  it('keeps a date-only transaction on its calendar day west of UTC', () => {
    vi.stubEnv('TZ', 'America/New_York')
    const date = '2026-07-31'

    render(detail(date))

    const raw = new Intl.DateTimeFormat('fr-FR', dateOptions)
      .format(new Date(`${date}T00:00:00`))
    const expected = raw.charAt(0).toLocaleUpperCase('fr-FR') + raw.slice(1)
    expect(screen.getByText(expected)).toBeInTheDocument()
  })
})

describe('TransactionDetailSheet peer-loan link', () => {
  function linkedTransaction(): Transaction {
    return {
      ...transaction('2026-02-01'),
      amount: 100,
      peerLoanLink: { kind: 'REPAYMENT', accountId: 16, accountName: 'Jean' },
    }
  }

  it('hides the link actions and points at the loan when the row is linked', () => {
    const onClose = vi.fn()
    render(
      <TransactionDetailSheet
        transaction={linkedTransaction()}
        open
        onClose={onClose}
        onCreatePeerLoan={vi.fn()}
        onAssignRepayment={vi.fn()}
      />,
    )

    expect(screen.queryByText('peerLoan.fromTransaction.action')).not.toBeInTheDocument()
    expect(screen.queryByText('peerLoan.fromTransaction.assignAction')).not.toBeInTheDocument()
    const link = screen.getByText('peerLoan.linkedTransaction')
    expect(link).toBeInTheDocument()

    fireEvent.click(link)
    expect(onClose).toHaveBeenCalled()
    expect(navigate).toHaveBeenCalledWith('/accounts/16', {
      state: { from: '/budget/transactions' },
    })
  })

  it('keeps the link actions for an unlinked transaction', () => {
    render(
      <TransactionDetailSheet
        transaction={{ ...transaction('2026-02-01'), peerLoanLink: null }}
        open
        onClose={vi.fn()}
        onCreatePeerLoan={vi.fn()}
        canCreatePeerLoan={() => true}
        onAssignRepayment={vi.fn()}
        canAssignRepayment={() => true}
      />,
    )

    expect(screen.getByText('peerLoan.fromTransaction.action')).toBeInTheDocument()
    expect(screen.getByText('peerLoan.fromTransaction.assignAction')).toBeInTheDocument()
    expect(screen.queryByText('peerLoan.linkedTransaction')).not.toBeInTheDocument()
  })
})

describe('TransactionDetailSheet surface, category and delete confirmation', () => {
  afterEach(() => { phone = false })

  it('opens as a drawer at the side, and as a sheet from the bottom on a phone', () => {
    const view = render(detail('2026-02-01'))
    expect(screen.getByRole('dialog', { name: 'Synthetic transaction' })).toHaveClass('astryx-drawer')
    view.unmount()

    phone = true
    render(detail('2026-02-01'))
    expect(document.querySelector('.astryx-bottom-sheet')).toBeInTheDocument()
    expect(document.querySelector('.astryx-drawer')).not.toBeInTheDocument()
  })

  it('shows the Budget category the server sends, not the bank text kept from the import', () => {
    const tx = { ...transaction('2026-02-01'), category: 'CARTE', categoryId: 3, categoryName: 'Courses' }
    render(
      <TransactionDetailSheet
        transaction={tx}
        open
        onClose={vi.fn()}
        onCategorize={vi.fn()}
        categories={[
          { id: 3, name: 'Courses', kind: 'EXPENSE', color: null, icon: null, isDefault: true, archived: false, sortOrder: 1, parentId: null },
        ]}
      />,
    )
    const trigger = screen.getByRole('button', { name: /budget\.operations\.categoryOf/ })
    expect(trigger).toHaveTextContent('Courses')
    expect(trigger).not.toHaveTextContent('CARTE')
  })

  it('names the Budget category, not the bank text, when the category cannot be changed', () => {
    const { rerender } = render(
      <TransactionDetailSheet
        transaction={{ ...transaction('2026-02-01'), category: 'CARTE', categoryId: 3, categoryName: 'Courses' }}
        open
        onClose={vi.fn()}
      />,
    )
    expect(screen.getByText('Courses')).toBeInTheDocument()
    expect(screen.queryByText('CARTE')).not.toBeInTheDocument()

    // No Budget category: no category line, whatever the bank wrote.
    rerender(
      <TransactionDetailSheet
        transaction={{ ...transaction('2026-02-01'), category: 'CARTE', categoryId: null }}
        open
        onClose={vi.fn()}
      />,
    )
    expect(screen.queryByText('CARTE')).not.toBeInTheDocument()
    expect(screen.queryByText('common.category')).not.toBeInTheDocument()
  })

  it('files the operation as soon as a category is chosen, with nothing to confirm', async () => {
    const onClose = vi.fn()
    const onCategorize = vi.fn()
    const tx = { ...transaction('2026-02-01'), category: 'Courses', categoryId: 3 }
    render(
      <TransactionDetailSheet
        transaction={tx}
        open
        onClose={onClose}
        onCategorize={onCategorize}
        categories={[
          { id: 3, name: 'Courses', kind: 'EXPENSE', color: null, icon: null, isDefault: true, archived: false, sortOrder: 1, parentId: null },
          { id: 4, name: 'Transport', kind: 'EXPENSE', color: null, icon: null, isDefault: true, archived: false, sortOrder: 2, parentId: null },
        ]}
      />,
    )
    expect(screen.queryByRole('button', { name: 'common.confirm' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /budget\.operations\.categoryOf/ }))
    const trigger = screen.getByRole('button', { name: /budget\.operations\.categoryOf/ })
    const listbox = document.getElementById(trigger.getAttribute('aria-controls') ?? '') as HTMLElement
    await act(async () => {
      fireEvent.click(within(listbox).getByRole('option', { name: 'Transport' }))
    })

    expect(onCategorize).toHaveBeenCalledWith(tx, 4)
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('requires confirmation before deleting a manual transaction and surfaces errors', async () => {
    const onClose = vi.fn()
    const onDelete = vi.fn()
      .mockRejectedValueOnce(new Error('Network down'))
      .mockResolvedValueOnce(undefined)

    render(
      <TransactionDetailSheet
        transaction={{ ...transaction('2026-02-01'), id: 77, isManual: true }}
        open
        onClose={onClose}
        onDelete={onDelete}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    expect(onDelete).not.toHaveBeenCalled()

    const confirmDialog = await screen.findByRole('alertdialog')
    expect(within(confirmDialog).getByText('transactions.deleteTitle')).toBeInTheDocument()

    // First attempt fails -> keeps ConfirmDialog open with error alert
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(within(confirmDialog).getByRole('alert')).toBeInTheDocument())
    expect(onClose).not.toHaveBeenCalled()

    // Cancelling after an error leaves the details open beneath and clears the error on retry
    fireEvent.click(within(confirmDialog).getByRole('button', { name: 'common.cancel' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(screen.getByRole('dialog', { name: 'Synthetic transaction' })).toBeInTheDocument()
    expect(onClose).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    const retryDialog = await screen.findByRole('alertdialog')
    expect(within(retryDialog).queryByRole('alert')).not.toBeInTheDocument()

    // Second attempt succeeds -> calls onClose
    fireEvent.click(within(retryDialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1))
    expect(onDelete).toHaveBeenCalledWith(77)
  })
})
