import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { SHOWN } from '@/test/visible-text'

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, delete: apiDelete },
}))

// Interpolation options are appended to the key so tests can assert on them.
vi.mock('react-i18next', () => {
  const t = (key: string, options?: Record<string, unknown>) =>
    options && Object.keys(options).length > 0 ? `${key} ${JSON.stringify(options)}` : key
  return { useTranslation: () => ({ t }) }
})

const { CaisseEpargneTab } = await import('./CaisseEpargneTab')

const DISCONNECTED = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
  unsupported: [],
  unsupportedCount: 0,
  remembered: false,
}

const DISCONNECTED_REMEMBERED = { ...DISCONNECTED, remembered: true }

const PAD = Array.from({ length: 10 }, (_, i) => `data:image/png;base64,PAD${i}`)

const INITIATED = {
  processId: 'p1',
  keypad: { images: PAD, columns: 5 },
  expiresInSeconds: 90,
}

const KEYPAD_DONE = { processId: 'p1', status: 'SECURPASS_PENDING' }

/** The connection a login stores: an id the member did not have before it. */
const NEW_CONNECTION = { ...DISCONNECTED, id: 7, isActive: true, identifierHint: '678' }

/** The status URL answers `status`, the connection list answers `rows`. */
const answer = (url: string, status: unknown, rows: unknown[] = []) => ({
  data: url.endsWith('/sessions') ? rows : status,
})

let queryClient: QueryClient

function renderTab(props: { onConnected?: () => void } = {}) {
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  }
  return render(<CaisseEpargneTab {...props} />, { wrapper: Wrapper })
}

function problem(status: number, code: string, headers: Record<string, string> = {}) {
  return {
    response: { status, headers, data: { code, detail: 'raw upstream detail 10.0.0.1' } },
  }
}

async function typeIdentifier(customerId = '12345678') {
  fireEvent.change(await screen.findByLabelText('sync.caisseEpargne.customerId'), {
    target: { value: customerId },
  })
}

async function signIn(customerId?: string) {
  await typeIdentifier(customerId)
  fireEvent.click(screen.getByText('sync.caisseEpargne.connect'))
}

const keyButtons = () =>
  within(screen.getByTestId('caisse-epargne-keypad-grid')).getAllByRole('button')
const dots = () => screen.getByTestId('caisse-epargne-keypad-dots')
const validateButton = () => screen.getByText('sync.caisseEpargne.keypad.validate').closest('button')!

async function openKeypad() {
  apiPost.mockResolvedValueOnce({ data: INITIATED })
  renderTab()
  await signIn()
  await screen.findByTestId('caisse-epargne-keypad-grid')
}

function pressKeys(...indexes: number[]) {
  for (const index of indexes) fireEvent.click(keyButtons()[index])
}

describe('CaisseEpargneTab', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    apiGet.mockResolvedValue({ data: DISCONNECTED })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  describe('login form', () => {
    it('asks for the identifier only, never a password', async () => {
      renderTab()
      await typeIdentifier()

      expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(screen.queryByLabelText('sync.caisseEpargne.password')).not.toBeInTheDocument()
      expect(document.querySelector('input[type="password"]')).toBeNull()
    })

    it('keeps the identifier numeric and sends it alone to initiate', async () => {
      apiPost.mockReturnValueOnce(new Promise(() => {}))
      renderTab()
      await signIn('12ab34')

      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/initiate', {
          customerId: '1234',
        }),
      )
    })

    it('reuses the remembered identifier without asking for it', async () => {
      apiGet.mockResolvedValue({ data: DISCONNECTED_REMEMBERED })
      apiPost.mockReturnValueOnce(new Promise(() => {}))
      renderTab()

      expect(await screen.findByText('sync.caisseEpargne.rememberedIdentifier')).toBeInTheDocument()
      expect(screen.queryByLabelText('sync.caisseEpargne.customerId')).not.toBeInTheDocument()
      fireEvent.click(screen.getByText('sync.caisseEpargne.connect'))

      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/initiate', { customerId: '' }),
      )
    })

    it('shows the identifier field again when the bank rejects the remembered one', async () => {
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED_REMEMBERED })
        .mockResolvedValue({ data: DISCONNECTED })
      apiPost.mockRejectedValueOnce(problem(401, 'INVALID_CREDENTIALS'))
      renderTab()

      expect(await screen.findByText('sync.caisseEpargne.rememberedIdentifier')).toBeInTheDocument()
      fireEvent.click(screen.getByText('sync.caisseEpargne.connect'))

      expect(await screen.findByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.rememberedIdentifier')).not.toBeInTheDocument()
    })

    it('lets the user type another identifier instead of the remembered one', async () => {
      apiGet.mockResolvedValue({ data: DISCONNECTED_REMEMBERED })
      apiPost.mockReturnValueOnce(new Promise(() => {}))
      renderTab()

      fireEvent.click(await screen.findByText('sync.caisseEpargne.useAnotherIdentifier'))
      await signIn('87654321')

      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/initiate', {
          customerId: '87654321',
        }),
      )
    })

    it('lets the user go back to the remembered identifier', async () => {
      apiGet.mockResolvedValue({ data: DISCONNECTED_REMEMBERED })
      apiPost.mockReturnValueOnce(new Promise(() => {}))
      renderTab()

      fireEvent.click(await screen.findByText('sync.caisseEpargne.useAnotherIdentifier'))
      await typeIdentifier('87654321')
      fireEvent.click(screen.getByText('sync.caisseEpargne.backToRememberedIdentifier'))

      expect(screen.queryByLabelText('sync.caisseEpargne.customerId')).not.toBeInTheDocument()
      fireEvent.click(screen.getByText('sync.caisseEpargne.connect'))
      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/initiate', { customerId: '' }),
      )
    })

    it('does not offer the keypad before initiate answered', async () => {
      apiPost.mockReturnValueOnce(new Promise(() => {}))
      renderTab()
      await signIn()

      await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(1))
      expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument()
    })
  })

  describe('keypad pop-up', () => {
    it('shows the 10 images as plain <img src> buttons in DOM order, 5 columns', async () => {
      await openKeypad()

      const buttons = keyButtons()
      expect(buttons).toHaveLength(10)
      buttons.forEach((button, index) => {
        const img = button.querySelector('img')
        expect(img).not.toBeNull()
        expect(img).toHaveAttribute('src', PAD[index])
        expect(button.children).toHaveLength(1)
      })
      // jsdom 31 serializes the unitless 0 as 0px; both are the same 5-column track list.
      expect(screen.getByTestId('caisse-epargne-keypad-grid').style.gridTemplateColumns).toMatch(
        /^repeat\(5, minmax\(0(px)?, 1fr\)\)$/,
      )
    })

    it('labels keys by rank only: no accessible name reveals a digit', async () => {
      await openKeypad()

      keyButtons().forEach((button, index) => {
        expect(button).toHaveAccessibleName(`sync.caisseEpargne.keypad.key {"n":${index + 1}}`)
        expect(button.querySelector('img')).toHaveAttribute('alt', '')
      })
    })

    it('shows one dot per click and no digit', async () => {
      await openKeypad()
      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(0)

      pressKeys(3, 3, 7)

      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(3)
      expect(dots().textContent).toBe('')
    })

    it('Clear empties the entry', async () => {
      await openKeypad()
      pressKeys(1, 2, 3, 4, 5, 6)
      expect(validateButton()).not.toHaveAttribute('aria-disabled', 'true')

      fireEvent.click(screen.getByText('sync.caisseEpargne.keypad.clear'))

      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(0)
      fireEvent.click(validateButton())
      expect(screen.getAllByText('sync.keypad.incomplete').length).toBeGreaterThan(0)
    })

    // Validate is never greyed out: under six clicks, a press says digits are missing.
    it('validates only 6 to 12 clicks, and says digits are missing before', async () => {
      await openKeypad()
      const calls = apiPost.mock.calls.length
      const incomplete = () => screen.queryByText('sync.keypad.incomplete', SHOWN)

      pressKeys(0, 1, 2, 3, 4)
      fireEvent.click(validateButton())
      expect(incomplete()).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(calls)
      pressKeys(5)
      expect(incomplete()).not.toBeInTheDocument()
      pressKeys(6, 7, 8, 9, 0, 1)
      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(12)

      pressKeys(2)
      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(12)
      expect(incomplete()).not.toBeInTheDocument()
    })

    it('counts down from expiresInSeconds', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      await openKeypad()

      expect(screen.getByTestId('caisse-epargne-keypad-countdown')).toHaveTextContent('1:30')
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000)
      })
      expect(screen.getByTestId('caisse-epargne-keypad-countdown')).toHaveTextContent('1:25')
    })

    it('Cancel closes the pop-up, resets, and sends no keypad call', async () => {
      await openKeypad()
      pressKeys(1, 2, 3, 4, 5, 6)

      fireEvent.click(screen.getByText('sync.caisseEpargne.keypad.cancel'))

      await waitFor(() =>
        expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument(),
      )
      expect(await screen.findByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(1)
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/auth/keypad', expect.anything())
    })

    it('a cancelled pad is not kept: the next one starts empty', async () => {
      await openKeypad()
      pressKeys(1, 2, 3)
      fireEvent.click(screen.getByText('sync.caisseEpargne.keypad.cancel'))
      await waitFor(() =>
        expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument(),
      )

      apiPost.mockResolvedValueOnce({ data: INITIATED })
      fireEvent.click(await screen.findByText('sync.caisseEpargne.connect'))
      await screen.findByTestId('caisse-epargne-keypad-grid')

      expect(dots().querySelectorAll('[data-dot]')).toHaveLength(0)
    })

    it('expiry closes the pop-up, resets, explains, and sends nothing', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      await openKeypad()
      pressKeys(1, 2, 3, 4, 5, 6)

      await act(async () => {
        await vi.advanceTimersByTimeAsync(91_000)
      })

      expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument()
      expect(screen.getByText('sync.caisseEpargne.errors.keypadExpired')).toBeInTheDocument()
      expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(1)
    })

    it('Validate sends the clicked indexes once, then waits for Sécur’Pass and completes', async () => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockReturnValueOnce(new Promise(() => {}))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(4, 0, 9, 9, 2, 7)

      fireEvent.click(validateButton())

      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/keypad', {
          processId: 'p1',
          positions: [4, 0, 9, 9, 2, 7],
        }),
      )
      expect(await screen.findByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument()
      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', {
          processId: 'p1',
        }, { timeout: 180_000 }),
      )
      expect(apiPost.mock.calls.map(c => c[0])).toEqual([
        '/caisse-epargne/auth/initiate',
        '/caisse-epargne/auth/keypad',
        '/caisse-epargne/auth/complete',
      ])
    })

    it('keeps waiting when the completion is lost, then queues the first sync once the session is live', async () => {
      // iOS drops Safari's pending request while the user approves Sécur'Pass in the bank's app.
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const NETWORK_ERROR = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })
      let live = false
      let syncStatus = 'IDLE'
      apiGet.mockImplementation(async (url: string) =>
        answer(
          url,
          live ? { ...DISCONNECTED, isActive: true, syncStatus } : DISCONNECTED,
          live ? [{ ...NEW_CONNECTION, syncStatus }] : [],
        ),
      )
      apiPost.mockImplementation(async (url: string) => {
        if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
        if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
        if (url === '/caisse-epargne/auth/complete') throw NETWORK_ERROR
        syncStatus = 'RUNNING'
        return { data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } }
      })
      const onConnected = vi.fn()
      renderTab({ onConnected })
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(4, 0, 9, 9, 2, 7)
      fireEvent.click(validateButton())
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

      // Lost: no error, the Sécur'Pass card stays, counting down the recovery window.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      expect(screen.getByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(screen.getByText(/^2:5\d$/)).toBeInTheDocument()
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')

      // The backend stored the session: the next poll sees it and queues the first sync.
      live = true
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)

      // Not while the first sync still runs: the accounts do not exist yet.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      expect(onConnected).not.toHaveBeenCalled()

      // The caller (the add-account modal closes on it) is told once that sync succeeded.
      syncStatus = 'SUCCESS'
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000)
      })
      await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
    })

    it('recovers even when every status read takes longer than the poll interval', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const NETWORK_ERROR = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })
      let live = false
      let slow = false
      // Once the completion is lost the network turns slow: each read answers after 5 s,
      // longer than the 3 s between ticks.
      apiGet.mockImplementation((url: string) => new Promise((resolve) => {
        const reply = answer(url, live ? { ...DISCONNECTED, isActive: true } : DISCONNECTED, live ? [NEW_CONNECTION] : [])
        setTimeout(() => resolve(reply), slow ? 5_000 : 0)
      }))
      apiPost.mockImplementation(async (url: string) => {
        if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
        if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
        if (url === '/caisse-epargne/auth/complete') throw NETWORK_ERROR
        return { data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } }
      })
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(4, 0, 9, 9, 2, 7)
      fireEvent.click(validateButton())
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

      slow = true
      live = true
      await act(async () => {
        await vi.advanceTimersByTimeAsync(12_000)
      })

      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)
      // Each read is bounded, so one that never answers cannot hold the recovery.
      expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.objectContaining({ timeout: 10_000 }))
    })

    it('drops the timeout message when a check sent before it brings the session', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const NETWORK_ERROR = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })
      let armed = false
      let answerLateCheck: ((value: unknown) => void) | null = null
      apiGet.mockImplementation((url: string) => {
        if (armed && answerLateCheck === null && url.endsWith('/sessions')) {
          return new Promise((resolve) => {
            answerLateCheck = resolve
          })
        }
        return Promise.resolve(answer(url, DISCONNECTED))
      })
      apiPost.mockImplementation(async (url: string) => {
        if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
        if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
        if (url === '/caisse-epargne/auth/complete') throw NETWORK_ERROR
        return { data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } }
      })
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(4, 0, 9, 9, 2, 7)
      fireEvent.click(validateButton())
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

      // The check sent at 177 s is still out when the 180 s window closes.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(175_000)
      })
      armed = true
      await act(async () => {
        await vi.advanceTimersByTimeAsync(6_000)
      })
      expect(await screen.findByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()

      await act(async () => {
        answerLateCheck?.({ data: [NEW_CONNECTION] })
      })

      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(screen.queryByText('sync.caisseEpargne.errors.appValidationTimeout')).not.toBeInTheDocument()
    })

    it('reports a timeout when a lost completion never brings a session', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const NETWORK_ERROR = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })
      apiPost.mockImplementation(async (url: string) => {
        if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
        if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
        throw NETWORK_ERROR
      })
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(4, 0, 9, 9, 2, 7)
      fireEvent.click(validateButton())
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

      await act(async () => {
        await vi.advanceTimersByTimeAsync(183_000)
      })

      expect(await screen.findByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
    })

    it('ignores a second Validate click while the keypad call is out', async () => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockReturnValueOnce(new Promise(() => {}))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(1, 2, 3, 4, 5, 6)
      const validate = validateButton()

      fireEvent.click(validate)
      fireEvent.click(validate)

      await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(2))
    })

    it('does not leave positions in the mutation cache', async () => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockRejectedValueOnce(problem(401, 'INVALID_CREDENTIALS'))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(8, 8, 8, 7, 7, 7)
      fireEvent.click(validateButton())

      await screen.findByText('sync.caisseEpargne.errors.invalidCredentials')
      const cached = JSON.stringify(
        queryClient
          .getMutationCache()
          .getAll()
          .map(m => m.state.variables),
      )
      expect(cached).not.toContain('888777')
      expect(cached).not.toContain('[8,8,8,7,7,7]')
    })

    it('never writes positions to the console', async () => {
      const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map(name =>
        vi.spyOn(console, name).mockImplementation(() => {}),
      )
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockRejectedValueOnce(problem(409, 'KEYPAD_CHANGED'))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(8, 8, 8, 7, 7, 7)
      fireEvent.click(validateButton())
      await screen.findByText('sync.caisseEpargne.errors.keypadChanged')

      for (const spy of spies) {
        expect(JSON.stringify(spy.mock.calls)).not.toMatch(/888777|8,8,8,7,7,7/)
        spy.mockRestore()
      }
    })
  })

  describe('no retry', () => {
    it('sends initiate once after a rejected initiate and shows the form again', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiPost.mockRejectedValueOnce(problem(429, 'RATE_LIMITED'))
      renderTab()
      await signIn()

      await screen.findByText('sync.caisseEpargne.errors.rateLimited')
      expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()

      await act(async () => {
        await vi.advanceTimersByTimeAsync(10 * 60_000)
      })
      expect(apiPost).toHaveBeenCalledTimes(1)
    })

    it('a rejected keypad is never replayed, and complete is never called', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockRejectedValueOnce(problem(401, 'INVALID_CREDENTIALS'))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(1, 2, 3, 4, 5, 6)
      fireEvent.click(validateButton())

      expect(
        await screen.findByText('sync.caisseEpargne.errors.invalidCredentials'),
      ).toBeInTheDocument()
      expect(screen.queryByTestId('caisse-epargne-keypad-grid')).not.toBeInTheDocument()
      expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()

      await act(async () => {
        await vi.advanceTimersByTimeAsync(10 * 60_000)
      })
      expect(apiPost).toHaveBeenCalledTimes(2)
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/auth/complete', expect.anything())
    })

    it.each([
      ['KEYPAD_CHANGED', 409, 'keypadChanged'],
      ['KEYPAD_EXPIRED', 408, 'keypadExpired'],
      ['INVALID_POSITIONS', 400, 'invalidPositions'],
    ])('explains %s from the keypad call without retrying', async (code, status, suffix) => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockRejectedValueOnce(problem(status, code))
      renderTab()
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(1, 2, 3, 4, 5, 6)
      fireEvent.click(validateButton())

      expect(await screen.findByText(`sync.caisseEpargne.errors.${suffix}`)).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(2)
    })
  })

  describe('Sécur’Pass wait', () => {
    const toSecurPass = async () => {
      await signIn()
      await screen.findByTestId('caisse-epargne-keypad-grid')
      pressKeys(1, 2, 3, 4, 5, 6)
      fireEvent.click(validateButton())
    }

    it('asks for the phone approval and counts down from the real 150 s human wait, not the 90 s keypad TTL', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockReturnValueOnce(new Promise(() => {}))

      renderTab()
      await toSecurPass()

      expect(await screen.findByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(screen.getByTestId('caisse-epargne-countdown')).toHaveTextContent('2:30')

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2_000)
      })
      expect(screen.getByTestId('caisse-epargne-countdown')).toHaveTextContent('2:28')
    })

    it('makes one long complete call without replaying authentication', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockReturnValueOnce(new Promise(() => {}))

      renderTab()
      await toSecurPass()

      await waitFor(() =>
        expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', {
          processId: 'p1',
        }, { timeout: 180_000 }),
      )
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5 * 60_000)
      })

      expect(apiPost).toHaveBeenCalledTimes(3)
    })

    it.each([
      ['a network error', new Error('Network Error')],
      ['a 502', problem(502, 'UPSTREAM_UNAVAILABLE')],
      ['a 504', problem(504, 'UPSTREAM_UNAVAILABLE')],
    ])('keeps waiting after %s and queues the first sync once the session is active', async (_, failure) => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const onConnected = vi.fn()
      let isActive = false
      let syncStatus = 'IDLE'
      apiGet.mockImplementation(async (url: string) =>
        answer(url, { ...DISCONNECTED, isActive, syncStatus }, isActive ? [{ ...NEW_CONNECTION, syncStatus }] : []),
      )
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(failure)
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })
      renderTab({ onConnected })
      await toSecurPass()

      await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(3))
      expect(screen.getByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(screen.queryByLabelText('sync.caisseEpargne.customerId')).not.toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.errors.serverError')).not.toBeInTheDocument()
      const initialStatusCalls = apiGet.mock.calls.length

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2_000)
      })
      expect(apiGet).toHaveBeenCalledTimes(initialStatusCalls)
      await act(async () => {
        await vi.advanceTimersByTimeAsync(4_000)
      })
      expect(apiGet).toHaveBeenCalledTimes(initialStatusCalls + 2)
      expect(apiPost).toHaveBeenCalledTimes(3)

      isActive = true
      syncStatus = 'RUNNING'
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })

      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()
      expect(apiPost.mock.calls.map(c => c[0])).toEqual([
        '/caisse-epargne/auth/initiate',
        '/caisse-epargne/auth/keypad',
        '/caisse-epargne/auth/complete',
        '/caisse-epargne/sync',
      ])
      expect(onConnected).not.toHaveBeenCalled()

      syncStatus = 'SUCCESS'
      await act(async () => {
        await queryClient.invalidateQueries()
        await vi.advanceTimersByTimeAsync(30_000)
      })
      expect(onConnected).toHaveBeenCalledTimes(1)
      expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)
    })

    it('recovers a lost completion when status responses take longer than the polling interval', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      const onConnected = vi.fn()
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockImplementation((url: string) => new Promise(resolve => {
          setTimeout(() => resolve(answer(
            url,
            { ...DISCONNECTED, isActive: true, syncStatus: 'RUNNING' },
            [{ ...NEW_CONNECTION, syncStatus: 'RUNNING' }],
          )), 4_000)
        }))
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(new Error('Network Error'))
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })
      renderTab({ onConnected })
      await toSecurPass()
      await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(3))

      await act(async () => {
        await vi.advanceTimersByTimeAsync(6_000)
      })
      expect(screen.getByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(3)

      await act(async () => {
        await vi.advanceTimersByTimeAsync(1_000)
      })
      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()
      expect(apiPost.mock.calls.map(c => c[0])).toEqual([
        '/caisse-epargne/auth/initiate',
        '/caisse-epargne/auth/keypad',
        '/caisse-epargne/auth/complete',
        '/caisse-epargne/sync',
      ])
      expect(onConnected).not.toHaveBeenCalled()

      await act(async () => {
        await vi.advanceTimersByTimeAsync(180_000)
      })
      expect(screen.getByText('sync.caisseEpargne.sessionActive')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.errors.appValidationTimeout')).not.toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(4)
    })

    it.each([
      ['a network error', new Error('Network Error')],
      ['a 502', problem(502, 'UPSTREAM_UNAVAILABLE')],
      ['a 504', problem(504, 'UPSTREAM_UNAVAILABLE')],
    ])('reports the approval timeout 180 seconds after %s if no session appears', async (_, failure) => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(failure)
      renderTab()
      await toSecurPass()
      await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(3))

      await act(async () => {
        await vi.advanceTimersByTimeAsync(177_000)
      })
      expect(screen.getByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.errors.appValidationTimeout')).not.toBeInTheDocument()
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })

      expect(screen.getByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()
      expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()

      apiGet.mockResolvedValue({ data: { ...DISCONNECTED, isActive: true } })
      const statusCallsAtTimeout = apiGet.mock.calls.length
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10_000)
      })
      expect(apiGet).toHaveBeenCalledTimes(statusCallsAtTimeout)
      expect(apiPost).toHaveBeenCalledTimes(3)
    })

    it.each(['timeout', 'unmount'])('ignores an expired or cancelled status read after %s', async (end) => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      let resolveStatus!: (value: { data: unknown }) => void
      const pendingStatus = new Promise<{ data: unknown }>(resolve => {
        resolveStatus = resolve
      })
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockReturnValueOnce(pendingStatus)
        .mockResolvedValue({ data: DISCONNECTED })
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(new Error('Network Error'))
      const { unmount } = renderTab()
      await toSecurPass()
      await screen.findByText('sync.caisseEpargne.securPassPrompt')
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      expect(apiGet).toHaveBeenCalledTimes(2)

      if (end === 'unmount') unmount()
      else {
        await act(async () => {
          await vi.advanceTimersByTimeAsync(177_000)
        })
        expect(screen.getByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()
      }

      const statusCallsAfterRecovery = apiGet.mock.calls.length
      await act(async () => {
        resolveStatus({ data: [NEW_CONNECTION] })
        await vi.advanceTimersByTimeAsync(10_000)
      })
      expect(apiGet).toHaveBeenCalledTimes(statusCallsAfterRecovery)
      expect(apiPost).toHaveBeenCalledTimes(3)
    })

    it('recovers through a later read while an earlier read is stalled', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockReturnValueOnce(new Promise(() => {}))
        .mockImplementation(async (url: string) =>
          answer(
            url,
            { ...DISCONNECTED, isActive: true, syncStatus: 'RUNNING' },
            [{ ...NEW_CONNECTION, syncStatus: 'RUNNING' }],
          ),
        )
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(new Error('Network Error'))
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })
      renderTab()
      await toSecurPass()
      await screen.findByText('sync.caisseEpargne.securPassPrompt')

      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      expect(apiGet).toHaveBeenNthCalledWith(2, '/caisse-epargne/sessions', {
        skipGlobalErrorRedirect: true,
        timeout: 10_000,
      })
      expect(apiPost).toHaveBeenCalledTimes(3)

      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_000)
      })
      expect(apiGet).toHaveBeenNthCalledWith(3, '/caisse-epargne/sessions', {
        skipGlobalErrorRedirect: true,
        timeout: 10_000,
      })
      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()
      expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)
    })

    it.each(['a new login', 'unmount', 'its read deadline'])(
      'ignores a recent pre-timeout read after %s', async (end) => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        let armed = false
        let answerLateCheck: ((value: { data: unknown }) => void) | null = null
        apiGet.mockImplementation((url: string) => {
          if (armed && answerLateCheck === null && url.endsWith('/sessions')) {
            return new Promise(resolve => {
              answerLateCheck = resolve
            })
          }
          return Promise.resolve(answer(url, DISCONNECTED))
        })
        apiPost
          .mockResolvedValueOnce({ data: INITIATED })
          .mockResolvedValueOnce({ data: KEYPAD_DONE })
          .mockRejectedValueOnce(new Error('Network Error'))
          .mockResolvedValueOnce({ data: { ...INITIATED, processId: 'p2' } })
        const { unmount } = renderTab()
        await toSecurPass()
        await screen.findByText('sync.caisseEpargne.securPassPrompt')

        await act(async () => {
          await vi.advanceTimersByTimeAsync(175_000)
        })
        armed = true
        await act(async () => {
          await vi.advanceTimersByTimeAsync(6_000)
        })
        expect(screen.getByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()
        expect(answerLateCheck).not.toBeNull()

        if (end === 'a new login') {
          await signIn()
          await screen.findByTestId('caisse-epargne-keypad-grid')
        } else if (end === 'unmount') {
          unmount()
        } else {
          await act(async () => {
            await vi.advanceTimersByTimeAsync(8_000)
          })
        }
        const callsBeforeAnswer = apiPost.mock.calls.length
        await act(async () => {
          answerLateCheck?.({ data: [NEW_CONNECTION] })
          await vi.advanceTimersByTimeAsync(1_000)
        })

        expect(apiPost).toHaveBeenCalledTimes(callsBeforeAnswer)
        expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
        if (end === 'a new login') {
          expect(screen.getByTestId('caisse-epargne-keypad-grid')).toBeInTheDocument()
        } else if (end === 'its read deadline') {
          expect(screen.getByText('sync.caisseEpargne.errors.appValidationTimeout')).toBeInTheDocument()
        }
      },
    )

    it('shows the connected state once complete answers connected', async () => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockResolvedValueOnce({ data: { connected: true } })
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })

      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockResolvedValue({ data: { ...DISCONNECTED, isActive: true } })
      renderTab()
      await toSecurPass()

      expect(await screen.findByText('sync.caisseEpargne.sessionActive')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()
    })

    it('queues the first sync once right after the login, so the accounts get created', async () => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockResolvedValueOnce({ data: { connected: true } })
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockResolvedValue({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'RUNNING' } })
      renderTab()
      await toSecurPass()

      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(apiPost.mock.calls.map(c => c[0])).toEqual([
        '/caisse-epargne/auth/initiate',
        '/caisse-epargne/auth/keypad',
        '/caisse-epargne/auth/complete',
        '/caisse-epargne/sync',
      ])
    })

    it('calls onConnected only once that first sync succeeded, not right after Sécur’Pass', async () => {
      const onConnected = vi.fn()
      let syncStatus = 'RUNNING'
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockResolvedValueOnce({ data: { connected: true } })
        .mockResolvedValueOnce({ data: { ...DISCONNECTED, isActive: true, syncStatus: 'QUEUED' } })
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockImplementation(async (url: string) =>
          answer(url, { ...DISCONNECTED, isActive: true, syncStatus }, [{ ...NEW_CONNECTION, syncStatus }]),
        )
      renderTab({ onConnected })
      await toSecurPass()

      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(onConnected).not.toHaveBeenCalled()

      syncStatus = 'SUCCESS'
      await act(async () => {
        await queryClient.invalidateQueries()
      })

      await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
    })

    describe('adding a connection next to an existing one', () => {
      const KNOWN = { ...DISCONNECTED, id: 1, isActive: true, identifierHint: '123', syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-07T08:00:00Z' }
      const aggregate = (syncStatus: string) => ({ ...KNOWN, id: undefined, syncStatus, remembered: false })

      async function startAdding() {
        await screen.findByText(/connectionLabel.*123/)
        fireEvent.click(screen.getByText('sync.caisseEpargne.addConnection'))
        await signIn('87654321')
        await screen.findByTestId('caisse-epargne-keypad-grid')
        pressKeys(4, 0, 9, 9, 2, 7)
        fireEvent.click(validateButton())
      }

      it('does not take the connection that was already active for the login that was lost', async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        let rows: unknown[] = [KNOWN]
        apiGet.mockImplementation(async (url: string) => answer(url, aggregate('SUCCESS'), rows))
        apiPost.mockImplementation(async (url: string) => {
          if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
          if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
          if (url === '/caisse-epargne/auth/complete') throw new Error('Network Error')
          return { data: aggregate('QUEUED') }
        })
        renderTab()
        await startAdding()
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

        // The aggregate already says active and the old connection is listed: nothing is confirmed.
        await act(async () => {
          await vi.advanceTimersByTimeAsync(12_000)
        })
        expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.objectContaining({ timeout: 10_000 }))
        expect(screen.getByText('sync.caisseEpargne.securPassPrompt')).toBeInTheDocument()
        expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')

        // The new login is stored: a row the attempt did not start with.
        rows = [KNOWN, { ...NEW_CONNECTION, syncStatus: 'IDLE' }]
        await act(async () => {
          await vi.advanceTimersByTimeAsync(3_000)
        })
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
        expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)
      })

      it('tells the caller the login is done and refreshes the accounts when the new connection syncs while another stays failed', async () => {
        const FAILED = { ...KNOWN, id: 2, identifierHint: '456', isActive: false, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' }
        let rows: unknown[] = [KNOWN, FAILED]
        let status: unknown = { ...aggregate('FAILED'), isActive: true, lastSyncError: 'SESSION_EXPIRED' }
        apiGet.mockImplementation(async (url: string) => answer(url, status, rows))
        apiPost.mockImplementation(async (url: string) => {
          if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
          if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
          if (url === '/caisse-epargne/auth/complete') return { data: { connected: true } }
          return { data: status }
        })
        const onConnected = vi.fn()
        renderTab({ onConnected })
        await screen.findByText(/connectionLabel.*456/)
        fireEvent.click(screen.getByText('sync.caisseEpargne.addConnection'))
        await signIn('87654321')
        await screen.findByTestId('caisse-epargne-keypad-grid')
        pressKeys(4, 0, 9, 9, 2, 7)
        fireEvent.click(validateButton())
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
        expect(onConnected).not.toHaveBeenCalled()

        // The new connection completes, the failed one still fails: the aggregate stays FAILED.
        const invalidate = vi.spyOn(queryClient, 'invalidateQueries')
        rows = [KNOWN, FAILED, { ...NEW_CONNECTION, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }]
        status = { ...(status as object), syncStatus: 'FAILED' }
        await act(async () => {
          await queryClient.invalidateQueries({ queryKey: ['sync', 'caisse-epargne'] })
        })

        await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
        expect(invalidate).toHaveBeenCalledWith({ queryKey: ['accounts'] })
        const rowsShown = screen.getAllByRole('listitem').filter((li) => /connectionLabel/.test(li.textContent ?? ''))
        expect(rowsShown.filter((li) => li.textContent?.includes('sync.caisseEpargne.errors.sessionExpired'))).toHaveLength(1)
      })

      it('tells the caller the login is done when the new connection synced before the sync request answered', async () => {
        let rows: unknown[] = [KNOWN]
        let answerSync: () => void = () => undefined
        apiGet.mockImplementation(async (url: string) => answer(url, aggregate('SUCCESS'), rows))
        apiPost.mockImplementation(async (url: string) => {
          if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
          if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
          if (url === '/caisse-epargne/auth/complete') return { data: { connected: true } }
          await new Promise<void>((resolve) => {
            answerSync = resolve
          })
          return { data: aggregate('SUCCESS') }
        })
        const onConnected = vi.fn()
        renderTab({ onConnected })
        await screen.findByText(/connectionLabel.*123/)
        fireEvent.click(screen.getByText('sync.caisseEpargne.addConnection'))
        await signIn('87654321')
        await screen.findByTestId('caisse-epargne-keypad-grid')
        pressKeys(4, 0, 9, 9, 2, 7)
        fireEvent.click(validateButton())
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))

        // The list already shows the new connection synced while the request that queued it is pending.
        rows = [KNOWN, { ...NEW_CONNECTION, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }]
        await act(async () => {
          await queryClient.invalidateQueries({ queryKey: ['sync', 'caisse-epargne'] })
        })
        await screen.findByText(/connectionLabel.*678/)
        expect(onConnected).not.toHaveBeenCalled()

        await act(async () => {
          answerSync()
        })
        await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
      })
    })

    describe('before the connection list is known', () => {
      const KNOWN = { ...DISCONNECTED, id: 1, isActive: true, identifierHint: '123', syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-07T08:00:00Z' }
      const aggregate = { ...KNOWN, id: undefined, remembered: false }

      async function openAddForm() {
        fireEvent.click(await screen.findByText('sync.caisseEpargne.addConnection'))
        await typeIdentifier('87654321')
        return screen.getByText('sync.caisseEpargne.connect').closest('button')!
      }

      it('does not start the login while the connection list is still being read', async () => {
        apiGet.mockImplementation((url: string) =>
          url.endsWith('/sessions') ? new Promise(() => {}) : Promise.resolve({ data: aggregate }),
        )
        renderTab()
        const connect = await openAddForm()

        expect(connect).toHaveAttribute('aria-disabled', 'true')
        fireEvent.submit(connect.closest('form')!)
        await act(async () => {})
        expect(apiPost).not.toHaveBeenCalled()
      })

      it('does not take the list of an earlier status read as the baseline while the list is read again', async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        let listRequests = 0
        let answerList: (rows: unknown[]) => void = () => undefined
        apiGet.mockImplementation((url: string) => {
          if (!url.endsWith('/sessions')) return Promise.resolve({ data: aggregate })
          listRequests += 1
          return listRequests === 1
            ? Promise.resolve({ data: [KNOWN] })
            : new Promise((resolve) => {
                answerList = (list) => resolve({ data: list })
              })
        })
        renderTab()
        const connect = await openAddForm()
        await waitFor(() => expect(connect).not.toHaveAttribute('aria-disabled', 'true'))

        // The status is read again: the rows already shown date from before that read.
        await act(async () => {
          await vi.advanceTimersByTimeAsync(30_000)
        })
        await waitFor(() => expect(listRequests).toBe(2))
        expect(connect).toHaveAttribute('aria-disabled', 'true')
        fireEvent.submit(connect.closest('form')!)
        await act(async () => {})
        expect(apiPost).not.toHaveBeenCalled()

        await act(async () => {
          answerList([KNOWN])
        })
        await waitFor(() => expect(connect).not.toHaveAttribute('aria-disabled', 'true'))
      })

      it('offers a retry when the list could not be read, and starts the login only after it was', async () => {
        let listing: 'failing' | 'working' = 'failing'
        apiGet.mockImplementation((url: string) => {
          if (!url.endsWith('/sessions')) return Promise.resolve({ data: aggregate })
          return listing === 'failing'
            ? Promise.reject(problem(503, 'UPSTREAM_UNAVAILABLE'))
            : Promise.resolve({ data: [KNOWN] })
        })
        apiPost.mockResolvedValueOnce({ data: INITIATED })
        renderTab()
        const connect = await openAddForm()

        const retry = await screen.findByText('common.retry')
        expect(connect).toHaveAttribute('aria-disabled', 'true')
        fireEvent.submit(connect.closest('form')!)
        await act(async () => {})
        expect(apiPost).not.toHaveBeenCalled()

        listing = 'working'
        fireEvent.click(retry)
        await screen.findByText(/connectionLabel.*123/)
        await waitFor(() => expect(connect).not.toHaveAttribute('aria-disabled', 'true'))
        fireEvent.click(connect)

        await waitFor(() =>
          expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/initiate', { customerId: '87654321' }),
        )
      })

      it('still recovers a lost completion when the list was read before the login started', async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        let rows: unknown[] = [KNOWN]
        apiGet.mockImplementation(async (url: string) => answer(url, aggregate, rows))
        apiPost.mockImplementation(async (url: string) => {
          if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
          if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
          if (url === '/caisse-epargne/auth/complete') throw new Error('Network Error')
          return { data: aggregate }
        })
        renderTab()
        await screen.findByText(/connectionLabel.*123/)
        fireEvent.click(screen.getByText('sync.caisseEpargne.addConnection'))
        await signIn('87654321')
        await screen.findByTestId('caisse-epargne-keypad-grid')
        pressKeys(4, 0, 9, 9, 2, 7)
        fireEvent.click(validateButton())
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/auth/complete', { processId: 'p1' }, { timeout: 180_000 }))

        rows = [KNOWN, { ...NEW_CONNECTION, syncStatus: 'IDLE' }]
        await act(async () => {
          await vi.advanceTimersByTimeAsync(3_000)
        })
        await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      })
    })

    describe('removing a connection while the login is waiting for its first sync', () => {
      const KNOWN = { ...DISCONNECTED, id: 1, isActive: true, identifierHint: '123', syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-07T08:00:00Z' }
      const FRESH = { ...NEW_CONNECTION, syncStatus: 'RUNNING', lastSyncCompletedAt: null }

      async function addAndAwaitFirstSync(onConnected: () => void) {
        let rows: unknown[] = [KNOWN]
        let aggregate: Record<string, unknown> = { ...KNOWN, id: undefined, remembered: false }
        apiGet.mockImplementation(async (url: string) => answer(url, aggregate, rows))
        apiPost.mockImplementation(async (url: string) => {
          if (url === '/caisse-epargne/auth/initiate') return { data: INITIATED }
          if (url === '/caisse-epargne/auth/keypad') return { data: KEYPAD_DONE }
          if (url === '/caisse-epargne/auth/complete') return { data: { connected: true } }
          rows = [KNOWN, FRESH]
          aggregate = { ...aggregate, syncStatus: 'RUNNING' }
          return { data: aggregate }
        })
        apiDelete.mockResolvedValue({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        renderTab({ onConnected })
        await screen.findByText(/connectionLabel.*123/)
        fireEvent.click(screen.getByText('sync.caisseEpargne.addConnection'))
        await signIn('87654321')
        await screen.findByTestId('caisse-epargne-keypad-grid')
        pressKeys(4, 0, 9, 9, 2, 7)
        fireEvent.click(validateButton())
        await screen.findByText(/connectionLabel.*678/)
        return {
          settle: (next: unknown[]) => {
            rows = next
            aggregate = { ...aggregate, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }
          },
        }
      }

      const removeRow = async (hint: string) => {
        const item = screen.getByText(new RegExp(`connectionLabel.*${hint}`)).closest('li')!
        fireEvent.click(within(item).getByLabelText(/sync\.caisseEpargne\.disconnectRow/))
        fireEvent.click(await screen.findByText('sync.caisseEpargne.disconnectConfirmAction'))
      }

      it('does not tell the caller the login is done when the awaited connection is removed', async () => {
        const onConnected = vi.fn()
        const { settle } = await addAndAwaitFirstSync(onConnected)

        settle([KNOWN])
        await removeRow('678')

        await waitFor(() =>
          expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session', { params: { sessionId: 7 } }),
        )
        await waitFor(() => expect(screen.queryByText(/connectionLabel.*678/)).not.toBeInTheDocument())
        await act(async () => {
          await queryClient.invalidateQueries()
        })
        expect(onConnected).not.toHaveBeenCalled()
      })

      it('does not tell the caller the login is done when only another connection is synced after the awaited one vanished', async () => {
        const onConnected = vi.fn()
        const { settle } = await addAndAwaitFirstSync(onConnected)

        // Another tab removed the awaited connection: the aggregate is the remaining one's SUCCESS.
        settle([KNOWN])
        await act(async () => {
          await queryClient.invalidateQueries()
        })
        await waitFor(() => expect(screen.queryByText(/connectionLabel.*678/)).not.toBeInTheDocument())
        await act(async () => {
          await queryClient.invalidateQueries()
        })

        expect(onConnected).not.toHaveBeenCalled()
      })

      it('tells the caller once the awaited connection itself synced', async () => {
        const onConnected = vi.fn()
        const { settle } = await addAndAwaitFirstSync(onConnected)

        settle([KNOWN, { ...FRESH, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }])
        await act(async () => {
          await queryClient.invalidateQueries()
        })

        await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
      })

      it('tells the caller once the awaited connection synced when its removal fails', async () => {
        const onConnected = vi.fn()
        const { settle } = await addAndAwaitFirstSync(onConnected)
        let failRemoval!: (reason: unknown) => void
        apiDelete.mockReturnValue(new Promise((_, reject) => { failRemoval = reject }))

        await removeRow('678')
        await waitFor(() =>
          expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session', { params: { sessionId: 7 } }),
        )
        settle([KNOWN, { ...FRESH, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }])
        await act(async () => {
          await queryClient.refetchQueries({ queryKey: ['sync', 'caisse-epargne'] })
        })
        // The awaited connection is SUCCESS before the removal fails, and the removal is still
        // pending, so nothing may have been told yet.
        await waitFor(() => expect(screen.getAllByText('sync.caisseEpargne.syncSuccess').length).toBeGreaterThan(0))
        expect(onConnected).not.toHaveBeenCalled()

        await act(async () => {
          failRemoval(problem(500, 'INTERNAL_ERROR'))
        })

        await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
      })

      it('still tells the caller once the awaited connection synced when another one is removed', async () => {
        const onConnected = vi.fn()
        const { settle } = await addAndAwaitFirstSync(onConnected)

        settle([{ ...FRESH, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-10-08T08:00:00Z' }])
        await removeRow('123')

        await waitFor(() =>
          expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session', { params: { sessionId: 1 } }),
        )
        await waitFor(() => expect(onConnected).toHaveBeenCalledTimes(1))
      })
    })

    it('keeps the panel open and explains a failed first sync, without calling onConnected', async () => {
      const onConnected = vi.fn()
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockResolvedValueOnce({ data: { connected: true } })
        .mockRejectedValueOnce(problem(503, 'UPSTREAM_UNAVAILABLE'))
      apiGet
        .mockResolvedValueOnce({ data: DISCONNECTED })
        .mockResolvedValue({ data: { ...DISCONNECTED, isActive: true } })
      renderTab({ onConnected })
      await toSecurPass()

      expect(await screen.findByText('sync.caisseEpargne.errors.serverError')).toBeInTheDocument()
      expect(onConnected).not.toHaveBeenCalled()
      expect(apiPost.mock.calls.filter(c => c[0] === '/caisse-epargne/sync')).toHaveLength(1)
    })

    it.each([
      ['APP_VALIDATION_TIMEOUT', 408, 'appValidationTimeout'],
      ['AUTH_ATTEMPT_EXPIRED', 410, 'authAttemptExpired'],
    ])('explains %s and offers the form again without retrying', async (code, status, suffix) => {
      apiPost
        .mockResolvedValueOnce({ data: INITIATED })
        .mockResolvedValueOnce({ data: KEYPAD_DONE })
        .mockRejectedValueOnce(problem(status, code))

      renderTab()
      await toSecurPass()

      expect(await screen.findByText(`sync.caisseEpargne.errors.${suffix}`)).toBeInTheDocument()
      expect(await screen.findByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      expect(screen.queryByText('sync.caisseEpargne.securPassPrompt')).not.toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(3)
    })
  })

  describe('error mapping', () => {
    it('says the bank changed its login page and nothing was sent', async () => {
      apiPost.mockRejectedValueOnce(problem(409, 'KEYPAD_CHANGED'))
      renderTab()
      await signIn()

      expect(await screen.findByText('sync.caisseEpargne.errors.keypadChanged')).toBeInTheDocument()
    })

    it('shows the Retry-After wait in minutes when rate limited', async () => {
      apiPost.mockRejectedValueOnce(problem(429, 'RATE_LIMITED', { 'retry-after': '600' }))
      renderTab()
      await signIn()

      expect(
        await screen.findByText('sync.caisseEpargne.errors.rateLimitedRetryAfter {"minutes":10}'),
      ).toBeInTheDocument()
      expect(apiPost).toHaveBeenCalledTimes(1)
    })

    it('falls back to a plain rate-limit message without Retry-After', async () => {
      apiPost.mockRejectedValueOnce({ response: { status: 429, headers: {}, data: {} } })
      renderTab()
      await signIn()

      expect(await screen.findByText('sync.caisseEpargne.errors.rateLimited')).toBeInTheDocument()
    })

    it('reads the code from the problem detail when no code field is sent', async () => {
      apiPost.mockRejectedValueOnce({
        response: { status: 401, headers: {}, data: { detail: 'INVALID_CREDENTIALS' } },
      })
      renderTab()
      await signIn()

      expect(
        await screen.findByText('sync.caisseEpargne.errors.invalidCredentials'),
      ).toBeInTheDocument()
    })

    it('uses a generic message instead of leaking an unknown server error', async () => {
      apiPost.mockRejectedValueOnce({
        response: {
          status: 500,
          headers: {},
          data: { detail: 'java.lang.NullPointerException at com.picsou.X' },
        },
      })
      renderTab()
      await signIn()

      expect(await screen.findByText('sync.caisseEpargne.errors.serverError')).toBeInTheDocument()
      expect(screen.queryByText(/NullPointer/)).not.toBeInTheDocument()
    })

    it('reports a failed background sync from the polled status alone', async () => {
      apiGet.mockResolvedValue({
        data: { ...DISCONNECTED, isActive: true, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' },
      })
      renderTab()

      expect(await screen.findByText('sync.caisseEpargne.errors.sessionExpired')).toBeInTheDocument()
    })
  })

  describe('connected', () => {
    const CONNECTED = {
      ...DISCONNECTED,
      isActive: true,
      syncStatus: 'SUCCESS',
      lastSyncCompletedAt: '2026-10-07T08:00:00Z',
      unsupported: [
        { externalId: 'SECRET-CONTRACT-ID-1', familyCode: '0123' },
        { externalId: 'SECRET-CONTRACT-ID-2', familyCode: '0456', subFamilyCode: null },
        { externalId: 'SECRET-CONTRACT-ID-3', familyCode: '4', subFamilyCode: '02' },
      ],
      unsupportedCount: 3,
    }

    it('hides the login form and syncs on demand with POST /sync', async () => {
      apiGet.mockResolvedValue({ data: CONNECTED })
      apiPost.mockResolvedValueOnce({ data: { ...CONNECTED, syncStatus: 'QUEUED' } })
      renderTab()

      fireEvent.click(await screen.findByText('sync.caisseEpargne.sync'))

      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(screen.queryByLabelText('sync.caisseEpargne.customerId')).not.toBeInTheDocument()
    })

    it('lists unsupported contracts by family and sub-family code only', async () => {
      apiGet.mockResolvedValue({ data: CONNECTED })
      renderTab()

      expect(await screen.findByText('0123')).toBeInTheDocument()
      expect(screen.getByText('0456')).toBeInTheDocument()
      expect(screen.getByText('4/02')).toBeInTheDocument()
      expect(screen.queryByText(/SECRET-CONTRACT-ID/)).not.toBeInTheDocument()
    })

    it('asks for confirmation that the bank session may stay active before disconnecting', async () => {
      apiGet.mockResolvedValue({ data: CONNECTED })
      apiDelete.mockResolvedValue({
        data: { removed: true, bankSessionRevoked: false, message: 'm' },
      })
      renderTab()

      fireEvent.click(await screen.findByText('sync.caisseEpargne.clearSession'))

      expect(
        await screen.findByText('sync.caisseEpargne.disconnectConfirm'),
      ).toBeInTheDocument()
      expect(apiDelete).not.toHaveBeenCalled()

      fireEvent.click(screen.getByText('sync.caisseEpargne.disconnectConfirmAction'))

      await waitFor(() =>
        expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session'),
      )
    })

    it('does not delete when the confirmation is cancelled', async () => {
      apiGet.mockResolvedValue({ data: CONNECTED })
      renderTab()

      fireEvent.click(await screen.findByText('sync.caisseEpargne.clearSession'))
      fireEvent.click(await screen.findByText('common.cancel'))

      expect(apiDelete).not.toHaveBeenCalled()
      expect(screen.queryByText('sync.caisseEpargne.disconnectConfirm')).not.toBeInTheDocument()
    })

    describe('several connections', () => {
      const rows = [
        { ...CONNECTED, id: 1, identifierHint: '123' },
        { ...CONNECTED, id: 2, identifierHint: '456' },
      ]
      beforeEach(() => {
        apiGet.mockImplementation((url: string) =>
          Promise.resolve({ data: url.endsWith('/sessions') ? rows : { ...CONNECTED, remembered: false } }),
        )
      })

      it('lists one line per connection with its hint', async () => {
        renderTab()

        expect(await screen.findByText(/sync\.caisseEpargne\.connectionLabel.*123/)).toBeInTheDocument()
        expect(screen.getByText(/sync\.caisseEpargne\.connectionLabel.*456/)).toBeInTheDocument()
      })

      it('shows the identifier field to add another connection while connected', async () => {
        renderTab()

        expect(screen.queryByLabelText('sync.caisseEpargne.customerId')).not.toBeInTheDocument()
        fireEvent.click(await screen.findByText('sync.caisseEpargne.addConnection'))

        expect(screen.getByLabelText('sync.caisseEpargne.customerId')).toBeInTheDocument()
      })

      it('disconnects one connection by id', async () => {
        apiDelete.mockResolvedValue({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        renderTab()

        const row = (await screen.findByText(/connectionLabel.*456/)).closest('li')!
        fireEvent.click(within(row).getByLabelText(/sync\.caisseEpargne\.disconnectRow/))
        expect(apiDelete).not.toHaveBeenCalled()
        fireEvent.click(await screen.findByText('sync.caisseEpargne.disconnectConfirmAction'))

        await waitFor(() =>
          expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session', { params: { sessionId: 2 } }),
        )
      })

      it('names the top-level action and its confirmation after every connection, and removes them all', async () => {
        apiDelete.mockResolvedValue({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        renderTab()

        fireEvent.click(await screen.findByText('sync.caisseEpargne.clearAllSessions'))

        expect(await screen.findByText('sync.caisseEpargne.disconnectAllConfirm')).toBeInTheDocument()
        expect(screen.queryByText('sync.caisseEpargne.disconnectConfirm')).not.toBeInTheDocument()
        fireEvent.click(screen.getByText('sync.caisseEpargne.disconnectAllConfirmAction'))
        await waitFor(() => expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session'))
      })

      it('gives connections with the same or no hint a distinct label in the button name and the confirmation', async () => {
        const same = [
          { ...CONNECTED, id: 11, identifierHint: '123' },
          { ...CONNECTED, id: 12, identifierHint: '123' },
          { ...CONNECTED, id: 13, identifierHint: null },
          { ...CONNECTED, id: 14, identifierHint: '999' },
        ]
        apiGet.mockImplementation((url: string) =>
          Promise.resolve({ data: url.endsWith('/sessions') ? same : { ...CONNECTED, remembered: false } }),
        )
        apiDelete.mockResolvedValue({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        renderTab()

        await screen.findByText(/connectionLabel.*999/)
        const buttons = screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)
        const names = buttons.map((button) => button.getAttribute('aria-label'))
        expect(new Set(names).size).toBe(4)
        // The session id is the only thing added to a repeated or missing hint, never more of the identifier.
        expect(names[1]).toContain('connectionLabelNumbered')
        expect(names[1]).toContain('\\"n\\":12')
        // A row without a hint is named by its id alone, any other by its hint and its id.
        expect(names[2]).toContain('connectionLabelNoHint')
        expect(names[2]).toContain('\\"n\\":13')
        expect(names[3]).toContain('connectionLabelNumbered')
        expect(names[3]).toContain('\\"n\\":14')

        fireEvent.click(buttons[1])
        expect(await screen.findByText(/disconnectRowConfirm.*n\\":12/)).toBeInTheDocument()
        fireEvent.click(screen.getByText('sync.caisseEpargne.disconnectConfirmAction'))
        await waitFor(() =>
          expect(apiDelete).toHaveBeenCalledWith('/caisse-epargne/session', { params: { sessionId: 12 } }),
        )
      })

      it('keeps the reference of a connection when another one is removed', async () => {
        let listed = [
          { ...CONNECTED, id: 11, identifierHint: '123' },
          { ...CONNECTED, id: 12, identifierHint: '123' },
          { ...CONNECTED, id: 13, identifierHint: '123' },
        ]
        apiGet.mockImplementation((url: string) =>
          Promise.resolve({ data: url.endsWith('/sessions') ? listed : { ...CONNECTED, remembered: false } }),
        )
        apiDelete.mockImplementation(() => {
          listed = listed.filter((row) => row.id !== 11)
          return Promise.resolve({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        })
        renderTab()

        await screen.findAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)
        const names = () =>
          screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/).map((b) => b.getAttribute('aria-label'))
        const before = names()
        expect(before).toHaveLength(3)

        fireEvent.click(screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)[0])
        fireEvent.click(await screen.findByText('sync.caisseEpargne.disconnectConfirmAction'))
        await waitFor(() => expect(names()).toHaveLength(2))

        // The remaining rows keep the label they had, whatever their position or hint count now.
        expect(names()).toEqual([before[1], before[2]])
      })

      it('keeps the label of the remaining connection when its duplicate is removed', async () => {
        let listed = [
          { ...CONNECTED, id: 11, identifierHint: '123' },
          { ...CONNECTED, id: 12, identifierHint: '123' },
        ]
        apiGet.mockImplementation((url: string) =>
          Promise.resolve({ data: url.endsWith('/sessions') ? listed : { ...CONNECTED, remembered: false } }),
        )
        apiDelete.mockImplementation(() => {
          listed = listed.filter((row) => row.id !== 11)
          return Promise.resolve({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        })
        renderTab()

        await screen.findAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)
        const names = () =>
          screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/).map((b) => b.getAttribute('aria-label'))
        const before = names()
        expect(before).toHaveLength(2)

        fireEvent.click(screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)[0])
        fireEvent.click(await screen.findByText('sync.caisseEpargne.disconnectConfirmAction'))
        await waitFor(() => expect(names()).toHaveLength(1))

        expect(names()).toEqual([before[1]])
        expect(screen.getByText(/connectionLabel.*123.*"n":12/)).toBeInTheDocument()
      })

      it('drops the removed last connection when the status turns inactive before the list answers', async () => {
        let removed = false
        let answerList: (rows: unknown[]) => void = () => undefined
        apiGet.mockImplementation((url: string) => {
          if (!url.endsWith('/sessions')) {
            return Promise.resolve({ data: removed ? DISCONNECTED : { ...CONNECTED, remembered: false } })
          }
          return removed
            ? new Promise((resolve) => {
                answerList = (list) => resolve({ data: list })
              })
            : Promise.resolve({ data: [{ ...CONNECTED, id: 1, identifierHint: '123' }] })
        })
        apiDelete.mockImplementation(() => {
          removed = true
          return Promise.resolve({ data: { removed: true, bankSessionRevoked: false, message: 'm' } })
        })
        renderTab()

        fireEvent.click(await screen.findByLabelText(/sync\.caisseEpargne\.disconnectRow/))
        fireEvent.click(await screen.findByText('sync.caisseEpargne.disconnectConfirmAction'))

        // The status answers first: no connection is active and none has a sync state.
        await waitFor(() => expect(screen.queryByText(/connectionLabel.*123/)).not.toBeInTheDocument())
        await act(async () => {
          answerList([])
        })
        expect(screen.queryByText(/connectionLabel.*123/)).not.toBeInTheDocument()
      })

      it('keeps the list retry when the aggregate status is FAILED but the list could not be read', async () => {
        let listing: 'failing' | 'working' = 'failing'
        apiGet.mockImplementation((url: string) => {
          if (!url.endsWith('/sessions')) {
            return Promise.resolve({
              data: { ...CONNECTED, remembered: false, syncStatus: 'FAILED', lastSyncError: 'UPSTREAM_UNAVAILABLE' },
            })
          }
          return listing === 'failing'
            ? Promise.reject(problem(503, 'UPSTREAM_UNAVAILABLE'))
            : Promise.resolve({ data: rows })
        })
        renderTab()

        const retry = await screen.findByText('common.retry')
        listing = 'working'
        fireEvent.click(retry)

        expect(await screen.findByText(/connectionLabel.*456/)).toBeInTheDocument()
        expect(screen.queryByText('common.retry')).not.toBeInTheDocument()
      })

      it('still lists expired connections so they can be removed', async () => {
        const expired = rows.map((row) => ({ ...row, isActive: false }))
        apiGet.mockImplementation((url: string) =>
          Promise.resolve({
            data: url.endsWith('/sessions')
              ? expired
              : { ...CONNECTED, isActive: false, remembered: false, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' },
          }),
        )
        renderTab()

        expect(await screen.findByText(/connectionLabel.*123/)).toBeInTheDocument()
        const items = screen.getAllByRole('listitem').filter((li) => /connectionLabel/.test(li.textContent ?? ''))
        expect(items).toHaveLength(2)
        for (const item of items) expect(item).toHaveTextContent('sync.caisseEpargne.errors.sessionExpired')
        expect(screen.getAllByLabelText(/sync\.caisseEpargne\.disconnectRow/)).toHaveLength(2)
      })
    })
  })
})
