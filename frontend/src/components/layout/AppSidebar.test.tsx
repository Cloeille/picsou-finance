import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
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

const { LinkProvider } = await import('@astryxdesign/core/Link')
const { AppSidebar } = await import('./AppSidebar')
const { RouterLink } = await import('./RouterLink')
// A namespace, not a destructured name: money-guard reads `{ use…Amounts… }` as an amount in JSX.
const hideAmounts = await import('@/hooks/use-hide-amounts-shortcut')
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
  // AppLayout's providers: Astryx links route through React Router, and the shortcut listens.
  function Shortcut() {
    hideAmounts.useHideAmountsShortcut()
    return null
  }
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={[initialPath]}>
          <LinkProvider component={RouterLink}>
            {children}
            <Shortcut />
            <CurrentPath />
          </LinkProvider>
        </MemoryRouter>
      </QueryClientProvider>
    )
  }

  render(<AppSidebar />, { wrapper: Wrapper })
  return queryClient
}

function openAccountMenu() {
  fireEvent.click(screen.getByRole('button', { name: 'nav.account' }))
}

function resetStores() {
  listMembers.mockReset()
  listMembers.mockResolvedValue([])
  useAuthStore.getState().logout()
  useAppStore.getState().setDemoMode(false)
  useAppStore.getState().setHideAmounts(false)
  useProfileStore.getState().reset()
}

describe('AppSidebar destinations', () => {
  beforeEach(resetStores)

  it('renders the Picsou coin wordmark as a link home', () => {
    renderSidebar()
    expect(screen.getByRole('img', { name: 'Picsou' }).closest('a')).toHaveAttribute('href', '/')
  })

  it('lists the destinations in the order a household opens them, then the household group', () => {
    renderSidebar()
    const [main, household] = screen.getAllByRole('group')
    const rows = (group: HTMLElement) => within(group).getAllByRole('link').map((link) => link.getAttribute('href'))
    expect(rows(main)).toEqual(['/', '/accounts', '/budget', '/goals', '/analysis'])
    expect(rows(household)).toEqual(['/family', '/settings'])
    expect(within(household).getByText('nav.household')).toBeInTheDocument()
  })

  it('marks the destination of the page shown, its sub-pages included, and nothing else', () => {
    renderSidebar(makeClient(), '/settings/family')
    const current = screen.getAllByRole('link').filter((link) => link.getAttribute('aria-current') === 'page')
    expect(current.map((link) => link.getAttribute('href'))).toEqual(['/settings'])
  })

  it('keeps Accounts lit on the connections page, which belongs to it', () => {
    renderSidebar(makeClient(), '/sync?tab=bnp')
    const current = screen.getAllByRole('link').filter((link) => link.getAttribute('aria-current') === 'page')
    expect(current.map((link) => link.getAttribute('href'))).toEqual(['/accounts'])
  })

  it('changes page without reloading the app', () => {
    renderSidebar()
    fireEvent.click(screen.getByRole('link', { name: 'nav.budget' }))
    expect(screen.getByTestId('current-path')).toHaveTextContent('/budget')
  })
})

describe('AppSidebar profile switcher', () => {
  beforeEach(resetStores)

  it('does not load family members for non-admin users, and hides profile switching from their account menu', async () => {
    useAuthStore.getState().login({ username: 'robin', role: 'MEMBER', memberId: 7, displayName: 'Robin' })

    renderSidebar()

    await screen.findByText('Robin')
    expect(screen.getByText('nav.account')).toBeInTheDocument()

    openAccountMenu()
    expect(await screen.findByRole('menuitem', { name: 'settings.logout' })).toBeInTheDocument()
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
    queryClient.setQueryData(['accounts'], [{ name: 'Account of Chloe' }])

    await screen.findByText('Chloe')
    expect(listMembers).toHaveBeenCalledTimes(1)

    openAccountMenu()
    expect(await screen.findByRole('menuitemradio', { name: /Lou/ })).toBeInTheDocument()
    expect(screen.queryByRole('menuitemradio', { name: /Maya/ })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('menuitemradio', { name: /Lou/ }))

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBe(2))
    expect(invalidateSpy).toHaveBeenCalled()
    expect(queryClient.getQueryData(['accounts'])).toBeUndefined()
    queryClient.setQueryData(['accounts'], [{ name: 'Account of Lou' }])
    // The account row now names the profile shown.
    const trigger = screen.getByRole('button', { name: 'nav.account' })
    expect(await within(trigger).findByText('Lou')).toBeInTheDocument()
    expect(within(trigger).getByText('nav.managedProfile')).toBeInTheDocument()

    openAccountMenu()
    fireEvent.click(await screen.findByRole('menuitemradio', { name: /Chloe/ }))

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBeNull())
    expect(invalidateSpy).toHaveBeenCalledTimes(2)
    expect(queryClient.getQueryData(['accounts'])).toBeUndefined()
  })

  it('auto-resets activeMemberId when the impersonated member is deleted or activated', async () => {
    listMembers.mockResolvedValue([
      member({ id: 3, displayName: 'Maya', managed: true, hasLogin: true, activated: true }),
    ])
    useAuthStore.getState().login({ username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' })
    useProfileStore.getState().setActiveMember(2)

    const queryClient = makeClient()
    queryClient.setQueryData(['accounts'], [{ name: 'Account of a member gone' }])
    renderSidebar(queryClient)
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

    await waitFor(() => expect(useProfileStore.getState().activeMemberId).toBeNull())
    expect(invalidateSpy).toHaveBeenCalled()
    expect(queryClient.getQueryData(['accounts'])).toBeUndefined()
    expect(await screen.findByText('Chloe')).toBeInTheDocument()
  })
})

describe('AppSidebar account menu', () => {
  beforeEach(() => {
    resetStores()
    useAuthStore.getState().login({ username: 'robin', role: 'MEMBER', memberId: 7, displayName: 'Robin' })
  })

  it('opens the profile settings, and no longer the connections, which moved into Accounts', async () => {
    renderSidebar()

    openAccountMenu()
    const profile = await screen.findByRole('menuitem', { name: 'settings.tabs.profile' })
    expect(profile).toHaveAttribute('href', '/settings?tab=profile')
    expect(screen.queryByRole('menuitem', { name: /sync/ })).not.toBeInTheDocument()

    fireEvent.click(profile)
    expect(screen.getByTestId('current-path')).toHaveTextContent('/settings')
  })
})

describe('AppSidebar privacy toggle', () => {
  beforeEach(resetStores)

  it('hides and reveals every amount in the app with the eye button', () => {
    renderSidebar()

    fireEvent.click(screen.getByRole('button', { name: 'nav.hideAmounts' }))
    expect(useAppStore.getState().hideAmounts).toBe(true)

    fireEvent.click(screen.getByRole('button', { name: 'nav.showAmounts' }))
    expect(useAppStore.getState().hideAmounts).toBe(false)
  })

  it('persists the choice, because a refresh mid-demo must not reveal anything', () => {
    renderSidebar()
    fireEvent.click(screen.getByRole('button', { name: 'nav.hideAmounts' }))

    // Written deliberately: `partialize` in app-store is an allowlist, so leaving the field out
    // fails silently -- no type error, no runtime error, the setting simply does not survive a
    // reload. Nothing else in the suite would notice.
    const stored = JSON.parse(localStorage.getItem('picsou-app') ?? '{}')
    expect(stored.state.hideAmounts).toBe(true)
  })

  it('toggles with Alt+Shift+H anywhere, but not while typing in a field', () => {
    renderSidebar()
    const press = (target: Element, init: KeyboardEventInit = {}) =>
      fireEvent.keyDown(target, { code: 'KeyH', key: 'H', altKey: true, shiftKey: true, ...init })

    press(document.body)
    expect(useAppStore.getState().hideAmounts).toBe(true)
    press(document.body, { altKey: false })
    press(document.body, { metaKey: true })
    expect(useAppStore.getState().hideAmounts).toBe(true)

    const field = document.createElement('input')
    document.body.append(field)
    press(field)
    expect(useAppStore.getState().hideAmounts).toBe(true)
    field.remove()

    press(document.body)
    expect(useAppStore.getState().hideAmounts).toBe(false)
  })
})

describe('AppSidebar Christmas tree', () => {
  beforeEach(() => {
    resetStores()
    useAppStore.setState({ christmasMode: 'snowing', dismissedWhatsNewVersion: null })
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 11, 16, 10))
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('stands in the menu in season, and stays once the release card is closed', () => {
    renderSidebar()
    expect(screen.getByTestId('christmas-tree')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.dismiss' }))
    expect(screen.getByTestId('christmas-tree')).toBeInTheDocument()
  })

  it('goes with the mode, which a reload keeps, and with the season', () => {
    useAppStore.getState().setChristmasMode('off')
    renderSidebar()
    expect(screen.queryByTestId('christmas-tree')).not.toBeInTheDocument()
    // `partialize` again: left out of it, the mode would come back with every reload.
    expect(JSON.parse(localStorage.getItem('picsou-app') ?? '{}').state.christmasMode).toBe('off')

    useAppStore.setState({ christmasMode: 'snowing' })
    vi.setSystemTime(new Date(2027, 1, 10, 10))
    renderSidebar()
    expect(screen.queryByTestId('christmas-tree')).not.toBeInTheDocument()
  })
})
