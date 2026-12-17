import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { HoldingResponse, UpcomingDividend } from '@/types/api'
import fr from '@/i18n/locales/fr.json'

const useUpcomingDividends = vi.hoisted(() => vi.fn())
const holdingLogo = vi.hoisted(() => vi.fn())

vi.mock('@/features/dividends/hooks', () => ({ useUpcomingDividends }))
vi.mock('@/components/shared/HoldingLogo', () => ({
  HoldingLogo: (props: { logoUrl?: string | null; ticker: string }) => {
    holdingLogo(props)
    return <span data-testid="holding-logo">{props.ticker}</span>
  },
}))
vi.mock('react-i18next', () => ({
  // Options are printed after the key, so a test sees which date or count went into a sentence.
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value}</span>,
}))
vi.mock('@/lib/utils', async (importOriginal) => ({
  ...await importOriginal<typeof import('@/lib/utils')>(),
  formatDate: (value: string) => value,
}))

const { AccountDividendsSection } = await import('./AccountDividendsSection')

function row(overrides: Partial<UpcomingDividend> & Pick<UpcomingDividend, 'name'>): UpcomingDividend {
  return {
    id: overrides.id ?? overrides.name,
    source: 'HOLDING',
    accountId: 3,
    accountName: 'Compte Titres Degiro',
    ticker: 'TTE.PA',
    expectedDate: '2026-11-08',
    exDate: '2026-11-08',
    paymentDate: '2026-11-13',
    paymentDateEstimated: true,
    cadence: 'QUARTERLY',
    basis: 'HISTORY_CADENCE',
    quantity: 40,
    amountPerShare: 0.85,
    amountPerShareEur: 0.85,
    currency: 'EUR',
    amountEur: 34,
    reinvested: false,
    accountType: 'COMPTE_TITRES',
    countsInBudget: true,
    ...overrides,
  }
}

function loaded(data: UpcomingDividend[]) {
  useUpcomingDividends.mockReturnValue({ data, isLoading: false, isError: false })
}

/** The list's rows, in order. */
function rows() {
  return screen.getAllByRole('listitem')
}

describe('AccountDividendsSection', () => {
  beforeEach(() => {
    useUpcomingDividends.mockReset()
    holdingLogo.mockReset()
  })

  it('uses the French wording from the contract', () => {
    expect(fr.accounts.dividends.title).toBe('Dividendes à venir')
    expect(fr.accounts.dividends.paidOn).toBe('Versé le {{date}}')
    expect(fr.accounts.dividends.paidAround).toBe('Versé vers le {{date}}')
    expect(fr.accounts.dividends.detachedOn).toBe('Détaché le {{date}}')
    expect(fr.accounts.dividends.paymentDateUnknown).toBe('Date de versement inconnue')
    expect(fr.accounts.dividends.announced).toBe('Annoncé')
    expect(fr.accounts.dividends.estimatedBasis).toBe('Estimé')
    expect(fr.accounts.dividends.empty).toBe('Aucun dividende prévu')
    expect(fr.accounts.dividends.refreshWeekly).toContain('semaine')
    expect(fr.budget.overview.staysInEnvelope).toBe("Reste dans l'enveloppe")
  })

  it('lists each payment with when it is paid, its amount and whether that amount is estimated', () => {
    loaded([
      row({ name: 'TotalEnergies', ticker: 'TTE.PA', exDate: '2026-11-08', paymentDate: '2026-11-13' }),
      row({
        id: 'sanofi', name: 'Sanofi', ticker: 'SAN.PA', amountEur: 6, amountPerShareEur: 1.2,
        exDate: '2026-12-01', paymentDate: '2026-12-08', paymentDateEstimated: false,
      }),
    ])

    render(<AccountDividendsSection accountId={3} />)

    expect(useUpcomingDividends).toHaveBeenCalledWith({ horizonDays: 366, accountId: 3 })
    const [first, second] = rows()
    expect(within(first).getByText('TotalEnergies')).toBeInTheDocument()
    // The forecast guessed the payment date: "around" it, and no ex-date beside a known payment.
    expect(within(first).getByText('accounts.dividends.paidAround 2026-11-13')).toBeInTheDocument()
    expect(within(first).queryByText(/2026-11-08/)).not.toBeInTheDocument()
    expect(within(first).getByText('34')).toBeInTheDocument()
    expect(within(first).getByText('accounts.dividends.estimatedBasis')).toBeInTheDocument()
    expect(within(first).queryByText(/staysInEnvelope/)).not.toBeInTheDocument()
    // A date the issuer gave is stated plainly.
    expect(within(second).getByText('accounts.dividends.paidOn 2026-12-08')).toBeInTheDocument()

    expect(screen.getByText('40')).toBeInTheDocument()
    expect(screen.getByText(/accounts\.dividends\.yearTotal/)).toBeInTheDocument()
    expect(screen.queryByText(/keptInEnvelope/)).not.toBeInTheDocument()
    // No carousel, no per-share amount: a short list.
    expect(screen.queryByRole('region')).not.toBeInTheDocument()
    expect(screen.queryByText('0.85')).not.toBeInTheDocument()
  })

  it('falls back to the ex-date when no payment date is known, and says so with no date at all', () => {
    loaded([
      row({ name: 'Sanofi', ticker: 'SAN.PA', exDate: '2026-12-01', paymentDate: null, paymentDateEstimated: false }),
      row({ id: 'b', name: 'LVMH', ticker: 'MC.PA', exDate: null, paymentDate: null, paymentDateEstimated: false }),
    ])

    render(<AccountDividendsSection accountId={3} />)

    // "Detached on" is not a payment date by its own words: nothing joined to it.
    expect(within(rows()[0]).getByText('accounts.dividends.detachedOn 2026-12-01')).toBeInTheDocument()
    expect(within(rows()[0]).queryByText(/paymentDateUnknown/)).not.toBeInTheDocument()
    expect(within(rows()[1]).getByText('accounts.dividends.paymentDateUnknown')).toBeInTheDocument()
  })

  it('says once that a PEA keeps its dividends, not on every row', () => {
    loaded([
      row({ name: 'Sanofi', ticker: 'SAN.PA', accountType: 'PEA', countsInBudget: false, amountEur: 18 }),
      row({ id: 'b', name: 'LVMH', ticker: 'MC.PA', accountType: 'PEA', countsInBudget: false, amountEur: 52 }),
    ])

    render(<AccountDividendsSection accountId={2} />)

    // On a line of its own under the total, not joined to it.
    expect(screen.getByText('accounts.dividends.keptInEnvelope')).toBeInTheDocument()
    expect(screen.queryByText(/budget\.overview\.staysInEnvelope/)).not.toBeInTheDocument()
  })

  it('names the envelope on the one row that stays in it when the others do not', () => {
    loaded([
      row({ name: 'TotalEnergies' }),
      row({ id: 'b', name: 'Sanofi', ticker: 'SAN.PA', countsInBudget: false }),
    ])

    render(<AccountDividendsSection accountId={3} />)

    expect(within(rows()[0]).queryByText(/staysInEnvelope/)).not.toBeInTheDocument()
    expect(within(rows()[1]).getByText('budget.overview.staysInEnvelope')).toBeInTheDocument()
    expect(screen.queryByText(/keptInEnvelope/)).not.toBeInTheDocument()
  })

  it('marks an announced amount as announced and not as estimated', () => {
    loaded([
      row({
        name: 'Microsoft', ticker: 'MSFT', basis: 'ANNOUNCED',
        paymentDate: '2026-12-10', paymentDateEstimated: false, currency: 'USD',
      }),
    ])

    render(<AccountDividendsSection accountId={3} />)

    const item = rows()[0]
    expect(within(item).getByText('accounts.dividends.announced')).toBeInTheDocument()
    expect(within(item).queryByText('accounts.dividends.estimatedBasis')).not.toBeInTheDocument()
    expect(within(item).getByText('accounts.dividends.paidOn 2026-12-10')).toBeInTheDocument()
  })

  it('reuses the holding logo when the account already has one for the ticker', () => {
    loaded([row({ name: 'TotalEnergies', ticker: 'TTE.PA' })])
    const holdings = [{
      ticker: 'tte.pa', name: 'TotalEnergies', logoUrl: 'https://logos.example/tte.png', quantity: 40,
    }] as HoldingResponse[]

    render(<AccountDividendsSection accountId={3} holdings={holdings} />)

    expect(holdingLogo).toHaveBeenCalledWith(expect.objectContaining({
      logoUrl: 'https://logos.example/tte.png',
      ticker: 'TTE.PA',
    }))
    expect(screen.getByTestId('holding-logo')).toHaveTextContent('TTE.PA')
  })

  it('shows the next four payments and the rest of the year behind a button', () => {
    loaded(['A', 'B', 'C', 'D', 'E', 'F'].map((name) => row({ id: name, name, ticker: `${name}.PA` })))

    render(<AccountDividendsSection accountId={3} />)

    expect(rows()).toHaveLength(4)
    expect(screen.queryByText('E')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'accounts.dividends.showMore 2' }))
    expect(rows()).toHaveLength(6)
    expect(screen.getByText('F')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /showMore/ })).not.toBeInTheDocument()
  })

  it('offers no button when every payment already shows', () => {
    loaded(['A', 'B', 'C', 'D'].map((name) => row({ id: name, name, ticker: `${name}.PA` })))

    render(<AccountDividendsSection accountId={3} />)

    expect(rows()).toHaveLength(4)
    expect(screen.queryByRole('button', { name: /showMore/ })).not.toBeInTheDocument()
  })

  it('says nothing is expected, and that histories refresh weekly', () => {
    loaded([])
    render(<AccountDividendsSection accountId={3} />)

    expect(screen.getByText('accounts.dividends.empty')).toBeInTheDocument()
    expect(screen.getByText('accounts.dividends.refreshWeekly')).toBeInTheDocument()
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument()
    expect(screen.queryByText(/yearTotal/)).not.toBeInTheDocument()
  })

  it('keeps a failed forecast as a quiet line and does not replace the page', () => {
    useUpcomingDividends.mockReturnValue({ data: undefined, isLoading: false, isError: true })
    render(<AccountDividendsSection accountId={3} />)

    expect(screen.getByText('accounts.dividends.title')).toBeInTheDocument()
    expect(screen.getByText('accounts.dividends.error')).toBeInTheDocument()
    expect(screen.queryByText('accounts.dividends.empty')).not.toBeInTheDocument()
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument()
  })
})
