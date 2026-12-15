import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import type { Account } from '@/types/api'

const { apiGet, apiPut } = vi.hoisted(() => ({ apiGet: vi.fn(), apiPut: vi.fn() }))

vi.mock('@/lib/api-client', () => ({ api: { get: apiGet, put: apiPut } }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

const { AccountsVisibilityTab } = await import('./AccountsVisibilityTab')

function account(id: number, name: string, hidden: boolean): Account {
  return {
    id,
    name,
    type: 'CHECKING',
    provider: 'Wise',
    currency: 'EUR',
    currentBalance: 100,
    currentBalanceEur: 100,
    lastSyncedAt: null,
    isManual: false,
    color: '#0B6B4F',
    ticker: null,
    logoUrl: null,
    logoKey: null,
    createdAt: '2026-01-01T00:00:00Z',
    hidden,
    listPosition: null,
    listCollapsed: false,
  }
}

const SHOWN = account(1, 'Shown account', false)
const HIDDEN = account(2, 'Hidden account', true)

function renderTab() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<AccountsVisibilityTab />, { wrapper: Wrapper })
}

describe('AccountsVisibilityTab', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPut.mockReset()
    apiGet.mockResolvedValue({ data: [SHOWN, HIDDEN] })
    apiPut.mockResolvedValue({ data: SHOWN })
  })

  it('shows a visible account as on and a hidden one as off', async () => {
    renderTab()

    expect(await screen.findByRole('switch', { name: SHOWN.name })).toBeChecked()
    expect(screen.getByRole('switch', { name: HIDDEN.name })).not.toBeChecked()
  })

  it('hides a visible account when its switch is turned off', async () => {
    renderTab()

    fireEvent.click(await screen.findByRole('switch', { name: SHOWN.name }))

    await vi.waitFor(() =>
      expect(apiPut).toHaveBeenCalledWith(`/accounts/${SHOWN.id}/visibility`, { hidden: true }),
    )
  })

  it('shows a hidden account when its switch is turned on', async () => {
    renderTab()

    fireEvent.click(await screen.findByRole('switch', { name: HIDDEN.name }))

    await vi.waitFor(() =>
      expect(apiPut).toHaveBeenCalledWith(`/accounts/${HIDDEN.id}/visibility`, { hidden: false }),
    )
  })
})
