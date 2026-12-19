import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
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

  it('offers no second view unless one is given: every other account keeps its curve alone', () => {
    render(<AccountsSummaryCard label="Total" value={2500} history={history} now={now} />)
    expect(screen.getAllByRole('radio').map((r) => r.getAttribute('aria-label') ?? r.textContent))
      .toHaveLength(4)
    expect(screen.queryByRole('radio', { name: 'Repayments' })).not.toBeInTheDocument()
    expect(screen.getByTestId('value-chart')).toBeInTheDocument()
  })

  it('switches between the curve and a second view of the same period', () => {
    const render2 = vi.fn((period: string) => <div data-testid="second-view">{period}</div>)
    render(
      <AccountsSummaryCard
        label="Total"
        value={2500}
        history={history}
        now={now}
        secondView={{ label: 'Repayments', curveLabel: 'Value', render: render2 }}
      />,
    )
    // The curve first, as on any account.
    expect(screen.getByTestId('value-chart')).toBeInTheDocument()
    expect(screen.queryByTestId('second-view')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('radio', { name: 'Repayments' }))
    expect(screen.getByTestId('second-view')).toHaveTextContent('1Y')
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
    // The card's own period drives it, and its figure and change stay.
    fireEvent.click(screen.getByRole('radio', { name: 'dashboard.periods.3M' }))
    expect(screen.getByTestId('second-view')).toHaveTextContent('3M')
    expect(screen.getByText('dashboard.periodChange.3M')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('radio', { name: 'Value' }))
    expect(screen.getByTestId('value-chart')).toBeInTheDocument()
  })

  it('shows what it is given in place of the period\'s change, or nothing, and the change otherwise', () => {
    const { rerender } = render(<AccountsSummaryCard label="Total" value={2500} history={history} now={now} />)
    expect(screen.getByText('dashboard.periodChange.1Y')).toBeInTheDocument()

    rerender(<AccountsSummaryCard label="Total" value={2500} history={history} now={now} renderChange={() => null} />)
    expect(screen.queryByText('dashboard.periodChange.1Y')).not.toBeInTheDocument()
    expect(screen.getByTestId('value-chart')).toBeInTheDocument()

    rerender(
      <AccountsSummaryCard
        label="Total"
        value={2500}
        history={history}
        now={now}
        renderChange={(period) => <span data-testid="own-change">{period}</span>}
      />,
    )
    expect(screen.getByTestId('own-change')).toHaveTextContent('1Y')
    fireEvent.click(screen.getByRole('radio', { name: 'dashboard.periods.3M' }))
    expect(screen.getByTestId('own-change')).toHaveTextContent('3M')
  })

  it('does not colour a debt that went up as a loss, nor one that went down as a gain', () => {
    const owed = [
      { date: '2026-03-01', total: 95000 },
      { date: '2026-12-16', total: 90000 },
    ]
    render(<AccountsSummaryCard label="Restant dû" value={90000} history={owed} neutralChange now={now} />)

    const change = screen.getByText(`-${shown(5000, 0)} (-5.3%)`)
    expect(change).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(change.className).not.toMatch(/emerald/)
  })

  it("draws no curve, period or change for an account whose balance is a saw, and keeps its figures", () => {
    render(
      <AccountsSummaryCard
        label="Solde"
        value={2500}
        history={history}
        facts={[{ id: 'incoming', label: 'Entrées', value: '3 200' }]}
        showsCurve={false}
        now={now}
      />,
    )

    expect(screen.getByText(shown(2500))).toBeInTheDocument()
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
    expect(screen.queryAllByRole('radio')).toHaveLength(0)
    expect(screen.queryByText(/dashboard\.periodChange/)).not.toBeInTheDocument()
    expect(screen.queryByText('dashboard.noHistoryForRange')).not.toBeInTheDocument()
    expect(screen.getByText('Entrées')).toBeInTheDocument()
  })

  it('claims no change and draws no curve with a single reading', () => {
    render(<AccountsSummaryCard label="Total" value={2500} history={[{ date: '2026-12-16', total: 2500 }]} now={now} />)

    expect(screen.getByText('dashboard.noHistoryForRange')).toBeInTheDocument()
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
    expect(screen.queryByText(/dashboard\.periodChange/)).not.toBeInTheDocument()
  })

  it('names the selection\'s own figures under the curve, a gain or a loss in its colour', () => {
    render(
      <AccountsSummaryCard
        label="Total"
        value={2500}
        history={history}
        facts={[
          { id: 'debt', label: 'Restant dû', value: shown(1000), detail: '40 % de la valeur' },
          {
            id: 'gain',
            label: 'Moins-value latente',
            value: shown(-300),
            percent: '-10.0%',
            sign: -300,
            help: { label: 'Qu\'est-ce que c\'est ?', content: 'Une explication' },
          },
        ]}
        footnote="Une part manque de prix"
        now={now}
      />,
    )

    const terms = screen.getAllByRole('term')
    expect(terms).toHaveLength(2)
    expect(terms[0]).toHaveTextContent(/^Restant dû$/)
    // The tip's text lives beside its button, read on demand.
    expect(terms[1]).toHaveTextContent(/^Moins-value latente/)
    const [debt, gain] = screen.getAllByRole('definition')
    expect(debt).toHaveTextContent(`${shown(1000)}40 % de la valeur`)
    // A debt is not a loss: no sign given, no colour.
    const owed = within(debt).getByText(shown(1000))
    expect(owed).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(owed).not.toHaveClass(...POSITIVE_AMOUNT_CLASS.split(' '))
    // The amount, then its share in brackets on the same line, both in the loss's colour.
    expect(within(gain).getByText(shown(-300))).toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(within(gain).getByText('(-10.0%)')).toHaveClass(NEGATIVE_AMOUNT_CLASS)
    expect(within(gain).getByText(shown(-300)).parentElement).toBe(within(gain).getByText('(-10.0%)').parentElement)
    expect(within(terms[1]).getByRole('button', { name: 'Qu\'est-ce que c\'est ?' })).toBeInTheDocument()
    expect(screen.getByText('Une part manque de prix')).toBeInTheDocument()
  })

  it('keeps the card to its figure and curve when the selection has nothing of its own', () => {
    render(<AccountsSummaryCard label="Total" value={2500} history={history} now={now} />)

    expect(screen.queryByRole('term')).not.toBeInTheDocument()
  })
})
