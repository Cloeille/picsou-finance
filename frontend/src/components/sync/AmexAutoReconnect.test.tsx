import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet, apiPut, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPut: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, put: apiPut, delete: apiDelete },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { AmexAutoReconnect } = await import('./AmexAutoReconnect')

const ACTIVE = {
  isActive: true,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
}

function renderIt() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  }
  return { ...render(<AmexAutoReconnect />, { wrapper: Wrapper }), queryClient }
}

const LABEL = 'sync.amex.autoReconnect.label'

describe('AmexAutoReconnect', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPut.mockReset()
    apiDelete.mockReset()
  })
  afterEach(cleanup)

  it('is hidden when the server does not report autoReconnect', async () => {
    apiGet.mockResolvedValue({ data: ACTIVE })
    renderIt()
    await waitFor(() => expect(apiGet).toHaveBeenCalled())
    expect(screen.queryByText(LABEL)).toBeNull()
  })

  it('is hidden while the member is not connected', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, isActive: false, autoReconnect: false } })
    renderIt()
    await waitFor(() => expect(apiGet).toHaveBeenCalled())
    expect(screen.queryByText(LABEL)).toBeNull()
  })

  it('stays available to opt out when the session lapsed but the login is still stored', async () => {
    apiGet.mockResolvedValue({
      data: { ...ACTIVE, isActive: false, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED', autoReconnect: true },
    })
    apiDelete.mockResolvedValue({ data: { ...ACTIVE, isActive: false, autoReconnect: false } })
    renderIt()
    const box = await screen.findByRole('checkbox', { name: LABEL })
    expect(box).toBeChecked()

    apiGet.mockResolvedValue({ data: { ...ACTIVE, isActive: false, autoReconnect: false } })
    fireEvent.click(box)

    await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/amex/auto-reconnect'))
    await waitFor(() => expect(screen.queryByText(LABEL)).toBeNull())
  })

  it('is unchecked by default and shows no form', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    renderIt()
    const box = await screen.findByRole('checkbox', { name: LABEL })
    expect(box).not.toBeChecked()
    expect(screen.queryByLabelText('sync.amex.autoReconnect.login')).toBeNull()
  })

  it('ticks, fills the form and saves through PUT with a masked password', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    apiPut.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: true } })
    renderIt()

    fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
    const login = screen.getByLabelText('sync.amex.autoReconnect.login')
    const password = screen.getByLabelText('sync.amex.autoReconnect.password')
    expect(password).toHaveAttribute('type', 'password')
    expect(screen.getByText('sync.amex.autoReconnect.notice')).toBeInTheDocument()

    fireEvent.change(login, { target: { value: ' jdupont ' } })
    fireEvent.change(password, { target: { value: 's3cret' } })
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: true } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.amex.autoReconnect.save' }))

    await waitFor(() =>
      expect(apiPut).toHaveBeenCalledWith('/amex/auto-reconnect', { login: 'jdupont', password: 's3cret' }),
    )
    await waitFor(() => expect(screen.queryByLabelText('sync.amex.autoReconnect.login')).toBeNull())
    expect(screen.getByRole('checkbox', { name: LABEL })).toBeChecked()
    expect(screen.queryByDisplayValue('s3cret')).toBeNull()
  })

  it('cannot save a password made only of spaces', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    renderIt()
    fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
    fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.login'), { target: { value: 'u' } })
    fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.password'), { target: { value: '   ' } })
    expect(screen.getByRole('button', { name: 'sync.amex.autoReconnect.save' })).toBeDisabled()
  })

  it('drops a typed password when the session lapses while the form is open', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    const { queryClient } = renderIt()
    fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
    fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.password'), { target: { value: 's3cret' } })

    apiGet.mockResolvedValue({ data: { ...ACTIVE, isActive: false, autoReconnect: false } })
    await queryClient.invalidateQueries()
    await waitFor(() => expect(screen.queryByText(LABEL)).toBeNull())

    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    await queryClient.invalidateQueries()
    expect(await screen.findByRole('checkbox', { name: LABEL })).not.toBeChecked()
    expect(screen.queryByLabelText('sync.amex.autoReconnect.password')).toBeNull()
    expect(screen.queryByDisplayValue('s3cret')).toBeNull()
  })

  it('cancel closes the form without calling the API', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    renderIt()
    fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(screen.queryByLabelText('sync.amex.autoReconnect.login')).toBeNull()
    expect(screen.getByRole('checkbox', { name: LABEL })).not.toBeChecked()
    expect(apiPut).not.toHaveBeenCalled()
  })

  it('unticking a stored opt-in calls DELETE', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: true } })
    apiDelete.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    renderIt()
    const box = await screen.findByRole('checkbox', { name: LABEL })
    expect(box).toBeChecked()

    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    fireEvent.click(box)

    await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/amex/auto-reconnect'))
    await waitFor(() => expect(screen.getByRole('checkbox', { name: LABEL })).not.toBeChecked())
  })

  it('shows an error and keeps the form when saving fails', async () => {
    apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
    apiPut.mockRejectedValue({})
    renderIt()
    fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
    fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.login'), { target: { value: 'u' } })
    fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.password'), { target: { value: 'p' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.amex.autoReconnect.save' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('sync.amex.autoReconnect.error')
    expect(screen.getByLabelText('sync.amex.autoReconnect.login')).toBeInTheDocument()
  })

  describe('after a failed save', () => {
    async function failedSave() {
      apiGet.mockResolvedValue({ data: { ...ACTIVE, autoReconnect: false } })
      apiPut.mockRejectedValue({})
      renderIt()
      fireEvent.click(await screen.findByRole('checkbox', { name: LABEL }))
      fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.login'), { target: { value: 'u' } })
      fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.password'), { target: { value: 'p' } })
      fireEvent.click(screen.getByRole('button', { name: 'sync.amex.autoReconnect.save' }))
      expect(await screen.findByRole('alert')).toBeInTheDocument()
    }

    it('keeps the error while the failed values are unchanged', async () => {
      await failedSave()
      expect(screen.getByRole('alert')).toHaveTextContent('sync.amex.autoReconnect.error')
      expect(screen.getByLabelText('sync.amex.autoReconnect.login')).toHaveValue('u')
    })

    it('clears the error when the login is edited', async () => {
      await failedSave()
      fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.login'), { target: { value: 'u2' } })
      expect(screen.queryByRole('alert')).toBeNull()
    })

    it('clears the error when the password is edited', async () => {
      await failedSave()
      fireEvent.change(screen.getByLabelText('sync.amex.autoReconnect.password'), { target: { value: 'p2' } })
      expect(screen.queryByRole('alert')).toBeNull()
    })

    it('clears the error when the form is cancelled', async () => {
      await failedSave()
      fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
      expect(screen.queryByRole('alert')).toBeNull()
    })
  })
})
