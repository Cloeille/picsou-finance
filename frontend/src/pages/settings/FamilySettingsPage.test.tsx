import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/auth-store'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const mutation = () => ({ mutate: vi.fn(), reset: vi.fn(), isPending: false, isError: false, error: null })

vi.mock('@/features/family/hooks', () => ({
  useFamilyMembers: () => ({ data: [], isLoading: false }),
  useCreateMember: mutation,
  useDeleteMember: mutation,
  useGenerateActivationLink: mutation,
  useSharingSettings: () => ({ data: { sharingLevel: 'NONE', sharedResourceIds: [] }, isLoading: false }),
  useUpdateSharingSettings: mutation,
}))

vi.mock('@/features/accounts/hooks', () => ({
  useAccounts: () => ({ data: [] }),
}))

vi.mock('@/features/goals/hooks', () => ({
  useGoals: () => ({ data: [] }),
}))

const { FamilySettingsPage } = await import('./FamilySettingsPage')

describe('FamilySettingsPage back control', () => {
  beforeEach(() => {
    useAuthStore.setState({
      user: { username: 'jane', role: 'ADMIN', memberId: 1, displayName: 'Jane' },
      isAuthenticated: true,
    })
  })

  it('links back to /settings?tab=system', () => {
    render(
      <MemoryRouter initialEntries={['/settings/family']}>
        <Routes>
          <Route path="/settings/family" element={<FamilySettingsPage />} />
        </Routes>
      </MemoryRouter>,
    )

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/settings?tab=system',
    )
  })
})
