import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const { get, post } = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/lib/api-client', () => ({ api: { get, post } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { TradeRepublicLogin } = await import('./TradeRepublicLogin')

const onConnected = vi.fn()

const STARTED_AT = '2026-01-15T10:00:00Z'
const NEW_SESSION = { isActive: true, connectedAt: '2026-01-15T10:01:00Z' }

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  vi.setSystemTime(new Date('2026-01-15T10:00:00Z'))
  onConnected.mockReset()
  get.mockReset().mockResolvedValue({ data: { isActive: false } })
  post.mockReset()
})
afterEach(() => vi.useRealTimers())

/** Signs in up to the in-app confirmation, whose request then ends with `answer`. */
async function confirmInApp(answer: Promise<unknown>) {
  post.mockResolvedValueOnce({ data: { processId: 'p1', flow: 'confirmInApp', countdownInSeconds: 120, startedAt: STARTED_AT } })
    .mockReturnValueOnce(answer)
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TradeRepublicLogin variant="modal" onConnected={onConnected} />
    </QueryClientProvider>,
  )
  fireEvent.change(screen.getByLabelText('sync.tr.phone'), { target: { value: '+33600000000' } })
  fireEvent.change(screen.getByLabelText('sync.tr.pin'), { target: { value: '1234' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))
  await waitFor(() => expect(post).toHaveBeenCalledTimes(2))
}

// What Safari gives back once the member returns from the Trade Republic app, and what a proxy answers.
it.each([
  ['no response', new Error('Network Error')],
  ['a proxy timeout', { response: { status: 504, data: '<html>' } }],
])('follows the session when the confirmation ends with %s', async (_, lost) => {
  await confirmInApp(Promise.reject(lost))
  await waitFor(() => expect(get).toHaveBeenCalled())
  expect(screen.getByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
  expect(onConnected).not.toHaveBeenCalled()

  get.mockResolvedValue({ data: NEW_SESSION })
  document.dispatchEvent(new Event('visibilitychange'))
  await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
  expect(screen.queryByText('sync.tr.appConfirmPrompt')).not.toBeInTheDocument()
  expect(post).toHaveBeenCalledTimes(2)
})

it('does not take the session that was already there for the new one', async () => {
  get.mockResolvedValue({ data: { isActive: true, connectedAt: '2026-01-10T06:00:00Z' } })
  await confirmInApp(Promise.reject(new Error('Network Error')))
  await vi.advanceTimersByTimeAsync(6_000)
  expect(screen.getByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
  expect(onConnected).not.toHaveBeenCalled()

  get.mockResolvedValue({ data: NEW_SESSION })
  await vi.advanceTimersByTimeAsync(3_000)
  await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
})

it('asks again when the network is not back yet on a return past the wait', async () => {
  get.mockReturnValue(new Promise(() => {}))
  await confirmInApp(Promise.reject(new Error('Network Error')))
  get.mockRejectedValue(new Error('Network Error'))
  // Suspended meanwhile: the clock moves, no timer runs.
  vi.setSystemTime(new Date('2026-01-15T10:03:20Z'))
  await vi.advanceTimersByTimeAsync(6_000)
  expect(onConnected).not.toHaveBeenCalled()
  expect(screen.getByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()

  get.mockResolvedValue({ data: NEW_SESSION })
  await vi.advanceTimersByTimeAsync(3_000)
  await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
})

it('stops asking when the network never comes back', async () => {
  await confirmInApp(Promise.reject(new Error('Network Error')))
  get.mockRejectedValue(new Error('Network Error'))
  await vi.advanceTimersByTimeAsync(170_000)
  expect(await screen.findByText('sync.tr.errors.appValidationTimeout')).toBeInTheDocument()
})

it('says the confirmation never came once the backend has stopped waiting', async () => {
  await confirmInApp(Promise.reject(new Error('Network Error')))
  await vi.advanceTimersByTimeAsync(153_000)
  expect(await screen.findByText('sync.tr.errors.appValidationTimeout')).toBeInTheDocument()
  expect(screen.getByLabelText('sync.tr.pin')).toBeInTheDocument()
  expect(onConnected).not.toHaveBeenCalled()
})

it('shows at once a refusal the backend did answer', async () => {
  await confirmInApp(Promise.reject({
    response: { status: 422, data: { code: 'APP_VALIDATION_CANCELLED', detail: 'refused' } },
  }))
  expect(await screen.findByText('sync.tr.errors.appValidationCancelled')).toBeInTheDocument()
  expect(get).not.toHaveBeenCalled()
})
