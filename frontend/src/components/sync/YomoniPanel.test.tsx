import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet, apiPost, apiDelete, toastSuccess } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
  toastSuccess: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, delete: apiDelete },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, vars?: { count?: number; label?: string }) =>
      vars?.label ? `${vars.label}:` : vars?.count != null ? `${key}:${vars.count}` : key,
  }),
}))

vi.mock('sonner', () => ({
  toast: { success: toastSuccess, error: vi.fn() },
}))

const { YomoniPanel } = await import('./YomoniPanel')

const DISCONNECTED = {
  data: { connected: false, status: null, lastSyncedAt: null },
}

function connected(overrides: Record<string, unknown> = {}) {
  return {
    data: {
      connected: true,
      status: 'CONNECTED',
      lastSyncedAt: '2026-12-06T08:30:00Z',
      ...overrides,
    },
  }
}

function renderPanel(props: { onConnected?: () => void } = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return { ...render(<YomoniPanel {...props} />, { wrapper: Wrapper }), client }
}

async function fillAndSubmit(email: string, password: string, buttonKey = 'sync.yomoni.connect') {
  const emailInput = await screen.findByLabelText('sync.yomoni.email')
  const passwordInput = screen.getByLabelText('sync.yomoni.password')
  fireEvent.change(emailInput, { target: { value: email } })
  fireEvent.change(passwordInput, { target: { value: password } })
  fireEvent.click(screen.getByRole('button', { name: buttonKey }))
  return { emailInput, passwordInput }
}

describe('YomoniPanel', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    toastSuccess.mockReset()
  })

  it('retries an unavailable status before offering sign-in', async () => {
    apiGet.mockRejectedValueOnce({ response: { status: 500 } }).mockResolvedValue(DISCONNECTED)
    renderPanel()
    expect(await screen.findByText('sync.yomoni.errors.statusFailed')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.yomoni.email')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(await screen.findByLabelText('sync.yomoni.email')).toBeInTheDocument()
  })

  it('ignores a successful sign-in callback after its panel unmounts', async () => {
    const onConnected = vi.fn()
    let finish!: () => void
    const pending = new Promise<void>(resolve => { finish = resolve })
    apiGet.mockResolvedValue(DISCONNECTED)
    apiPost.mockReturnValue(pending.then(() => ({ data: { contracts: 1 } })))
    const panel = renderPanel({ onConnected })
    await fillAndSubmit('alice@example.com', 'pw')
    await waitFor(() => expect(apiPost).toHaveBeenCalled())
    panel.unmount()
    finish()
    await waitFor(() => expect(panel.client.isMutating()).toBe(0))
    expect(onConnected).not.toHaveBeenCalled()
  })

  it('translates a server error on disconnect', async () => {
    apiGet.mockResolvedValue(connected())
    apiDelete.mockRejectedValue({ response: { status: 500, data: { detail: 'An unexpected error occurred' } } })
    renderPanel()
    fireEvent.click(await screen.findByRole('button', { name: 'sync.yomoni.disconnect' }))
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'common.delete' }))
    expect(await screen.findByText('sync.yomoni.errors.disconnectFailed')).toBeInTheDocument()
  })

  describe('disconnected', () => {
    it('says what is missing while email or password is empty, rather than greying Connect out', async () => {
      apiGet.mockResolvedValue(DISCONNECTED)
      renderPanel()

      const emailInput = await screen.findByLabelText('sync.yomoni.email')
      const button = screen.getByRole('button', { name: 'sync.yomoni.connect' })
      expect(button).not.toHaveAttribute('aria-disabled')
      fireEvent.click(button)
      expect(screen.getAllByText('sync.field.missing').length).toBeGreaterThan(0)

      fireEvent.change(emailInput, { target: { value: '  ' } })
      fireEvent.click(button)
      fireEvent.submit(emailInput.closest('form')!)
      expect(apiPost).not.toHaveBeenCalled()
    })

    it('connects with trimmed email, clears password, toasts count and calls onConnected', async () => {
      const onConnected = vi.fn()
      apiGet.mockResolvedValue(DISCONNECTED)
      apiPost.mockImplementation(() => {
        apiGet.mockResolvedValue(connected())
        return Promise.resolve({ data: { contracts: 1 } })
      })

      renderPanel({ onConnected })
      await fillAndSubmit('  alice@example.com  ', 'secret-pw')

      await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
      expect(apiPost).toHaveBeenCalledWith('/yomoni/connect', {
        username: 'alice@example.com',
        password: 'secret-pw',
      })
      expect(toastSuccess).toHaveBeenCalledWith('sync.yomoni.syncedToast:1')
    })

    it.each([
      ['NO_IMPORTABLE_CONTRACT', 'sync.yomoni.errors.noImportableContract'],
      ['INVALID_CREDENTIALS', 'sync.yomoni.errors.invalidCredentials'],
      ['AUTH_CHALLENGE', 'sync.yomoni.errors.authChallenge'],
      ['UNSUPPORTED_CONTRACT', 'sync.yomoni.errors.unsupportedContract'],
      ['PORTFOLIO_INCOMPLETE', 'sync.yomoni.errors.portfolioIncomplete'],
      ['RATE_LIMITED', 'sync.yomoni.errors.rateLimited'],
    ])('translates backend error code %s', async (code, expectedKey) => {
      apiGet.mockResolvedValue(DISCONNECTED)
      apiPost.mockRejectedValue({ response: { status: 422, data: { code, detail: 'raw' } } })

      renderPanel()
      await fillAndSubmit('alice@example.com', 'secret-pw')

      expect(await screen.findByText(expectedKey)).toBeInTheDocument()
    })

    it('translates uncoded HTTP 429 and 502 responses instead of leaking raw English details', async () => {
      apiGet.mockResolvedValue(DISCONNECTED)
      apiPost
        .mockRejectedValueOnce({ response: { status: 429, data: { detail: 'Too many Yomoni requests.' } } })
        .mockRejectedValueOnce({ response: { status: 502, data: { detail: 'Yomoni could not complete the request.' } } })

      renderPanel()
      await fillAndSubmit('alice@example.com', 'secret-pw')
      expect(await screen.findByText('sync.yomoni.errors.rateLimited')).toBeInTheDocument()

      await fillAndSubmit('alice@example.com', 'secret-pw')
      expect(await screen.findByText('sync.yomoni.errors.connectFailed')).toBeInTheDocument()
    })
  })

  describe('connected', () => {
    it('shows connected badge, triggers manual sync and disconnects after confirmation', async () => {
      apiGet.mockResolvedValue(connected())
      apiPost.mockResolvedValue({ data: { contracts: 2 } })
      apiDelete.mockImplementation(() => {
        apiGet.mockResolvedValue(DISCONNECTED)
        return Promise.resolve({ data: null })
      })

      renderPanel()

      expect(await screen.findByText('sync.yomoni.connected')).toBeInTheDocument()
      fireEvent.click(screen.getByRole('button', { name: 'sync.yomoni.sync' }))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/yomoni/sync'))
      expect(toastSuccess).toHaveBeenCalledWith('sync.yomoni.syncedToast:2')

      fireEvent.click(screen.getByRole('button', { name: 'sync.yomoni.disconnect' }))
      const dialog = await screen.findByRole('alertdialog')
      expect(within(dialog).getByText('sync.yomoni.disconnectConfirm')).toBeInTheDocument()
      fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
      await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/yomoni/connection'))
      expect(await screen.findByLabelText('sync.yomoni.email')).toHaveValue('')
    })

    it('turns a sync that Yomoni refuses into the reconnect form with a translated message', async () => {
      apiGet.mockResolvedValue(connected())
      apiPost.mockImplementation(() => {
        apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
        return Promise.reject({
          response: { status: 422, data: { detail: 'Yomoni refused the stored session.', code: 'REAUTH_REQUIRED' } },
        })
      })

      renderPanel()
      fireEvent.click(await screen.findByRole('button', { name: 'sync.yomoni.sync' }))

      expect(await screen.findByText('sync.yomoni.errors.reauthRequired')).toBeInTheDocument()
      expect(await screen.findByRole('button', { name: 'sync.yomoni.reconnect' })).toBeInTheDocument()
    })

    it('shows reconnect form instead of sync button when status is REAUTH_REQUIRED', async () => {
      apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
      renderPanel()

      expect(await screen.findByText('sync.yomoni.statusReauth')).toBeInTheDocument()
      expect(screen.getByText('sync.yomoni.reauthHint')).toBeInTheDocument()
      expect(screen.queryByRole('button', { name: 'sync.yomoni.sync' })).not.toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'sync.yomoni.reconnect' })).toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'sync.yomoni.disconnect' })).toBeInTheDocument()
    })

    it('shows error badge and still lets the member retry sync when status is ERROR', async () => {
      apiGet.mockResolvedValue(connected({ status: 'ERROR' }))
      renderPanel()

      expect(await screen.findByText('sync.yomoni.statusError')).toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'sync.yomoni.sync' })).toBeInTheDocument()
    })
  })
})
