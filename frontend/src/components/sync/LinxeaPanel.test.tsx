import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import type { LinxeaSessionStatus } from '@/types/api'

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
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { LinxeaPanel } = await import('./LinxeaPanel')

const NO_SESSION: LinxeaSessionStatus = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncError: null,
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  credentialsRemembered: false,
}

function apiError(code: string) {
  return Object.assign(new Error(code), { response: { status: 400, data: { code } } })
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return render(<LinxeaPanel />, { wrapper: Wrapper })
}

async function reachEmailCode(remember = false) {
  fireEvent.change(await screen.findByLabelText('sync.linxea.login'), {
    target: { value: 'member@example.org' },
  })
  fireEvent.change(screen.getByLabelText('sync.linxea.password'), { target: { value: 'pw' } })
  if (remember) {
    fireEvent.click(screen.getByLabelText('sync.linxea.remember'))
  }
  fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.connect' }))
  return screen.findByLabelText('sync.linxea.otpCode')
}

describe('LinxeaPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    apiGet.mockResolvedValue({ data: NO_SESSION })
  })

  it('sends remember flag and submits a 4-to-10-digit e-mail code', async () => {
    apiPost
      .mockResolvedValueOnce({ data: { processId: 'p1', mfaRequired: true, mfaType: 'EMAIL' } })
      .mockResolvedValueOnce({
        data: { ...NO_SESSION, isActive: true, syncStatus: 'QUEUED', credentialsRemembered: true },
      })
    renderPanel()

    const code = await reachEmailCode(true)
    expect(apiPost).toHaveBeenCalledWith('/linxea/auth/initiate', {
      login: 'member@example.org',
      password: 'pw',
      remember: true,
    })
    expect(code).toHaveAttribute('maxlength', '10')

    fireEvent.change(code, { target: { value: '0421' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.validate' }))
    await waitFor(() =>
      expect(apiPost).toHaveBeenLastCalledWith('/linxea/auth/complete', {
        processId: 'p1',
        code: '0421',
      }),
    )
  })

  it('keeps the attempt on INVALID_OTP so the member can retry the e-mail code', async () => {
    apiPost.mockImplementation((url: string, body: { code?: string }) => {
      if (url === '/linxea/auth/initiate') {
        return Promise.resolve({ data: { processId: 'p1', mfaRequired: true, mfaType: 'EMAIL' } })
      }
      if (url === '/linxea/auth/complete' && body.code === '000000') {
        return Promise.reject(apiError('INVALID_OTP'))
      }
      return Promise.resolve({ data: { ...NO_SESSION, isActive: true, syncStatus: 'QUEUED' } })
    })
    renderPanel()

    fireEvent.change(await reachEmailCode(), { target: { value: '000000' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.validate' }))

    expect(await screen.findByText('sync.linxea.errors.invalidCode')).toBeInTheDocument()
    const otp = screen.getByLabelText('sync.linxea.otpCode')
    expect(otp).toHaveValue('')

    fireEvent.change(otp, { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.validate' }))
    await waitFor(() =>
      expect(apiPost).toHaveBeenLastCalledWith('/linxea/auth/complete', {
        processId: 'p1',
        code: '123456',
      }),
    )
  })

  it('drops the attempt when completion fails with a non-OTP error', async () => {
    apiPost.mockImplementation((url: string) =>
      url === '/linxea/auth/initiate'
        ? Promise.resolve({ data: { processId: 'p1', mfaRequired: true, mfaType: 'EMAIL' } })
        : Promise.reject(apiError('AUTH_ATTEMPT_EXPIRED')),
    )
    renderPanel()

    fireEvent.change(await reachEmailCode(), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.validate' }))

    expect(await screen.findByText('sync.linxea.errors.authAttemptExpired')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.linxea.otpCode')).not.toBeInTheDocument()
  })

  it('shows remembered-credentials note, queued sync failure, and disconnect', async () => {
    const active: LinxeaSessionStatus = {
      ...NO_SESSION,
      isActive: true,
      syncStatus: 'SUCCESS',
      lastSyncCompletedAt: '2026-11-06T10:00:00Z',
      credentialsRemembered: true,
    }
    let status: LinxeaSessionStatus = active
    apiGet.mockImplementation(() => Promise.resolve({ data: status }))
    apiPost.mockImplementation((url: string) => {
      if (url === '/linxea/sync') {
        status = { ...active, syncStatus: 'FAILED', lastSyncError: 'PORTFOLIO_INCOMPLETE' }
        return Promise.resolve({ data: { ...active, syncStatus: 'QUEUED' } })
      }
      return Promise.reject(new Error(url))
    })
    apiDelete.mockImplementation(() => {
      status = NO_SESSION
      return Promise.resolve({ data: null })
    })
    renderPanel()

    expect(await screen.findByText('sync.linxea.credentialsRemembered')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.sync' }))
    expect(await screen.findByText('sync.linxea.errors.portfolioIncomplete')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'sync.linxea.clearSession' }))
    const buttons = await screen.findAllByRole('button', { name: 'sync.linxea.clearSession' })
    fireEvent.click(buttons[buttons.length - 1])
    await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/linxea/session'))
    expect(await screen.findByLabelText('sync.linxea.login')).toBeInTheDocument()
  })
})
