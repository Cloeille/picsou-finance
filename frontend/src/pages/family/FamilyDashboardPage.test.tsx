import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/family/hooks', () => ({
  useFamilyDashboard: () => ({
    isLoading: false,
    isError: false,
    refetch: vi.fn(),
    data: {
      totalNetWorthEur: 12000,
      members: [],
      sharedAccounts: [
        {
          id: 1,
          name: 'Livret commun',
          ownerName: 'Jane Doe',
          type: 'LIVRET_A',
          balance: 12000,
          balanceEur: 12000,
          currency: 'EUR',
        },
      ],
      sharedGoals: [],
    },
  }),
}))

const { FamilyDashboardPage } = await import('./FamilyDashboardPage')

describe('FamilyDashboardPage', () => {
  it('translates shared account types via accountTypeLabelKey instead of raw enum codes', () => {
    render(<FamilyDashboardPage />)

    expect(screen.getByText('accountTypes.livretA')).toBeInTheDocument()
    expect(screen.queryByText('accounts.types.LIVRET_A')).not.toBeInTheDocument()
  })
})
