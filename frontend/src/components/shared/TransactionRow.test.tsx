import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { createEvent, fireEvent, render, screen } from '@testing-library/react'
import type { Transaction } from '@/types/api'
import { TransactionRow } from './TransactionRow'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

function tx(amount: number): Transaction {
  return {
    id: 1, date: '2026-10-01', description: 'SALARY', amount, type: null,
    category: null, nativeCurrency: 'EUR', isManual: false,
    ticker: null, name: null, quantity: null, pricePerUnit: null, fees: null, budgetNeutral: false,
    merchantLabel: 'Acme',
  }
}

const amountText = (amount: number) => {
  render(<TransactionRow transaction={tx(amount)} />)
  return screen.getByText(/\d[.,]\d\d/).textContent
}

describe('TransactionRow amount sign', () => {
  it('signs income with a plus', () => {
    expect(amountText(1250)).toMatch(/^\+/)
  })

  it('signs a debit with a minus', () => {
    expect(amountText(-42)).toMatch(/^-/)
  })

  it('leaves a zero amount unsigned', () => {
    expect(amountText(0)).toMatch(/^[^+-]/)
  })
})

describe('TransactionRow CORUM Life operations', () => {
  /** A budget-neutral CORUM Life row, the default shape every case below varies from. */
  const corum = (overrides: Partial<Transaction>): Transaction => ({
    ...tx(100), description: 'RAW CORUM', merchantLabel: null, budgetNeutral: true, ...overrides,
  })

  it('labels a known operation type and shows the neutral badge', () => {
    render(<TransactionRow transaction={corum({ type: 'scheduledPayment' })} />)
    expect(screen.getByText('accounts.corumLifeOperation.scheduledPayment')).toBeInTheDocument()
    const badge = screen.getByText('accounts.inContract')
    expect(badge).toHaveAttribute('title', 'accounts.inContractHint')
  })

  it('prefers the CORUM label over a conflicting merchant label', () => {
    render(<TransactionRow transaction={corum({ type: 'scheduledPayment', merchantLabel: 'Acme' })} />)
    expect(screen.getByText('accounts.corumLifeOperation.scheduledPayment')).toBeInTheDocument()
    expect(screen.queryByText('Acme')).not.toBeInTheDocument()
  })

  it('keeps the trade label of a manual row on a CORUM Life line', () => {
    render(
      <TransactionRow
        transaction={corum({ isManual: true, budgetNeutral: false, txType: 'BUY', ticker: 'CORUM-LIFE-XL' })}
        accountProvider="CORUM"
      />,
    )
    expect(screen.getByText('accounts.buy CORUM-LIFE-XL')).toBeInTheDocument()
    expect(screen.queryByText(/accounts\.corumLifeOperation/)).not.toBeInTheDocument()
  })

  it('appends the fund label to a coupon', () => {
    render(<TransactionRow transaction={corum({ type: 'couponDetachment', ticker: 'CORUM-LIFE-XL', name: 'Corum XL' })} />)
    expect(screen.getByText('accounts.corumLifeOperation.couponDetachment Corum XL')).toBeInTheDocument()
  })

  it('labels a payment, which counts in the budget, without the neutral badge', () => {
    render(<TransactionRow transaction={corum({ type: 'subscription', budgetNeutral: false })} accountProvider="CORUM" />)
    expect(screen.getByText('accounts.corumLifeOperation.subscription')).toBeInTheDocument()
    expect(screen.queryByText('accounts.inContract')).not.toBeInTheDocument()
  })

  it('keeps the description of a payment-typed row outside a CORUM account', () => {
    for (const accountProvider of [undefined, null, 'Boursorama']) {
      const { unmount } = render(
        <TransactionRow transaction={corum({ type: 'subscription', budgetNeutral: false })} accountProvider={accountProvider} />,
      )
      expect(screen.getByText('RAW CORUM')).toBeInTheDocument()
      expect(screen.queryByText('accounts.corumLifeOperation.subscription')).not.toBeInTheDocument()
      unmount()
    }
  })

  it('keeps the description of a manual payment-typed row on a CORUM account', () => {
    render(
      <TransactionRow
        transaction={corum({ type: 'scheduledPayment', budgetNeutral: false, isManual: true })}
        accountProvider="CORUM"
      />,
    )
    expect(screen.getByText('RAW CORUM')).toBeInTheDocument()
  })

  it('falls back to the generic label for an unknown type on a CORUM account', () => {
    render(<TransactionRow transaction={corum({ type: 'somethingNew' })} accountProvider="CORUM" />)
    expect(screen.getByText('accounts.corumLifeOperation.unknown')).toBeInTheDocument()
    expect(screen.getByText('accounts.inContract')).toBeInTheDocument()
  })

  it('keeps the description of a neutral row of an unknown type where the account is not known', () => {
    render(<TransactionRow transaction={corum({ type: 'somethingNew' })} />)
    expect(screen.getByText('RAW CORUM')).toBeInTheDocument()
    expect(screen.getByText('accounts.notInBudget')).toBeInTheDocument()
  })

  it.each([
    ['another provider', { type: 'PAYMENTS' }, 'Linxea'],
    ['an unknown account', { type: 'PAYMENTS' }, undefined],
  ])('keeps the description of another contract\'s neutral row on %s', (_case, overrides, provider) => {
    render(
      <TransactionRow
        transaction={corum({ ...overrides, description: 'Versement libre programmé' })}
        accountProvider={provider}
      />,
    )
    expect(screen.getByText('Versement libre programmé')).toBeInTheDocument()
    expect(screen.queryByText('accounts.corumLifeOperation.unknown')).not.toBeInTheDocument()
  })

  it('shows no badge and keeps the bank label for an ordinary row', () => {
    render(<TransactionRow transaction={tx(10)} />)
    expect(screen.getByText('Acme')).toBeInTheDocument()
    expect(screen.queryByText('accounts.inContract')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.notInBudget')).not.toBeInTheDocument()
  })
})

describe('TransactionRow budget-neutral rows outside CORUM Life', () => {
  /** An immediate-debit card's purchase (#667): budget-neutral, nothing of CORUM's. */
  const cardPurchase = (merchantLabel: string | null): Transaction => ({
    ...tx(-12.34), description: 'CARTE SYNTHETIC SHOP', merchantLabel, budgetNeutral: true,
  })

  it.each([undefined, 'Synthetic Bank'])('keeps the bank label and says not in budget (provider %s)', (accountProvider) => {
    render(<TransactionRow transaction={cardPurchase(null)} accountProvider={accountProvider} />)
    expect(screen.getByText('CARTE SYNTHETIC SHOP')).toBeInTheDocument()
    expect(screen.queryByText(/accounts\.corumLifeOperation/)).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.inContract')).not.toBeInTheDocument()
    expect(screen.getByText('accounts.notInBudget')).toHaveAttribute('title', 'accounts.notInBudgetHint')
  })

  it('prefers the merchant label', () => {
    render(<TransactionRow transaction={cardPurchase('Synthetic Shop')} />)
    expect(screen.getByText('Synthetic Shop')).toBeInTheDocument()
  })
})

describe('TransactionRow keyboard activation', () => {
  it.each([' ', 'Enter'])('prevents default and activates on %j when clickable', (key) => {
    const onClick = vi.fn()
    const item = tx(-25)
    render(<TransactionRow transaction={item} onClick={onClick} />)
    const row = screen.getByRole('button')
    const event = createEvent.keyDown(row, { key })
    fireEvent(row, event)
    expect(event.defaultPrevented).toBe(true)
    expect(onClick).toHaveBeenCalledWith(item)
  })

  it('does not prevent default scrolling on Space when not clickable', () => {
    const { container } = render(<TransactionRow transaction={tx(-25)} />)
    const event = createEvent.keyDown(container.firstElementChild!, { key: ' ' })
    fireEvent(container.firstElementChild!, event)
    expect(event.defaultPrevented).toBe(false)
  })
})

describe('TransactionRow account name', () => {
  const row = { ...tx(-12), accountName: 'Main account', category: 'Groceries' }

  it('names the account beside the category on a list spanning accounts', () => {
    render(<TransactionRow transaction={row} />)
    expect(screen.getByText('Main account, Groceries')).toBeInTheDocument()
  })

  it("leaves it off on the account's own page, and the line too when nothing else is left", () => {
    const { unmount } = render(<TransactionRow transaction={row} hideAccount />)
    expect(screen.getByText('Groceries')).toBeInTheDocument()
    expect(screen.queryByText(/Main account/)).not.toBeInTheDocument()
    unmount()

    const { container } = render(<TransactionRow transaction={{ ...row, category: null }} hideAccount />)
    expect(container.querySelectorAll('p')).toHaveLength(1)
  })
})
