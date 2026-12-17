import '@testing-library/jest-dom/vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'
import type { BudgetSettings } from '@/types/api'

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
const budgetHooksState = {
  settings: {
    cycleStartDay: 5,
    logoFetchEnabled: false,
    aiAvailable: true,
    aiMode: 'AUTO_HIGH_CONFIDENCE',
    aiConfidenceThreshold: 80,
    currentCycleStart: '2026-01-05',
    currentCycleEnd: '2026-02-04',
  } as BudgetSettings | undefined,
  isError: false,
  refetch: vi.fn(),
  mutate: vi.fn(),
  isPending: false,
  mutateError: false,
  queryCallCount: 0,
}

vi.mock('@/features/auth/hooks', () => ({
  useLogout: () => ({ mutate: vi.fn() }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => {
    budgetHooksState.queryCallCount += 1
    return {
      data: budgetHooksState.settings,
      isError: budgetHooksState.isError,
      refetch: budgetHooksState.refetch,
    }
  },
  useUpdateBudgetSettings: () => ({
    mutate: budgetHooksState.mutate,
    isPending: budgetHooksState.isPending,
    isError: budgetHooksState.mutateError,
  }),
}))
vi.mock('./security/SecuritySection', () => ({ SecuritySection: () => null }))
vi.mock('./sections/AccessKeysSection', () => ({ AccessKeysSection: () => null }))
vi.mock('./sections/ProfileSection', () => ({ ProfileSection: () => null }))
vi.mock('./sections/ConnectedAppsSection', () => ({ ConnectedAppsSection: () => null }))
vi.mock('./sections/DeletedAccountsSection', () => ({ DeletedAccountsSection: () => null }))

const { SettingsPage } = await import('./SettingsPage')

describe('SettingsPage', () => {
  beforeEach(() => {
    budgetHooksState.settings = {
      cycleStartDay: 5,
      logoFetchEnabled: false,
      aiAvailable: true,
      aiMode: 'AUTO_HIGH_CONFIDENCE',
      aiConfidenceThreshold: 80,
      currentCycleStart: '2026-01-05',
      currentCycleEnd: '2026-02-04',
    }
    budgetHooksState.isError = false
    budgetHooksState.refetch = vi.fn()
    budgetHooksState.mutate = vi.fn()
    budgetHooksState.isPending = false
    budgetHooksState.mutateError = false
    budgetHooksState.queryCallCount = 0
  })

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

  it('toggles brand and bank logos on and off from Appearance while preserving other budget settings', () => {
    const { unmount } = render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(budgetHooksState.queryCallCount).toBeGreaterThan(0)
    const toggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(toggle).toHaveAttribute('aria-checked', 'false')
    expect(toggle).toHaveAttribute('aria-describedby', 'appearance-brand-logos-hint')
    expect(toggle).not.toBeDisabled()
    expect(screen.getByText('budget.settings.logoHint')).toBeInTheDocument()

    fireEvent.click(toggle)
    expect(budgetHooksState.mutate).toHaveBeenCalledTimes(1)
    expect(budgetHooksState.mutate).toHaveBeenCalledWith({
      cycleStartDay: 5,
      logoFetchEnabled: true,
      aiMode: 'AUTO_HIGH_CONFIDENCE',
      aiConfidenceThreshold: 80,
    })

    unmount()
    budgetHooksState.mutate.mockClear()
    budgetHooksState.settings = { ...budgetHooksState.settings!, logoFetchEnabled: true }

    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const enabledToggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(enabledToggle).toHaveAttribute('aria-checked', 'true')
    fireEvent.click(enabledToggle)
    expect(budgetHooksState.mutate).toHaveBeenCalledWith({
      cycleStartDay: 5,
      logoFetchEnabled: false,
      aiMode: 'AUTO_HIGH_CONFIDENCE',
      aiConfidenceThreshold: 80,
    })
  })

  it('disables the brand logos switch while saving and surfaces mutation errors', () => {
    budgetHooksState.isPending = true

    const { unmount } = render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const pendingToggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(pendingToggle).toBeDisabled()
    fireEvent.click(pendingToggle)
    expect(budgetHooksState.mutate).not.toHaveBeenCalled()

    unmount()
    budgetHooksState.isPending = false
    budgetHooksState.mutateError = true

    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('alert')).toHaveTextContent('common.error')
    expect(screen.getByRole('switch', { name: 'budget.settings.logoTitle' })).not.toBeDisabled()
  })

  it('disables the switch and offers a retry button when budget settings fail to load', () => {
    budgetHooksState.settings = undefined
    budgetHooksState.isError = true

    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const toggle = screen.getByRole('switch', { name: 'budget.settings.logoTitle' })
    expect(toggle).toBeDisabled()
    expect(screen.getByRole('alert')).toHaveTextContent('budget.settings.error')
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(budgetHooksState.refetch).toHaveBeenCalledTimes(1)
  })

  it('does not fetch budget settings when another settings tab is active', () => {
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(budgetHooksState.queryCallCount).toBe(0)
  })
})
