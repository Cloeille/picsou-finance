import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { expect, it, vi } from 'vitest'
import type { Account } from '@/types/api'

const get = vi.hoisted(() => vi.fn())
vi.mock('@/lib/api-client', () => ({ api: { get } }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'fr', language: 'fr' } }),
}))
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false, media: query, addEventListener: () => {}, removeEventListener: () => {},
}))

const { FavouriteAccounts } = await import('./FavouriteAccounts')
const { readAsNewProfile } = await import('@/features/family/profile-switch')

const account = {
  id: 1, name: 'Account of A', type: 'CHECKING', currency: 'EUR', currentBalance: 100, currentBalanceEur: 100,
  hidden: false, dashboardPinned: true,
} as Account

// These blocks keep what they had when a read fails: it must be the figures of the member shown.
it("does not keep the previous member's figures under the next one when the read fails", async () => {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  get.mockResolvedValueOnce({ data: [account] })
  render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <FavouriteAccounts holdingAccountIds={new Set()} range="ALL" />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  await waitFor(() => expect(screen.getByText('Account of A')).toBeInTheDocument())

  get.mockRejectedValue({ response: { status: 504 } })
  act(() => readAsNewProfile(queryClient))
  await waitFor(() => expect(screen.getByRole('button', { name: 'common.retry' })).toBeInTheDocument())
  expect(screen.queryByText('Account of A')).not.toBeInTheDocument()
  expect(screen.queryByText('common.refreshFailed')).not.toBeInTheDocument()
})
