import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { useAppStore } from '@/stores/app-store'
import { syncKeys } from '@/features/sync/keys'

const { apiGet, apiPost, apiPut, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiPut: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, put: apiPut, delete: apiDelete },
}))

// Key-echo translator: assertions target i18n keys, locale content is covered by locales-parity.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', exists: () => true } }),
}))

const { CicPanel } = await import('./CicPanel')

const status = (isActive: boolean) => ({
  data: { isActive, syncStatus: isActive ? 'SUCCESS' : 'IDLE', lastSyncCompletedAt: null, lastSyncError: null },
})
// What axios rejects with when the connection drops before any response.
const NETWORK_ERROR = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })

function renderPanel(
  onConnected = vi.fn(),
  client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } }),
) {
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<CicPanel onConnected={onConnected} />, { wrapper: Wrapper })
  return onConnected
}

async function startMobileConfirmation() {
  fireEvent.change(await screen.findByLabelText('sync.cic.login'), { target: { value: '12345678' } })
  fireEvent.change(screen.getByLabelText('sync.cic.password'), { target: { value: 'secret' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.cic.connect' }))
  await screen.findByText('sync.cic.appValidationPrompt')
}

describe('CicPanel bank choice', () => {
  beforeEach(() => {
    apiGet.mockReset().mockImplementation(async () => status(false))
    apiPost.mockReset().mockResolvedValue({ data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } })
  })

  async function connect(bank?: string) {
    renderPanel()
    fireEvent.change(await screen.findByLabelText('sync.cic.login'), { target: { value: '12345678' } })
    fireEvent.change(screen.getByLabelText('sync.cic.password'), { target: { value: 'secret' } })
    // The two brands are a segmented choice, named as the member reads them.
    if (bank) fireEvent.click(screen.getByRole('radio', { name: bank }))
    fireEvent.click(screen.getByRole('button', { name: 'sync.cic.connect' }))
    await waitFor(() => expect(apiPost).toHaveBeenCalled())
  }

  it('logs in at CIC unless another bank is chosen', async () => {
    await connect()

    expect(apiPost).toHaveBeenCalledWith('/cic/auth/initiate', {
      login: '12345678', password: 'secret', bank: 'CIC', selectAccounts: true,
    })
  })

  it('logs in at Crédit Mutuel when it is chosen', async () => {
    await connect('Crédit Mutuel')

    expect(apiPost).toHaveBeenCalledWith('/cic/auth/initiate', {
      login: '12345678',
      password: 'secret',
      bank: 'CREDIT_MUTUEL',
      selectAccounts: true,
    })
  })
})

describe('CicPanel account selection', () => {
  const listing = {
    bank: 'CREDIT_MUTUEL',
    revision: 'v1',
    accounts: [
      { id: 'account-7', name: 'Joint', lastFour: '7801', balanceEur: 48, selected: true, isNew: false },
      { id: 'new-0', name: 'Livret', lastFour: '7802', balanceEur: 30, selected: false, isNew: true },
    ],
  }
  const save = () => fireEvent.click(screen.getByRole('button', { name: 'sync.cic.selection.save' }))

  beforeEach(() => {
    apiGet.mockReset().mockImplementation(async (url: string) => url === '/cic/selection' ? { data: listing } : status(true))
    apiPost.mockReset()
    apiPut.mockReset().mockResolvedValue({ data: null })
  })

  it('only submits choices, including an explicit pause, without another login or sync', async () => {
    renderPanel()
    const [existing, proposed] = await screen.findAllByRole('checkbox')
    expect(existing).toBeChecked()
    expect(proposed).not.toBeChecked()
    expect(screen.getByText(/7802/)).toBeInTheDocument()
    fireEvent.click(existing)
    fireEvent.click(proposed)
    save()
    await waitFor(() => expect(apiPut).toHaveBeenCalledWith('/cic/selection', {
      bank: listing.bank, revision: listing.revision,
      accounts: [{ id: 'account-7', selected: false }, { id: 'new-0', selected: true }],
    }, { skipGlobalErrorRedirect: true }))
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('enables selection before the first successful listing without contacting the bank', async () => {
    let enabled = false
    apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
      ? { data: { bank: listing.bank, accounts: [], revision: enabled ? 'v1' : undefined } }
      : status(true))
    apiPut.mockImplementationOnce(async () => {
      enabled = true
      return { data: null }
    })
    renderPanel()
    fireEvent.click(await screen.findByRole('button', { name: 'sync.cic.selection.enable' }))
    expect(await screen.findByText('sync.cic.selection.empty')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'sync.cic.selection.enable' })).not.toBeInTheDocument()
    expect(apiPut).toHaveBeenCalledWith('/cic/selection', {
      bank: listing.bank, accounts: [],
    }, { skipGlobalErrorRedirect: true })
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('lets an existing connection keep every current account while opting into confirmation', async () => {
    apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
      ? { data: { bank: listing.bank, accounts: [
        { id: 'account-7', name: 'Joint', balanceEur: 48, selected: true, isNew: false },
      ] } }
      : { data: { ...status(false).data, canReconnect: true } })
    renderPanel()
    expect(await screen.findByRole('checkbox')).toBeChecked()
    expect(screen.getByRole('heading', { name: /Crédit Mutuel/ })).toBeInTheDocument()
    expect(screen.getByText('sync.cic.selection.firstSave')).toBeInTheDocument()
    expect(screen.queryByText(/••••/)).not.toBeInTheDocument()
    save()
    await waitFor(() => expect(apiPut).toHaveBeenCalledWith('/cic/selection', {
      bank: listing.bank, accounts: [{ id: 'account-7', selected: true }],
    }, { skipGlobalErrorRedirect: true }))
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('masks both the suffixes and balances in privacy mode', async () => {
    const previous = useAppStore.getState().hideAmounts
    try {
      useAppStore.setState({ hideAmounts: true })
      renderPanel()
      await screen.findByRole('checkbox', { name: 'Joint' })
      expect(screen.queryByText(/7801|7802|48|30/)).not.toBeInTheDocument()
      expect(screen.getAllByText(/\*{5}/)).toHaveLength(2)
    } finally {
      act(() => useAppStore.setState({ hideAmounts: previous }))
    }
  })

  it('distinguishes a paused account from a proposal and lets the member resume it', async () => {
    apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
      ? { data: { ...listing, accounts: listing.accounts.map(a => ({ ...a, selected: false })) } } : status(true))
    renderPanel()
    const paused = await screen.findByRole('checkbox', { name: 'Joint' })
    expect(paused).toHaveAccessibleDescription(/sync.cic.selection.paused/)
    expect(screen.getByRole('checkbox', { name: 'Livret' })).toHaveAccessibleDescription(/sync.cic.selection.new/)
    fireEvent.click(paused)
    save()
    await waitFor(() => expect(apiPut).toHaveBeenCalledOnce())
    expect(apiPut.mock.calls[0][1].accounts).toEqual([
      { id: 'account-7', selected: true }, { id: 'new-0', selected: false },
    ])
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('rejects stale choices and reloads the bank list without resubmitting', async () => {
    apiPut.mockRejectedValueOnce({ response: { status: 409, data: { code: 'CIC_SELECTION_CHANGED' } } })
    renderPanel()
    fireEvent.click((await screen.findAllByRole('checkbox'))[0])
    save()
    expect(await screen.findByText('sync.cic.selection.changed')).toBeInTheDocument()
    apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
      ? { data: { ...listing, revision: 'v2', accounts: listing.accounts.slice(0, 1) } } : status(true))
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    await waitFor(() => expect(screen.getAllByRole('checkbox')).toHaveLength(1))
    expect(screen.getByRole('checkbox')).toBeChecked()
    expect(apiPut).toHaveBeenCalledOnce()
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('keeps unsaved choices after a network error and allows pausing all accounts', async () => {
    apiPut.mockRejectedValueOnce(NETWORK_ERROR)
    renderPanel()
    fireEvent.click((await screen.findAllByRole('checkbox'))[0])
    save()
    expect(await screen.findByText('sync.cic.selection.saveError')).toBeInTheDocument()
    expect(screen.getAllByRole('checkbox')[0]).not.toBeChecked()
    save()
    await waitFor(() => expect(apiPut).toHaveBeenCalledTimes(2))
    expect(apiPut.mock.calls[1][1].accounts).toEqual([
      { id: 'account-7', selected: false }, { id: 'new-0', selected: false },
    ])
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('does not present a stale list while a sync is running', async () => {
    apiGet.mockImplementation(async () => ({ data: { ...status(true).data, syncStatus: 'RUNNING' } }))
    renderPanel()
    await screen.findByText('sync.cic.sessionActive')
    expect(apiGet.mock.calls.some(([url]) => url === '/cic/selection')).toBe(false)
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument()
  })

  it('evicts unapproved balances when the preview expires, even without a network response', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      const client = new QueryClient()
      apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
        ? { data: { ...listing, previewExpiresInMs: 2000 } } : status(true))
      renderPanel(vi.fn(), client)
      expect(await screen.findByText(/7802/)).toBeInTheDocument()
      apiGet.mockImplementation(() => new Promise(() => {}))
      await act(() => vi.advanceTimersByTimeAsync(2100))
      expect(screen.queryByText(/7802/)).not.toBeInTheDocument()
      expect(screen.getByRole('checkbox')).toBeChecked()
      expect(JSON.stringify(client.getQueriesData({ queryKey: syncKeys.cicSelection() }))).not.toContain('7802')
      expect(apiPut).not.toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })

  it('keeps unsaved pauses when a proposal expires and submits only the remaining accounts', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      apiGet.mockImplementation(async (url: string) => url === '/cic/selection'
        ? { data: { ...listing, previewExpiresInMs: 2000 } } : status(true))
      renderPanel()
      fireEvent.click(await screen.findByRole('checkbox', { name: 'Joint' }))
      fireEvent.click(screen.getByRole('checkbox', { name: 'Livret' }))
      await act(() => vi.advanceTimersByTimeAsync(2100))
      expect(screen.queryByRole('checkbox', { name: 'Livret' })).not.toBeInTheDocument()
      expect(screen.getByRole('checkbox', { name: 'Joint' })).not.toBeChecked()
      save()
      await waitFor(() => expect(apiPut).toHaveBeenCalledWith('/cic/selection', {
        bank: listing.bank, revision: listing.revision, accounts: [{ id: 'account-7', selected: false }],
      }, { skipGlobalErrorRedirect: true }))
      expect(apiPost).not.toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })

  it('forgets removed approvals and resets edits when the bank or revision changes', async () => {
    const client = new QueryClient()
    renderPanel(vi.fn(), client)
    const replace = (next: typeof listing) => act(() => {
      client.setQueriesData({ queryKey: syncKeys.cicSelection() }, next)
    })
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Joint' }))
    fireEvent.click(screen.getByRole('checkbox', { name: 'Livret' }))
    replace({ ...listing, accounts: listing.accounts.slice(0, 1) })
    await waitFor(() => expect(screen.getAllByRole('checkbox')).toHaveLength(1))
    replace(listing)
    expect(await screen.findByRole('checkbox', { name: 'Livret' })).not.toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Joint' })).not.toBeChecked()
    replace({ ...listing, revision: 'v2' })
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Joint' })).toBeChecked())
    fireEvent.click(screen.getByRole('checkbox', { name: 'Joint' }))
    replace({ ...listing, bank: 'CIC', revision: 'v2' })
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Joint' })).toBeChecked())
    expect(apiPut).not.toHaveBeenCalled()
  })

  it('removes a preview immediately when another tab reports a failed sync', async () => {
    const client = new QueryClient()
    renderPanel(vi.fn(), client)
    await screen.findByText(/7802/)
    apiGet.mockImplementation(() => new Promise(() => {}))
    act(() => {
      client.setQueryData(syncKeys.cic(), {
        ...status(true).data, syncStatus: 'FAILED', lastSyncError: 'UPSTREAM_FORMAT_CHANGED',
      })
    })
    await waitFor(() => expect(screen.queryByText(/7802/)).not.toBeInTheDocument())
    expect(apiPost).not.toHaveBeenCalled()
  })
})

describe('CicPanel SMS confirmation', () => {
  it('allows correcting a wrong code on the same attempt without logging in again', async () => {
    let active = false
    apiGet.mockReset().mockImplementation(async (url: string) => url === '/cic/selection' ? { data: null } : status(active))
    apiPost.mockReset().mockImplementation(async (url: string, body?: { code?: string }) => {
      if (url === '/cic/auth/initiate') return { data: { processId: 'sms1', mfaRequired: true, mfaType: 'SMS' } }
      if (url === '/cic/auth/complete' && body?.code === '000000') {
        throw { response: { status: 400, data: { code: 'INVALID_OTP' } } }
      }
      active = true
      return status(active)
    })
    const onConnected = renderPanel()
    fireEvent.change(await screen.findByLabelText('sync.cic.login'), { target: { value: '12345678' } })
    fireEvent.change(screen.getByLabelText('sync.cic.password'), { target: { value: 'secret' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.cic.connect' }))
    fireEvent.change(await screen.findByLabelText('sync.cic.otpCode'), { target: { value: '000000' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.cic.validate' }))

    expect(await screen.findByText('sync.cic.errors.invalidCode')).toBeInTheDocument()
    const otp = screen.getByLabelText('sync.cic.otpCode')
    expect(otp).toHaveValue('')
    fireEvent.change(otp, { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.cic.validate' }))

    expect(await screen.findByText('sync.cic.sessionActive')).toBeInTheDocument()
    await waitFor(() => expect(onConnected).toHaveBeenCalledOnce())
    expect(apiPost.mock.calls.filter(([url]) => url === '/cic/auth/initiate')).toHaveLength(1)
    expect(apiPost).toHaveBeenLastCalledWith('/cic/auth/complete', { processId: 'sms1', code: '123456' })
  })
})

describe('CicPanel mobile confirmation', () => {
  let active: boolean

  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    active = false
    apiGet.mockReset().mockImplementation(async (url: string) => url === '/cic/selection' ? { data: null } : status(active))
    apiPost.mockReset().mockImplementation(async (url: string) => {
      if (url === '/cic/auth/initiate') return { data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } }
      throw NETWORK_ERROR
    })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('keeps waiting when the completion request is lost, then shows the session it opened', async () => {
    const onConnected = renderPanel()
    await startMobileConfirmation()

    expect(screen.queryByText('sync.cic.errors.serverError')).not.toBeInTheDocument()
    active = true
    await act(() => vi.advanceTimersByTimeAsync(3_000))

    expect(await screen.findByText('sync.cic.sessionActive')).toBeInTheDocument()
    expect(onConnected).toHaveBeenCalledOnce()
  })

  it('gives up once the confirmation window is over', async () => {
    renderPanel()
    await startMobileConfirmation()

    await act(() => vi.advanceTimersByTimeAsync(153_000))

    expect(await screen.findByText('sync.cic.errors.appValidationTimeout')).toBeInTheDocument()
  })

  it('still reports an answer from the backend as such', async () => {
    apiPost.mockImplementation(async (url: string) => {
      if (url === '/cic/auth/initiate') return { data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } }
      throw { response: { status: 401, data: { code: 'APP_VALIDATION_CANCELLED' } } }
    })
    renderPanel()
    await startMobileConfirmation().catch(() => undefined)

    expect(await screen.findByText('sync.cic.errors.appValidationCancelled')).toBeInTheDocument()
  })
})

describe('CicPanel reconnect from stored credentials', () => {
  let canReconnect: boolean

  function renderWith(props: { autoReconnect?: boolean; onAutoReconnectStarted?: () => void } = {}) {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    function Wrapper({ children }: { children: ReactNode }) {
      return <QueryClientProvider client={client}>{children}</QueryClientProvider>
    }
    render(<CicPanel {...props} />, { wrapper: Wrapper })
  }

  beforeEach(() => {
    canReconnect = true
    apiGet.mockReset().mockImplementation(async (url: string) => url === '/cic/selection'
      ? { data: null } : { data: { ...status(false).data, canReconnect } })
    apiPost.mockReset().mockImplementation(async (url: string) => {
      if (url === '/cic/auth/reconnect') return { data: { processId: 'p1', mfaRequired: true, mfaType: 'APP_PUSH' } }
      // The completion stays open while the user approves on the phone.
      return new Promise(() => {})
    })
  })

  it('logs in again without the form, then waits for the app confirmation', async () => {
    renderWith()

    fireEvent.click(await screen.findByRole('button', { name: 'sync.cic.reconnect' }))

    expect(await screen.findByText('sync.cic.appValidationPrompt')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledWith('/cic/auth/reconnect')
    expect(apiPost).toHaveBeenCalledWith('/cic/auth/complete', { processId: 'p1', code: undefined })
  })

  it('starts on arrival when asked to, and reports it once', async () => {
    const onAutoReconnectStarted = vi.fn()
    renderWith({ autoReconnect: true, onAutoReconnectStarted })

    expect(await screen.findByText('sync.cic.appValidationPrompt')).toBeInTheDocument()
    expect(apiPost.mock.calls.filter(([url]) => url === '/cic/auth/reconnect')).toHaveLength(1)
    expect(onAutoReconnectStarted).toHaveBeenCalledOnce()
  })

  it('offers only the form when no credentials are stored', async () => {
    canReconnect = false
    const onAutoReconnectStarted = vi.fn()
    renderWith({ autoReconnect: true, onAutoReconnectStarted })

    expect(await screen.findByLabelText('sync.cic.login')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'sync.cic.reconnect' })).not.toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalled()
    expect(onAutoReconnectStarted).toHaveBeenCalledOnce()
  })
})
