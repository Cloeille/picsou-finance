import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { makeMoneyFormatter, NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import { AccountsSummaryCard } from './AccountsSummaryCard'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'fr', language: 'fr' } }),
}))
// The curve is ValueChart's business: here, only which readings reach it.
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: ({ points }: { points: { total: number }[] }) => (
    <div data-testid="value-chart" data-totals={points.map((p) => p.total).join(',')} />
  ),
}))
vi.stubGlobal(
  'ResizeObserver',
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
)
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false,
  media: query,
  onchange: null,
  addEventListener: () => {},
  removeEventListener: () => {},
  addListener: () => {},
  removeListener: () => {},
  dispatchEvent: () => false,
}))

const now = new Date(2026, 11, 16)
// The figures as the card's own formatter prints them: the money guard keeps every currency
// symbol in the formatter, tests too. Testing Library reads no-break spaces as plain ones.
const fr = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
const shown = (value: number, maximumFractionDigits?: number) =>
  fr
    .amount(value, undefined, maximumFractionDigits === undefined ? undefined : { maximumFractionDigits })
    .replace(/\s/g, ' ')

const history = [
  { date: '2026-03-01', total: 1000 },
  { date: '2026-10-16', total: 2000 },
  { date: '2026-12-16', total: 2500 },
]

describe('AccountsSummaryCard', () => {
  it('states the change since the first reading of the period, and names the period', () => {
    render(<AccountsSummaryCard label="Total" value={2500} history={history} now={now} />)

    // A year back reaches the March reading: +1 500 on 1 000.
    expect(screen.getByText(`+${shown(1500, 0)} (+150.0%)`)).toHaveClass(...POSITIVE_AMOUNT_CLASS.split(' '))
    expect(screen.getByText('dashboard.periodChange.1Y')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('radio', { name: 'dashboard.periods.3M' }))
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '2000,2500')
    expect(screen.getByText(`+${shown(500, 0)} (+25.0%)`)).toBeInTheDocument()
    expect(screen.getByText('dashboard.periodChange.3M')).toBeInTheDocument()
  })

  it('does not colour a debt that went up as a loss, nor one that went down as a gain', () => {
    const owed = [
      { date: '2026-03-01', total: 95000 },
      { date: '2026-12-16', total: 90000 },
    ]
    render(<AccountsSummaryCard label="Restant dû" value={90000} history={owed} isDebt now={now} />)

    const change = screen.getByText(`-${shown(5000, 0)} (-5.3%)`)
    expect(change).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(change.className).not.toMatch(/emerald/)
  })

  it('claims no change and draws no curve with a single reading', () => {
    render(<AccountsSummaryCard label="Total" value={2500} history={[{ date: '2026-12-16', total: 2500 }]} now={now} />)

    expect(screen.getByText('dashboard.noHistoryForRange')).toBeInTheDocument()
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
    expect(screen.queryByText(/dashboard\.periodChange/)).not.toBeInTheDocument()
  })

  it('names a negative gain a loss, signed once', () => {
    render(
      <AccountsSummaryCard
        label="Total"
        value={2500}
        history={history}
        gain={{ amount: -300, percent: -10 }}
        now={now}
      />,
    )

    const gain = screen.getByTestId('unrealised-gain')
    expect(gain).toHaveTextContent('accounts.unrealisedLoss')
    expect(gain).toHaveTextContent(`${shown(-300)} (-10.0%)`)
    expect(gain).not.toHaveTextContent(`+${shown(-300)}`)
  })
})
