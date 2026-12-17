import '@testing-library/jest-dom/vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'

vi.stubGlobal('localStorage', {
  getItem: () => null,
  setItem: () => undefined,
  removeItem: () => undefined,
  clear: () => undefined,
})
vi.stubGlobal('matchMedia', () => ({
  matches: false,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'en', changeLanguage: vi.fn() },
  }),
}))
vi.mock('@/stores/auth-store', () => ({
  useAuthStore: (selector: (state: { user: null; setUsername: () => void }) => unknown) =>
    selector({ user: null, setUsername: vi.fn() }),
}))
vi.mock('@/stores/app-store', () => {
  const state = {
    demoMode: false,
    desktopMode: false,
    dateFormat: 'locale',
    setDateFormat: vi.fn(),
    hideAmounts: false,
    setHideAmounts: vi.fn(),
    profilePhotos: {},
    setProfilePhoto: vi.fn(),
  }
  return { useAppStore: Object.assign(() => state, { getState: () => state }) }
})
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ format: (value: number) => String(value), amount: (value: number) => String(value) }),
}))
// The Budget section renders the budget's own settings, tested with them in ManageTab.test.
vi.mock('@/pages/budget/ManageTab', () => ({ ManageTab: () => <div>budget settings</div> }))
vi.mock('./security/SecuritySection', () => ({ SecuritySection: () => null }))
vi.mock('./sections/AccessKeysSection', () => ({ AccessKeysSection: () => null }))
vi.mock('./sections/ProfileSection', () => ({ ProfileSection: () => null }))
vi.mock('./sections/ConnectedAppsSection', () => ({ ConnectedAppsSection: () => null }))
vi.mock('./sections/DeletedAccountsSection', () => ({ DeletedAccountsSection: () => null }))

const { SettingsPage } = await import('./SettingsPage')

describe('SettingsPage', () => {
  afterEach(cleanup)

  it('offers installation from the default web settings but not in the desktop app', () => {
    const state = useAppStore.getState()
    const client = new QueryClient()
    const settings = () => (
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>
    )
    const { rerender } = render(settings())
    const install = () => screen.queryByRole('button', { name: 'settings.install.action' })
    expect(install()).toBeVisible()
    try {
      state.desktopMode = true
      rerender(settings())
      expect(install()).not.toBeInTheDocument()
    } finally {
      state.desktopMode = false
    }
  })

  it('links the About section to the canonical GitHub repository without a What\'s new button', () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const repository = 'https://github.com/Cloeille/picsou-finance'
    expect(screen.getByRole('link', { name: /Cloeille\/picsou-finance/ })).toHaveAttribute(
      'href',
      repository,
    )
    expect(screen.getByRole('link', { name: 'whatsNew.starGithub' })).toHaveAttribute(
      'href',
      repository,
    )
    expect(screen.queryByRole('button', { name: 'whatsNew.title' })).not.toBeInTheDocument()
  })

  it('opens the Contributors page from the About section', async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <Routes>
            <Route path="/settings" element={<SettingsPage />} />
            <Route path="/settings/contributors" element={<p>contributors route</p>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const link = screen.getByRole('link', { name: 'settings.contributors.link' })
    expect(link).toHaveAttribute('href', '/settings/contributors')
    fireEvent.click(link)

    expect(await screen.findByText('contributors route')).toBeInTheDocument()
  })

  // The connections page used to be reachable only from the account menu or a reconnect prompt.
  it('opens the connections page from the Sync tab', async () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings?tab=sync']}>
          <Routes>
            <Route path="/settings" element={<SettingsPage />} />
            <Route path="/sync" element={<p>sync route</p>} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('tab', { name: 'settings.tabs.sync' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('button', { name: /settings\.sync\.syncNow/ })).toBeInTheDocument()
    // Only an administrator sets the daily sync times.
    expect(screen.queryByText('admin.syncSchedule.title')).not.toBeInTheDocument()
    const connections = screen.getByRole('link', { name: /settings\.sync\.connections/ })
    expect(connections).toHaveAttribute('href', '/sync')
    fireEvent.click(connections)

    expect(await screen.findByText('sync route')).toBeInTheDocument()
  })

  it('names username controls and supports roving tabIndex & arrow keys on settings tabs', () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const tabs = screen.getAllByRole('tab')
    expect(tabs[0].tabIndex).toBe(0)
    expect(tabs[1].tabIndex).toBe(-1)
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[0].id)

    fireEvent.keyDown(tabs[0], { key: 'ArrowRight' })
    expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
    expect(tabs[1]).toHaveFocus()

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByRole('textbox', { name: 'settings.username' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'common.save' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'common.cancel' })).toBeInTheDocument()
  })

  it('keeps the logo choice out of Appearance: it is a budget preference', () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('tab', { name: 'settings.tabs.appearance' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.queryByRole('switch', { name: 'budget.settings.logoTitle' })).not.toBeInTheDocument()
    expect(screen.queryByText('budget settings')).not.toBeInTheDocument()
  })

  it('opens the budget settings from ?tab=budget, where the former Budget tab now points', () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings?tab=budget#rules']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('tab', { name: 'settings.tabs.budget' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tabpanel')).toHaveTextContent('budget settings')
  })
})
