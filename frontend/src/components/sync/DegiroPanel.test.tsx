import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const { post, session } = vi.hoisted(() => ({
  post: vi.fn(),
  session: { isActive: false, status: null as string | null, lastSyncedAt: null as string | null },
}))
let statusFails = false
vi.mock('@/lib/api-client', () => ({ api: {
  get: async () => {
    if (statusFails) throw new Error('Network Error')
    return { data: { ...session } }
  },
  post,
} }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { DegiroPanel } = await import('./DegiroPanel')

beforeEach(() => {
  post.mockReset()
  Object.assign(session, { isActive: false, status: null })
  statusFails = false
})
afterEach(() => vi.useRealTimers())

async function signIn(onConnected?: () => void) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(<QueryClientProvider client={client}><DegiroPanel onConnected={onConnected} /></QueryClientProvider>)
  fireEvent.change(await screen.findByLabelText('sync.degiro.username'), { target: { value: 'sample' } })
  fireEvent.change(screen.getByLabelText('sync.degiro.password'), { target: { value: 'synthetic' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.degiro.connect' }))
  return client
}

const APPROVAL = { data: { processId: 'p1', totpRequired: false, approvalRequired: true } }

it('waits for the approval in the DEGIRO app without asking for a code', async () => {
  const onConnected = vi.fn()
  let approve: (answer: unknown) => void = () => {}
  post.mockResolvedValueOnce(APPROVAL).mockReturnValueOnce(new Promise(resolve => { approve = resolve }))
  await signIn(onConnected)

  expect(await screen.findByText('sync.degiro.approvalPrompt')).toBeVisible()
  expect(screen.queryByLabelText('sync.degiro.totpCode')).not.toBeInTheDocument()
  expect(post).toHaveBeenLastCalledWith('/degiro/auth/complete', { processId: 'p1', code: undefined })

  session.isActive = true
  approve({ data: { isActive: true } })
  await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
  expect(screen.queryByText('sync.degiro.approvalPrompt')).not.toBeInTheDocument()
})

it('says so when the sign-in was not approved', async () => {
  post.mockResolvedValueOnce(APPROVAL).mockRejectedValueOnce({
    response: { status: 422, data: { detail: 'The login was not approved in the DEGIRO app. Please try again.' } },
  })
  await signIn()
  expect(await screen.findByText('sync.degiro.errors.notApproved')).toBeVisible()
})

it('keeps waiting when the phone drops the request while the member approves', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  const onConnected = vi.fn()
  post.mockResolvedValueOnce(APPROVAL).mockRejectedValueOnce(new Error('Network Error'))
  await signIn(onConnected)
  await waitFor(() => expect(post).toHaveBeenCalledTimes(2))
  expect(await screen.findByText('sync.degiro.approvalPrompt')).toBeVisible()

  // The session is stored before its first import ends: the panel imports before it closes.
  let imported: (answer: unknown) => void = () => {}
  post.mockReturnValueOnce(new Promise(resolve => { imported = resolve }))
  session.isActive = true
  await vi.advanceTimersByTimeAsync(3_000)
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/degiro/sync'))
  expect(onConnected).not.toHaveBeenCalled()
  imported({ data: {} })
  await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
})

it('blames nobody when the answer is lost and no session appears', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  post.mockResolvedValueOnce(APPROVAL).mockRejectedValueOnce(new Error('Network Error'))
  await signIn()
  await waitFor(() => expect(post).toHaveBeenCalledTimes(2))
  await vi.advanceTimersByTimeAsync(163_000)
  expect(await screen.findByText('sync.degiro.errors.approvalUnconfirmed')).toBeVisible()
})

it('forgets an abandoned approval when the member starts over', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  post.mockResolvedValueOnce(APPROVAL).mockRejectedValueOnce(new Error('Network Error'))
  const client = await signIn()
  await waitFor(() => expect(post).toHaveBeenCalledTimes(2))

  // A status read that fails meanwhile offers to try again, which goes back to the form.
  statusFails = true
  void client.invalidateQueries()
  fireEvent.click(await screen.findByRole('button', { name: 'common.retry' }))
  statusFails = false
  expect(await screen.findByLabelText('sync.degiro.username')).toBeVisible()
  await vi.advanceTimersByTimeAsync(200_000)
  expect(screen.queryByText('sync.degiro.errors.approvalUnconfirmed')).not.toBeInTheDocument()
})

it('requires a six-digit DEGIRO code and keeps leading zeroes', async () => {
  post.mockResolvedValueOnce({ data: { processId: 'p1', totpRequired: true } })
    .mockResolvedValueOnce({ data: { isActive: true } })
  render(<QueryClientProvider client={new QueryClient()}><DegiroPanel /></QueryClientProvider>)
  fireEvent.change(await screen.findByLabelText('sync.degiro.username'), { target: { value: 'sample' } })
  expect(screen.getByText('sync.degiro.scope')).toBeVisible()
  const password = screen.getByLabelText('sync.degiro.password')
  expect(password).toHaveAttribute('type', 'password')
  fireEvent.change(password, { target: { value: 'synthetic' } })
  const submit = () => screen.getByRole('button', { name: 'sync.degiro.connect' })
  fireEvent.click(submit())
  const code = await screen.findByLabelText('sync.degiro.totpCode')
  fireEvent.change(code, { target: { value: '0012' } })
  // Never greyed out: a short code is refused under the field.
  fireEvent.click(submit())
  expect(screen.getAllByText('sync.field.digitsExact').length).toBeGreaterThan(0)
  expect(post).toHaveBeenCalledTimes(1)
  fireEvent.change(code, { target: { value: '001234' } })
  fireEvent.click(submit())
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/degiro/auth/complete', { processId: 'p1', code: '001234' }))
})
