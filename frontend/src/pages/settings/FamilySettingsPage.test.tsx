import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SharingSettings } from '@/features/family/api'
import en from '@/i18n/locales/en.json'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replaceAll(`{{${k}}}`, String(v)), str)
    },
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const family = vi.hoisted(() => ({ getSharingSettings: vi.fn(), updateSharingSettings: vi.fn() }))
vi.mock('@/features/family/api', () => ({ familyApi: family }))
vi.mock('@/features/accounts/hooks', () => ({
  useAccounts: () => ({
    data: [
      { id: 10, name: 'Checking', hidden: false },
      { id: 11, name: 'Savings', hidden: false },
      { id: 12, name: 'Old card', hidden: true },
    ],
  }),
}))
vi.mock('@/features/goals/hooks', () => ({ useGoals: () => ({ data: [{ id: 20, name: 'Holidays' }] }) }))
const { toast } = vi.hoisted(() => ({ toast: Object.assign(vi.fn(), { error: vi.fn(), dismiss: vi.fn(), getToasts: () => [] }) }))
vi.mock('sonner', () => ({ toast }))

const { FamilySettingsPage } = await import('./FamilySettingsPage')
const { readAsNewProfile } = await import('@/features/family/profile-switch')
const { useAuthStore } = await import('@/stores/auth-store')

const fs = en.family.settings

/** The server's sharing, kept per resource and replaced by each save, as the real one does. */
let stored: Record<string, SharingSettings>

function Location() {
  const location = useLocation()
  return <output aria-label="location">{location.pathname + location.search}</output>
}

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/settings/family']}>
        <Routes>
          <Route path="/settings/family" element={<FamilySettingsPage />} />
          <Route path="/settings" element={<Location />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return queryClient
}

/** The sharing choice of one kind of resource, named after it. */
const share = (label: string) => screen.findByRole('radiogroup', { name: label })

beforeEach(() => {
  family.getSharingSettings.mockReset()
  family.updateSharingSettings.mockReset()
  toast.mockReset()
  toast.error.mockReset()
  stored = {
    ACCOUNT: { resourceType: 'ACCOUNT', sharingLevel: 'ALL', sharedResourceIds: [-1] },
    GOAL: { resourceType: 'GOAL', sharingLevel: 'NONE', sharedResourceIds: [] },
  }
  family.getSharingSettings.mockImplementation(async (type: string) => stored[type])
  family.updateSharingSettings.mockImplementation(async (body: { resourceType: string; sharingLevel: SharingSettings['sharingLevel']; sharedResourceIds?: number[] }) => {
    stored[body.resourceType] = {
      resourceType: body.resourceType,
      sharingLevel: body.sharingLevel,
      sharedResourceIds: body.sharingLevel === 'ALL' ? [-1] : body.sharedResourceIds ?? [],
    }
  })
  useAuthStore.setState({
    user: { username: 'jane', role: 'ADMIN', memberId: 1, displayName: 'Jane' },
    isAuthenticated: true,
  })
})

describe('FamilySettingsPage', () => {
  it('links back to the household and system settings', () => {
    renderPage()

    expect(screen.getByRole('link', { name: en.common.back })).toHaveAttribute('href', '/settings?tab=system')
  })

  it('sends an administrator to Members and access to manage the members', async () => {
    renderPage()

    fireEvent.click(screen.getByRole('button', { name: fs.membersOpen }))

    expect(await screen.findByRole('status', { name: 'location' })).toHaveTextContent('/settings?tab=members')
  })

  it('shows no member management to a member who is not an administrator', () => {
    useAuthStore.setState({ user: { username: 'bob', role: 'MEMBER', memberId: 2, displayName: 'Bob' } })
    renderPage()

    expect(screen.queryByRole('button', { name: fs.membersOpen })).not.toBeInTheDocument()
  })

  it("offers no choice on the previous member's sharing while the next member's loads", async () => {
    const queryClient = renderPage()
    const accounts = await share(fs.accountsShareLabel)
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())

    // A click here would save a list made from A's level for B.
    family.getSharingSettings.mockReturnValue(new Promise(() => {}))
    act(() => readAsNewProfile(queryClient))
    await waitFor(() => expect(screen.queryByRole('radiogroup')).not.toBeInTheDocument())
    expect(family.updateSharingSettings).not.toHaveBeenCalled()
  })

  it('starts a chosen list from what "share all" covered, hidden accounts left out', async () => {
    renderPage()
    const accounts = await share(fs.accountsShareLabel)
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())

    fireEvent.click(within(accounts).getByRole('radio', { name: fs.shareManual }))

    await waitFor(() => expect(family.updateSharingSettings).toHaveBeenCalledTimes(1))
    expect(family.updateSharingSettings).toHaveBeenCalledWith({ resourceType: 'ACCOUNT', sharingLevel: 'MANUAL', sharedResourceIds: [10, 11] })
    const list = await screen.findByRole('list', { name: fs.accountsTitle })
    expect(within(list).getByRole('checkbox', { name: 'Checking' })).toBeChecked()
    expect(within(list).getByRole('checkbox', { name: 'Old card' })).not.toBeChecked()
  })

  it('saves a change of sharing at once and puts it back on Undo', async () => {
    renderPage()
    const accounts = await share(fs.accountsShareLabel)
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())

    fireEvent.click(within(accounts).getByRole('radio', { name: fs.shareNone }))
    await waitFor(() => expect(stored.ACCOUNT.sharingLevel).toBe('NONE'))
    expect(toast).toHaveBeenCalledWith(fs.saved, expect.objectContaining({ action: expect.objectContaining({ label: en.common.undo }) }))

    await act(async () => { toast.mock.calls[0][1].action.onClick() })

    await waitFor(() => expect(stored.ACCOUNT.sharingLevel).toBe('ALL'))
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())
  })

  it('builds on each tick, even before the server answered the previous one', async () => {
    stored.GOAL = { resourceType: 'GOAL', sharingLevel: 'MANUAL', sharedResourceIds: [] }
    stored.ACCOUNT = { resourceType: 'ACCOUNT', sharingLevel: 'MANUAL', sharedResourceIds: [] }
    let answer: () => void = () => {}
    family.updateSharingSettings.mockImplementationOnce(() => new Promise<void>((resolve) => { answer = resolve }))
    renderPage()
    const list = await screen.findByRole('list', { name: fs.accountsTitle })

    fireEvent.click(within(list).getByRole('checkbox', { name: 'Checking' }))
    fireEvent.click(within(list).getByRole('checkbox', { name: 'Savings' }))
    await act(async () => answer())

    expect(family.updateSharingSettings).toHaveBeenLastCalledWith({ resourceType: 'ACCOUNT', sharingLevel: 'MANUAL', sharedResourceIds: [10, 11] })
  })

  it('reports a save the server refused and shows the sharing it kept', async () => {
    family.updateSharingSettings.mockRejectedValueOnce({ response: { status: 500, data: {} } })
    renderPage()
    const accounts = await share(fs.accountsShareLabel)
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())

    fireEvent.click(within(accounts).getByRole('radio', { name: fs.shareNone }))

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(fs.saveFailed, { description: en.common.errors.serverError }))
    await waitFor(() => expect(within(accounts).getByRole('radio', { name: fs.shareAll })).toBeChecked())
  })
})
