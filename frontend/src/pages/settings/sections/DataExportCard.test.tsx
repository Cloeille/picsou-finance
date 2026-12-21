import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { StrictMode } from 'react'
import { MemoryRouter, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

// zustand stores read localStorage/sessionStorage at module evaluation (node 26 jsdom gap).
function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, String(v)),
    removeItem: (k) => void m.delete(k),
    clear: () => m.clear(),
    key: (i) => [...m.keys()][i] ?? null,
    get length() { return m.size },
  } as Storage
}
vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())
vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
Element.prototype.scrollIntoView = vi.fn()

const api = vi.hoisted(() => ({
  getSignInMethods: vi.fn(),
  reauth: vi.fn(),
  refresh: vi.fn(),
  submitSsoStart: vi.fn(),
  download: vi.fn(),
  getMfaStatus: vi.fn(),
}))
vi.mock('@/features/sso/api', () => ({ ssoApi: api }))
vi.mock('@/features/auth/api', () => ({ authApi: { refresh: api.refresh } }))
vi.mock('@/features/sso/start', () => ({ submitSsoStart: api.submitSsoStart }))
vi.mock('@/features/export/api', () => ({ exportApi: { download: api.download } }))
vi.mock('@/lib/download', () => ({ triggerBlobDownload: vi.fn() }))
vi.mock('@/features/mfa/api', () => ({ mfaApi: { getStatus: api.getMfaStatus } }))

const { DataExportCard } = await import('./DataExportCard')
const { useAppStore } = await import('@/stores/app-store')
const { useAuthStore } = await import('@/stores/auth-store')

const PASSWORDLESS = {
  hasPassword: false,
  mfaEnabled: false,
  identities: [],
  ssoEnabled: true,
  providerName: 'Zitadel',
  adminGroupManaged: false,
}
const WITH_PASSWORD = { ...PASSWORDLESS, hasPassword: true }

function LocationProbe() {
  const location = useLocation()
  // A div, not <output>: that element carries the implicit role=status.
  return <div data-testid="location">{location.pathname + location.search}</div>
}

function renderCard(entry: string, methods = PASSWORDLESS) {
  api.getSignInMethods.mockResolvedValue(methods)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={[entry]}>
          <DataExportCard />
          <LocationProbe />
        </MemoryRouter>
      </QueryClientProvider>
    </StrictMode>,
  )
}

/** The card has handled the arrival once the one-shot parameters are gone from the URL. */
async function expectCleanUrl() {
  await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent(/^\/settings$/))
}

// The rows are buttons named by their label, then their description.
const exportRow = () => screen.getByRole('button', { name: (name) => name.startsWith(en.settings.exportButton) })

function apiError(status: number, code?: string) {
  return { response: { status, data: code ? { code } : {} } }
}

describe('DataExportCard', () => {
  beforeEach(() => {
    Object.values(api).forEach(fn => fn.mockReset())
    api.download.mockResolvedValue({ blob: new Blob(['zip']), filename: 'picsou-export.zip' })
    api.getMfaStatus.mockResolvedValue({ enabled: false, enrolledAt: null, remainingRecoveryCodes: 0 })
    useAppStore.setState({ desktopMode: false, desktopLockEnabled: false, demoMode: false })
    useAuthStore.setState({ user: { username: 'm', role: 'MEMBER', memberId: 2, displayName: 'M' }, isAuthenticated: true })
  })

  it('asks for nothing on the desktop app without its lock', async () => {
    useAppStore.setState({ desktopMode: true, desktopLockEnabled: false })
    renderCard('/settings', WITH_PASSWORD)

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')
    const download = await within(dialog).findByRole('button', { name: en.settings.exportDownload })
    expect(within(dialog).queryByLabelText(en.settings.currentPassword)).not.toBeInTheDocument()
    fireEvent.click(download)

    await waitFor(() => expect(api.download).toHaveBeenCalledWith({ includeBalanceSnapshots: false }))
  })

  it('asks for the password after all when the unlocked desktop app refuses the account', async () => {
    useAppStore.setState({ desktopMode: true, desktopLockEnabled: false })
    api.download.mockRejectedValueOnce(apiError(401))
    renderCard('/settings', WITH_PASSWORD)

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: en.settings.exportDownload }))

    const password = await within(dialog).findByLabelText(en.settings.currentPassword)
    expect(within(dialog).queryByText(en.settings.exportInvalidCredentials)).not.toBeInTheDocument()
    fireEvent.change(password, { target: { value: 'my-own-password' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.exportDownload }))

    await waitFor(() =>
      expect(api.download).toHaveBeenLastCalledWith({
        reAuth: { password: 'my-own-password' },
        includeBalanceSnapshots: false,
      }),
    )
  })

  it('reopens the export confirmed after the IdP round trip and downloads with the proof alone', async () => {
    renderCard('/settings?resume=export')

    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: en.settings.exportDownload }))

    await waitFor(() => expect(api.download).toHaveBeenCalledTimes(1))
    expect(api.download.mock.calls[0][0]).toStrictEqual({ includeBalanceSnapshots: false })
    expect(within(dialog).queryByLabelText(en.settings.currentPassword)).not.toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    await expectCleanUrl()
  })

  it('brings the confirmation back when the export refuses an expired proof', async () => {
    api.download.mockRejectedValue(apiError(401))
    renderCard('/settings?resume=export')

    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: en.settings.exportDownload }))

    expect(await within(dialog).findByText(en.reauth.expired)).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'Confirm with Zitadel' })).toBeInTheDocument()
  })

  it('asks a password-less user to confirm with the IdP before an export', async () => {
    api.refresh.mockResolvedValue({ username: 'alice' })
    renderCard('/settings')

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: 'Confirm with Zitadel' }))

    await waitFor(() => expect(api.submitSsoStart).toHaveBeenCalledWith({
      intent: 'reauth',
      redirect: '/settings?resume=export',
    }))
    expect(api.download).not.toHaveBeenCalled()
  })

  it('keeps the inline password for an export by a password user, with the daily balances when asked', async () => {
    renderCard('/settings', WITH_PASSWORD)

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')
    const download = await within(dialog).findByRole('button', { name: en.settings.exportDownload })
    // Nothing is sent before the password is typed: a press says it is missing.
    expect(download).not.toHaveAttribute('aria-disabled')
    fireEvent.click(download)
    expect(within(dialog).getAllByText(en.auth.passwordMissing).length).toBeGreaterThan(0)
    expect(api.download).not.toHaveBeenCalled()
    fireEvent.change(await within(dialog).findByLabelText(en.settings.currentPassword), { target: { value: 's3cret' } })
    const snapshots = within(dialog).getByRole('switch', { name: en.settings.exportIncludeSnapshots })
    // Its hint, drawn beside it rather than by the switch, is still read with it.
    expect(snapshots).toHaveAccessibleDescription(en.settings.exportIncludeSnapshotsHint)
    fireEvent.click(snapshots)
    fireEvent.click(download)

    await waitFor(() => expect(api.download).toHaveBeenCalledTimes(1))
    expect(api.download.mock.calls[0][0]).toStrictEqual({
      reAuth: { password: 's3cret' },
      includeBalanceSnapshots: true,
    })
  })

  it('asks for the code of the app instead of the password when 2FA is on', async () => {
    api.getMfaStatus.mockResolvedValue({ enabled: true, enrolledAt: null, remainingRecoveryCodes: 8 })
    renderCard('/settings', WITH_PASSWORD)

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')
    // A code pasted with a space still fits: only its digits are kept.
    fireEvent.change(await within(dialog).findByLabelText(en.auth.mfaCodeLabel), { target: { value: '123 456' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.exportDownload }))

    await waitFor(() => expect(api.download).toHaveBeenCalledWith({
      reAuth: { totpCode: '123456' },
      includeBalanceSnapshots: false,
    }))
  })

  it('shows why the export cannot be confirmed instead of asking for a password', async () => {
    renderCard('/settings', { ...PASSWORDLESS, ssoEnabled: false })

    fireEvent.click(exportRow())
    const dialog = await screen.findByRole('dialog')

    expect(await within(dialog).findByText(en.ssoErrors.SSO_DISABLED)).toBeInTheDocument()
    expect(within(dialog).queryByLabelText(en.settings.currentPassword)).not.toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: en.settings.exportDownload })).not.toBeInTheDocument()
  })

  it('shows the IdP refusal and resumes nothing', async () => {
    renderCard('/settings?resume=export&ssoError=REAUTH_TOO_OLD')

    // Found by its words: Astryx keeps live regions of its own.
    const alert = (await screen.findByText(en.ssoErrors.REAUTH_TOO_OLD)).closest('[role="alert"]')
    expect(alert).not.toBeNull()
    expect(alert).not.toHaveTextContent('REAUTH_TOO_OLD')
    await expectCleanUrl()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(api.download).not.toHaveBeenCalled()
  })

  it.each(['set-password', 'link', 'unlink-7'])('leaves the resume value %s to Security', async (resume) => {
    renderCard(`/settings?resume=${resume}`)

    await expectCleanUrl()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('starts each export with an empty password, even reopened at once', async () => {
    renderCard('/settings', WITH_PASSWORD)

    fireEvent.click(exportRow())
    const password = await screen.findByLabelText(en.settings.currentPassword)
    fireEvent.change(password, { target: { value: 'sample' } })
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    fireEvent.click(exportRow())
    expect(await screen.findByLabelText(en.settings.currentPassword)).toHaveValue('')
  })
})
