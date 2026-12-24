import '@testing-library/jest-dom/vitest'
import { act, render } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'
import type { Account } from '@/types/api'

const hooks = vi.hoisted(() => ({
  useAccounts: vi.fn(),
  usePnl: vi.fn(),
}))

vi.mock('@/features/accounts/hooks', () => ({ useAccounts: hooks.useAccounts }))
vi.mock('@/features/dashboard/hooks', () => ({ usePnl: hooks.usePnl }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { FavouriteAccounts } = await import('./FavouriteAccounts')

function digitsOf(container: HTMLElement): string {
  return (container.textContent ?? '').replace(/\D/g, '')
}

describe('FavouriteAccounts privacy mode', () => {
  beforeEach(() => {
    useAppStore.getState().setHideAmounts(false)
    // Astryx reads the reduced-motion and pointer queries, which jsdom does not implement.
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: false,
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }))
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('masks both balance and PnL amounts when hideAmounts toggles on, keeping percentages legible', () => {
    const pinnedAccount: Account = {
      id: 3,
      name: 'PEA',
      type: 'PEA',
      provider: null,
      currency: 'EUR',
      currentBalance: 987654,
      currentBalanceEur: 987654,
      lastSyncedAt: null,
      isManual: true,
      color: '#000000',
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-01-01T00:00:00Z',
      hidden: false,
      listPosition: null,
      listCollapsed: false,
      dashboardPinned: true,
    }
    hooks.useAccounts.mockReturnValue({ data: [pinnedAccount] })
    hooks.usePnl.mockReturnValue({
      data: {
        total: 987654,
        invested: 864198,
        pnl: 123456,
        pnlPercent: 14.3,
        valueAtFrom: 864198,
        rangePnl: 123456,
        rangePnlPercent: 14.3,
      },
      isLoading: false,
    })

    const { container } = render(
      <MemoryRouter>
        <FavouriteAccounts holdingAccountIds={new Set([3])} pnlFromDate="2026-01-01" range="1Y" />
      </MemoryRouter>,
    )

    expect(digitsOf(container)).toContain('987654')
    expect(digitsOf(container)).toContain('123456')

    act(() => { useAppStore.getState().setHideAmounts(true) })

    expect(digitsOf(container)).not.toContain('987654')
    expect(digitsOf(container)).not.toContain('123456')
    expect(container.textContent).toContain('14')
  })
})
