import '@testing-library/jest-dom/vitest'
import { AxiosError } from 'axios'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, expect, it, vi } from 'vitest'

const { get, post } = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/lib/api-client', () => ({ api: { get, post } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { GroupamaEsPanel } = await import('./GroupamaEsPanel')

beforeEach(() => {
  get.mockReset().mockResolvedValue({ data: { isActive: false, syncStatus: 'IDLE' } })
  post.mockReset()
})

it('warns that Groupama has not been verified on a live account before sign-in', async () => {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <GroupamaEsPanel />
    </QueryClientProvider>,
  )
  expect(await screen.findByText('sync.unverifiedConnector')).toBeInTheDocument()
  expect(post).not.toHaveBeenCalled()
})

async function signIn() {
  const onConnected = vi.fn()
  render(
    <QueryClientProvider client={new QueryClient()}>
      <GroupamaEsPanel onConnected={onConnected} />
    </QueryClientProvider>,
  )
  fireEvent.change(await screen.findByLabelText('sync.groupamaEs.login'), { target: { value: 'fixture' } })
  fireEvent.change(screen.getByLabelText('sync.groupamaEs.password'), { target: { value: 'example' } })
  fireEvent.click(screen.getByText('sync.groupamaEs.connect'))
  await waitFor(() => expect(post).toHaveBeenCalledWith('/groupama-es/auth/initiate', {
    login: 'fixture', password: 'example',
  }))
  return onConnected
}

it('retries a rejected 4-digit code with 8 digits without restarting the login', async () => {
  post.mockResolvedValueOnce({ data: { processId: 'attempt', mfaRequired: true, mfaType: 'SMS' } })
    .mockRejectedValueOnce({ response: { status: 422, data: { code: 'INVALID_OTP' } } })
    .mockResolvedValueOnce({ data: { isActive: true, syncStatus: 'QUEUED' } })
  const connected = await signIn()
  const code = await screen.findByLabelText('sync.groupamaEs.otpCode')
  expect(code).toHaveAttribute('maxlength', '8')
  fireEvent.change(code, { target: { value: '001' } })
  expect(code).toBeInvalid()
  fireEvent.click(screen.getByRole('button', { name: 'sync.groupamaEs.validate' }))
  expect(post).toHaveBeenCalledTimes(1)
  fireEvent.change(code, { target: { value: '0012' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.groupamaEs.validate' }))
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/groupama-es/auth/complete', {
    processId: 'attempt', code: '0012',
  }))
  expect(await screen.findByText('sync.groupamaEs.errors.invalidCode')).toBeInTheDocument()
  const retry = screen.getByLabelText('sync.groupamaEs.otpCode')
  expect(retry).toHaveValue('')
  fireEvent.change(retry, { target: { value: '00123456' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.groupamaEs.validate' }))
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/groupama-es/auth/complete', {
    processId: 'attempt', code: '00123456',
  }))
  expect(post).toHaveBeenCalledTimes(3)
  expect(connected).not.toHaveBeenCalled()
})

it('handles a failed import after direct login and closes only after a successful retry', async () => {
  post.mockImplementationOnce(() => {
    get.mockResolvedValue({ data: { isActive: true, syncStatus: 'FAILED', lastSyncError: 'PORTFOLIO_INCOMPLETE' } })
    return Promise.resolve({ data: { mfaRequired: false } })
  }).mockImplementationOnce(() => {
    get.mockResolvedValue({ data: { isActive: true, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-12-01T10:00:00Z' } })
    return Promise.resolve({ data: { isActive: true, syncStatus: 'QUEUED' } })
  })
  const connected = await signIn()
  expect(await screen.findByRole('alert')).toHaveTextContent('sync.groupamaEs.errors.portfolioIncomplete')
  expect(connected).not.toHaveBeenCalled()
  fireEvent.click(screen.getByText('sync.groupamaEs.sync'))
  await waitFor(() => expect(connected).toHaveBeenCalledOnce())
  expect(post).toHaveBeenLastCalledWith('/groupama-es/sync')
  expect(post).toHaveBeenCalledTimes(2)
})

it.each([['CAPTCHA_BLOCKED', 'captchaBlocked'], ['UNEXPECTED', 'serverError']])(
  'shows safe guidance for %s and clears the password',
  async (code, key) => {
    post.mockRejectedValueOnce({ response: { status: 422, data: { code, detail: 'private bank detail' } } })
    await signIn()
    expect(await screen.findByRole('alert')).toHaveTextContent('sync.groupamaEs.errors.' + key)
    expect(screen.queryByText(/private bank detail/)).not.toBeInTheDocument()
    fireEvent.click(screen.getByText('common.retry'))
    expect(screen.getByLabelText('sync.groupamaEs.password')).toHaveValue('')
  },
)

it('identifies an unreachable Picsou server during Groupama login', async () => {
  post.mockRejectedValueOnce(new AxiosError('Network Error', 'ERR_NETWORK'))
  await signIn()
  const alert = await screen.findByRole('alert')
  expect(alert).toHaveTextContent('common.errors.network')
  expect(alert).not.toHaveTextContent('sync.groupamaEs.errors.serverError')
})

it('requires a decision per earlier plan, clears choices on a login change and sends them only at sign-in', async () => {
  get.mockResolvedValue({ data: {
    isActive: false, syncStatus: 'IDLE',
    legacyAccounts: [{ id: 1, name: 'Plan A', deleted: false }, { id: 2, name: 'Plan B', deleted: true }],
  } })
  post.mockResolvedValueOnce({ data: { mfaRequired: true, mfaType: 'SMS', processId: 'attempt' } })
  render(
    <QueryClientProvider client={new QueryClient()}>
      <GroupamaEsPanel />
    </QueryClientProvider>,
  )
  const login = await screen.findByLabelText('sync.groupamaEs.login')
  fireEvent.change(login, { target: { value: 'first' } })
  fireEvent.change(screen.getByLabelText('sync.groupamaEs.password'), { target: { value: 'example' } })
  const connect = screen.getByText('sync.groupamaEs.connect')
  expect(screen.getByText('Plan A')).toBeInTheDocument()
  expect(screen.getByText(/Plan B.*sync.groupamaEs.deleted/)).toBeInTheDocument()
  fireEvent.click(screen.getAllByText('sync.groupamaEs.sameLogin')[0])
  fireEvent.click(connect)
  expect(await screen.findByText('sync.groupamaEs.chooseLogin')).toBeInTheDocument()
  expect(post).not.toHaveBeenCalled()
  fireEvent.change(login, { target: { value: 'second' } })
  fireEvent.click(screen.getAllByText('sync.groupamaEs.otherLogin')[1])
  fireEvent.click(connect)
  expect(post).not.toHaveBeenCalled()
  fireEvent.click(screen.getAllByText('sync.groupamaEs.sameLogin')[0])
  fireEvent.click(connect)
  await waitFor(() => expect(post).toHaveBeenCalledWith('/groupama-es/auth/initiate', {
    login: 'second', password: 'example',
    legacyAccounts: [{ id: 1, sameLogin: true }, { id: 2, sameLogin: false }],
  }))
  expect(await screen.findByLabelText('sync.groupamaEs.otpCode')).toBeInTheDocument()
  expect(screen.queryByText('Plan A')).not.toBeInTheDocument()
})
