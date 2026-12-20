import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { HoldingResponse } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

let holdings: HoldingResponse[] | undefined = []
let isLoading = false

vi.mock('@/features/accounts/hooks', () => ({
  useHoldingsWithLivePrices: () => ({ data: holdings, isLoading }),
}))

const { AllocationPicker } = await import('./AllocationPicker')

function holding(ticker: string, name: string): HoldingResponse {
  return {
    ticker,
    name,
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
  }
}

beforeEach(() => {
  holdings = [holding('CW8', 'Amundi MSCI World'), holding('ESE', 'BNP S&P 500')]
  isLoading = false
})

describe('AllocationPicker', () => {
  it('offers the account own holdings, never a free-text ticker', () => {
    render(
      <AllocationPicker accountId={2} monthlyAmount={400} allocations={[]} onChange={() => {}} showMissing={false} />,
    )

    expect(screen.getByText('CW8')).toBeInTheDocument()
    expect(screen.getByText('Amundi MSCI World')).toBeInTheDocument()
    // Nothing ticked yet, so no amount field is on screen to type a stray value into.
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('adds and removes a line when its checkbox is toggled', () => {
    const onChange = vi.fn()
    const { rerender } = render(
      <AllocationPicker accountId={2} monthlyAmount={400} allocations={[]} onChange={onChange} showMissing={false} />,
    )

    fireEvent.click(screen.getAllByRole('checkbox')[0])
    expect(onChange).toHaveBeenCalledWith([{ ticker: 'CW8', amount: '' }])

    rerender(
      <AllocationPicker
        accountId={2}
        monthlyAmount={400}
        allocations={[{ ticker: 'CW8', amount: '150' }]}
        onChange={onChange} showMissing={false}
      />,
    )
    fireEvent.click(screen.getAllByRole('checkbox')[0])
    expect(onChange).toHaveBeenLastCalledWith([])
  })

  // A partial split is the normal case, not an error state.
  it('reports what is left when the split covers only part of the amount', () => {
    render(
      <AllocationPicker
        accountId={2}
        monthlyAmount={400}
        allocations={[{ ticker: 'CW8', amount: '150' }]}
        onChange={() => {}} showMissing={false}
      />,
    )

    expect(screen.getByText(/^goals\.allocation\.summaryLeft 150\s\u20ac 250\s\u20ac$/)).toBeInTheDocument()
    expect(screen.queryByText(/goals\.allocation\.summaryOver/)).not.toBeInTheDocument()
  })

  it('flags an over-allocation before the backend has to', () => {
    const { container } = render(
      <AllocationPicker
        accountId={2}
        monthlyAmount={400}
        allocations={[{ ticker: 'CW8', amount: '300' }, { ticker: 'ESE', amount: '250' }]}
        onChange={() => {}} showMissing={false}
      />,
    )

    expect(screen.getByText(/^goals\.allocation\.summaryOver 550\s\u20ac 150\s\u20ac$/)).toHaveClass('text-destructive')
    expect(container.querySelectorAll('.text-destructive')).toHaveLength(1)
  })

  it('asks for an account before offering anything to split', () => {
    render(
      <AllocationPicker accountId={null} monthlyAmount={400} allocations={[]} onChange={() => {}} showMissing={false} />,
    )

    expect(screen.getByText('goals.allocation.pickAccountFirst')).toBeInTheDocument()
  })

  it('says so when the account holds nothing to split across', () => {
    holdings = []
    render(
      <AllocationPicker accountId={2} monthlyAmount={400} allocations={[]} onChange={() => {}} showMissing={false} />,
    )

    expect(screen.getByText('goals.allocation.noHoldings')).toBeInTheDocument()
  })

  // Ticking a box makes an empty field appear: that is the next thing to fill, not a mistake to
  // flag. Once Save is pressed, a line still without an amount says so under its own field.
  it('flags a ticked line with no amount under its field once Save has been pressed', () => {
    const props = { accountId: 2, monthlyAmount: 200, allocations: [{ ticker: 'CW8', amount: '' }], onChange: () => {} }
    const { rerender } = render(<AllocationPicker {...props} showMissing={false} />)

    expect(screen.getByRole('textbox', { name: /goals\.allocation\.amountFor CW8/ })).not.toHaveAttribute('aria-invalid', 'true')
    expect(screen.queryByText('goals.allocation.lineMissing')).not.toBeInTheDocument()

    rerender(<AllocationPicker {...props} showMissing />)
    expect(screen.getByRole('textbox', { name: /goals\.allocation\.amountFor CW8/ })).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText('goals.allocation.lineMissing')).toBeInTheDocument()
  })

  it('says the whole amount is split only when there is an amount to split', () => {
    const { rerender } = render(
      <AllocationPicker accountId={2} monthlyAmount={0} allocations={[{ ticker: 'CW8', amount: '' }]} onChange={() => {}} showMissing={false} />,
    )
    expect(screen.queryByText(/goals\.allocation\.summary/)).not.toBeInTheDocument()

    rerender(
      <AllocationPicker accountId={2} monthlyAmount={300} allocations={[{ ticker: 'CW8', amount: '100' }, { ticker: 'ESE', amount: '200' }]} onChange={() => {}} showMissing={false} />,
    )
    expect(screen.getByText('goals.allocation.summaryExact')).toBeInTheDocument()
  })

  // Whole euros stay whole; a third of 100 keeps its cents rather than rounding to a split that
  // does not add up.
  it('writes whole amounts without cents and keeps them otherwise', () => {
    render(
      <AllocationPicker accountId={2} monthlyAmount={100} allocations={[{ ticker: 'CW8', amount: '33,33' }]} onChange={() => {}} showMissing={false} />,
    )
    expect(screen.getByText(/^goals\.allocation\.summaryLeft 33[.,]33\s\u20ac 66[.,]67\s\u20ac$/)).toBeInTheDocument()
  })

  it('splits the monthly amount equally across checked holdings in one click', () => {
    const onChange = vi.fn()
    render(
      <AllocationPicker
        accountId={2}
        monthlyAmount={200}
        allocations={[{ ticker: 'CW8', amount: '' }, { ticker: 'ESE', amount: '' }]}
        onChange={onChange} showMissing={false}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'goals.allocation.splitEqually' }))
    expect(onChange).toHaveBeenCalledWith([
      { ticker: 'CW8', amount: '100' },
      { ticker: 'ESE', amount: '100' },
    ])
  })
})
