import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '@testing-library/react'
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

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { BoursoTab } = await import('./BoursoTab')

const DISCONNECTED = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
}

function renderTab(onConnected?: () => void) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<BoursoTab onConnected={onConnected} />, { wrapper: Wrapper })
}

async function signIn(customerId = '12345678', password = '123456') {
  fireEvent.change(await screen.findByLabelText('sync.bourso.customerId'), {
    target: { value: customerId },
  })
  fireEvent.change(await screen.findByLabelText('sync.bourso.password'), {
    target: { value: password },
  })
  fireEvent.click(screen.getByText('sync.bourso.connect'))
}

describe('BoursoTab', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    apiGet.mockResolvedValue({ data: DISCONNECTED })
  })

  /**
   * The app push has nothing to type: the completion call goes out on its own
   * and stays open while the user approves on their phone.
   */
  it('waits on the app without asking for a code', async () => {
    apiPost
      .mockResolvedValueOnce({ data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } })
      .mockReturnValueOnce(new Promise(() => {}))

    renderTab()
    await signIn()

    expect(await screen.findByText('sync.bourso.appValidationPrompt')).toBeInTheDocument()
    expect(screen.queryByText('sync.bourso.browserPair.open')).not.toBeInTheDocument()
    await vi.waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/bourso/auth/complete', { processId: 'p1' }),
    )
  })

  it('explains how to use the local browser for proximity checks when it is available', async () => {
    apiGet.mockImplementation(async (url: string) => ({
      data: url.endsWith('/availability') ? { available: true } : DISCONNECTED,
    }))
    apiPost.mockResolvedValueOnce({ data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } })
      .mockReturnValueOnce(new Promise(() => {}))
    renderTab()
    await signIn()
    expect(await screen.findByText('sync.bourso.browserPair.pushHint')).toBeInTheDocument()
  })

  it.each([false, true])('pairs the local assistant and waits for import (active=%s)', async (isActive) => {
    const queued = { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' }
    let remoteStatus = { ...DISCONNECTED, isActive }
    apiGet.mockImplementation(async (url: string) => ({
      data: url.endsWith('/availability') ? { available: true } : remoteStatus,
    }))
    apiPost.mockImplementation(async () => {
      remoteStatus = queued
      return { data: queued }
    })
    const onConnected = vi.fn()
    renderTab(onConnected)
    fireEvent.click(await screen.findByText('sync.bourso.browserPair.open'))
    const input = screen.getByLabelText('sync.bourso.browserPair.code')
    fireEvent.change(input, { target: { value: '123456' } })
    fireEvent.click(screen.getByText('sync.bourso.browserPair.submit'))
    expect(apiPost).not.toHaveBeenCalled()
    fireEvent.change(input, { target: { value: 'A0123456789B01234567' } })
    fireEvent.click(screen.getByText('sync.bourso.browserPair.submit'))
    expect(await screen.findByText('sync.bourso.queued')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledTimes(1)
    expect(apiPost).toHaveBeenCalledWith('/bourso/browser-pair', { pairingCode: 'A0123456789B01234567' }, expect.anything())
    expect(screen.queryByLabelText('sync.bourso.browserPair.code')).not.toBeInTheDocument()
    expect(onConnected).not.toHaveBeenCalled()
    remoteStatus = { ...queued, syncStatus: 'SUCCESS' }
    await vi.waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1), { timeout: 4_000 })
  })

  it('clears a rejected pairing code and keeps it out of the error message', async () => {
    apiGet.mockImplementation(async (url: string) => ({
      data: url.endsWith('/availability') ? { available: true } : DISCONNECTED,
    }))
    const code = 'A0123456789B01234567'
    apiPost.mockRejectedValueOnce({ response: { status: 422, data: { detail: code } } })
    renderTab()
    fireEvent.click(await screen.findByText('sync.bourso.browserPair.open'))
    fireEvent.change(screen.getByLabelText('sync.bourso.browserPair.code'), { target: { value: code } })
    fireEvent.click(screen.getByText('sync.bourso.browserPair.submit'))
    expect(await screen.findByText('sync.bourso.browserPair.error')).toBeInTheDocument()
    expect(screen.getByLabelText('sync.bourso.browserPair.code')).toHaveValue('')
    expect(screen.queryByText(code)).not.toBeInTheDocument()
  })

  it('lists what the last sync skipped: each PER on its own line, other banks as a count', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...DISCONNECTED,
        isActive: true,
        syncStatus: 'SUCCESS',
        lastSyncCompletedAt: '2026-11-20T08:00:00Z',
        skipped: [
          { kind: 'PER_UNREADABLE', reason: 'PORTFOLIO_INCOMPLETE', accountName: 'PER Bourso', lastSyncedAt: '2026-11-12T08:00:00Z' },
          { kind: 'PER_UNREADABLE', reason: 'UPSTREAM_FORMAT_CHANGED', accountName: null, lastSyncedAt: null },
          { kind: 'THIRD_PARTY', reason: 'OUT_OF_SCOPE', accountName: null, lastSyncedAt: null },
          { kind: 'THIRD_PARTY', reason: 'OUT_OF_SCOPE', accountName: null, lastSyncedAt: null },
        ],
      },
    })

    renderTab()

    expect(await screen.findByText('sync.bourso.skipped.title')).toBeInTheDocument()
    expect(screen.getByText('sync.bourso.skipped.count')).toBeInTheDocument()
    expect(screen.getByText('sync.bourso.skipped.per')).toBeInTheDocument()
    expect(screen.getByText('sync.bourso.skipped.perNew')).toBeInTheDocument()
    expect(screen.getAllByText('sync.bourso.skipped.thirdParty')).toHaveLength(1)
  })

  it('signs in directly when BoursoBank asks for no second factor', async () => {
    apiPost.mockResolvedValueOnce({
      data: { processId: null, mfaRequired: false, mfaType: null },
    })

    renderTab()
    await signIn()

    await vi.waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/bourso/auth/initiate', {
        customerId: '12345678',
        password: '123456',
      }),
    )
    expect(screen.queryByText('sync.bourso.appValidationPrompt')).not.toBeInTheDocument()
  })

  /**
   * BoursoBank's virtual keyboard can only encode digits, and a stray character
   * would spend a login attempt on a password the user never typed.
   */
  it('keeps the credentials numeric', async () => {
    apiPost.mockResolvedValueOnce({
      data: { processId: null, mfaRequired: false, mfaType: null },
    })

    renderTab()
    await signIn('12ab34', '56cd78')

    await vi.waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/bourso/auth/initiate', {
        customerId: '1234',
        password: '5678',
      }),
    )
  })

  it('translates an unsupported second factor instead of leaking its message', async () => {
    apiPost.mockRejectedValueOnce({
      response: {
        status: 422,
        data: { code: 'MFA_TYPE_UNSUPPORTED', detail: 'raw upstream detail' },
      },
    })

    renderTab()
    await signIn()

    expect(await screen.findByText('sync.bourso.errors.mfaTypeUnsupported')).toBeInTheDocument()
    expect(screen.queryByText('raw upstream detail')).not.toBeInTheDocument()
  })

  it('tells the user to acknowledge the fraud notice instead of blaming the password', async () => {
    apiPost.mockRejectedValueOnce({
      response: {
        status: 422,
        data: { code: 'FRAUD_ACK_REQUIRED', detail: 'raw upstream detail' },
      },
    })

    renderTab()
    await signIn()

    expect(await screen.findByText('sync.bourso.errors.fraudAckRequired')).toBeInTheDocument()
    expect(screen.queryByText('raw upstream detail')).not.toBeInTheDocument()
  })

  it('reports an internal sign-in error without claiming an import failed', async () => {
    apiPost.mockRejectedValueOnce({
      response: { status: 500, data: { code: 'INTERNAL_ERROR' } },
    })

    renderTab()
    await signIn()

    expect(await screen.findByText('common.errors.serverError')).toBeInTheDocument()
    expect(screen.queryByText('sync.failure.internal')).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('sync.failure.code'))
    expect(screen.getByText('INTERNAL_ERROR')).toBeInTheDocument()
  })

  it('keeps the import message for an internal failure in a background job', async () => {
    apiGet.mockResolvedValue({
      data: { ...DISCONNECTED, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INTERNAL_ERROR' },
    })

    renderTab()

    expect(await screen.findByText('sync.failure.internal')).toBeInTheDocument()
  })

  it('reports a failed background sync from the polled status alone', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...DISCONNECTED,
        isActive: true,
        syncStatus: 'FAILED',
        lastSyncError: 'PORTFOLIO_INCOMPLETE',
      },
    })

    renderTab()

    expect(
      await screen.findByText('sync.bourso.errors.portfolioIncomplete'),
    ).toBeInTheDocument()
  })

  it('explains an unresolved identity selector instead of a format change', async () => {
    apiGet.mockResolvedValue({
      data: {
        ...DISCONNECTED,
        isActive: true,
        syncStatus: 'FAILED',
        lastSyncError: 'IDENTITY_SELECTION_UNSUPPORTED',
      },
    })

    renderTab()

    expect(
      await screen.findByText('sync.bourso.errors.identitySelectionUnsupported'),
    ).toBeInTheDocument()
  })

  it('offers sync and disconnect once a session is active', async () => {
    apiGet.mockResolvedValue({ data: { ...DISCONNECTED, isActive: true } })
    apiDelete.mockResolvedValue({ data: null })

    renderTab()

    fireEvent.click(await screen.findByText('sync.bourso.clearSession'))
    expect(apiDelete).not.toHaveBeenCalled()
    const dialog = screen.getByRole('alertdialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'sync.bourso.clearSession' }))

    await vi.waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/bourso/session'))
  })
})
