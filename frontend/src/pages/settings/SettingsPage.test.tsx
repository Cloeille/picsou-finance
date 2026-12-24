import '@testing-library/jest-dom/vitest'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { LinkProvider } from '@astryxdesign/core/Link'
import { MemoryRouter, Route, Routes, type InitialEntry } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { RouterLink } from '@/components/layout/RouterLink'
import type { WidthTier } from '@/hooks/use-width-tier'
import { useAppStore } from '@/stores/app-store'

function memoryStorage(): Storage {
  const values = new Map<string, string>()
  return {
    get length() {
      return values.size
    },
    clear: () => values.clear(),
    getItem: (key) => values.get(key) ?? null,
    key: (index) => [...values.keys()][index] ?? null,
    removeItem: (key) => void values.delete(key),
    setItem: (key, value) => void values.set(key, String(value)),
  }
}
vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('matchMedia', () => ({
  matches: false,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
}))

const auth = vi.hoisted(() => ({
  user: null as null | { username: string; role: 'ADMIN' | 'MEMBER'; memberId?: number },
}))
// jsdom has no layout: the tier is set by each test, the wide one by default. Only the list of
// sections reads it, to set its two groups side by side.
const layout = vi.hoisted(() => ({ tier: 'wide' as WidthTier }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'en', changeLanguage: vi.fn() },
  }),
}))
vi.mock('@/stores/auth-store', () => ({
  useAuthStore: (selector: (state: { user: typeof auth.user; setUsername: () => void }) => unknown) =>
    selector({ user: auth.user, setUsername: vi.fn() }),
}))
vi.mock('@/hooks/use-width-tier', () => ({ useWidthTier: () => [() => undefined, layout.tier] }))
vi.mock('@/features/admin/hooks', () => ({
  useInstanceStatus: () => ({ data: undefined, isFetching: false, refetch: vi.fn() }),
  useAdminSettings: () => ({ data: undefined, isLoading: false, isError: false }),
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ format: (value: number) => String(value), amount: (value: number) => String(value) }),
}))
// Each section's own blocks are tested with them; here only which section shows.
vi.mock('@/pages/budget/ManageTab', () => ({ ManageTab: () => <div>budget settings</div> }))
vi.mock('@/pages/admin/AdminSettingsSection', () => ({
  AdminSettingsSection: ({ section }: { section: string }) => <div>admin section {section}</div>,
}))
vi.mock('./security/SecuritySection', () => ({ SecuritySection: () => <div>security settings</div> }))
vi.mock('./sections/DataExportCard', () => ({ DataExportCard: () => <div>data export</div> }))
vi.mock('./security/DesktopLockCard', () => ({ DesktopLockCard: () => null }))
vi.mock('./sections/AccessKeysSection', () => ({ AccessKeysSection: () => null }))
vi.mock('./sections/ProfileSection', () => ({ ProfileSection: () => null }))
vi.mock('./sections/ConnectedAppsSection', () => ({ ConnectedAppsSection: () => null }))
vi.mock('./sections/DeletedAccountsSection', () => ({ DeletedAccountsSection: () => null }))

const { SettingsPage } = await import('./SettingsPage')

function renderSettings(entry: InitialEntry = '/settings') {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter initialEntries={[entry]}>
        <LinkProvider component={RouterLink}>
          <Routes>
            <Route path="/settings" element={<SettingsPage />} />
            <Route path="/settings/contributors" element={<p>contributors route</p>} />
            <Route path="/sync" element={<p>sync route</p>} />
          </Routes>
        </LinkProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

const nav = () => screen.getByRole('navigation', { name: 'settings.title' })
const sectionLink = (labelKey: string) => within(nav()).getByRole('link', { name: labelKey })

describe('SettingsPage', () => {
  beforeEach(() => {
    auth.user = { username: 'jane', role: 'MEMBER', memberId: 1 }
    layout.tier = 'wide'
    useAppStore.setState({ desktopMode: false, advancedMode: false, demoMode: false })
  })
  afterEach(cleanup)

  it('is the list of sections when the address names none, each leading to its own page', () => {
    renderSettings()

    expect(screen.getByRole('heading', { level: 1, name: 'settings.title' })).toBeInTheDocument()
    expect(sectionLink('settings.tabs.budget')).toHaveAttribute('href', '/settings?tab=budget')
    expect(sectionLink('settings.tabs.appearance')).toHaveAttribute('href', '/settings?tab=appearance')
    // No section shows beside the list: it is the whole page.
    expect(screen.queryByRole('region')).not.toBeInTheDocument()
    // A member's own list alone needs no heading of its own.
    expect(within(nav()).queryByText('settings.memberGroup')).not.toBeInTheDocument()
  })

  // The list beside the section repeated the app's own sidebar: two columns of links side by side.
  it('opens a section on its own page, with the way back to the list and no list beside it', () => {
    renderSettings({ pathname: '/settings', search: '?tab=appearance', state: { from: '/settings' } })

    expect(screen.queryByRole('navigation', { name: 'settings.title' })).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 1, name: 'settings.tabs.appearance' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'settings.title' })).toHaveAttribute('href', '/settings')
    expect(screen.getByRole('region', { name: 'settings.tabs.appearance' })).toBeInTheDocument()
    expect(screen.getByRole('radiogroup', { name: 'settings.theme' })).toBeInTheDocument()
    // Hiding the amounts lives in the frame's eye button; the logos are a budget preference.
    expect(screen.queryByText('settings.amounts')).not.toBeInTheDocument()
    expect(screen.queryByRole('switch', { name: 'budget.settings.logoTitle' })).not.toBeInTheDocument()
  })

  it('returns to the page that sent the member to a section', () => {
    renderSettings({ pathname: '/settings', search: '?tab=budget', state: { from: '/budget/categorize' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/budget/categorize')
  })

  it('keeps Administration for administrators, under its own heading', async () => {
    // A member asking for an administration section gets the list, without it.
    renderSettings('/settings?tab=members')
    expect(screen.queryByRole('region')).not.toBeInTheDocument()
    expect(within(nav()).queryByText('admin.title')).not.toBeInTheDocument()
    expect(within(nav()).queryByRole('link', { name: 'admin.tabs.members' })).not.toBeInTheDocument()
    cleanup()

    auth.user = { username: 'admin', role: 'ADMIN', memberId: 1 }
    renderSettings()
    // Two groups, each named.
    expect(within(nav()).getByText('settings.memberGroup')).toBeInTheDocument()
    expect(within(nav()).getByText('admin.title')).toBeInTheDocument()
    expect(sectionLink('admin.tabs.ai')).toHaveAttribute('href', '/settings?tab=ai')
    cleanup()

    renderSettings('/settings?tab=ai')
    expect(screen.getByRole('heading', { level: 1, name: 'admin.tabs.ai' })).toBeInTheDocument()
    expect(await screen.findByText('admin section ai')).toBeInTheDocument()
  })

  it('opens the budget settings from ?tab=budget, where the former Budget tab points', () => {
    renderSettings('/settings?tab=budget#rules')

    expect(screen.getByRole('region', { name: 'settings.tabs.budget' })).toHaveTextContent('budget settings')
  })

  it('opens Security on a return from re-authentication, which it reads', () => {
    renderSettings('/settings?resume=set-password')

    expect(screen.getByRole('heading', { level: 1, name: 'settings.tabs.security' })).toBeInTheDocument()
    expect(screen.getByText('security settings')).toBeInTheDocument()
  })

  it('opens Space and system on a return from the re-authentication of an export, where it resumes', () => {
    renderSettings('/settings?resume=export')

    expect(screen.getByRole('heading', { level: 1, name: 'settings.tabs.system' })).toBeInTheDocument()
    expect(screen.getByText('data export')).toBeInTheDocument()
  })

  it('offers installation on the web but not in the desktop app', () => {
    renderSettings()
    expect(screen.getByRole('button', { name: 'settings.install.action' })).toBeVisible()
    cleanup()

    useAppStore.setState({ desktopMode: true })
    renderSettings()
    expect(screen.queryByRole('button', { name: 'settings.install.action' })).not.toBeInTheDocument()
  })

  it('links the source code and the contributors from Espace et système', async () => {
    renderSettings('/settings?tab=system')

    expect(screen.getByRole('link', { name: /settings\.sourceCode/ })).toHaveAttribute(
      'href',
      'https://github.com/Cloeille/picsou-finance',
    )
    expect(screen.getByRole('link', { name: /settings\.family/ })).toHaveAttribute('href', '/settings/family')
    fireEvent.click(screen.getByRole('link', { name: 'settings.contributors.link' }))
    expect(await screen.findByText('contributors route')).toBeInTheDocument()
  })

  // The connections page used to be reachable only from the account menu or a reconnect prompt.
  it('opens the connections page from Synchronisation', async () => {
    renderSettings('/settings?tab=sync')

    expect(screen.getByRole('button', { name: /settings\.sync\.syncNow/ })).toBeInTheDocument()
    // Only an administrator sets the daily sync times.
    expect(screen.queryByText('admin.syncSchedule.title')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('link', { name: /settings\.sync\.connections/ }))
    expect(await screen.findByText('sync route')).toBeInTheDocument()
  })

  it('edits the username in a dialog from Profile', () => {
    renderSettings('/settings?tab=profile')

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByRole('textbox', { name: 'settings.username' })).toHaveValue('jane')
    expect(within(dialog).getByRole('button', { name: 'common.save' })).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'common.cancel' })).toBeInTheDocument()
  })

  it('shows Applications once advanced mode is on in the desktop app', () => {
    useAppStore.setState({ desktopMode: true, advancedMode: false })
    renderSettings()
    expect(within(nav()).queryByRole('link', { name: 'settings.tabs.api' })).not.toBeInTheDocument()
    cleanup()

    // The switch is in Appearance; the list shows the section on the way back.
    renderSettings('/settings?tab=appearance')
    fireEvent.click(screen.getByRole('switch', { name: 'desktop.advancedMode.title' }))
    expect(useAppStore.getState().advancedMode).toBe(true)
    cleanup()

    renderSettings()
    expect(sectionLink('settings.tabs.api')).toHaveAttribute('href', '/settings?tab=api')
  })
})
