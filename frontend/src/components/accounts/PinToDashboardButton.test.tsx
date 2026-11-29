import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mutation = vi.hoisted(() => ({ mutate: vi.fn(), isPending: false }))

vi.mock('@/features/accounts/hooks', () => ({ useSetDashboardPinned: () => mutation }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { PinToDashboardButton } = await import('./PinToDashboardButton')

describe('PinToDashboardButton', () => {
  beforeEach(() => {
    mutation.mutate.mockReset()
    mutation.isPending = false
  })

  it('pins an unpinned account', () => {
    render(<PinToDashboardButton account={{ id: 7 }} />)
    const button = screen.getByRole('button', { name: 'accounts.pinToDashboard' })
    expect(button).toHaveAttribute('aria-pressed', 'false')
    fireEvent.click(button)
    expect(mutation.mutate).toHaveBeenCalledWith({ id: 7, pinned: true })
  })

  it('unpins a pinned account', () => {
    render(<PinToDashboardButton account={{ id: 7, dashboardPinned: true }} />)
    const button = screen.getByRole('button', { name: 'accounts.unpinFromDashboard' })
    expect(button).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(button)
    expect(mutation.mutate).toHaveBeenCalledWith({ id: 7, pinned: false })
  })

  it('stays disabled while the change is saving', () => {
    mutation.isPending = true
    render(<PinToDashboardButton account={{ id: 7 }} />)
    expect(screen.getByRole('button')).toBeDisabled()
  })
})
