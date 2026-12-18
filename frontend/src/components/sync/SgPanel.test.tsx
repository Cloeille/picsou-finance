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

const { SgPanel } = await import('./SgPanel')

const NO_SESSION = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncError: null,
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return render(<SgPanel />, { wrapper: Wrapper })
}

describe('SgPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    apiGet.mockResolvedValue({ data: NO_SESSION })
    apiPost.mockImplementation((url: string) => {
      if (url === '/sg/auth/initiate') {
        return Promise.resolve({ data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } })
      }
      return new Promise(() => {})
    })
  })

  it('requires terms confirmation and waits for SG app approval instead of asking for an OTP code', async () => {
    renderPanel()
    expect(await screen.findByText('sync.sg.termsWarning')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('sync.sg.login'), { target: { value: '12345678' } })
    fireEvent.change(screen.getByLabelText('sync.sg.password'), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.sg.connect' }))

    expect(apiPost).not.toHaveBeenCalled()
    expect(screen.getByText('sync.sg.termsRequired')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('checkbox', { name: 'sync.sg.termsConfirm' }))
    fireEvent.click(screen.getByRole('button', { name: 'sync.sg.connect' }))

    await waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/sg/auth/initiate', {
        identifier: '12345678',
        code: '123456',
      }),
    )
    expect(await screen.findByText('sync.sg.appValidationPrompt')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.sg.otpCode')).not.toBeInTheDocument()
    await waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/sg/auth/complete', { processId: 'p1' }),
    )
  })
})
