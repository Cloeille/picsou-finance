import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { HoldingPriceAliasField } from './HoldingPriceAliasField'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const mutate = vi.fn()
let target: string | null = null

vi.mock('@/features/analysis/hooks', () => ({
  usePriceAlias: () => ({ data: { ticker: 'FR0000000001', target } }),
  useSetPriceAlias: () => ({ mutate, isPending: false, isError: false }),
}))

describe('HoldingPriceAliasField', () => {
  beforeEach(() => {
    mutate.mockReset()
    target = null
  })

  it('saves the instrument typed, trimmed, and only once something changed', () => {
    render(<HoldingPriceAliasField accountId={7} ticker="FR0000000001" open />)
    const save = screen.getByRole('button', { name: 'holdings.priceAlias.save' })
    expect(save).toBeDisabled()
    expect(screen.queryByRole('button', { name: 'holdings.priceAlias.clear' })).toBeNull()

    fireEvent.change(screen.getByLabelText('holdings.priceAlias.label'), {
      target: { value: ' fr0000000002 ' },
    })
    expect(save).toBeEnabled()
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
})
