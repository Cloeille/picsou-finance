import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { Ownership } from '@/types/api'

const { mutate, ownership, lang } = vi.hoisted(() => ({
  mutate: vi.fn(),
  ownership: { current: null as Ownership | null },
  lang: { current: 'en' },
}))

// An interpolated percent is printed after its key, so the tests can read it.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { percent?: string }) => (opts?.percent ? `${key} ${opts.percent}` : key),
    i18n: { language: lang.current, resolvedLanguage: lang.current },
  }),
}))
vi.mock('@/features/accounts/hooks', () => ({
  useOwnership: () => ({ data: ownership.current, isLoading: false }),
  useUpdateOwnership: () => ({ mutate, isPending: false, isError: false, error: null }),
}))
vi.mock('@/features/family/hooks', () => ({ useFamilyMembers: () => ({ data: [] }) }))

const { OwnershipEditor } = await import('./OwnershipEditor')

const SPLIT: Ownership = {
  shares: [
    { memberId: 1, displayName: 'Alex', avatarColor: '#10b981', sharePercent: 60 },
    { memberId: 2, displayName: 'Sam', avatarColor: '#6366f1', sharePercent: 30 },
  ] as Ownership['shares'],
  totalAssigned: 90,
  unassigned: 10,
}

beforeEach(() => {
  mutate.mockReset()
  ownership.current = SPLIT
  lang.current = 'en'
})
afterEach(cleanup)

describe('OwnershipEditor', () => {
  it('reads the split on the page, with what nobody in Picsou holds, and no Save of its own', () => {
    render(<OwnershipEditor accountId={11} canEdit />)

    expect(screen.getByText('Alex')).toBeInTheDocument()
    // Whole shares without a decimal: "100.0%" read as a measurement, not as "all of it".
    expect(screen.getByText('60%')).toBeInTheDocument()
    expect(screen.getByText('property.ownership.unassigned 10%')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.save' })).not.toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('changes the split in a dialog, saves only the holders, and closes once saved', () => {
    mutate.mockImplementation((_vars, opts: { onSuccess: () => void }) => opts.onSuccess())
    render(<OwnershipEditor accountId={11} canEdit />)

    fireEvent.click(screen.getByRole('button', { name: 'property.ownership.edit' }))
    const dialog = screen.getByRole('dialog')
    fireEvent.change(within(dialog).getByLabelText('Sam'), { target: { value: '0' } })
    fireEvent.change(within(dialog).getByLabelText('Alex'), { target: { value: '100' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    // A zero share is no holder: it is left out rather than sent as a row.
    expect(mutate).toHaveBeenCalledWith(
      { id: 11, data: { shares: [{ memberId: 1, sharePercent: 100 }] } },
      expect.anything(),
    )
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('refuses a split over 100 % and says why', () => {
    render(<OwnershipEditor accountId={11} canEdit />)

    fireEvent.click(screen.getByRole('button', { name: 'property.ownership.edit' }))
    const dialog = screen.getByRole('dialog')
    fireEvent.change(within(dialog).getByLabelText('Sam'), { target: { value: '50' } })

    expect(within(dialog).getByRole('alert')).toHaveTextContent('property.ownership.overAllocated')
    // Save stays pressable, as everywhere: the message says why it sends nothing.
    const save = within(dialog).getByRole('button', { name: 'common.save' })
    expect(save).not.toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(save)
    expect(mutate).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('shows a share as the language types it', () => {
    lang.current = 'fr'
    ownership.current = { ...SPLIT, shares: [{ ...SPLIT.shares[0], sharePercent: 33.5 }] as Ownership['shares'] }
    render(<OwnershipEditor accountId={11} canEdit />)

    fireEvent.click(screen.getByRole('button', { name: 'property.ownership.edit' }))
    // A comma in French, as the member would type it, not the stored "33.5".
    expect(within(screen.getByRole('dialog')).getByLabelText('Alex')).toHaveValue('33,5')
  })

  it('gives a co-owner the split to read and nothing to change', () => {
    render(<OwnershipEditor accountId={11} canEdit={false} />)

    expect(screen.getByText('Sam')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'property.ownership.edit' })).not.toBeInTheDocument()
  })
})
