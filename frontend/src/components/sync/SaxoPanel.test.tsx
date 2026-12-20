import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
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
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { SaxoPanel } = await import('./SaxoPanel')

const NO_SESSION = {
  isActive: false, syncStatus: 'IDLE', lastSyncError: null,
  lastSyncStartedAt: null, lastSyncCompletedAt: null,
}

function apiError(code: string) {
  return Object.assign(new Error(code), { response: { status: 401, data: { code } } })
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return render(<SaxoPanel />, { wrapper: Wrapper })
}

async function reachCode() {
  fireEvent.change(await screen.findByLabelText('sync.saxo.login'), { target: { value: 'investor' } })
  fireEvent.change(screen.getByLabelText('sync.saxo.password'), { target: { value: 'pw' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.connect' }))
  return screen.findByLabelText('sync.saxo.otpCode')
}

describe('SaxoPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    apiGet.mockResolvedValue({ data: NO_SESSION })
  })

  /** The sidecar parks the attempt again after a wrong code: the member types it again. */
  it('stays on the code form with the same attempt after a wrong code', async () => {
    apiPost.mockImplementation((url: string, body: { code?: string }) => {
      if (url === '/saxo/auth/initiate') {
        return Promise.resolve({ data: { processId: 'p1', mfaRequired: true, mfaType: 'OTP' } })
      }
      if (url === '/saxo/auth/complete' && body.code === '000000') return Promise.reject(apiError('INVALID_OTP'))
      return Promise.resolve({ data: { ...NO_SESSION, isActive: true, syncStatus: 'QUEUED' } })
    })
    renderPanel()

    fireEvent.change(await reachCode(), { target: { value: '000000' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.validate' }))

    expect(await screen.findByText('sync.saxo.errors.invalidCode')).toBeInTheDocument()
    const otp = screen.getByLabelText('sync.saxo.otpCode')
    expect(otp).toHaveValue('')

    fireEvent.change(otp, { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.validate' }))
    await waitFor(() =>
      expect(apiPost).toHaveBeenLastCalledWith('/saxo/auth/complete', { processId: 'p1', code: '123456' }))
  })

  /** The backend refuses a short code without INVALID_OTP, which would cost the attempt. */
  it('sends nothing until the code has its six digits', async () => {
    apiPost.mockResolvedValue({ data: { processId: 'p1', mfaRequired: true, mfaType: 'OTP' } })
    renderPanel()

    const otp = await reachCode()
    expect(otp).toHaveAttribute('maxlength', '6')
    expect(otp).toHaveAttribute('pattern', '[0-9]{6,6}')
    fireEvent.change(otp, { target: { value: '12345' } })
    // Never greyed out: a short code is refused under the field.
    fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.validate' }))
    expect(screen.getAllByText('sync.field.digitsExact').length).toBeGreaterThan(0)
    expect(apiPost).toHaveBeenCalledTimes(1)
    fireEvent.change(otp, { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.validate' }))
    await waitFor(() =>
      expect(apiPost).toHaveBeenLastCalledWith('/saxo/auth/complete', { processId: 'p1', code: '123456' }))
  })

  it('drops the attempt on any other second-factor error', async () => {
    apiPost.mockImplementation((url: string) =>
      url === '/saxo/auth/initiate'
        ? Promise.resolve({ data: { processId: 'p1', mfaRequired: true, mfaType: 'OTP' } })
        : Promise.reject(apiError('AUTH_ATTEMPT_EXPIRED')))
    renderPanel()

    fireEvent.change(await reachCode(), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.saxo.validate' }))

    expect(await screen.findByText('sync.saxo.errors.authAttemptExpired')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.saxo.otpCode')).not.toBeInTheDocument()
  })
})
