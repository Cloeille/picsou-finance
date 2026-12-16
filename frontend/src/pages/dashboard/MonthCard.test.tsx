import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'

const useCashflow = vi.hoisted(() => vi.fn())

vi.mock('@/features/budget/hooks', () => ({ useCashflow }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { MonthCard } = await import('./MonthCard')

// The figure as the page's own formatter prints it, symbol and no-break spaces included: the
// money guard keeps every currency symbol in the formatter, tests too.
const fr = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
const eur = (value: number, maximumFractionDigits?: number) =>
  fr.amount(value, undefined, maximumFractionDigits === undefined ? undefined : { maximumFractionDigits })
// Intl separates groups and the currency with no-break spaces: match any space.
const amount = (text: string) => new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\s/g, '\\s'))

function renderCard() {
  return render(
    <MemoryRouter>
      <MonthCard />
    </MemoryRouter>,
  )
}

beforeEach(() => {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('MonthCard', () => {
  it('reads the current budget cycle, not the calendar month', () => {
    useCashflow.mockReturnValue({ data: { income: 3200, expense: 2176, net: 1024 }, isError: false })
    renderCard()

    expect(useCashflow).toHaveBeenLastCalledWith('CYCLE')
    expect(screen.getByText('dashboard.month.in').nextSibling).toHaveTextContent(amount(eur(3200, 0)))
    expect(screen.getByText('dashboard.month.out').nextSibling).toHaveTextContent(amount(eur(2176, 0)))
    expect(screen.getByText(amount(`dashboard.month.left ${eur(1024, 0)}`))).toBeInTheDocument()
    expect(screen.getByRole('progressbar', { name: 'dashboard.month.spentShare' })).toHaveAttribute('aria-valuenow', '68')
    expect(screen.getByRole('link', { name: 'nav.budget' })).toHaveAttribute('href', '/budget')
  })

  it('says by how much spending passed income, and fills the bar', () => {
    useCashflow.mockReturnValue({ data: { income: 1000, expense: 1250, net: -250 }, isError: false })
    renderCard()

    expect(screen.getByText(amount(`dashboard.month.over ${eur(250, 0)}`))).toBeInTheDocument()
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100')
  })

  it('says when the cycle has no transaction yet', () => {
    useCashflow.mockReturnValue({ data: { income: 0, expense: 0, net: 0 }, isError: false })
    renderCard()

    expect(screen.getByText('dashboard.month.empty')).toBeInTheDocument()
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument()
  })

  it('says the figures could not load, rather than showing zeros', () => {
    useCashflow.mockReturnValue({ data: undefined, isError: true })
    renderCard()

    expect(screen.getByText('dashboard.month.error')).toBeInTheDocument()
  })
})
