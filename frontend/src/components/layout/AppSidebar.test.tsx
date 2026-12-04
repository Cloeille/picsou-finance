import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import type { FamilyMemberItem } from '@/features/family/api'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (key) => m.get(key) ?? null,
    setItem: (key, value) => void m.set(key, String(value)),
    removeItem: (key) => void m.delete(key),
    clear: () => m.clear(),
    key: (index) => [...m.keys()][index] ?? null,
    get length() { return m.size },
  } as Storage
}

vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())

const { listMembers } = vi.hoisted(() => ({ listMembers: vi.fn() }))

vi.mock('@/features/family/api', () => ({
  familyApi: {
    listMembers,
  },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'fr', changeLanguage: () => {} },
  }),
}))

const { AppSidebar } = await import('./AppSidebar')
const { useAuthStore } = await import('@/stores/auth-store')
const { useAppStore } = await import('@/stores/app-store')
const { useProfileStore } = await import('@/stores/profile-store')

function member(overrides: Partial<FamilyMemberItem>): FamilyMemberItem {
  return {
    id: 2,
    displayName: 'Lou',
    avatarColor: '#2563eb',
    managed: true,
    hasLogin: false,
    activated: false,
    loginName: null,
    mfaEnabled: false,
    hasPassword: true,
    ssoLinked: false,
    ...overrides,
  }
}

function makeClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })
}

function CurrentPath() {
  return <output data-testid="current-path">{useLocation().pathname}</output>
}

function renderSidebar(queryClient = makeClient(), initialPath = '/') {
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={[initialPath]}>
          {children}
          <CurrentPath />
        </MemoryRouter>
      </QueryClientProvider>
    )
  }

  render(<AppSidebar />, { wrapper: Wrapper })
  return queryClient
}

function openAccountMenu(name = 'nav.account') {
  fireEvent.pointerDown(screen.getByRole('button', { name }), {
    button: 0,
    ctrlKey: false,
  })
}

describe('AppSidebar profile switcher', () => {
  beforeEach(() => {
    listMembers.mockReset()
    listMembers.mockResolvedValue([])
    useAuthStore.getState().logout()
    useAppStore.getState().setDemoMode(false)
    useAppStore.getState().setHideAmounts(false)
    useProfileStore.getState().reset()
  })

  it('renders the Picsou coin wordmark with accessible name', () => {
    renderSidebar()
    expect(screen.getByRole('img', { name: 'Picsou' })).toBeInTheDocument()
  })

  it('does not load family members for non-admin users, and hides profile switching from their account menu', async () => {
    useAuthStore.getState().login({ username: 'robin', role: 'MEMBER', memberId: 7, displayName: 'Robin' })

    renderSidebar()

    await screen.findByText('Robin')

    openAccountMenu()
    expect(await screen.findByRole('menuitem', { name: 'nav.settings' })).toHaveAttribute('href', '/settings')
    expect(screen.getByRole('menuitem', { name: 'settings.logout' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitemradio')).not.toBeInTheDocument()
    expect(listMembers).not.toHaveBeenCalled()
  })

  it('lets an admin switch to a managed profile and back to their own account', async () => {
    listMembers.mockResolvedValue([
      member({ id: 2, displayName: 'Lou', managed: true, activated: false }),
      member({ id: 3, displayName: 'Maya', managed: true, hasLogin: true, activated: true }),
    ])
    useAuthStore.getState().login({ username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' })
    const queryClient = renderSidebar()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

    await screen.findByText('Chloe')
    expect(listMembers).toHaveBeenCalledTimes(1)

    openAccountMenu()
    expect(await screen.findByRole('menuitemradio', { name: /Lou/ })).toBeInTheDocument()
    expect(screen.queryByRole('menuitemradio', { name: /Maya/ })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('menuitemradio', { name: /Lou/ }))

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBe(2))
    expect(invalidateSpy).toHaveBeenCalled()
    expect(await screen.findByText('Lou')).toBeInTheDocument()

    openAccountMenu()
    fireEvent.click(await screen.findByRole('menuitemradio', { name: /Chloe/ }))

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBeNull())
    expect(invalidateSpy).toHaveBeenCalledTimes(2)
  })

  it('auto-resets activeMemberId when the impersonated member is deleted or activated', async () => {
    listMembers.mockResolvedValue([
      member({ id: 3, displayName: 'Maya', managed: true, hasLogin: true, activated: true }),
    ])
    useAuthStore.getState().login({ username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' })
    useProfileStore.getState().setActiveMember(2)

    const queryClient = renderSidebar()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBeNull())
    expect(invalidateSpy).toHaveBeenCalled()
    expect(await screen.findByText('Chloe')).toBeInTheDocument()
  })
})


describe('AppSidebar account menu sync entry', () => {
  const side = 'top'
  beforeEach(() => {
    listMembers.mockReset()
    listMembers.mockResolvedValue([])
    useAuthStore.getState().logout()
    useAppStore.getState().setDemoMode(false)
    useAppStore.getState().setHideAmounts(false)
    useProfileStore.getState().reset()
    useAuthStore.getState().login({ username: 'robin', role: 'MEMBER', memberId: 7, displayName: 'Robin' })
  })

  it(`opens the menu on the ${side} side of the profile trigger`, async () => {
    renderSidebar()

    openAccountMenu()
    expect(await screen.findByRole('menu')).toHaveAttribute('data-side', side)
  })

  it('navigates to /sync from the account menu', async () => {
    renderSidebar()

    openAccountMenu()
    const sync = await screen.findByRole('menuitem', { name: 'nav.sync' })
    expect(sync).toHaveAttribute('href', '/sync')
    expect(sync).not.toHaveAttribute('aria-current')

    fireEvent.click(sync)
    expect(screen.getByTestId('current-path')).toHaveTextContent('/sync')
  })

  it('marks the sync entry as the current page on /sync', async () => {
    renderSidebar(makeClient(), '/sync')

    openAccountMenu()
    expect(await screen.findByRole('menuitem', { name: 'nav.sync' })).toHaveAttribute('aria-current', 'page')
  })
})

describe('AppSidebar privacy toggle', () => {
  beforeEach(() => {
    listMembers.mockReset()
    listMembers.mockResolvedValue([])
    useAuthStore.getState().logout()
    useAppStore.getState().setDemoMode(false)
    useAppStore.getState().setHideAmounts(false)
    useProfileStore.getState().reset()
  })

  it('hides and reveals every amount in the app from the account menu', async () => {
    renderSidebar()

    openAccountMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'nav.hideAmounts' }))

    expect(useAppStore.getState().hideAmounts).toBe(true)

    openAccountMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'nav.showAmounts' }))
    expect(useAppStore.getState().hideAmounts).toBe(false)
  })

  it('persists the choice, because a refresh mid-demo must not reveal anything', async () => {
    renderSidebar()
    openAccountMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'nav.hideAmounts' }))

    // Written deliberately: `partialize` in app-store is an allowlist, so leaving the field out
    // fails silently -- no type error, no runtime error, the setting simply does not survive a
    // reload. Nothing else in the suite would notice.
    const stored = JSON.parse(localStorage.getItem('picsou-app') ?? '{}')
    expect(stored.state.hideAmounts).toBe(true)
  })
})
