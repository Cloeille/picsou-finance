import '@testing-library/jest-dom/vitest'
import { afterEach, beforeAll, describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { chooseSelectorOption } from '@/test/astryx-selector'
import { PeerLoanTermsDialog } from './PeerLoanTermsDialog'
import type { Account, PeerLoanDetail, PeerLoanTermsRequest } from '@/types/api'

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

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const simulate = vi.fn()
vi.mock('@/features/peer-loans/hooks', () => ({
  usePeerLoanSimulation: () => ({ mutateAsync: simulate, isPending: false }),
}))

function openDialog(props: {
  initial?: PeerLoanDetail | null
  cashAccounts?: Account[]
  onSubmit?: (data: PeerLoanTermsRequest) => void | Promise<void>
}) {
  const view = render(
    <QueryClientProvider client={new QueryClient()}>
      <PeerLoanTermsDialog
        open={false}
        onOpenChange={() => {}}
        initial={props.initial ?? null}
        cashAccounts={props.cashAccounts ?? []}
        onSubmit={props.onSubmit ?? (() => {})}
      />
    </QueryClientProvider>,
  )
  view.rerender(
    <QueryClientProvider client={new QueryClient()}>
      <PeerLoanTermsDialog
        open
        onOpenChange={() => {}}
        initial={props.initial ?? null}
        cashAccounts={props.cashAccounts ?? []}
        onSubmit={props.onSubmit ?? (() => {})}
      />
    </QueryClientProvider>,
  )
  return view
}

function detail(overrides: Partial<PeerLoanDetail> = {}): PeerLoanDetail {
  return {
    accountId: 16,
    accountName: 'Jean',
    configured: true,
    principal: 500,
    lentAt: '2026-01-01',
    expectedBack: null,
    annualRate: 0.029,
    ratePeriod: 'ANNUAL',
    plannedMonthlyAmount: null,
    plannedMonths: null,
    linkedAccountId: 4,
    linkedAccountName: 'Compte courant',
    note: null,
    closedAt: null,
    principalRemaining: 500,
    interestAccrued: 0,
    interestReceived: 0,
    principalRepaid: 0,
    totalRepaid: 0,
    writtenOff: 0,
    repaidPct: 0,
    scheduledRemaining: null,
    installmentsBehind: null,
    plannedInterest: null,
    repayments: [],
    curve: [],
    ...overrides,
  }
}

const cashAccount = { id: 4, name: 'Compte courant' } as unknown as Account

describe('PeerLoanTermsDialog rate display', () => {
  it('shows a stored rate without floating-point noise', () => {
    openDialog({ initial: detail(), cashAccounts: [cashAccount] })

    // 0.029 * 100 is 2.9000000000000004 in floating point; the dialog must show 2.9, in the
    // member's notation.
    const rate = screen.getByDisplayValue('2,9')
    expect(rate).toBeInTheDocument()
  })

  it('converts a monthly-stated rate for display without noise', () => {
    openDialog({ initial: detail({ annualRate: 0.06, ratePeriod: 'MONTHLY' }), cashAccounts: [cashAccount] })

    expect(screen.getByDisplayValue('0,5')).toBeInTheDocument()
  })

  it('submits a rounded annual rate', async () => {
    const onSubmit = vi.fn()
    openDialog({ initial: detail(), cashAccounts: [cashAccount], onSubmit })

    fireEvent.click(screen.getByText('common.save'))
    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalled())

    const submitted = onSubmit.mock.calls[0][0] as { annualRate: number }
    expect(submitted.annualRate).toBeCloseTo(0.029, 10)
  })
})

describe('PeerLoanTermsDialog default local date', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllEnvs()
  })

  it.each([
    ['Europe/Paris', '2026-06-14T22:30:00Z', '2026-06-15'],
    ['America/New_York', '2026-06-15T02:30:00Z', '2026-06-14'],
  ])('defaults lentAt to the local calendar date in %s', async (tz, instant, expectedDate) => {
    vi.stubEnv('TZ', tz)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(instant))

    const onSubmit = vi.fn()
    openDialog({ initial: null, cashAccounts: [cashAccount], onSubmit })

    fireEvent.change(screen.getByLabelText('peerLoan.fields.principal'), { target: { value: '500' } })
    await chooseSelectorOption(() => screen.getByRole('combobox', { name: /peerLoan\.fields\.linkedAccount/ }), 'Compte courant')
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ lentAt: expectedDate }))
  })
})

describe('PeerLoanTermsDialog checks', () => {
  afterEach(() => simulate.mockReset())

  it('marks each missing field and sends nothing', async () => {
    const onSubmit = vi.fn()
    openDialog({ initial: null, cashAccounts: [cashAccount], onSubmit })

    fireEvent.click(screen.getByText('common.save'))

    expect(await screen.findByText('peerLoan.validation.principal')).toBeInTheDocument()
    expect(screen.getByText('peerLoan.validation.linkedAccount')).toBeInTheDocument()
    expect(screen.getByLabelText('peerLoan.fields.principal')).toHaveAttribute('aria-invalid', 'true')
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('works out the other plan figure on save when only one is typed', async () => {
    simulate.mockResolvedValue({ months: 12, monthlyPayment: 42.5, totalInterest: 10, totalCost: 510 })
    const onSubmit = vi.fn()
    openDialog({ initial: detail(), cashAccounts: [cashAccount], onSubmit })

    fireEvent.change(screen.getByLabelText(/^peerLoan\.fields\.plannedMonths/), { target: { value: '12' } })
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(simulate).toHaveBeenCalledWith(expect.objectContaining({ principal: 500, months: 12 }))
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ plannedMonths: 12, plannedMonthlyAmount: 42.5 }))
  })

  it('asks for a duration or a monthly payment before calculating', async () => {
    openDialog({ initial: detail(), cashAccounts: [cashAccount] })

    fireEvent.click(screen.getByRole('button', { name: 'peerLoan.actions.simulate' }))

    expect(await screen.findByText('peerLoan.validation.plan')).toBeInTheDocument()
    expect(simulate).not.toHaveBeenCalled()
  })

  it('says a refused save in the dialog, which stays open', async () => {
    const onSubmit = vi.fn().mockRejectedValue({ response: { status: 400, data: { message: 'The amount cannot change.' } } })
    openDialog({ initial: detail(), cashAccounts: [cashAccount], onSubmit })

    fireEvent.click(screen.getByText('common.save'))

    // Announced at once, under the fields.
    expect((await screen.findByText('The amount cannot change.')).closest('[role="alert"]')).not.toBeNull()
    expect(screen.getByRole('heading', { name: 'peerLoan.editTerms' })).toBeInTheDocument()
  })
})
