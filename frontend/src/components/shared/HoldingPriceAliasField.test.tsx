import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { HoldingPriceAliasField } from './HoldingPriceAliasField'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const mutate = vi.fn()
let target: string | null = null
let editable = true
let isPending = false
let loadFailed = false
let saveFailed = false
const refetch = vi.fn()
const reset = vi.fn()

vi.mock('@/features/analysis/hooks', () => ({
  usePriceAlias: () =>
    loadFailed
      ? { data: undefined, isError: true, refetch, isFetching: false }
      : { data: { ticker: 'FR0000000001', target, editable }, isError: false, refetch, isFetching: false },
  useSetPriceAlias: () => ({ mutate, isPending, isError: saveFailed, reset }),
}))

describe('HoldingPriceAliasField', () => {
  beforeEach(() => {
    mutate.mockReset()
    target = null
    editable = true
    isPending = false
    loadFailed = false
    saveFailed = false
    refetch.mockReset()
    reset.mockReset()
  })

  it('saves the instrument typed, trimmed, and only once something changed', () => {
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    const save = screen.getByRole('button', { name: 'holdings.priceAlias.save' })
    // Astryx keeps a disabled button focusable: aria-disabled, and it ignores the click.
    expect(save).toHaveAttribute('aria-disabled', 'true')
    expect(screen.queryByRole('button', { name: 'holdings.priceAlias.clear' })).toBeNull()

    fireEvent.change(screen.getByLabelText('holdings.priceAlias.label'), {
      target: { value: ' fr0000000002 ' },
    })
    expect(save).not.toHaveAttribute('aria-disabled')
    fireEvent.click(save)

    expect(mutate).toHaveBeenCalledWith(
      { accountId: 7, ticker: 'FR0000000001', target: 'fr0000000002' },
      expect.anything(),
    )
  })

  it('shows the instrument followed and removes it', () => {
    target = 'FR0000000002'
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    expect(screen.getByLabelText('holdings.priceAlias.label')).toHaveValue('FR0000000002')
    fireEvent.click(screen.getByRole('button', { name: 'holdings.priceAlias.clear' }))
    expect(mutate).toHaveBeenCalledWith(
      { accountId: 7, ticker: 'FR0000000001', target: null },
      expect.anything(),
    )
  })

  it('is read-only for a co-owner, who sees the owner\'s choice', () => {
    target = 'FR0000000002'
    editable = false
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    expect(screen.getByText('FR0000000002')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).toBeNull()
    expect(screen.queryByRole('button')).toBeNull()
  })

  it('cannot be edited while a save is pending', () => {
    isPending = true
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    // Astryx keeps a disabled field in the tab order, read-only and marked aria-disabled.
    const field = screen.getByLabelText('holdings.priceAlias.label')
    expect(field).toHaveAttribute('aria-disabled', 'true')
    expect(field).toHaveAttribute('readonly')
  })

  it('offers a retry when the alias could not be loaded', () => {
    loadFailed = true
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    expect(screen.getByRole('alert')).toHaveTextContent('holdings.priceAlias.loadError')
    expect(screen.queryByRole('textbox')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'holdings.priceAlias.retry' }))
    expect(refetch).toHaveBeenCalled()
  })

  it('does not save again when Enter is pressed on an unchanged value', () => {
    target = 'FR0000000002'
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    fireEvent.submit(screen.getByLabelText('holdings.priceAlias.label').closest('form')!)
    expect(mutate).not.toHaveBeenCalled()
  })

  it('marks the field with a save error and clears it once the value changes', () => {
    saveFailed = true
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    // Astryx announces a field's error through its own live region; on the page, the field is
    // marked invalid and described by the message.
    const field = screen.getByLabelText('holdings.priceAlias.label')
    expect(field).toHaveAttribute('aria-invalid', 'true')
    expect(field).toHaveAccessibleDescription(/holdings\.priceAlias\.error/)
    fireEvent.change(screen.getByLabelText('holdings.priceAlias.label'), {
      target: { value: 'FR0000000003' },
    })
    expect(reset).toHaveBeenCalled()
  })
})
