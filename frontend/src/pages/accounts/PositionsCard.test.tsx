import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { PortfolioLine } from '@/features/accounts/hooks'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import { StubImage } from '@/test/stubImage'

const { sheetRender } = vi.hoisted(() => ({ sheetRender: vi.fn() }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) => {
      if (key === 'accounts.perEuroFundBalance') return 'PER euro fund (last sync)'
      return options ? `${key}(${Object.values(options).join(',')})` : key
    },
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))
vi.mock('@/features/accounts/hooks', () => ({
  usePortfolio: vi.fn(),
  useCrowdfundingLoansByAccount: (ids: number[]) => new Map(ids.includes(20)
    ? [[20, [{ id: 501, ticker: 'LPB-OPERATION-3F9A2C', repaid: false, gainPercent: 8.3 }]]] : []),
  useCrowdfundingLoans: (accountId: number, enabled: boolean) =>
    ({ data: enabled && accountId === 20 ? [{ id: 501, ticker: 'LPB-OPERATION-3F9A2C', repaid: false }] : [], isLoading: false }),
}))
vi.mock('@/components/crowdfunding/LoanSheet', () => ({
  LoanSheet: ({ loanId, open }: { loanId: number | null; open: boolean }) =>
    open && loanId != null ? <div data-testid="loan-sheet">{loanId}</div> : null,
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number) => `amount(${value})`, quantity: (value: string) => value }),
}))
vi.mock('@/lib/utils', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/utils')>()),
  formatDate: (value: string) => value,
}))
vi.mock('@/components/shared/HoldingDetailSheet', () => ({
  HoldingDetailSheet: ({ line }: { line: PortfolioLine | null }) => {
    sheetRender(line)
    return line ? <div data-testid="holding-sheet">{line.ticker}</div> : null
  },
}))

const { usePortfolio } = await import('@/features/accounts/hooks')
const { PositionsCard } = await import('./PositionsCard')

const holding: PortfolioLine = {
  id: '1-AI.PA',
  name: 'Air Liquide',
  ticker: 'AI.PA',
  quantity: 2,
  accountId: 1,
  accountName: 'PEA',
  accountType: 'PEA',
  accountColor: '#000000',
  valueEur: 200,
  costBasisEur: 180,
  averageBuyIn: 90,
  quoteCurrency: 'EUR',
  pnlEur: 20,
  pnlPercent: 11.1,
  priceUpdatedAt: '2026-08-19T11:59:00Z',
  priceAsOf: null,
  priceStale: false,
}

const euroFund: PortfolioLine = {
  ...holding,
  id: 'per-euro-fund-7',
  name: 'PER Caisse d’Epargne',
  nameKey: 'accounts.perEuroFundBalance',
  ticker: 'EUR',
  isCash: true,
  quantity: 0,
  accountId: 7,
  accountName: 'PER Caisse d’Epargne',
  accountType: 'PER',
  valueEur: 350,
  costBasisEur: null,
  averageBuyIn: null,
  pnlEur: null,
  pnlPercent: null,
  priceUpdatedAt: null,
}

const coin: PortfolioLine = {
  ...holding,
  id: '9-BTC',
  name: 'Bitcoin',
  ticker: 'BTC',
  quantity: 0.032,
  accountId: 9,
  accountName: 'Wallet',
  accountType: 'CRYPTO',
  valueEur: 2704,
}

/** Nine lines of one account, enough for the search field. */
function manyLines(accountId = 1): PortfolioLine[] {
  return Array.from({ length: 9 }, (_, index) => ({
    ...holding,
    id: `${accountId}-T${index}`,
    name: `Company ${index}`,
    ticker: `T${index}`,
    accountId,
    valueEur: 100 + index,
  }))
}

function setPortfolio(data: PortfolioLine[], state: Partial<ReturnType<typeof usePortfolio>> = {}) {
  vi.mocked(usePortfolio).mockReturnValue({
    data,
    isLoading: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
    ...state,
  } as unknown as ReturnType<typeof usePortfolio>)
}

const ids = (...accountIds: number[]) => new Set(accountIds)

beforeEach(() => {
  vi.mocked(usePortfolio).mockReset()
  sheetRender.mockReset()
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('PositionsCard', () => {
  it('shows the plan and fund name without the technical Groupama reference', () => {
    const ticker = 'GES-A1B2C3D4E5F6A1B2C3D4E5F6'
    setPortfolio([{ ...holding, ticker, accountType: 'EMPLOYEE_SAVINGS', accountName: 'PEE', name: 'Fonds A', quantity: 0 }])
    render(<PositionsCard accountIds={ids(1)} />)
    const row = screen.getByRole('listitem')
    expect(row).toHaveTextContent('Fonds A')
    expect(row).toHaveTextContent('PEE')
    expect(row).not.toHaveTextContent(ticker)
  })

  it("lists the given accounts' lines, largest first, and nothing for an account without one", () => {
    setPortfolio([
      { ...holding, id: 'small', name: 'Small', valueEur: 50 },
      { ...holding, id: 'other', name: 'Elsewhere', accountId: 2, valueEur: 900 },
      { ...holding, id: 'large', name: 'Large', valueEur: 500 },
    ])

    const { container, rerender } = render(<PositionsCard accountIds={ids(1)} />)

    expect(screen.getByRole('heading', { name: 'accounts.positions.title' })).toBeInTheDocument()
    expect(screen.getAllByRole('listitem').map((row) => row.textContent)).toEqual([
      expect.stringContaining('Large'),
      expect.stringContaining('Small'),
    ])
    expect(screen.queryByText('Elsewhere')).not.toBeInTheDocument()

    rerender(<PositionsCard accountIds={ids(3)} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('names the value and the gain once, in the header, not on every row', () => {
    setPortfolio([holding, { ...holding, id: 'second', name: 'Second' }])

    render(<PositionsCard accountIds={ids(1)} />)

    expect(screen.getAllByText('accounts.positions.columns')).toHaveLength(1)
    expect(screen.queryByText('portfolio.value')).not.toBeInTheDocument()
    // A screen reader reaches a row alone, without the header: the gain is named there too.
    expect(screen.getAllByText('accounts.unrealisedGain')).toHaveLength(2)
    expect(screen.getAllByText('accounts.unrealisedGain')[0]).toHaveClass('sr-only')
  })

  it('offers a search from nine lines, by name, translated label, ticker or account', () => {
    setPortfolio([...manyLines(), euroFund])

    render(<PositionsCard accountIds={ids(1, 7)} />)
    const search = screen.getByRole('searchbox', { name: 'accounts.positions.search' })

    fireEvent.change(search, { target: { value: 'last sync' } })
    expect(screen.getByText('PER euro fund (last sync)')).toBeInTheDocument()
    expect(screen.queryByText('Company 0')).not.toBeInTheDocument()

    fireEvent.change(search, { target: { value: 't4' } })
    expect(screen.getAllByRole('listitem')).toHaveLength(1)
    expect(screen.getByText('Company 4')).toBeInTheDocument()

    fireEvent.change(search, { target: { value: 'nothing like it' } })
    expect(screen.queryAllByRole('listitem')).toHaveLength(0)
    expect(screen.getByText('common.noResults')).toBeInTheDocument()
  })

  it('neither prints the internal code of an unlisted line nor finds the line by it', () => {
    const unlisted = { ...holding, id: 'deal', name: 'Acme Robotics', ticker: 'UNLISTED-0A1B2C3D4E5F6071' }
    setPortfolio([...manyLines(), unlisted])

    const { container } = render(<PositionsCard accountIds={ids(1)} />)
    expect(screen.getByText('Acme Robotics')).toBeInTheDocument()
    expect(container.textContent).not.toContain('UNLISTED')

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'unlisted' } })
    expect(screen.queryByText('Acme Robotics')).not.toBeInTheDocument()
  })

  it('shows no search for a few lines, and drops a query typed on a longer tab', () => {
    setPortfolio([...manyLines(), coin])

    const { rerender } = render(<PositionsCard accountIds={ids(1, 9)} />)
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'company' } })
    expect(screen.queryByText('Bitcoin')).not.toBeInTheDocument()

    // The crypto tab: one line, no field, and the query typed under "All" no longer applies.
    rerender(<PositionsCard accountIds={ids(9)} />)
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument()
    expect(screen.getByText('Bitcoin')).toBeInTheDocument()
  })

  it("opens a holding's sheet on a click or Enter, and leaves a euro fund still", () => {
    setPortfolio([euroFund, holding])

    render(<PositionsCard accountIds={ids(1, 7)} />)

    expect(screen.queryByRole('button', { name: /PER euro fund/ })).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('PER euro fund (last sync)'))
    expect(sheetRender).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: /Air Liquide/ }))
    expect(screen.getByTestId('holding-sheet')).toHaveTextContent('AI.PA')
  })

  it("opens a platform's loan on its loan's sheet, as its account's positions do", () => {
    const loanLine: PortfolioLine = {
      ...holding, id: '20-LPB', name: 'Résidence des Tilleuls', ticker: 'LPB-OPERATION-3F9A2C',
      accountId: 20, accountName: 'La Première Brique (prêts)', accountType: 'CROWDFUNDING',
    }
    const subscription: PortfolioLine = { ...loanLine, id: '20-SUB', name: 'Les Jardins', ticker: 'LPB-SUB-77' }
    setPortfolio([loanLine, subscription])
    render(<PositionsCard accountIds={ids(20)} />)

    fireEvent.click(screen.getByRole('button', { name: /Résidence des Tilleuls/ }))
    expect(screen.getByTestId('loan-sheet')).toHaveTextContent('501')
    expect(screen.queryByTestId('holding-sheet')).not.toBeInTheDocument()
  })

  it('opens the position sheet for a subscription no loan carries yet', () => {
    setPortfolio([{
      ...holding, id: '20-SUB', name: 'Les Jardins', ticker: 'LPB-SUB-77',
      accountId: 20, accountName: 'La Première Brique (prêts)', accountType: 'CROWDFUNDING',
    }])
    render(<PositionsCard accountIds={ids(20)} />)
    fireEvent.click(screen.getByRole('button', { name: /Les Jardins/ }))
    expect(screen.getByTestId('holding-sheet')).toHaveTextContent('LPB-SUB-77')
    expect(screen.queryByTestId('loan-sheet')).not.toBeInTheDocument()
  })

  it("flags a price that is not today's with its date, and says nothing of a live one", () => {
    setPortfolio([{ ...holding, id: 'stale', name: 'Stale fund', priceAsOf: '2026-08-18', priceStale: true }, holding])

    render(<PositionsCard accountIds={ids(1)} />)

    const [stale, live] = screen.getAllByRole('listitem')
    expect(stale).toHaveTextContent('accounts.positions.priceFrom(2026-08-18)')
    expect(live).not.toHaveTextContent('accounts.positions.priceFrom')
    expect(screen.queryByRole('img', { name: 'accounts.priceLive' })).not.toBeInTheDocument()
  })

  it('names a share by its ticker and a coin by its count in its own unit, in the interface language', () => {
    document.documentElement.lang = 'fr'
    setPortfolio([{ ...holding, quantity: 1234.5 }, coin, euroFund])

    try {
      render(<PositionsCard accountIds={ids(1, 7, 9)} />)
      const rows = screen.getAllByRole('listitem')
      // Testing Library folds the U+00A0 into a plain space, so the exact text is read off the node.
      expect(rows[0].querySelector('[data-position-what]')?.textContent).toBe('0,032 BTC · Wallet')
      expect(rows[1].querySelector('[data-position-what]')?.textContent).toBe('PER Caisse d’Epargne')
      // Two words: the count of shares is in the position's sheet.
      expect(rows[2].querySelector('[data-position-what]')?.textContent).toBe('AI.PA · PEA')
    } finally {
      document.documentElement.lang = ''
    }
  })

  it("shows a crowdfunding platform's loan by its account and its loan's gain, not its ticker or a 0 % gain", () => {
    const loanLine: PortfolioLine = {
      ...holding, id: '20-LPB', name: 'Résidence des Tilleuls', ticker: 'LPB-OPERATION-3F9A2C', quantity: 1,
      accountId: 20, accountName: 'La Première Brique (prêts)', accountType: 'CROWDFUNDING', valueEur: 2000, pnlPercent: 0,
    }
    // A line entered by hand on the same account stays an ordinary holding.
    const handLine: PortfolioLine = { ...loanLine, id: '20-HAND', name: 'Saisie', ticker: 'HAND1', valueEur: 100, pnlPercent: 5 }
    setPortfolio([loanLine, handLine])

    render(<PositionsCard accountIds={ids(20)} />)
    const [loanRow, handRow] = screen.getAllByRole('listitem')
    expect(loanRow.querySelector('[data-position-what]')?.textContent).toBe('La Première Brique (prêts)')
    // The loan's own gain, interest over invested, not the line's 0 %.
    expect(loanRow).toHaveTextContent(/\+8[.,]3\s?%/)
    expect(loanRow).not.toHaveTextContent(/\+0[.,]0\s?%/)
    expect(handRow.querySelector('[data-position-what]')?.textContent).toBe('HAND1 · La Première Brique (prêts)')
    expect(handRow).toHaveTextContent('%')
  })

  it('colours a gain or a loss by its sign and leaves zero plain', () => {
    setPortfolio([
      { ...holding, id: 'gain', name: 'GainCo', valueEur: 300, pnlPercent: 12.5 },
      { ...holding, id: 'loss', name: 'LossCo', valueEur: 200, pnlPercent: -4.2 },
      { ...holding, id: 'flat', name: 'FlatCo', valueEur: 100, pnlPercent: 0 },
    ])

    render(<PositionsCard accountIds={ids(1)} />)

    expect(screen.getByText(/^\+12[.,]5\s?%$/)).toHaveClass(POSITIVE_AMOUNT_CLASS)
    expect(screen.getByText(/^-4[.,]2\s?%$/)).toHaveClass(NEGATIVE_AMOUNT_CLASS)
    const flat = screen.getByText(/^0[.,]0\s?%$/)
    expect(flat).not.toHaveClass(POSITIVE_AMOUNT_CLASS)
    expect(flat).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it("shows the holding's mark when one was resolved, and the dark one under the dark palette", async () => {
    vi.stubGlobal('Image', StubImage)
    document.documentElement.classList.add('dark')
    setPortfolio([
      { ...holding, logoUrl: '/api/instrument-logos/AI.PA', logoUrlDark: '/api/instrument-logos/AI.PA?variant=dark' },
    ])

    try {
      const { container } = render(<PositionsCard accountIds={ids(1)} />)
      await waitFor(() => {
        expect(container.querySelector('img')).toHaveAttribute('src', '/api/instrument-logos/AI.PA?variant=dark')
      })
      expect(container.querySelector('img')).toHaveAttribute('alt', 'AI.PA')
    } finally {
      document.documentElement.classList.remove('dark')
    }
  })

  it("shows a crowdfunding platform's mark on its loan's line, read as the platform's name", async () => {
    vi.stubGlobal('Image', StubImage)
    setPortfolio([{
      ...holding, id: '20-LPB', name: 'Résidence des Tilleuls', ticker: 'LPB-OPERATION-3F9A2C', logoUrl: null,
      accountId: 20, accountName: 'La Première Brique (prêts)', accountType: 'CROWDFUNDING',
    }])

    const { container } = render(<PositionsCard accountIds={ids(20)} />)
    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', '/providers/la-premiere-brique.svg')
    })
    expect(container.querySelector('img')).toHaveAttribute('alt', 'La Première Brique')
  })

  it('draws the kind of asset where no mark is known, never initials', async () => {
    vi.stubGlobal('Image', StubImage)
    setPortfolio([
      { ...holding, logoUrl: null },
      { ...coin, logoUrl: '/api/instrument-logos/broken' },
      { ...euroFund, logoUrl: '/api/instrument-logos/EUR' },
    ])

    const { container } = render(<PositionsCard accountIds={ids(1, 7, 9)} />)

    await waitFor(() => expect(container.querySelector('img')).toBeNull())
    const [coinRow, fundRow, holdingRow] = screen.getAllByRole('listitem')
    expect(holdingRow.querySelector('[data-position-mark]')).toHaveAttribute('data-position-mark', 'STOCKS')
    expect(coinRow.querySelector('[data-position-mark]')).toHaveAttribute('data-position-mark', 'CRYPTO')
    // A euro fund has no issuer: no mark is even looked up.
    expect(fundRow.querySelector('[data-position-mark]')).toHaveAttribute('data-position-mark', 'EURO_FUND')
    expect(fundRow.querySelector('[data-slot="avatar"]')).toBeNull()
    expect(holdingRow).not.toHaveTextContent(/\bAL\b/)
  })

  it('says the positions could not be loaded rather than hiding the card, and retries', () => {
    const refetch = vi.fn()
    setPortfolio([], { isError: true, error: new Error('boom'), refetch } as never)

    render(<PositionsCard accountIds={ids(1)} />)

    expect(screen.getByRole('heading', { name: 'accounts.positions.title' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(refetch).toHaveBeenCalled()
  })
})
