import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { DiscoveredRevolutAccount } from '@/types/api'
import { RevolutSelectionCard } from './RevolutSelectionCard'
import { SHOWN } from '@/test/visible-text'

vi.mock('react-i18next', () => ({
  // The balance is formatted in the reader's language.
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

// Synthetic accounts: a wallet with one pocket, and a second wallet on its own.
function account(externalId: string, name: string, parentExternalId: string | null = null): DiscoveredRevolutAccount {
  return { externalId, name, type: 'CHECKING', currency: 'EUR', balance: 100, parentExternalId, alreadyImported: false, transactionCount: 3 }
}
const DISCOVERED = [account('w1', 'Main'), account('p1', 'Holidays', 'w1'), account('w2', 'Travel')]

function renderCard(onConfirm = vi.fn(), discovered = DISCOVERED) {
  render(<RevolutSelectionCard discovered={discovered} onConfirm={onConfirm} />)
  return onConfirm
}

const box = (name: string) => screen.getByRole('checkbox', { name })
const selectAll = () => box('sync.revolut.selection.selectAll')

describe('RevolutSelectionCard', () => {
  it('ticks the wallet of a pocket picked on its own, so the pocket is never imported without it', () => {
    const onConfirm = renderCard()

    fireEvent.click(box('Holidays'))
    expect(box('Main')).toBeChecked()

    fireEvent.click(screen.getByRole('button', { name: 'sync.revolut.selection.confirm' }))
    expect(onConfirm).toHaveBeenCalledWith(['w1', 'p1'])
  })

  it('unticks the pockets of a wallet left out', () => {
    renderCard()
    fireEvent.click(box('Holidays'))

    fireEvent.click(box('Main'))
    expect(box('Holidays')).not.toBeChecked()
  })

  it('shows Select all as partly ticked when some are, and ticks them all when pressed', () => {
    const onConfirm = renderCard()
    expect(selectAll()).not.toBeChecked()
    expect(selectAll()).not.toBePartiallyChecked()

    fireEvent.click(box('Travel'))
    expect(selectAll()).toBePartiallyChecked()

    fireEvent.click(selectAll())
    expect(selectAll()).toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'sync.revolut.selection.confirm' }))
    expect(onConfirm).toHaveBeenCalledWith(['w1', 'p1', 'w2'])
  })

  it('imports nothing until an account is ticked, and says so rather than greying out', () => {
    const onConfirm = renderCard()
    const confirm = screen.getByRole('button', { name: 'sync.revolut.selection.confirm' })
    expect(confirm).not.toHaveAttribute('aria-disabled')
    fireEvent.click(confirm)
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getAllByText('sync.revolut.selection.noneSelected').length).toBeGreaterThan(0)

    fireEvent.click(box('Travel'))
    expect(screen.queryByText('sync.revolut.selection.noneSelected', SHOWN)).not.toBeInTheDocument()
  })

  it('names each account with what it holds, so a box is read with its account', () => {
    renderCard()
    expect(box('Main')).toHaveAccessibleDescription('sync.revolut.selection.transactions')
  })

  it('says an account is already imported rather than its count, never both joined', () => {
    renderCard(vi.fn(), [{ ...account('w9', 'Imported'), alreadyImported: true }])
    expect(box('Imported')).toHaveAccessibleDescription('sync.revolut.selection.alreadyImported')
  })
})
