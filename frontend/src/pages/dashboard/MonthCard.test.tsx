import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMoneyFormatter } from '@/lib/money'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'
import { escapeRegExp } from '@/test/escape-regexp'

const useMonthOutlook = vi.hoisted(() => vi.fn())

vi.mock('@/pages/budget/month-outlook', () => ({ useMonthOutlook }))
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
const amount = (text: string) => new RegExp(escapeRegExp(text).replace(/\s/g, '\\s'))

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

const END = '2026-12-31'

describe('MonthCard', () => {
  it('reads the current budget cycle, not the calendar month', () => {
    useMonthOutlook.mockReturnValue({ data: { income: 3200, expense: 2176, leftAtEnd: 1024, to: END }, isError: false })
    renderCard()

    // No anchor: the cycle running today.
    expect(useMonthOutlook).toHaveBeenLastCalledWith()
    expect(screen.getByText('dashboard.month.in').closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(3200, 0)))
    expect(screen.getByText('dashboard.month.out').closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(2176, 0)))
    expect(screen.getByText(`dashboard.month.left ${formatLocalDate(END)}`).closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(1024, 0)))
    expect(screen.getByRole('progressbar', { name: 'dashboard.month.spentShare' })).toHaveAttribute('aria-valuenow', '68')
    expect(screen.getByRole('link', { name: 'nav.budget' })).toHaveAttribute('href', '/budget')
  })

  it('says by how much spending passed income, and fills the bar', () => {
    useMonthOutlook.mockReturnValue({ data: { income: 1000, expense: 1250, leftAtEnd: -250, to: END }, isError: false })
    renderCard()

    expect(screen.getByText(`dashboard.month.over ${formatLocalDate(END)}`).closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(250, 0)))
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100')
  })

  // The Budget's amount left takes off savings and the dues ahead; the home page said the bare
  // income minus spending, a second figure for the same question.
  it('gives what is left as the Budget does, after savings and dues', () => {
    useMonthOutlook.mockReturnValue({ data: { income: 3200, expense: 2176, leftAtEnd: 174, to: END }, isError: false })
    renderCard()

    expect(screen.getByText(`dashboard.month.left ${formatLocalDate(END)}`).closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(174, 0)))
  })

  it('says when the cycle has no transaction yet', () => {
    useMonthOutlook.mockReturnValue({ data: { income: 0, expense: 0, leftAtEnd: 0, to: END }, isError: false })
    renderCard()

    expect(screen.getByText('dashboard.month.empty')).toBeInTheDocument()
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument()
  })

  it('says the figures could not load, rather than showing zeros', () => {
    useMonthOutlook.mockReturnValue({ data: undefined, isError: true })
    renderCard()

    expect(screen.getByText('dashboard.month.error')).toBeInTheDocument()
  })
})
