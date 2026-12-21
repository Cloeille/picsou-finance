import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet, apiPut, toastError } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPut: vi.fn(),
  toastError: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({ api: { get: apiGet, put: apiPut } }))
vi.mock('sonner', () => ({ toast: { error: toastError } }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

const { AccountsVisibilityTab } = await import('./AccountsVisibilityTab')

// Synthetic accounts: a wallet with one pocket at one provider, a manual account with none.
const ACCOUNTS = [
  { id: 1, name: 'Wallet', type: 'CHECKING', provider: 'Bank One', currency: 'EUR', currentBalance: 10, hidden: false, parentAccountId: null },
  { id: 2, name: 'Pocket', type: 'SAVINGS', provider: 'Bank One', currency: 'EUR', currentBalance: 5, hidden: false, parentAccountId: 1 },
  { id: 3, name: 'Cash box', type: 'CASH', provider: null, currency: 'EUR', currentBalance: 2, hidden: true, parentAccountId: null },
]

function renderTab() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<AccountsVisibilityTab />, { wrapper: Wrapper })
}

const switchFor = (name: string) => within(screen.getByText(name).closest('li') as HTMLElement).getByRole('switch')

describe('AccountsVisibilityTab', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPut.mockReset()
    toastError.mockReset()
    apiGet.mockImplementation((url: string) => {
      if (url === '/accounts') return Promise.resolve({ data: ACCOUNTS })
      return Promise.reject(new Error(`Unexpected GET ${url}`))
    })
  })

  it('groups the accounts by provider, a pocket under its wallet, and shows which ones are on', async () => {
    renderTab()
    expect(await screen.findByRole('heading', { name: 'Bank One' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'sync.visibility.manualGroup' })).toBeInTheDocument()
    // Providers in order, and in each the wallet then its pocket.
    const rows = screen.getAllByRole('listitem').map((item) => item.textContent ?? '')
    expect(rows.map((text) => ['Wallet', 'Pocket', 'Cash box'].find((name) => text.includes(name)))).toEqual(['Wallet', 'Pocket', 'Cash box'])
    expect(switchFor('Wallet')).toBeChecked()
    expect(switchFor('Cash box')).not.toBeChecked()
  })

  it('moves a switch at once and saves it', async () => {
    let resolvePut: (value: unknown) => void = () => {}
    apiPut.mockImplementation(() => new Promise((resolve) => { resolvePut = resolve }))
    renderTab()
    await screen.findByText('Wallet')

    fireEvent.click(switchFor('Wallet'))
    // Before the save answers: the switch already reads off.
    expect(switchFor('Wallet')).not.toBeChecked()
    await waitFor(() => expect(apiPut).toHaveBeenCalledWith('/accounts/1/visibility', { hidden: true }))
    resolvePut({ data: { ...ACCOUNTS[0], hidden: true } })
  })

  it('shows a hidden account by clearing the hidden flag', async () => {
    apiPut.mockResolvedValue({ data: { ...ACCOUNTS[2], hidden: false } })
    renderTab()
    await screen.findByText('Cash box')

    fireEvent.click(switchFor('Cash box'))
    expect(switchFor('Cash box')).toBeChecked()
    await waitFor(() => expect(apiPut).toHaveBeenCalledWith('/accounts/3/visibility', { hidden: false }))
  })

  it('puts a switch back and says so when the save fails', async () => {
    apiPut.mockRejectedValue(new Error('offline'))
    renderTab()
    await screen.findByText('Wallet')

    fireEvent.click(switchFor('Wallet'))
    await waitFor(() => expect(toastError).toHaveBeenCalled())
    expect(switchFor('Wallet')).toBeChecked()
  })
})
