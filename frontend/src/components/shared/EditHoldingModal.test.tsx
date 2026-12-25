import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AMOUNT_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'
import type { HoldingResponse } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'fr', resolvedLanguage: 'fr' } }),
}))

const { EditHoldingModal } = await import('./EditHoldingModal')

function holding(): HoldingResponse {
  return { ticker: 'BTC', name: 'Bitcoin', quantity: 2, averageBuyIn: 30000 } as unknown as HoldingResponse
}

describe('EditHoldingModal', () => {
  afterEach(() => {
    act(() => useAppStore.setState({ hideAmounts: false }))
  })

  it('derives total invested and average buy-in from each other via the quantity', () => {
    render(<EditHoldingModal open holding={holding()} onSubmit={vi.fn()} onOpenChange={() => {}} />)

    // qty 2, avg 30000 → total seeded to 60000. Editing total updates the average.
    fireEvent.change(screen.getByDisplayValue('60000'), { target: { value: '80000' } })
    expect(screen.getByDisplayValue('40000')).toBeInTheDocument()
  })

  it('keeps the synced quantity legible but read-only, and says why', () => {
    render(<EditHoldingModal open holding={holding()} onSubmit={vi.fn()} onOpenChange={() => {}} quantityReadOnly />)
    const quantity = screen.getByRole('textbox', { name: /holdings\.quantity/ })
    expect(quantity).toHaveValue('2')
    expect(quantity).toHaveAttribute('readonly')
    expect(quantity).toHaveAccessibleDescription(/holdings\.quantitySyncedHint/)
  })

  it('shows a small crypto price whole, with the decimal comma of French', () => {
    const tiny = { ticker: 'PEPE', name: 'Pepe', quantity: 1000000, averageBuyIn: 0.00000012 } as unknown as HoldingResponse
    render(<EditHoldingModal open holding={tiny} onSubmit={vi.fn()} onOpenChange={() => {}} />)
    // Never "1.2e-7", which the field could not read back.
    expect(screen.getByRole('textbox', { name: /holdings\.avgBuyIn/ })).toHaveValue('0,00000012')
    expect(screen.getByRole('textbox', { name: /holdings\.totalInvested/ })).toHaveValue('0,12')
  })

  it('names the holding under its ticker', () => {
    render(<EditHoldingModal open holding={holding()} onSubmit={vi.fn()} onOpenChange={() => {}} />)
    expect(screen.getByText('Bitcoin')).toBeInTheDocument()
  })

  it('accepts a quantity and cost for a former plan under the original private key', async () => {
    const ticker = 'GES-A1B2C3D4E5F6A1B2C3D4E5F6'
    const fund = { ...holding(), name: 'Fonds A', ticker, quantity: 0, averageBuyIn: null }
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<EditHoldingModal open holding={fund} onSubmit={onSubmit} onOpenChange={() => {}} />)

    expect(screen.queryByText(/GES-/)).not.toBeInTheDocument()
    fireEvent.change(screen.getByRole('textbox', { name: /holdings\.quantity/ }), { target: { value: '3' } })
    fireEvent.change(screen.getByRole('textbox', { name: /holdings\.avgBuyIn/ }), { target: { value: '8' } })
    fireEvent.click(screen.getByText('common.save'))
    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith(ticker, 3, 8))
  })

  it('masks a saved private fund price on reopening without changing the saved cost', async () => {
    const ticker = 'GES-A1B2C3D4E5F6A1B2C3D4E5F6'
    const fund = { ...holding(), name: 'Fonds A', ticker, quantity: 3, averageBuyIn: 7 }
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    useAppStore.setState({ hideAmounts: true })
    render(<EditHoldingModal open holding={fund} onSubmit={onSubmit} onOpenChange={() => {}} />)

    expect(screen.getByRole('textbox', { name: /holdings\.avgBuyIn/ })).toHaveValue(AMOUNT_MASK)
    expect(screen.queryByDisplayValue('7')).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('common.save'))
    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith(ticker, 3, 7))
  })

  it('submits the unchanged synced quantity with the edited cost basis', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<EditHoldingModal open holding={holding()} onSubmit={onSubmit} onOpenChange={() => {}} quantityReadOnly />)

    fireEvent.change(screen.getByDisplayValue('30000'), { target: { value: '25000' } })
    fireEvent.click(screen.getByText('common.save'))

    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('BTC', 2, 25000))
  })

  it('blocks submit and shows an error for a zero quantity', () => {
    const onSubmit = vi.fn()
    render(<EditHoldingModal open holding={holding()} onSubmit={onSubmit} onOpenChange={() => {}} />)

    // 0 passes the HTML `required` gate but must be rejected by the JS validation.
    fireEvent.change(screen.getByDisplayValue('2'), { target: { value: '0' } })
    fireEvent.click(screen.getByText('common.save'))

    expect(onSubmit).not.toHaveBeenCalled()
    // On the field itself, which Astryx marks invalid and describes with the message.
    const quantity = screen.getByRole('textbox', { name: /holdings\.quantity/ })
    expect(quantity).toHaveAttribute('aria-invalid', 'true')
    expect(quantity).toHaveAccessibleDescription(/holdings\.quantityInvalid/)
  })

  it('marks a negative cost basis on its field and sends nothing', () => {
    const onSubmit = vi.fn()
    render(<EditHoldingModal open holding={holding()} onSubmit={onSubmit} onOpenChange={() => {}} />)

    fireEvent.change(screen.getByDisplayValue('30000'), { target: { value: '-5' } })
    fireEvent.click(screen.getByText('common.save'))

    expect(onSubmit).not.toHaveBeenCalled()
    expect(screen.getByRole('textbox', { name: /holdings\.avgBuyIn/ })).toHaveAccessibleDescription(/holdings\.costBasisInvalid/)
  })

  it('submits on Enter in a field, as any form', async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined)
    render(<EditHoldingModal open holding={holding()} onSubmit={onSubmit} onOpenChange={() => {}} />)

    fireEvent.submit(screen.getByDisplayValue('2').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('BTC', 2, 30000))
  })

  it('keeps the form open when submission fails', async () => {
    const onSubmit = vi.fn().mockRejectedValue(new Error('boom'))
    const onOpenChange = vi.fn()
    render(<EditHoldingModal open holding={holding()} onSubmit={onSubmit} onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('common.save'))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
    // What went wrong, under the fields, in a banner announced at once.
    expect(await screen.findByText('boom')).toBeInTheDocument()
    expect(screen.getByText('boom').closest('[role="alert"]')).not.toBeNull()
  })
})
