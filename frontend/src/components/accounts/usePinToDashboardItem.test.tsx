import { renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mutation = vi.hoisted(() => ({ mutate: vi.fn(), isPending: false }))
const toastError = vi.hoisted(() => vi.fn())

vi.mock('@/features/accounts/hooks', () => ({ useSetDashboardPinned: () => mutation }))
vi.mock('sonner', () => ({ toast: { error: toastError } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { usePinToDashboardItem } = await import('./usePinToDashboardItem')

describe('usePinToDashboardItem', () => {
  beforeEach(() => {
    mutation.mutate.mockReset()
    mutation.isPending = false
    toastError.mockReset()
  })

  it('offers to pin an unpinned account, and pins it', () => {
    const { result } = renderHook(() => usePinToDashboardItem({ id: 7 }))
    expect(result.current.label).toBe('accounts.pinToDashboard')

    result.current.onClick?.({} as never)
    expect(mutation.mutate).toHaveBeenCalledWith(
      { id: 7, pinned: true },
      expect.objectContaining({ onError: expect.any(Function) }),
    )
  })

  it('offers to unpin a pinned account, and unpins it', () => {
    const { result } = renderHook(() => usePinToDashboardItem({ id: 7, dashboardPinned: true }))
    expect(result.current.label).toBe('accounts.unpinFromDashboard')

    result.current.onClick?.({} as never)
    expect(mutation.mutate).toHaveBeenCalledWith(
      { id: 7, pinned: false },
      expect.objectContaining({ onError: expect.any(Function) }),
    )
  })

  it('shows an error toast when saving the pin fails', () => {
    mutation.mutate.mockImplementation((_vars, opts?: { onError?: (err: unknown) => void }) => {
      opts?.onError?.(new Error('Server down'))
    })
    const { result } = renderHook(() => usePinToDashboardItem({ id: 7 }))
    result.current.onClick?.({} as never)
    expect(toastError).toHaveBeenCalledWith('Server down')
  })

  it('is disabled while the change is saving', () => {
    mutation.isPending = true
    const { result } = renderHook(() => usePinToDashboardItem({ id: 7 }))
    expect(result.current.isDisabled).toBe(true)
  })
})
