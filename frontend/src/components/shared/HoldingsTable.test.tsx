import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import { StubImage } from '@/test/stubImage'
import type { HoldingResponse } from '@/types/api'
import { useAppStore } from '@/stores/app-store'

vi.mock('react-i18next', () => ({
  // CurrencyDisplay reads i18n.resolvedLanguage to pick its number format.
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { HoldingsTable } = await import('./HoldingsTable')

function holding(partial: Partial<HoldingResponse> & { ticker: string }): HoldingResponse {
  return {
    name: null,
    logoUrl: null,
    quantity: 1,
    averageBuyIn: null,
    currentPrice: null,
    quoteCurrency: 'EUR',
    currentValueEur: null,
    costBasisEur: null,
    pnlEur: null,
    pnlPercent: null,
    priceUpdatedAt: null,
    priceAsOf: null,
    priceStale: false,
    ...partial,
  }
}

const HOLDINGS: HoldingResponse[] = [
  holding({ ticker: 'ESE', name: 'Emerging', quantity: 4, currentValueEur: 200, pnlEur: -30, pnlPercent: -13 }),
  holding({ ticker: 'CW8', name: 'Élan Monde', quantity: 2, currentValueEur: 300, pnlEur: 50, pnlPercent: 20 }),
  // Never priced: every numeric column is null. It must never lead an ascending sort.
  holding({ ticker: 'ZZZ', name: 'Zeta', quantity: 9 }),
  holding({ ticker: 'AAPL', name: 'Apple', quantity: 1, currentValueEur: 100, pnlEur: 10, pnlPercent: 11 }),
]

const GROUPAMA_FUND = holding({ ticker: 'GES-A1B2C3D4E5F6A1B2C3D4E5F6', name: 'Fonds A', quantity: 0, currentValueEur: 30 })

const BTC_LOGO = 'https://coin-images.coingecko.com/coins/images/1/small/bitcoin.png'

const BTC: HoldingResponse = holding({
  ticker: 'BTC', name: 'Bitcoin', logoUrl: BTC_LOGO, quantity: 0.5,
  averageBuyIn: 80, currentPrice: 100, currentValueEur: 50, costBasisEur: 40, pnlEur: 10, pnlPercent: 25,
})

// An equity whose mark has not been stored (yet, or ever): exactly the pre-logo rendering.
const AAPL: HoldingResponse = { ...BTC, ticker: 'AAPL', name: 'Apple', logoUrl: null }

const MC_LOGO = '/api/instrument-logos/MC.PA?v=1759400000'

// An equity whose mark the backend stored: the URL is Picsou's own endpoint, never Yahoo's.
const MC: HoldingResponse = { ...BTC, ticker: 'MC.PA', name: 'LVMH', logoUrl: MC_LOGO }

/** The tickers in render order, one per body row. */
function renderedTickers(): string[] {
  return screen
    .getAllByRole('row')
    .slice(1)
    .map(row => row.getAttribute('data-ticker')!)
}

/** Exact match, not a regex: `holdings.pnl` is a prefix of `holdings.pnlPercent`. */
function header(key: string) {
  return screen.getByRole('button', { name: key })
}

/** The body row showing `ticker`, scoped for queries. */
function rowFor(ticker: string) {
  const row = screen.getByText(ticker).closest('tr')
  if (!row) throw new Error(`no row for ${ticker}`)
  return within(row)
}

describe('HoldingsTable unlisted line', () => {
  it('prints its name and never its internal code', () => {
    const unlisted = holding({ ticker: 'UNLISTED-0A1B2C3D4E5F6071', name: 'Acme Robotics', currentValueEur: 100 })
    const { container } = render(<HoldingsTable holdings={[unlisted]} />)

    expect(screen.getByText('Acme Robotics')).toBeInTheDocument()
    expect(container.textContent).not.toContain('UNLISTED')
  })
})

describe('HoldingsTable sorting', () => {
  it('keeps a regular symbol starting with GES editable and shows its units', async () => {
    const ordinary = holding({ ticker: 'GES-ABC', name: 'Example', quantity: 3 })
    const edit = vi.fn()
    render(<HoldingsTable holdings={[ordinary]} onEdit={edit} />)
    const row = rowFor('Example')
    expect(row.getByText('GES-ABC')).toBeInTheDocument()
    expect(row.getAllByRole('cell')[1]).toHaveTextContent(/^3$/)
    const actions = screen.getByRole('button', { name: 'common.actions' })
    fireEvent.pointerDown(actions, { button: 0, ctrlKey: false })
    fireEvent.click(actions)
    fireEvent.click(await screen.findByRole('menuitem', { name: 'common.edit' }))
    expect(edit).toHaveBeenCalledWith(ordinary)
  })

  it('lets a manual owner edit a private fund without disclosing its key', async () => {
    const edit = vi.fn()
    const { rerender } = render(<HoldingsTable holdings={[GROUPAMA_FUND]} onEdit={edit} />)
    expect(screen.queryByRole('button', { name: 'common.actions' })).not.toBeInTheDocument()

    rerender(<HoldingsTable holdings={[GROUPAMA_FUND]} isManual onEdit={edit} />)
    const actions = screen.getByRole('button', { name: 'common.actions' })
    fireEvent.pointerDown(actions, { button: 0, ctrlKey: false })
    fireEvent.click(actions)
    fireEvent.click(await screen.findByRole('menuitem', { name: 'common.edit' }))
    expect(edit).toHaveBeenCalledWith(GROUPAMA_FUND)

    rerender(<HoldingsTable holdings={[{ ...GROUPAMA_FUND, quantity: 3, averageBuyIn: 8 }]} isManual />)
    expect(rowFor('Fonds A').getAllByRole('cell')[1]).toHaveTextContent(/^3$/)
    expect(screen.queryByText(/GES-/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.actions' })).not.toBeInTheDocument()
  })

  it('distinguishes an unknown Groupama fund unit count from zero', () => {
    render(<HoldingsTable holdings={[GROUPAMA_FUND]} />)
    const cells = rowFor('Fonds A').getAllByRole('cell')
    expect(screen.queryByText(/GES-A1B2C3D4E5F6A1B2C3D4E5F6|dashboard\.shares/)).not.toBeInTheDocument()
    expect(cells[1]).toHaveTextContent(/^—$/)
    expect(cells[3]).toHaveTextContent(/^—$/)
    const money = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
    expect(cells[4].textContent).toBe(money.amount(30))
  })

  it('opens on the largest position, without being asked', () => {
    render(<HoldingsTable holdings={HOLDINGS} />)
    expect(renderedTickers()).toEqual(['CW8', 'ESE', 'AAPL', 'ZZZ'])
  })

  it('flips a column between descending and ascending', () => {
    render(<HoldingsTable holdings={HOLDINGS} />)

    fireEvent.click(header('portfolio.value'))
    expect(renderedTickers()).toEqual(['AAPL', 'ESE', 'CW8', 'ZZZ'])

    fireEvent.click(header('portfolio.value'))
    expect(renderedTickers()).toEqual(['CW8', 'ESE', 'AAPL', 'ZZZ'])
  })

  it('sorts the position column alphabetically by name and the P&L column numerically', () => {
    render(<HoldingsTable holdings={HOLDINGS} />)

    // Apple, Élan Monde, Emerging, Zeta: the accent sorts with its letter, not after the alphabet.
    fireEvent.click(header('holdings.position'))
    expect(renderedTickers()).toEqual(['AAPL', 'CW8', 'ESE', 'ZZZ'])

    fireEvent.click(header('holdings.pnlPercent'))
    expect(renderedTickers()).toEqual(['CW8', 'AAPL', 'ESE', 'ZZZ'])
  })

  // The unpriced line is the reason the comparator treats null as "unknown" rather than as zero:
  // sorted ascending on a loss column it would otherwise sit above a real loss.
  it('leaves an unpriced line at the bottom whichever way a column points', () => {
    render(<HoldingsTable holdings={HOLDINGS} />)

    fireEvent.click(header('holdings.pnl'))
    expect(renderedTickers().at(-1)).toBe('ZZZ')

    fireEvent.click(header('holdings.pnl'))
    expect(renderedTickers().at(-1)).toBe('ZZZ')
  })

  it('reports the active column and direction to assistive technology', () => {
    render(<HoldingsTable holdings={HOLDINGS} />)

    const valueHead = screen.getByRole('columnheader', { name: 'portfolio.value' })
    expect(valueHead).toHaveAttribute('aria-sort', 'descending')
    expect(screen.getByRole('columnheader', { name: 'holdings.position' })).toHaveAttribute('aria-sort', 'none')

    fireEvent.click(header('portfolio.value'))
    expect(valueHead).toHaveAttribute('aria-sort', 'ascending')
  })
})

describe('HoldingsTable logos', () => {
  beforeEach(() => {
    vi.stubGlobal('Image', StubImage)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('renders nothing for an account with no holdings', () => {
    const { container } = render(<HoldingsTable holdings={[]} />)

    expect(container).toBeEmptyDOMElement()
  })

  it('shows the mark beside the ticker when one resolved, and the ticker exactly once', async () => {
    render(<HoldingsTable holdings={[BTC]} />)

    // The count matters as much as the presence: a text fallback here would print "BTC" twice,
    // and this table is the one place a duplicate is visible on a user's own portfolio.
    expect(screen.getAllByText('BTC')).toHaveLength(1)
    // Radix mounts the image only once its probe reports loaded, so the row is asserted on
    // after a tick rather than on first paint.
    await waitFor(() => {
      expect(rowFor('BTC').getByRole('img')).toHaveAttribute('src', BTC_LOGO)
    })
  })

  it('shows a stock row with its stored mark beside the ticker', async () => {
    render(<HoldingsTable holdings={[MC]} />)

    expect(screen.getAllByText('MC.PA')).toHaveLength(1)
    await waitFor(() => {
      expect(rowFor('MC.PA').getByRole('img')).toHaveAttribute('src', MC_LOGO)
    })
    expect(rowFor('MC.PA').getByRole('img')).toHaveAttribute('alt', 'MC.PA')
  })

  it('renders an equity row on its ticker alone, with the empty disc in place of a mark', () => {
    // A share with no stored mark decides what an unresolvable mark looks like, and it must be
    // exactly the rendering from before share logos existed. The disc stays, so the column does
    // not jump when a line with a mark sits next to it.
    render(<HoldingsTable holdings={[AAPL]} />)

    expect(rowFor('AAPL').queryByRole('img')).not.toBeInTheDocument()
    expect(rowFor('AAPL').getByText('AAPL')).toBeInTheDocument()
  })

  it('mixes both without the columns shifting', async () => {
    render(<HoldingsTable holdings={[BTC, AAPL]} />)

    await waitFor(() => {
      expect(rowFor('BTC').getByRole('img')).toBeInTheDocument()
    })
    expect(rowFor('AAPL').queryByRole('img')).not.toBeInTheDocument()
    expect(screen.getByText('accounts.holdings')).toBeInTheDocument()
  })

  it('opens row detail on click and exposes edit, classify, and delete in the actions menu without triggering row select', async () => {
    const onSelect = vi.fn()
    const onEdit = vi.fn()
    const onClassify = vi.fn()
    const onDelete = vi.fn()
    render(
      <HoldingsTable
        holdings={[AAPL]}
        onSelect={onSelect}
        onEdit={onEdit}
        onClassify={onClassify}
        onDelete={onDelete}
      />,
    )

    fireEvent.click(screen.getByText('Apple'))
    expect(onSelect).toHaveBeenCalledTimes(1)
    expect(onSelect).toHaveBeenCalledWith(AAPL)

    const actionsBtn = screen.getByRole('button', { name: 'common.actions' })
    fireEvent.pointerDown(actionsBtn, { button: 0, ctrlKey: false })
    fireEvent.click(actionsBtn)
    expect(onSelect).toHaveBeenCalledTimes(1)

    fireEvent.click(await screen.findByRole('menuitem', { name: 'common.edit' }))
    expect(onEdit).toHaveBeenCalledWith(AAPL)

    fireEvent.pointerDown(actionsBtn, { button: 0, ctrlKey: false })
    fireEvent.click(actionsBtn)
    fireEvent.click(await screen.findByRole('menuitem', { name: 'analysis.classification.action' }))
    expect(onClassify).toHaveBeenCalledWith(AAPL)

    fireEvent.pointerDown(actionsBtn, { button: 0, ctrlKey: false })
    fireEvent.click(actionsBtn)
    fireEvent.click(await screen.findByRole('menuitem', { name: 'common.delete' }))
    expect(onDelete).toHaveBeenCalledWith(AAPL)
    expect(onSelect).toHaveBeenCalledTimes(1)

    // A keyboard reaches the position through its name, a button; a pointer anywhere on the row.
    expect(screen.getByRole('button', { name: 'Apple' })).toBeInTheDocument()
    fireEvent.click(screen.getByText('Apple').closest('tr')!)
    expect(onSelect).toHaveBeenCalledTimes(2)
  })

  it('leaves the name as text, and the row inert, when there is nothing to open', () => {
    const { container } = render(<HoldingsTable holdings={[AAPL]} />)

    expect(screen.queryByRole('button', { name: 'Apple' })).not.toBeInTheDocument()
    expect(container.querySelector('tr.cursor-pointer')).toBeNull()
  })
})

/** Gives every element the width of a card on the given screen, so the table picks its columns. */
function measuredAt(width: number) {
  return vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(
    { width, height: 0, top: 0, left: 0, right: width, bottom: 0, x: 0, y: 0, toJSON: () => ({}) } as DOMRect,
  )
}

function headers(): string[] {
  return screen.getAllByRole('columnheader').map(h => h.textContent!.trim()).filter(Boolean)
}

describe('HoldingsTable columns by width', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('shows manually recorded units on a phone without using the private code as a coin', () => {
    measuredAt(303)
    render(<HoldingsTable holdings={[{ ...GROUPAMA_FUND, quantity: 3 }]} isManual countsInCoins />)
    expect(rowFor('Fonds A').getByText('3 dashboard.shares')).toBeInTheDocument()
    expect(screen.queryByText(/GES-/)).not.toBeInTheDocument()
  })

  it('keeps every column on a wide card, the ticker under the name', () => {
    render(<HoldingsTable holdings={[AAPL]} />)

    expect(headers()).toEqual([
      'holdings.position', 'holdings.quantity', 'holdings.avgBuyIn', 'holdings.assetPrice',
      'portfolio.value', 'holdings.pnl', 'holdings.pnlPercent',
    ])
    expect(rowFor('Apple').getByText('AAPL')).toBeInTheDocument()
  })

  it('drops the quantity and the average price beside a sidebar, the quantity moving under the name', () => {
    measuredAt(660)
    render(<HoldingsTable holdings={[AAPL]} />)

    expect(headers()).toEqual([
      'holdings.position', 'holdings.assetPrice', 'portfolio.value', 'holdings.pnl', 'holdings.pnlPercent',
    ])
    expect(rowFor('Apple').getByText(/^AAPL · .* dashboard\.shares$/)).toBeInTheDocument()
  })

  it('keeps the name and the value on a phone, the gain under the value and read with its name', () => {
    measuredAt(303)
    render(<HoldingsTable holdings={[AAPL]} onEdit={() => {}} />)

    expect(headers()).toEqual(['holdings.position', 'portfolio.value', 'common.actions'])
    const gain = rowFor('Apple').getByText('+25.0%', { exact: false })
    expect(gain).toHaveTextContent('holdings.pnlPercent +25.0%')
    // Once: the gain's own column is gone, not hidden with its text still there.
    expect(screen.getAllByText(/\+25[.,]0/)).toHaveLength(1)
  })

  it('writes a quantity in the reader\'s language', () => {
    // The table used to print the raw number: "0.5" for a French reader.
    document.documentElement.lang = 'fr'
    try {
      render(<HoldingsTable holdings={[BTC]} />)
      expect(rowFor('Bitcoin').getByText('0,5')).toBeInTheDocument()
    } finally {
      document.documentElement.lang = ''
    }
  })

  it('counts a coin in its own unit, the ticker said once', () => {
    measuredAt(303)
    render(<HoldingsTable holdings={[BTC]} countsInCoins />)

    expect(rowFor('Bitcoin').getByText(/^0[.,]5 BTC$/)).toBeInTheDocument()
    expect(screen.queryByText('BTC')).not.toBeInTheDocument()
  })
})

describe('HoldingsTable in privacy mode', () => {
  // A crowdfunding line: one unit whose buy-in and price are the amount the member lent.
  const LOAN: HoldingResponse = holding({
    ticker: 'LPB-LOAN-1', name: 'Le Projet', quantity: 1,
    averageBuyIn: 987654, currentPrice: 987654, currentValueEur: 987654, costBasisEur: 987654,
    pnlEur: 0, pnlPercent: 0,
  })

  function digits(): string {
    return document.body.textContent!.replace(/\D/g, '')
  }

  beforeEach(() => { useAppStore.getState().setHideAmounts(true) })
  afterEach(() => { useAppStore.getState().setHideAmounts(false) })

  it('masks private fund prices entered by the member', () => {
    render(<HoldingsTable holdings={[{ ...GROUPAMA_FUND, quantity: 3, averageBuyIn: 987654, currentPrice: 876543 }]} isManual />)
    expect(digits()).not.toContain('987654')
    expect(digits()).not.toContain('876543')
  })

  it('masks the Groupama value even when there is no unit price', () => {
    render(<HoldingsTable holdings={[GROUPAMA_FUND]} />)
    const cells = rowFor('Fonds A').getAllByRole('cell')
    const money = makeMoneyFormatter({ hidden: true, locale: localeFromLanguage('fr') })
    expect(cells[4].textContent).toBe(money.amount(30))
  })

  it('masks the buy-in and the price when they are the member own figures', () => {
    render(<HoldingsTable holdings={[LOAN]} privatePrices />)

    expect(digits()).not.toContain('987654')
  })

  it('keeps a public quote legible', () => {
    render(<HoldingsTable holdings={[LOAN]} />)

    expect(digits()).toContain('987654')
  })
})

describe('HoldingsTable title', () => {
  it('takes the title it is given, the holdings by default', () => {
    const { unmount } = render(<HoldingsTable holdings={HOLDINGS} />)
    expect(screen.getByText('accounts.holdings')).toBeInTheDocument()
    unmount()

    render(<HoldingsTable holdings={HOLDINGS} title="Other lines" />)
    expect(screen.getByText('Other lines')).toBeInTheDocument()
    expect(screen.queryByText('accounts.holdings')).not.toBeInTheDocument()
  })
})
