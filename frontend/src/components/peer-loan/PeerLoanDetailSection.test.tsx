import '@testing-library/jest-dom/vitest'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { PeerLoanDetailSection } from './PeerLoanDetailSection'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import en from '@/i18n/locales/en.json'
import type { PeerLoanDetail, PeerLoanRepayment } from '@/types/api'

// The real English strings, so a key missing from the locale fails here instead of rendering
// as its own name; a count picks its plural form, and every placeholder is filled.
const overrides: Record<string, string> = {}

function lookup(key: string): string | undefined {
  if (key in overrides) return overrides[key]
  const value = key.split('.').reduce<unknown>(
    (node, part) => (node && typeof node === 'object' ? (node as Record<string, unknown>)[part] : undefined),
    en,
  )
  return typeof value === 'string' ? value : undefined
}

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const plural = opts?.count != null ? lookup(`${key}_${opts.count === 1 ? 'one' : 'other'}`) : undefined
      return (plural ?? lookup(key) ?? key).replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(opts?.[name] ?? ''))
    },
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const deleteRepayment = vi.fn()
const detail: { current: PeerLoanDetail } = { current: loan([]) }

vi.mock('@/features/peer-loans/hooks', () => ({
  usePeerLoan: () => ({ data: detail.current, isLoading: false, isError: false }),
  useSavePeerLoanTerms: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useAddPeerLoanRepayment: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useUpdatePeerLoanRepayment: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useDeletePeerLoanRepayment: () => ({ mutateAsync: deleteRepayment, isPending: false }),
  useClosePeerLoan: () => ({ mutateAsync: vi.fn(), isPending: false }),
  usePeerLoanSimulation: () => ({ mutateAsync: vi.fn(), isPending: false }),
}))

vi.mock('@/features/accounts/hooks', () => ({
  useAccounts: () => ({ data: [] }),
}))

// The curve's props, read back: the chart itself draws nothing in jsdom.
const chartProps = vi.hoisted(() => ({
  last: null as null | {
    points: { t: number; total: number | null; plan?: number | null }[]
    label: string
    planLabel?: string
    marker?: { t: number; label: string }
    stepped?: boolean
  },
}))
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: (props: NonNullable<typeof chartProps.last>) => {
    chartProps.last = props
    return <div data-testid="value-chart" />
  },
}))

// Mid-December: the demo's lending date is in February, its planned end next March.
const NOW = new Date(2026, 11, 16)

function loan(repayments: PeerLoanRepayment[]): PeerLoanDetail {
  return {
    accountId: 16,
    accountName: 'Jean',
    configured: true,
    principal: 1000,
    lentAt: '2026-01-01',
    principalRemaining: 500,
    interestAccrued: 0,
    interestReceived: 0,
    principalRepaid: 500,
    totalRepaid: 500,
    writtenOff: 0,
    repaidPct: 50,
    repayments,
    curve: [],
  }
}

function row(overrides: Partial<PeerLoanRepayment>): PeerLoanRepayment {
  return {
    id: 1,
    paidOn: '2026-02-01',
    amount: 500,
    kind: 'PRINCIPAL',
    interestPart: 0,
    capitalPart: 500,
    ...overrides,
  }
}

function renderSection() {
  return render(<PeerLoanDetailSection accountId={16} now={NOW} />)
}

/** Opens the menu of the only ledger row, or of the one given by its position. */
function openRowMenu(index = 0) {
  const button = screen.getAllByRole('button', { name: 'Actions' })[index]!
  fireEvent.pointerDown(button, { button: 0, ctrlKey: false })
  fireEvent.click(button)
}

/** A term's value: each fact is a `dt` holding its name, then the `dd` holding its value. */
function value(label: string) {
  return screen.getByText(label).closest('dt')?.nextElementSibling
}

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

beforeEach(() => {
  deleteRepayment.mockReset()
  chartProps.last = null
})

/** Opens the delete confirmation of the only ledger row and returns its dialog. */
async function openDeleteDialog(repayment: PeerLoanRepayment) {
  detail.current = loan([repayment])
  renderSection()
  openRowMenu()
  fireEvent.click(await screen.findByRole('menuitem', { name: 'Delete' }))
  return screen.getByRole('alertdialog')
}

describe('PeerLoanDetailSection delete confirmation', () => {
  it('says the cash movement goes with a repayment Picsou wrote', async () => {
    const dialog = await openDeleteDialog(row({ hasCashLeg: true, cashLegOwned: true }))

    expect(within(dialog).getByText(/will be deleted together with its cash movement/)).toBeInTheDocument()
  })

  it('says a linked transaction stays in its account and is only unlinked', async () => {
    const dialog = await openDeleteDialog(row({ hasCashLeg: true, cashLegOwned: false }))

    expect(within(dialog).getByText(/will be unlinked from the loan/)).toBeInTheDocument()
    expect(within(dialog).getByText(/linked transaction stays in its account/)).toBeInTheDocument()
    expect(within(dialog).queryByText(/together with its cash movement/)).not.toBeInTheDocument()
  })

  it('claims no cash movement for a row that has none', async () => {
    const dialog = await openDeleteDialog(row({ hasCashLeg: false, cashLegOwned: true }))

    expect(within(dialog).getByText(/will be deleted\. The loan balance/)).toBeInTheDocument()
    expect(within(dialog).queryByText(/cash movement/)).not.toBeInTheDocument()
    expect(within(dialog).queryByText(/linked transaction/)).not.toBeInTheDocument()
  })
})

describe('PeerLoanDetailSection edit action', () => {
  it('offers an edit on a repayment Picsou wrote', async () => {
    detail.current = loan([row({ hasCashLeg: true, cashLegOwned: true })])
    renderSection()

    openRowMenu()
    expect(await screen.findByRole('menuitem', { name: 'Edit' })).toBeInTheDocument()
  })

  it('offers none on a repayment linked to a transaction, which the server refuses to edit', async () => {
    detail.current = loan([row({ hasCashLeg: true, cashLegOwned: false })])
    renderSection()

    openRowMenu()
    expect(await screen.findByRole('menuitem', { name: 'Delete' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Edit' })).not.toBeInTheDocument()
  })
})

describe('PeerLoanDetailSection on a closed loan', () => {
  it('adds nor edits nothing, but still lets a repayment be deleted', async () => {
    detail.current = {
      ...loan([row({ kind: 'WRITE_OFF', note: 'Closure write-off', hasCashLeg: false })]),
      closedAt: '2026-11-21',
      principalRemaining: 0,
      writtenOff: 1000,
    }
    renderSection()

    expect(screen.queryByRole('button', { name: 'Add a repayment' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Edit terms' })).not.toBeInTheDocument()
    openRowMenu()
    expect(await screen.findByRole('menuitem', { name: 'Delete' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Edit' })).not.toBeInTheDocument()
  })

  it("shows the closure write-off note in the reader's language", () => {
    overrides['peerLoan.ledger.closureWriteOffNote'] = 'Abandon lors de la clôture'
    detail.current = {
      ...loan([row({ kind: 'WRITE_OFF', note: 'Closure write-off', hasCashLeg: false })]),
      closedAt: '2026-11-21',
      writtenOff: 500,
    }
    renderSection()

    expect(screen.getByText(/Abandon lors de la clôture/)).toBeInTheDocument()
    expect(screen.queryByText(/Closure write-off/)).not.toBeInTheDocument()
    delete overrides['peerLoan.ledger.closureWriteOffNote']
  })
})

describe('PeerLoanDetailSection ledger rows', () => {
  it('puts each fact of a repayment on a line of its own, and its interest under its amount', () => {
    detail.current = loan([row({ note: 'After the holidays', interestPart: 7.24, hasCashLeg: false })])
    renderSection()

    const item = screen.getAllByRole('listitem')[0]
    for (const line of ['Repayment', 'After the holidays', 'No cash movement']) {
      expect(within(item).getByText(line)).toBeInTheDocument()
    }
    expect(within(item).getByText(/^of which .*7[.,]24.* interest$/)).toBeInTheDocument()
    expect(item).not.toHaveTextContent('·')
  })
})

describe('PeerLoanDetailSection signed ledger amounts', () => {
  it('renders repayments with a single sign and semantic colour, and keeps zero unsigned and neutral', () => {
    detail.current = loan([
      row({ id: 1, kind: 'PRINCIPAL', amount: 250 }),
      row({ id: 2, kind: 'WRITE_OFF', amount: 120 }),
      row({ id: 3, kind: 'WRITE_OFF', amount: 0 }),
      row({ id: 4, kind: 'INTEREST', amount: 0 }),
    ])
    const { container } = renderSection()

    const ledgerAmounts = Array.from(container.querySelectorAll('li span.tabular-nums'))
    expect(ledgerAmounts).toHaveLength(4)

    // Ledger renders repayments in reverse chronological order (id 4, 3, 2, 1).
    const [zeroInterest, zeroWriteOff, writeOff, principal] = ledgerAmounts

    expect(principal!.textContent).toMatch(/^\+/)
    expect(principal!.textContent).not.toMatch(/^\+\+/)
    expect(principal).toHaveClass(POSITIVE_AMOUNT_CLASS)

    expect(writeOff!.textContent).toMatch(/^-/)
    expect(writeOff!.textContent).not.toMatch(/^[-−]{2}/)
    expect(writeOff).toHaveClass(NEGATIVE_AMOUNT_CLASS)

    for (const zeroEl of [zeroWriteOff, zeroInterest]) {
      expect(zeroEl!.textContent).not.toMatch(/^[+−-]/)
      expect(zeroEl).not.toHaveClass(POSITIVE_AMOUNT_CLASS)
      expect(zeroEl).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    }
  })
})

describe('PeerLoanDetailSection curve', () => {
  it('draws what was repaid up to today only, against the plan to its end', () => {
    detail.current = {
      ...loan([]),
      plannedMonthlyAmount: 100,
      plannedMonths: 12,
      curve: [
        { date: '2026-11-01', actual: 600, scheduled: 550 },
        { date: '2026-12-16', actual: 500, scheduled: 480 },
        { date: '2027-01-01', actual: 500, scheduled: 450 },
      ],
    }
    renderSection()

    const props = chartProps.last!
    // The capital carried into January is not a fact yet: the solid line stops today.
    expect(props.points.map((p) => p.total)).toEqual([600, 500, null])
    expect(props.points.map((p) => p.plan)).toEqual([550, 480, 450])
    // Each on its calendar day, at local midnight, wherever the reader is.
    expect(new Date(props.points[1]!.t).getDate()).toBe(16)
    expect(props).toMatchObject({ label: 'Still owed', planLabel: 'Planned', stepped: true })
    expect(props.marker).toEqual({ t: NOW.getTime(), label: 'Today' })
  })

  it('names no plan when there is none, and draws nothing from a single point', () => {
    detail.current = {
      ...loan([]),
      curve: [
        { date: '2026-01-01', actual: 1000, scheduled: null },
        { date: '2026-12-16', actual: 500, scheduled: null },
      ],
    }
    const { unmount } = renderSection()
    expect(chartProps.last!.planLabel).toBeUndefined()
    // Today is the last point: no marker at the very edge.
    expect(chartProps.last!.marker).toBeUndefined()
    unmount()

    chartProps.last = null
    detail.current = { ...loan([]), curve: [{ date: '2026-12-16', actual: 500 }] }
    renderSection()
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
  })
})

describe('PeerLoanDetailSection terms', () => {
  it('lists the terms as agreed, a monthly rate monthly and the term in years and months', () => {
    detail.current = {
      ...loan([]),
      annualRate: 0.06,
      ratePeriod: 'MONTHLY',
      plannedMonthlyAmount: 210,
      plannedMonths: 13,
      plannedInterest: 130,
      linkedAccountId: 4,
      linkedAccountName: 'Current account',
    }
    renderSection()

    expect(value('Monthly rate')).toHaveTextContent('0.50%')
    expect(value('Planned term')).toHaveTextContent('1 year and 1 month')
    expect(screen.getByRole('link', { name: 'Current account' })).toHaveAttribute('href', '/accounts/4')
    // With a cash account and a plan, neither hint is needed.
    expect(screen.queryByText(/not counted as spending/)).not.toBeInTheDocument()
    expect(screen.queryByText(/No forecast set/)).not.toBeInTheDocument()
  })

  it('says what is missing: a cash account to keep the loan out of spending, a plan to forecast', () => {
    detail.current = loan([])
    renderSection()

    expect(screen.getByText(/not counted as spending/)).toBeInTheDocument()
    expect(screen.getByText(/No forecast set/)).toBeInTheDocument()
    expect(screen.queryByText('Monthly rate')).not.toBeInTheDocument()
    expect(screen.queryByText('Annual rate')).not.toBeInTheDocument()
  })

  it('asks for the terms of a loan created without them, and shows nothing else', () => {
    detail.current = { ...loan([row({})]), configured: false }
    renderSection()

    expect(screen.getByRole('button', { name: 'Set up the loan' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Add a repayment' })).not.toBeInTheDocument()
    expect(screen.queryByText('Repayments')).not.toBeInTheDocument()
  })
})
