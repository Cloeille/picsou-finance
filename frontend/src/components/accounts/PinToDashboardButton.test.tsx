import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mutation = vi.hoisted(() => ({ mutate: vi.fn(), isPending: false }))
const toastError = vi.hoisted(() => vi.fn())

vi.mock('@/features/accounts/hooks', () => ({ useSetDashboardPinned: () => mutation }))
vi.mock('sonner', () => ({ toast: { error: toastError } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { PinToDashboardButton } = await import('./PinToDashboardButton')

describe('PinToDashboardButton', () => {
  beforeEach(() => {
    mutation.mutate.mockReset()
    mutation.isPending = false
    toastError.mockReset()
  })

  it('pins an unpinned account', () => {
    render(<PinToDashboardButton account={{ id: 7 }} />)
    const button = screen.getByRole('button', { name: 'accounts.pinToDashboard' })
    expect(button).toHaveAttribute('aria-pressed', 'false')
    expect(button.querySelector('svg')).not.toHaveClass('text-primary')
    fireEvent.click(button)
    expect(mutation.mutate).toHaveBeenCalledWith(
      { id: 7, pinned: true },
      expect.objectContaining({ onError: expect.any(Function) }),
    )
  })

  it('unpins a pinned account and highlights the star in primary emerald', () => {
    render(<PinToDashboardButton account={{ id: 7, dashboardPinned: true }} />)
    const button = screen.getByRole('button', { name: 'accounts.pinToDashboard' })
    expect(button).toHaveAttribute('aria-pressed', 'true')
    expect(button.querySelector('svg')).toHaveClass('text-primary')
    fireEvent.click(button)
    expect(mutation.mutate).toHaveBeenCalledWith(
      { id: 7, pinned: false },
      expect.objectContaining({ onError: expect.any(Function) }),
    )
  })

  it('shows an error toast when saving the pin fails', () => {
    mutation.mutate.mockImplementation((_vars, opts?: { onError?: (err: unknown) => void }) => {
      opts?.onError?.(new Error('Server down'))
    })
    render(<PinToDashboardButton account={{ id: 7 }} />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.pinToDashboard' }))
    expect(toastError).toHaveBeenCalledWith('Server down')
  })

  it('stays disabled while the change is saving', () => {
    mutation.isPending = true
    render(<PinToDashboardButton account={{ id: 7 }} />)
    expect(screen.getByRole('button')).toBeDisabled()
  })
})
