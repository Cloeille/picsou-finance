import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { DeletedAccount } from '@/types/api'

const mockUseDeletedAccounts = vi.fn()
const mockMutate = vi.fn()
const mockUseRestoreAccount = vi.fn()
const mockToastSuccess = vi.fn()

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, string>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}))

vi.mock('sonner', () => ({
  toast: { success: (...args: unknown[]) => mockToastSuccess(...args) },
}))

vi.mock('@/features/accounts/hooks', () => ({
  useDeletedAccounts: () => mockUseDeletedAccounts(),
  useRestoreAccount: () => mockUseRestoreAccount(),
}))

vi.mock('@/lib/utils', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/utils')>()
  return {
    ...actual,
    getLocale: () => 'en-US',
    formatDate: (value: string) => value.slice(0, 10),
  }
})

const { DeletedAccountsSection } = await import('./DeletedAccountsSection')

const sampleDeleted: DeletedAccount[] = [
  {
    id: 42,
    name: 'Holiday Jar',
    type: 'SAVINGS',
    provider: 'Wise',
    institutionName: null,
    currency: 'EUR',
    currentBalance: 1200,
    isManual: false,
    deletedAt: '2026-01-12T10:00:00Z',
  },
  {
    id: 43,
    name: 'Old Cash',
    type: 'CHECKING',
    provider: null,
    institutionName: null,
    currency: 'EUR',
    currentBalance: 50,
    isManual: true,
    deletedAt: '2026-01-10T08:00:00Z',
  },
]

describe('DeletedAccountsSection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mockUseRestoreAccount.mockReturnValue({
      mutate: mockMutate,
      isPending: false,
    })
  })

  it('shows the empty message when there are no soft-deleted accounts', () => {
    mockUseDeletedAccounts.mockReturnValue({ data: [], isLoading: false, isError: false, refetch: vi.fn() })
    render(<DeletedAccountsSection />)
    expect(screen.getByText('settings.deletedAccounts.empty')).toBeInTheDocument()
  })

  it('lists deleted accounts with their provider and restores one on click', () => {
    mockUseDeletedAccounts.mockReturnValue({
      data: sampleDeleted,
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
    mockMutate.mockImplementation((_id: number, opts?: { onSuccess?: () => void }) => {
      opts?.onSuccess?.()
    })

    render(<DeletedAccountsSection />)

    expect(screen.getByText('Holiday Jar')).toBeInTheDocument()
    expect(screen.getByText('Wise')).toBeInTheDocument()
    expect(screen.getByText('Old Cash')).toBeInTheDocument()
    expect(screen.getByText('settings.deletedAccounts.manual')).toBeInTheDocument()
    // The source and the date, one a line: no separator joins them.
    expect(screen.getByText('Wise').parentElement).not.toHaveTextContent('·')

    const buttons = screen.getAllByRole('button', { name: 'settings.deletedAccounts.restore' })
    fireEvent.click(buttons[0])

    expect(mockMutate).toHaveBeenCalledWith(42, expect.any(Object))
    expect(mockToastSuccess).toHaveBeenCalledWith(
      'settings.deletedAccounts.restored:{"name":"Holiday Jar"}',
    )
  })

  it('displays the duplicate conflict message when restore returns 409', () => {
    mockUseDeletedAccounts.mockReturnValue({
      data: [sampleDeleted[0]],
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
    mockMutate.mockImplementation((_id: number, opts?: { onError?: (err: unknown) => void }) => {
      opts?.onError?.({
        response: {
          status: 409,
          data: { code: 'ACCOUNT_RESTORE_DUPLICATE', detail: 'duplicate' },
        },
      })
    })

    render(<DeletedAccountsSection />)

    fireEvent.click(screen.getByRole('button', { name: 'settings.deletedAccounts.restore' }))
    expect(screen.getByRole('alert')).toHaveTextContent('settings.deletedAccounts.duplicateError')
  })

  it('displays the removed-wallet message when the wallet behind the account is gone', () => {
    mockUseDeletedAccounts.mockReturnValue({
      data: [sampleDeleted[0]],
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
    mockMutate.mockImplementation((_id: number, opts?: { onError?: (err: unknown) => void }) => {
      opts?.onError?.({
        response: {
          status: 409,
          data: { code: 'ACCOUNT_RESTORE_WALLET_REMOVED', detail: 'wallet removed' },
        },
      })
    })

    render(<DeletedAccountsSection />)

    fireEvent.click(screen.getByRole('button', { name: 'settings.deletedAccounts.restore' }))
    expect(screen.getByRole('alert')).toHaveTextContent('settings.deletedAccounts.walletRemovedError')
  })
})
