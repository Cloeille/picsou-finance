import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { FamilyDashboard } from '@/features/family/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const state = vi.hoisted(() => ({ data: null as unknown }))

vi.mock('@/features/family/hooks', () => ({
  useFamilyDashboard: () => ({ isLoading: false, isError: false, refetch: vi.fn(), data: state.data }),
}))

const { FamilyDashboardPage } = await import('./FamilyDashboardPage')

const dashboard = (overrides: Partial<FamilyDashboard> = {}): FamilyDashboard => ({
  totalSharedNetWorth: 12000,
  sharedAccounts: [
    { id: 1, name: 'Livret commun', ownerName: 'Jane Doe', type: 'LIVRET_A', balance: 12000, balanceEur: 12000, currency: 'EUR' },
  ],
  sharedGoals: [],
  ...overrides,
})

const goal = (contributions: { memberName: string; amount: number }[]) => ({
  id: 7, ownerName: 'Jane Doe', name: 'Holidays', targetAmount: 2000, currentTotal: 500, contributions,
})

function renderPage() {
  return render(<MemoryRouter><FamilyDashboardPage /></MemoryRouter>)
}

describe('FamilyDashboardPage', () => {
  beforeEach(() => {
    state.data = dashboard()
  })

  it('translates shared account types via accountTypeLabelKey instead of raw enum codes', () => {
    renderPage()

    expect(screen.getByText(/accountTypes\.livretA/)).toBeInTheDocument()
    expect(screen.queryByText(/accounts\.types\.LIVRET_A/)).not.toBeInTheDocument()
  })

  it('leads to the sharing settings, where each member chooses what they share', () => {
    renderPage()

    expect(screen.getByRole('link', { name: 'family.dashboard.manageSharing' })).toHaveAttribute('href', '/settings/family')
  })

  it('says where sharing is chosen when nothing is shared yet', () => {
    state.data = dashboard({ totalSharedNetWorth: 0, sharedAccounts: [], sharedGoals: [] })
    renderPage()

    expect(screen.getByText('family.dashboard.netWorthEmpty')).toBeInTheDocument()
    expect(screen.getByText('family.dashboard.noSharedAccounts')).toBeInTheDocument()
    expect(screen.getByText('family.dashboard.noSharedGoals')).toBeInTheDocument()
  })

  it('lists who put in how much when several members did', () => {
    state.data = dashboard({ sharedGoals: [goal([{ memberName: 'Jane Doe', amount: 300 }, { memberName: 'John Doe', amount: 200 }])] })
    renderPage()

    expect(screen.getByText('family.dashboard.contributions')).toBeInTheDocument()
    expect(screen.getByText('John Doe')).toBeInTheDocument()
  })

  it('leaves the list out when the owner alone put money in, since the amount above says it', () => {
    state.data = dashboard({ sharedGoals: [goal([{ memberName: 'Jane Doe', amount: 500 }])] })
    renderPage()

    expect(screen.queryByText('family.dashboard.contributions')).not.toBeInTheDocument()
  })
})
