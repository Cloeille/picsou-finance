import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, delete: apiDelete },
}))

// Key-echo translator: assertions target i18n keys, locale content is covered by locales-parity.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, vars?: { count?: number; label?: string }) =>
      vars?.label ? `${vars.label}:` : vars?.count != null ? `${key}:${vars.count}` : key,
  }),
}))

vi.mock('sonner', () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}))

const { IbkrPanel } = await import('./IbkrPanel')

const EXPIRED_DETAIL = 'Interactive Brokers: Token has expired. (code 1012)'

function connected(overrides: Record<string, unknown> = {}) {
  return {
    data: {
      connected: true,
      connectionId: 1,
      status: 'CONNECTED',
      lastSyncedAt: '2026-12-19T08:30:00Z',
      maskedToken: '••••5678',
      ...overrides,
    },
  }
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return render(<IbkrPanel />, { wrapper: Wrapper })
}

describe('IbkrPanel', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
  })

  it('shows a refused token, hides Sync, and replaces the token through connect', async () => {
    apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
    apiPost.mockImplementation(() => {
      apiGet.mockResolvedValue(connected())
      return Promise.resolve({ data: null })
    })

    renderPanel()

    expect(await screen.findByText('sync.ibkr.statusTokenRefused')).toBeInTheDocument()
    expect(screen.getByText('sync.ibkr.replaceTokenHint')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'sync.ibkr.sync' })).not.toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('sync.ibkr.token'), { target: { value: 'tok-new' } })
    fireEvent.change(screen.getByLabelText('sync.ibkr.queryId'), { target: { value: '987654' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.ibkr.replaceToken' }))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/ibkr/connect', { token: 'tok-new', queryId: '987654' }))
    expect(await screen.findByRole('button', { name: 'sync.ibkr.sync' })).toBeInTheDocument()
    expect(screen.queryByText('sync.ibkr.statusTokenRefused')).not.toBeInTheDocument()
  })

  it('blocks Disconnect while a replacement token is being stored', async () => {
    apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
    apiPost.mockReturnValue(new Promise(() => {}))

    renderPanel()
    fireEvent.change(await screen.findByLabelText('sync.ibkr.token'), { target: { value: 'tok-new' } })
    fireEvent.change(screen.getByLabelText('sync.ibkr.queryId'), { target: { value: '987654' } })
    const disconnect = screen.getByRole('button', { name: 'sync.ibkr.disconnect' })
    expect(disconnect).not.toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(screen.getByRole('button', { name: 'sync.ibkr.replaceToken' }))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/ibkr/connect', { token: 'tok-new', queryId: '987654' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'sync.ibkr.disconnect' })).toHaveAttribute('aria-disabled', 'true'))
    fireEvent.click(screen.getByRole('button', { name: 'sync.ibkr.disconnect' }))
    expect(apiDelete).not.toHaveBeenCalled()
  })

  it('ignores a replacement token while the connection is being removed', async () => {
    apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
    apiDelete.mockReturnValue(new Promise(() => {}))

    renderPanel()
    const replace = await screen.findByRole('button', { name: 'sync.ibkr.replaceToken' })
    fireEvent.click(await screen.findByRole('button', { name: 'sync.ibkr.disconnect' }))
    const dialog = await screen.findByRole('alertdialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/ibkr/connection'))

    fireEvent.change(screen.getByLabelText('sync.ibkr.token'), { target: { value: 'tok-new' } })
    fireEvent.change(screen.getByLabelText('sync.ibkr.queryId'), { target: { value: '987654' } })
    await waitFor(() => expect(replace).toHaveAttribute('aria-disabled', 'true'))
    // A keyboard submit can bypass the button. Wait for the mutation to dispatch before checking.
    await act(async () => {
      fireEvent.submit(screen.getByLabelText('sync.ibkr.token').closest('form')!)
    })
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('turns a sync that IBKR refuses into the replace-token form with a translated message', async () => {
    apiGet.mockResolvedValue(connected())
    apiPost.mockImplementation(() => {
      apiGet.mockResolvedValue(connected({ status: 'REAUTH_REQUIRED' }))
      return Promise.reject({
        response: { status: 422, data: { detail: EXPIRED_DETAIL, code: 'SESSION_EXPIRED' } },
      })
    })

    renderPanel()
    fireEvent.click(await screen.findByRole('button', { name: 'sync.ibkr.sync' }))

    expect(await screen.findByText('sync.ibkr.errors.tokenRefused')).toBeInTheDocument()
    expect(screen.queryByText(EXPIRED_DETAIL)).not.toBeInTheDocument()
    expect(await screen.findByRole('button', { name: 'sync.ibkr.replaceToken' })).toBeInTheDocument()
  })

  it('keeps the server detail of any other failed sync', async () => {
    apiGet.mockResolvedValue(connected())
    apiPost.mockImplementation(() => {
      apiGet.mockResolvedValue(connected({ status: 'ERROR' }))
      return Promise.reject({
        response: { status: 422, data: { detail: 'Interactive Brokers: Query is invalid. (code 1014)' } },
      })
    })

    renderPanel()
    fireEvent.click(await screen.findByRole('button', { name: 'sync.ibkr.sync' }))

    expect(await screen.findByText('Interactive Brokers: Query is invalid. (code 1014)')).toBeInTheDocument()
    expect(await screen.findByText('sync.ibkr.statusError')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'sync.ibkr.sync' })).toBeInTheDocument()
  })
})
