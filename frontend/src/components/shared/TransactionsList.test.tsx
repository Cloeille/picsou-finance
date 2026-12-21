import '@testing-library/jest-dom/vitest'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { TransactionsList } from './TransactionsList'
import type { Transaction } from '@/types/api'

// jsdom lacks matchMedia, which useIsMobile (TransactionDetailSheet) probes.
beforeAll(() => {
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
})

// The sheet navigates to the linked loan; stub the router like the other
// shared-component tests do.
vi.mock('react-router', () => ({
  useNavigate: () => vi.fn(),
  useLocation: () => ({ pathname: '/accounts/1', search: '' }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) =>
      ({
        'accounts.buy': 'Achat',
        'accounts.sell': 'Vente',
        'accounts.dividend': 'Dividende',
        'accounts.fee': 'Frais',
        'accounts.interest': 'Intérêts',
      })[key] ?? key,
    i18n: { language: 'fr', resolvedLanguage: 'fr' },
  }),
}))

function transaction(overrides: Partial<Transaction>): Transaction {
  return {
    id: 1,
    date: '2026-03-04',
    description: 'Transaction',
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
    ...overrides,
  }
}

/** The one ledger row a test renders: the search box's clear button is a button too. */
const row = () => document.querySelector<HTMLElement>('[role="button"][tabindex="0"]')!

describe('TransactionsList', () => {
  it('keeps the header actions reachable on an empty account, and renders nothing without them', () => {
    const { container, rerender } = render(<TransactionsList transactions={[]} />)
    expect(container).toBeEmptyDOMElement()

    rerender(<TransactionsList transactions={[]} actions={<button>Add</button>} />)
    expect(screen.getByRole('button', { name: 'Add' })).toBeInTheDocument()
    expect(screen.getByText('accounts.transactions')).toBeInTheDocument()
    expect(screen.queryByPlaceholderText('common.search')).not.toBeInTheDocument()
    expect(screen.getByText('accounts.noTransactions')).toBeInTheDocument()
  })

  it('says so when the search matches nothing', () => {
    render(<TransactionsList transactions={[transaction({ description: 'Boulangerie' })]} />)

    fireEvent.change(screen.getByPlaceholderText('common.search'), { target: { value: 'zzz' } })

    expect(screen.queryByText('Boulangerie')).not.toBeInTheDocument()
    expect(screen.getByText('common.noResults')).toBeInTheDocument()
  })

  it('keeps single-year date headings compact', () => {
    render(<TransactionsList transactions={[transaction({ description: 'Single year' })]} />)

    expect(screen.getByText('Single year')).toBeInTheDocument()
    expect(screen.queryByText(/2026/)).not.toBeInTheDocument()
  })

  it('includes the year in every heading when the list spans multiple years', () => {
    render(
      <TransactionsList
        transactions={[
          transaction({ description: 'Recent transaction' }),
          transaction({ id: 2, date: '2025-03-04', description: 'Older transaction' }),
        ]}
      />,
    )

    expect(screen.getByText(/2026/)).toBeInTheDocument()
    expect(screen.getByText(/2025/)).toBeInTheDocument()
  })

  it.each([
    ['BUY', 'Achat'],
    ['SELL', 'Vente'],
    ['DIVIDEND', 'Dividende'],
    ['FEE', 'Frais'],
    ['INTEREST', 'Intérêts'],
  ] satisfies [NonNullable<Transaction['txType']>, string][])(
    'renders the %s fallback through frontend i18n',
    (txType, label) => {
      render(
        <TransactionsList
          transactions={[
            transaction({
              isManual: true,
              txType,
              ticker: 'AAPL',
              description: 'AAPL',
            }),
          ]}
        />,
      )

      expect(screen.getByText(`${label} AAPL`)).toBeInTheDocument()
    },
  )

  it('keeps a provider description on synced transactions', () => {
    render(
      <TransactionsList
        transactions={[
          transaction({
            txType: 'DIVIDEND',
            ticker: 'AAPL',
            description: 'Provider dividend payment',
          }),
        ]}
      />,
    )

    expect(screen.getByText('Provider dividend payment')).toBeInTheDocument()
    expect(screen.queryByText('Dividende AAPL')).not.toBeInTheDocument()
  })

  it('labels a CORUM Life payment only on the CORUM account it belongs to', () => {
    const payment = transaction({ type: 'scheduledPayment', description: 'Scheduled payment' })
    const { unmount } = render(<TransactionsList transactions={[payment]} accountProvider="CORUM" />)
    expect(screen.getByText('accounts.corumLifeOperation.scheduledPayment')).toBeInTheDocument()
    fireEvent.change(screen.getByPlaceholderText('common.search'), {
      target: { value: 'corumLifeOperation' },
    })
    expect(screen.getByText('accounts.corumLifeOperation.scheduledPayment')).toBeInTheDocument()
    unmount()

    // A list spanning accounts does not know the row's provider: the synced description stays.
    render(<TransactionsList transactions={[payment]} />)
    expect(screen.getByText('Scheduled payment')).toBeInTheDocument()
  })

  it('updates search and keyboard selection when the rows or provider change', () => {
    const rows = [transaction({ type: 'scheduledPayment', description: 'Raw transfer' })]
    const { rerender } = render(<TransactionsList transactions={rows} accountProvider="CORUM" />)
    const search = screen.getByRole('searchbox')
    fireEvent.change(search, { target: { value: 'corumLifeOperation' } })
    expect(row()).toHaveTextContent('scheduledPayment')
    rerender(<TransactionsList transactions={rows} />)
    expect(screen.getByText('common.noResults')).toBeInTheDocument()

    const replaced = [transaction({ id: 2, merchantLabel: 'Marché', description: 'Raw transfer' })]
    rerender(<TransactionsList transactions={replaced} />)
    fireEvent.change(search, { target: { value: 'RAW' } })
    expect(row()).toHaveTextContent('Marché')
    fireEvent.change(search, { target: { value: 'MARCHÉ' } })
    fireEvent.keyDown(row(), { key: 'Enter' })
    expect(screen.getByRole('dialog')).toHaveTextContent('Marché')
  })

  it('searches the localized fallback description', () => {
    render(
      <TransactionsList
        transactions={[
          transaction({
            isManual: true,
            txType: 'DIVIDEND',
            ticker: 'AAPL',
            description: 'AAPL',
          }),
        ]}
      />,
    )

    fireEvent.change(screen.getByPlaceholderText('common.search'), {
      target: { value: 'Dividende' },
    })

    expect(screen.getByText('Dividende AAPL')).toBeInTheDocument()
  })
})

describe("TransactionsList on one account's page", () => {
  const ledger = [
    transaction({ id: 1, date: '2026-12-03', description: 'December rent', accountName: 'Main account' }),
    transaction({ id: 2, date: '2026-11-20', description: 'November groceries', accountName: 'Main account' }),
    transaction({ id: 3, date: '2026-09-02', description: 'September fee', accountName: 'Main account' }),
  ]

  it('opens on its latest month and shows one more month at a time, the month named once', () => {
    render(<TransactionsList transactions={ledger} singleAccount />)

    expect(screen.getByRole('heading', { level: 3, name: 'Décembre 2026' })).toBeInTheDocument()
    expect(screen.getByText('December rent')).toBeInTheDocument()
    expect(screen.queryByText('November groceries')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.showMonth' }))
    expect(screen.getByRole('heading', { level: 3, name: 'Novembre 2026' })).toBeInTheDocument()
    expect(screen.getByText('November groceries')).toBeInTheDocument()
    expect(screen.queryByText('September fee')).not.toBeInTheDocument()

    // The next month is the next one that has movements, not the empty October.
    fireEvent.click(screen.getByRole('button', { name: 'accounts.showMonth' }))
    expect(screen.getByText('September fee')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'accounts.showMonth' })).not.toBeInTheDocument()
  })

  it('searches every month, and leaves the account name off its rows', () => {
    render(<TransactionsList transactions={ledger} singleAccount />)

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'september' } })
    expect(screen.getByText('September fee')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'accounts.showMonth' })).not.toBeInTheDocument()
    expect(screen.queryByText(/Main account/)).not.toBeInTheDocument()
  })

  it('keeps the account name and every month on a list spanning accounts', () => {
    render(<TransactionsList transactions={ledger} />)

    expect(screen.getByText('September fee')).toBeInTheDocument()
    expect(screen.getAllByText('Main account')).toHaveLength(3)
    expect(screen.queryByRole('button', { name: 'accounts.showMonth' })).not.toBeInTheDocument()
  })

  it('leaves its title to the tab that already names it, keeping its actions', () => {
    render(<TransactionsList transactions={ledger} singleAccount hidesTitle actions={<button>Add</button>} />)

    expect(screen.queryByRole('heading', { name: 'accounts.transactions' })).not.toBeInTheDocument()
    // The months step up a level in its place: the page's title, then the month, nothing skipped.
    expect(screen.getAllByRole('heading', { level: 2 }).length).toBeGreaterThan(0)
    expect(screen.queryByRole('heading', { level: 3 })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Add' })).toBeInTheDocument()
  })
})
