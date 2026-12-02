import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/auth-store'
import type { FamilyMemberItem } from '@/features/family/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && 'name' in opts ? `${key}:${String(opts.name)}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const state = vi.hoisted(() => ({
  members: [] as FamilyMemberItem[],
}))

const mutation = () => ({ mutate: vi.fn(), reset: vi.fn(), isPending: false, isError: false, error: null })

vi.mock('@/features/family/hooks', () => ({
  useFamilyMembers: () => ({ data: state.members, isLoading: false }),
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

describe('FamilySettingsPage', () => {
  beforeEach(() => {
    state.members = []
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

  it('exposes managed member actions in an accessible overflow menu and hides actions for self', () => {
    state.members = [
      {
        id: 1, displayName: 'Jane', avatarColor: '#000', managed: false, hasLogin: true,
        activated: true, loginName: 'jane', mfaEnabled: false, hasPassword: true, ssoLinked: false,
      },
      {
        id: 2, displayName: 'Bob', avatarColor: '#111', managed: true, hasLogin: false,
        activated: false, loginName: null, mfaEnabled: false, hasPassword: false, ssoLinked: false,
      },
    ]

    render(
      <MemoryRouter initialEntries={['/settings/family']}>
        <Routes>
          <Route path="/settings/family" element={<FamilySettingsPage />} />
        </Routes>
      </MemoryRouter>,
    )

    expect(screen.queryByRole('button', { name: 'common.actionsFor:Jane' })).not.toBeInTheDocument()

    fireEvent.pointerDown(
      screen.getByRole('button', { name: 'common.actionsFor:Bob' }),
      { button: 0, ctrlKey: false },
    )
    expect(screen.getByRole('menuitem', { name: 'family.settings.createLogin' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))
    expect(screen.getByText('family.settings.deleteMemberTitle')).toBeInTheDocument()
  })
})
