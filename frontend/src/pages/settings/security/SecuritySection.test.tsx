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
// jsdom lays nothing out: Radix Switch measures itself and the section scrolls a notice into view.
vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
Element.prototype.scrollIntoView = vi.fn()

const api = vi.hoisted(() => ({
  getSignInMethods: vi.fn(),
  reauth: vi.fn(),
  removePassword: vi.fn(),
  setPassword: vi.fn(),
  unlinkIdentity: vi.fn(),
  refresh: vi.fn(),
  submitSsoStart: vi.fn(),
  download: vi.fn(),
  getMfaStatus: vi.fn(),
  enrollInit: vi.fn(),
  enrollVerify: vi.fn(),
  regenerateRecoveryCodes: vi.fn(),
}))
vi.mock('@/features/sso/api', () => ({ ssoApi: api }))
vi.mock('@/features/auth/api', () => ({ authApi: { refresh: api.refresh } }))
vi.mock('@/features/sso/start', () => ({ submitSsoStart: api.submitSsoStart }))
vi.mock('@/features/export/api', () => ({ exportApi: { download: api.download } }))
vi.mock('@/lib/download', () => ({ triggerBlobDownload: vi.fn() }))
vi.mock('@/features/mfa/api', () => ({
  mfaApi: {
    getStatus: api.getMfaStatus,
    enrollInit: api.enrollInit,
    enrollVerify: api.enrollVerify,
    regenerateRecoveryCodes: api.regenerateRecoveryCodes,
    listSessions: () => Promise.resolve([]),
  },
}))

const { SecuritySection } = await import('./SecuritySection')
const { useAppStore } = await import('@/stores/app-store')

const IDENTITY = {
  id: 7,
  email: 'alice@example.com',
  displayName: 'Alice',
  createdAt: '2026-10-01T10:00:00Z',
  lastLoginAt: '2026-10-02T10:00:00Z',
  currentIssuer: true,
}
const PASSWORDLESS = {
  hasPassword: false,
  mfaEnabled: false,
  identities: [IDENTITY],
  ssoEnabled: true,
  providerName: 'Zitadel',
  adminGroupManaged: false,
}
const WITH_PASSWORD = { ...PASSWORDLESS, hasPassword: true }

function LocationProbe() {
  const location = useLocation()
  // A div, not <output>: that element carries the implicit role=status, which collides with the notices.
  return <div data-testid="location">{location.pathname + location.search}</div>
}

function renderSection(entry: string, methods = PASSWORDLESS, exportOnly = false) {
  api.getSignInMethods.mockResolvedValue(methods)
  mountSection(entry, exportOnly)
}

function mountSection(entry: string, exportOnly = false) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <MemoryRouter initialEntries={[entry]}>
          <SecuritySection exportOnly={exportOnly} />
          <LocationProbe />
        </MemoryRouter>
      </QueryClientProvider>
    </StrictMode>,
  )
}

/** The section has handled the arrival once the one-shot parameters are gone from the URL. */
async function expectCleanUrl() {
  await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent(/^\/settings$/))
}

function apiError(status: number, code?: string) {
  return { response: { status, data: code ? { code } : {} } }
}

function deferred() {
  let resolve: (value: unknown) => void = () => {}
  const promise = new Promise(r => { resolve = r })
  return { promise, resolve }
}

describe('SecuritySection', () => {
  beforeEach(() => {
    Object.values(api).forEach(fn => fn.mockReset())
    api.download.mockResolvedValue({ blob: new Blob(['zip']), filename: 'picsou-export.zip' })
    api.getMfaStatus.mockResolvedValue({ enabled: false, enrolledAt: null, remainingRecoveryCodes: 0 })
    useAppStore.setState({ desktopMode: false, desktopLockEnabled: false })
  })

  it('offers the export alone on a desktop app without its lock, and asks for no password', async () => {
    useAppStore.setState({ desktopMode: true, desktopLockEnabled: false })
    renderSection('/settings', WITH_PASSWORD, true)

    fireEvent.click(await screen.findByRole('button', { name: en.settings.exportButton }))
    const dialog = await screen.findByRole('dialog')
    const download = await within(dialog).findByRole('button', { name: en.settings.exportDownload })
    expect(within(dialog).queryByLabelText(en.settings.currentPassword)).not.toBeInTheDocument()
    fireEvent.click(download)

    await waitFor(() => expect(api.download).toHaveBeenCalledWith({ includeBalanceSnapshots: false }))
    expect(screen.queryByText(en.settings.mfaStatus)).not.toBeInTheDocument()
    expect(screen.queryByText(en.settings.sessions)).not.toBeInTheDocument()
  })

  it('asks for the password after all when the unlocked desktop app refuses the account', async () => {
    useAppStore.setState({ desktopMode: true, desktopLockEnabled: false })
    api.download.mockRejectedValueOnce(apiError(401))
    renderSection('/settings', WITH_PASSWORD, true)

    fireEvent.click(await screen.findByRole('button', { name: en.settings.exportButton }))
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

  it.each([
    ['hides', PASSWORDLESS, false],
    ['shows', WITH_PASSWORD, true],
  ])('%s the 2FA block according to the password', async (_, methods, shown) => {
    renderSection('/settings', methods)

    await screen.findByText(en.settings.signInMethods.title)
    expect(screen.queryByText(en.settings.mfaStatus) !== null).toBe(shown)
  })

  it('reopens the export confirmed after the IdP round trip and downloads with the proof alone', async () => {
    renderSection('/settings?resume=export')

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
    renderSection('/settings?resume=export')

    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: en.settings.exportDownload }))

    expect(await within(dialog).findByText(en.reauth.expired)).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'Confirm with Zitadel' })).toBeInTheDocument()
  })

  it('asks a password-less user to confirm with the IdP before an export', async () => {
    api.refresh.mockResolvedValue({ username: 'alice' })
    renderSection('/settings')

    fireEvent.click(await screen.findByRole('button', { name: en.settings.exportButton }))
    const dialog = await screen.findByRole('dialog')
    fireEvent.click(await within(dialog).findByRole('button', { name: 'Confirm with Zitadel' }))

    await waitFor(() => expect(api.submitSsoStart).toHaveBeenCalledWith({
      intent: 'reauth',
      redirect: '/settings?resume=export',
    }))
    expect(api.download).not.toHaveBeenCalled()
  })

  it('keeps the inline password for an export by a password user', async () => {
    renderSection('/settings', WITH_PASSWORD)

    fireEvent.click(await screen.findByRole('button', { name: en.settings.exportButton }))
    const dialog = await screen.findByRole('dialog')
    fireEvent.change(await within(dialog).findByLabelText(en.settings.currentPassword), { target: { value: 's3cret' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.exportDownload }))

    await waitFor(() => expect(api.download).toHaveBeenCalledTimes(1))
    expect(api.download.mock.calls[0][0]).toStrictEqual({
      reAuth: { password: 's3cret' },
      includeBalanceSnapshots: false,
    })
  })

  it.each([
    [en.settings.exportButton, false],
    [en.settings.mfaEnable, false],
    [en.settings.mfaDisable, true],
    [en.settings.mfaRegenerate, true],
  ] as const)('clears the password when reopening %s immediately', async (name, enabled) => {
    api.getMfaStatus.mockResolvedValue({ enabled, remainingRecoveryCodes: 0 })
    renderSection('/settings', WITH_PASSWORD)
    const open = await screen.findByRole('button', { name })
    fireEvent.click(open)
    const password = await screen.findByLabelText(en.settings.currentPassword)
    fireEvent.change(password, { target: { value: 'sample' } })
    expect(password).toHaveValue('sample')
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    fireEvent.click(open)
    expect(screen.getByLabelText(en.settings.currentPassword)).toHaveValue('')
  })

  it.each(['enroll', 'regenerate'])('keeps one-time codes visible until acknowledged (%s)', async flow => {
    const enroll = flow === 'enroll'
    const pending = deferred()
    const issue = enroll ? api.enrollVerify : api.regenerateRecoveryCodes
    issue.mockReturnValue(pending.promise)
    api.getMfaStatus.mockResolvedValue({ enabled: !enroll, remainingRecoveryCodes: 0 })
    api.enrollInit.mockResolvedValue({ qrCodeDataUri: 'data:,test', secret: 'example' })
    renderSection('/settings', WITH_PASSWORD)
    const open = await screen.findByRole('button', { name: enroll ? en.settings.mfaEnable : en.settings.mfaRegenerate })
    fireEvent.click(open)
    const dialog = screen.getByRole('dialog')
    const button = (name: string) => within(dialog).getByRole('button', { name })
    fireEvent.change(within(dialog).getByLabelText(en.settings.currentPassword), { target: { value: 'sample' } })
    if (enroll) {
      fireEvent.click(button(en.settings.mfaContinue))
      fireEvent.click(await within(dialog).findByRole('button', { name: en.settings.mfaNext }))
    }
    fireEvent.change(within(dialog).getByLabelText(en.auth.mfaCodeLabel), { target: { value: '123456' } })
    fireEvent.click(button(enroll ? en.settings.mfaConfirm : en.settings.mfaRegenerate))
    await waitFor(() => expect(issue).toHaveBeenCalledOnce())

    expect(button(enroll ? en.settings.mfaPrevious : en.settings.mfaCancel)).toBeDisabled()
    expect(within(dialog).queryByRole('button', { name: 'Close' })).not.toBeInTheDocument()
    fireEvent.keyDown(dialog, { key: 'Escape' })
    fireEvent.pointerDown(document.body, { button: 0 })
    expect(dialog).toBeInTheDocument()
    pending.resolve({ recoveryCodes: ['example-code'] })
    expect(await within(dialog).findByText('example-code')).toBeInTheDocument()
    fireEvent.keyDown(dialog, { key: 'Escape' })
    expect(button(en.settings.mfaDone)).toBeDisabled()
    fireEvent.click(within(dialog).getByRole('checkbox'))
    fireEvent.click(button(en.settings.mfaDone))
    expect(dialog).not.toBeInTheDocument()
    fireEvent.click(open)
    expect(screen.queryByText('example-code')).not.toBeInTheDocument()
    expect(screen.getByLabelText(en.settings.currentPassword)).toHaveValue('')
  })

  it('lets the user cancel again if recovery code generation fails', async () => {
    api.getMfaStatus.mockResolvedValue({ enabled: true, remainingRecoveryCodes: 0 })
    api.regenerateRecoveryCodes.mockRejectedValue(apiError(400))
    renderSection('/settings', WITH_PASSWORD)
    fireEvent.click(await screen.findByRole('button', { name: en.settings.mfaRegenerate }))
    const dialog = screen.getByRole('dialog')
    fireEvent.change(within(dialog).getByLabelText(en.settings.currentPassword), { target: { value: 'sample' } })
    fireEvent.change(within(dialog).getByLabelText(en.auth.mfaCodeLabel), { target: { value: '123456' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.mfaRegenerate }))
    expect(await within(dialog).findByText(en.auth.mfaInvalidCode)).toBeInTheDocument()
    fireEvent.keyDown(dialog, { key: 'Escape' })
    expect(dialog).not.toBeInTheDocument()
  })

  it('shows why the export cannot be confirmed instead of asking for a password', async () => {
    api.getSignInMethods.mockRejectedValue(apiError(409, 'SSO_DISABLED'))
    mountSection('/settings')

    fireEvent.click(await screen.findByRole('button', { name: en.settings.exportButton }))
    const dialog = await screen.findByRole('dialog')

    expect(await within(dialog).findByRole('alert')).toHaveTextContent(en.ssoErrors.SSO_DISABLED)
    expect(within(dialog).queryByLabelText(en.settings.currentPassword)).not.toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: en.settings.exportDownload })).not.toBeInTheDocument()
  })

  it('shows the IdP refusal and resumes nothing', async () => {
    renderSection('/settings?resume=export&ssoError=REAUTH_TOO_OLD')

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(en.ssoErrors.REAUTH_TOO_OLD)
    expect(alert).not.toHaveTextContent('REAUTH_TOO_OLD')
    await expectCleanUrl()
    await screen.findByText(en.settings.signInMethods.title)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(api.download).not.toHaveBeenCalled()
  })

  it('confirms a freshly linked identity', async () => {
    renderSection('/settings?sso=linked')

    expect(await screen.findByRole('status')).toHaveTextContent(en.settings.signInMethods.linked)
    await expectCleanUrl()
  })

  it.each(['bogus', 'unlink-abc', 'unlink-999'])('ignores the resume value %s', async (resume) => {
    renderSection(`/settings?resume=${resume}`)

    await expectCleanUrl()
    await screen.findByText(en.settings.signInMethods.title)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('starts linking once, right after the session refresh, when it comes back from the IdP', async () => {
    const refresh = deferred()
    api.refresh.mockReturnValue(refresh.promise)
    renderSection('/settings?resume=link')

    await waitFor(() => expect(api.refresh).toHaveBeenCalledTimes(1))
    expect(api.submitSsoStart).not.toHaveBeenCalled()
    refresh.resolve({ username: 'alice' })

    await waitFor(() => expect(api.submitSsoStart).toHaveBeenCalledTimes(1))
    expect(api.submitSsoStart).toHaveBeenCalledWith({ intent: 'link', redirect: '/settings' })
    expect(api.refresh).toHaveBeenCalledTimes(1)
  })

  it('links for a password user: password first, then the session refresh, then the IdP', async () => {
    api.reauth.mockResolvedValue({})
    api.refresh.mockResolvedValue({ username: 'alice' })
    renderSection('/settings', WITH_PASSWORD)

    fireEvent.click(await screen.findByRole('button', { name: 'Link Zitadel account' }))
    const dialog = await screen.findByRole('dialog')
    fireEvent.change(await within(dialog).findByLabelText(en.settings.currentPassword), { target: { value: 's3cret' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.reauth.confirm }))

    await waitFor(() => expect(api.submitSsoStart).toHaveBeenCalledWith({ intent: 'link', redirect: '/settings' }))
    const [reauthAt] = api.reauth.mock.invocationCallOrder
    const [refreshAt] = api.refresh.mock.invocationCallOrder
    expect(reauthAt).toBeLessThan(refreshAt)
    expect(refreshAt).toBeLessThan(api.submitSsoStart.mock.invocationCallOrder[0])
  })

  it.each([
    ['says', 'on', true],
    ['does not say', 'off', false],
  ])('%s that SSO sign-ins skip the authenticator code when linking with 2FA %s', async (_, __, enabled) => {
    api.getMfaStatus.mockResolvedValue({ enabled, enrolledAt: null, remainingRecoveryCodes: 2 })
    renderSection('/settings', WITH_PASSWORD)
    await screen.findByRole('button', { name: enabled ? en.settings.mfaDisable : en.settings.mfaEnable })

    fireEvent.click(screen.getByRole('button', { name: 'Link Zitadel account' }))

    const dialog = await screen.findByRole('dialog')
    const note = en.settings.signInMethods.linkMfaNote.replace('{{provider}}', 'Zitadel')
    expect(within(dialog).queryByText(note) !== null).toBe(enabled)
  })

  it('reopens an unlink confirmed and unlinks that identity', async () => {
    api.unlinkIdentity.mockResolvedValue({})
    renderSection('/settings?resume=unlink-7', {
      ...PASSWORDLESS,
      identities: [IDENTITY, { ...IDENTITY, id: 8, email: 'alice@work.example' }],
    })

    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('alice@example.com')).toBeInTheDocument()
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.signInMethods.unlink }))

    await waitFor(() => expect(api.unlinkIdentity).toHaveBeenCalledTimes(1))
    expect(api.unlinkIdentity.mock.calls[0][0]).toBe(7)
  })

  it('brings the confirmation back with a notice when the final action finds the proof expired', async () => {
    api.setPassword.mockRejectedValue(apiError(401, 'REAUTH_FAILED'))
    renderSection('/settings?resume=set-password')

    const dialog = await screen.findByRole('dialog')
    fireEvent.change(await within(dialog).findByLabelText(en.settings.newPassword), { target: { value: 'new-password-1' } })
    fireEvent.change(within(dialog).getByLabelText(en.settings.confirmPassword), { target: { value: 'new-password-1' } })
    fireEvent.click(within(dialog).getByRole('button', { name: en.settings.signInMethods.setPassword }))

    expect(await within(dialog).findByText(en.reauth.expired)).toBeInTheDocument()
    expect(api.setPassword.mock.calls[0][0]).toBe('new-password-1')
    expect(within(dialog).getByRole('button', { name: 'Confirm with Zitadel' })).toBeInTheDocument()
    expect(within(dialog).queryByLabelText(en.settings.newPassword)).not.toBeInTheDocument()
  })
})
