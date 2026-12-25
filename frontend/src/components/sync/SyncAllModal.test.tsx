import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useState, type ReactNode } from 'react'
import { SIDECAR_PROVIDER_TO_CONNECTOR_ID } from '@/lib/connector-report'
import { TooltipProvider } from '@/components/ui/tooltip'
import { useAuthStore } from '@/stores/auth-store'

const { apiGet, apiPost, apiDelete, navigate } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
  navigate: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: {
    get: apiGet,
    post: apiPost,
    delete: apiDelete,
  },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}))

vi.mock('react-router', () => ({
  useNavigate: () => navigate,
}))

const { SyncAllModal } = await import('./SyncAllModal')

const TR_ACCOUNT = {
  id: 1,
  name: 'TR Titres',
  type: 'COMPTE_TITRES',
  provider: 'Trade Republic',
  currency: 'EUR',
  currentBalance: 1000,
  currentBalanceEur: 1000,
  lastSyncedAt: '2026-07-07T08:00:00Z',
  isManual: false,
  color: '#3b82f6',
  ticker: null,
  createdAt: '2026-01-01T00:00:00Z',
}

/** Routes every GET the modal's status hooks fire; TR session is inactive. */
function mockStatusEndpoints(exchanges: unknown[] = [], sidecars?: Map<string, unknown>) {
  apiGet.mockImplementation((url: string) => {
    if (sidecars?.has(url)) return Promise.resolve({ data: sidecars.get(url) })
    switch (url) {
      case '/sync/status':
        return Promise.resolve({ data: banksFixture })
      case '/crypto/exchange/status':
        return Promise.resolve({ data: exchanges })
      case '/crypto/wallet':
        return Promise.resolve({ data: [] })
      case '/tr/status':
        return Promise.resolve({ data: trStatus })
      case '/bourso/status':
        return Promise.resolve({ data: { isActive: false, syncStatus: 'IDLE', lastSyncError: null, lastSyncStartedAt: null, lastSyncCompletedAt: null } })
      case '/finary/status':
        return Promise.resolve({ data: { connected: false, status: null, lastSyncedAt: null } })
      case '/amundi/status':
        return Promise.resolve({ data: amundiStatus })
      case '/bourse-direct/status':
        return Promise.resolve({ data: { isActive: false, syncStatus: 'IDLE', lastSyncError: null, expiresAt: null, lastSyncStartedAt: null, lastSyncCompletedAt: null } })
      case '/degiro/status':
        return Promise.resolve({ data: { isActive: false, status: null, lastSyncedAt: null } })
      case '/ibkr/status':
        return Promise.resolve({ data: ibkrStatus })
      case '/simplefin/status':
        return Promise.resolve({ data: simplefinStatus })
      case '/yomoni/status':
        return Promise.resolve({ data: yomoniStatus })
      case '/wise/status':
        return Promise.resolve({ data: wiseStatus })
      case '/amex/status':
        return Promise.resolve({ data: amexStatus })
      case '/caisse-epargne/status':
        return Promise.resolve({ data: caisseEpargneStatus })
      case '/banque-populaire/status':
        return Promise.resolve({ data: banquePopulaireStatus })
      case '/caisse-epargne/sessions':
        return caisseEpargneListAnswer?.() ?? Promise.resolve({ data: caisseEpargneConnections })
      case '/banque-populaire/sessions':
        return Promise.resolve({ data: banquePopulaireConnections })
      case '/corum/status':
        return Promise.resolve({ data: corumStatus })
      case '/cmes/status':
        return Promise.resolve({ data: cmesStatus })
      case '/natixis/status':
        return Promise.resolve({ data: natixisStatus })
      case '/cic/status':
        return Promise.resolve({ data: cicStatus })
      case '/lbp/status':
        return Promise.resolve({ data: lbpStatus })
      case '/sofidy/status':
        return Promise.resolve({ data: sofidyStatus })
      case '/accounts':
        return Promise.resolve({ data: accountsFixture })
      case '/revolut/status':
        return Promise.resolve({ data: revolutStatus })
      case '/revolut/sync/progress':
        return Promise.resolve({ data: revolutProgress })
      default:
        return Promise.reject(new Error(`Unexpected GET ${url}`))
    }
  })
}

/** Overridden per test to drive the session-provider rows. */
let banksFixture: unknown[] = []
let amundiStatus: Record<string, unknown>
let simplefinStatus: Record<string, unknown>
let yomoniStatus: Record<string, unknown>
let wiseStatus: Record<string, unknown>
let ibkrStatus: Record<string, unknown>
let accountsFixture: unknown[]
let revolutStatus: Record<string, unknown>
let revolutProgress: Record<string, unknown>

const REVOLUT_DISCONNECTED = { connected: false, lastSyncedAt: null }
const REVOLUT_DESKTOP_CONNECTED = {
  connected: true, lastSyncedAt: '2026-08-10T08:00:00Z', webviewLoginSupported: true,
}
const REVOLUT_REMOTE_CONNECTED = {
  connected: true, lastSyncedAt: '2026-08-10T08:00:00Z', webviewLoginSupported: true, remoteLogin: true,
}
const REVOLUT_RUNNING = {
  running: true, phase: 'LOGIN', elapsedSeconds: 1, remainingSeconds: null,
  accountsFound: null, done: false, error: null, errorCode: null, discovered: [],
}
const discoveredAccount = (externalId: string) => ({
  externalId, name: externalId, type: 'CHECKING', currency: 'EUR', balance: 10,
  parentExternalId: null, alreadyImported: false, transactionCount: 0,
})
const REVOLUT_DONE = {
  ...REVOLUT_RUNNING, running: false, phase: 'DONE', done: true, accountsFound: 2,
  discovered: [discoveredAccount('acc-1'), discoveredAccount('acc-2')],
}

const SIMPLEFIN_DISCONNECTED = {
  connected: false, connectionId: null, status: null, lastSyncedAt: null, maskedToken: null,
}
let amexStatus: Record<string, unknown>
let caisseEpargneStatus: Record<string, unknown>
let caisseEpargneConnections: unknown[] = []
/** Overrides how the Caisse d'Epargne connection list answers, e.g. late or failing. */
let caisseEpargneListAnswer: (() => Promise<unknown>) | null = null
let banquePopulaireConnections: unknown[] = []
let banquePopulaireStatus: Record<string, unknown>
let corumStatus: Record<string, unknown>
let sofidyStatus: Record<string, unknown>
let cmesStatus: Record<string, unknown>
let natixisStatus: Record<string, unknown>
let cicStatus: Record<string, unknown>
let lbpStatus: Record<string, unknown>
const TR_NO_SESSION = { isActive: false, syncStatus: 'IDLE', lastSyncError: null, lastSyncStartedAt: '2026-07-07T08:00:00Z', lastSyncCompletedAt: null, maskedPhone: null }
let trStatus: Record<string, unknown>

const AMUNDI_INACTIVE = {
  isActive: false, syncStatus: 'IDLE', lastSyncError: null,
  lastSyncStartedAt: null, lastSyncCompletedAt: null,
}

const AMUNDI_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 2,
  name: 'PEG — GROUPE ORANGE',
  type: 'EMPLOYEE_SAVINGS',
  provider: 'Amundi Épargne Salariale',
}

/** A credit card created by the Amex sidecar (`AmexSyncService.PROVIDER`). */
const AMEX_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 4,
  name: 'Gold Card',
  type: 'CREDIT_CARD',
  provider: 'American Express',
}

/** A current account created by the Caisse d'Epargne sidecar (`CaisseEpargneSyncService.PROVIDER`). */
const CAISSE_EPARGNE_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 5,
  name: 'Compte joint',
  type: 'CHECKING',
  provider: "Caisse d'Epargne",
}

/** A current account created by the Banque Populaire sidecar: its provider is the regional bank's name. */
const BANQUE_POPULAIRE_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 8,
  name: 'Compte courant',
  type: 'CHECKING',
  provider: 'Banque Populaire Rives de Paris',
}

/** An account created by the Crédit Mutuel / CIC Épargne Salariale sidecar (`CmesSyncService.PROVIDER`). */
const CMES_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 6,
  name: 'PEG — EURO-INFORMATION',
  type: 'EMPLOYEE_SAVINGS',
  provider: 'Crédit Mutuel Épargne Salariale',
}

/** An account created by the CIC / Crédit Mutuel (livrets) sidecar (`CicSyncService.PROVIDER`). */
const CIC_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 7,
  name: 'Livret Bleu',
  type: 'SAVINGS',
  provider: 'CIC',
}

/** An account created by the La Banque Postale sidecar (`LbpSyncService.PROVIDER`). */
const LBP_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 8,
  name: 'Livret A',
  type: 'LIVRET_A',
  provider: 'La Banque Postale',
}

/** A SCPI account linked to no provider fund; tests set `provider` and the fund codes. */
const SCPI_ACCOUNT = {
  ...TR_ACCOUNT,
  id: 3,
  name: 'Corum Origin',
  type: 'SCPI',
  provider: null as string | null,
  scpi: { corumFundCode: null, sofidyFundCode: null },
}

/** Resets the per-test fixtures to "only Trade Republic exists". */
function resetFixtures() {
  banksFixture = []
  amundiStatus = AMUNDI_INACTIVE
  simplefinStatus = SIMPLEFIN_DISCONNECTED
  yomoniStatus = { connected: false, status: null, lastSyncedAt: null }
  wiseStatus = SIMPLEFIN_DISCONNECTED
  ibkrStatus = SIMPLEFIN_DISCONNECTED
  amexStatus = AMUNDI_INACTIVE
  caisseEpargneStatus = { ...AMUNDI_INACTIVE, unsupported: [], unsupportedCount: 0 }
  caisseEpargneConnections = []
  caisseEpargneListAnswer = null
  banquePopulaireConnections = []
  banquePopulaireStatus = { ...AMUNDI_INACTIVE, unsupported: [], unsupportedCount: 0 }
  corumStatus = AMUNDI_INACTIVE
  sofidyStatus = AMUNDI_INACTIVE
  cmesStatus = AMUNDI_INACTIVE
  natixisStatus = AMUNDI_INACTIVE
  cicStatus = AMUNDI_INACTIVE
  lbpStatus = { ...AMUNDI_INACTIVE, unsupported: [], unsupportedCount: 0, savedIdentifier: null }
  trStatus = TR_NO_SESSION
  accountsFixture = [TR_ACCOUNT]
  revolutStatus = REVOLUT_DISCONNECTED
  revolutProgress = REVOLUT_DONE
}

function makeClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })
}

const REVOLUT_ACCOUNT = { ...TR_ACCOUNT, id: 3, name: 'Revolut Main', type: 'CHECKING', provider: 'Revolut' }

function renderModal(
  onOpenChange: (open: boolean) => void = () => {},
  onActiveSyncChange?: (active: boolean) => void,
) {
  const client = makeClient()
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={client}>
        <TooltipProvider>{children}</TooltipProvider>
      </QueryClientProvider>
    )
  }

  return render(
    <SyncAllModal open onOpenChange={onOpenChange} onActiveSyncChange={onActiveSyncChange} />,
    { wrapper: Wrapper },
  )
}

/** Opens the TR inline auth form and fills phone + PIN. */
async function openTrFormAndFillCredentials() {
  // The TR row's sync button opens the inline auth form when no session is active.
  const trRow = (await screen.findByText('Trade Republic')).closest('li') as HTMLElement
  expect(trRow).not.toBeNull()
  fireEvent.click(within(trRow).getByRole('button', { name: 'sync.all.connectOne' }))

  fireEvent.change(await screen.findByLabelText('sync.tr.phone'), {
    target: { value: '+33612345678' },
  })
  fireEvent.change(screen.getByLabelText('sync.tr.pin'), {
    target: { value: '1234' },
  })
}

describe('SyncAllModal Trade Republic inline auth', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    resetFixtures()
    mockStatusEndpoints()
  })

  it('reconnects an expired session with the PIN or password only, through /tr/auth/reconnect', async () => {
    trStatus = { ...TR_NO_SESSION, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED', maskedPhone: '+33 * ** ** ** 78' }
    apiPost.mockImplementation((url: string) => {
      if (url === '/tr/auth/reconnect') {
        return Promise.resolve({ data: { processId: 'process-123', flow: 'confirmInApp', countdownInSeconds: 120 } })
      }
      if (url === '/tr/auth/complete') return new Promise(() => {})
      return Promise.reject(new Error(`Unexpected POST ${url}`))
    })

    renderModal()
    const trRow = (await screen.findByText('Trade Republic')).closest('li') as HTMLElement
    fireEvent.click(within(trRow).getByRole('button', { name: 'sync.all.connectOne' }))

    expect(await screen.findByTestId('tr-modal-masked-phone')).toHaveTextContent('+33 * ** ** ** 78')
    expect(screen.queryByLabelText('sync.tr.phone')).not.toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('sync.tr.pin'), { target: { value: 'my password' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledWith('/tr/auth/reconnect', { pin: 'my password' })
    expect(apiPost).not.toHaveBeenCalledWith('/tr/auth/initiate', expect.anything())
  })

  it('falls back to the phone and PIN form when the reconnect finds no stored phone (409)', async () => {
    trStatus = { ...TR_NO_SESSION, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED', maskedPhone: '+33 * ** ** ** 78' }
    apiPost.mockRejectedValue({ response: { status: 409, data: { code: 'INVALID_SESSION_STATE' } } })

    renderModal()
    const trRow = (await screen.findByText('Trade Republic')).closest('li') as HTMLElement
    fireEvent.click(within(trRow).getByRole('button', { name: 'sync.all.connectOne' }))
    fireEvent.change(await screen.findByLabelText('sync.tr.pin'), { target: { value: 'pw' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByLabelText('sync.tr.phone')).toBeInTheDocument()
    expect(screen.queryByTestId('tr-modal-masked-phone')).not.toBeInTheDocument()
  })

  it('shows the mapped error and stays on the phone/PIN step when initiation fails', async () => {
    apiPost.mockRejectedValue({
      response: { status: 422, data: { detail: 'PIN_INVALID' } },
    })

    renderModal()
    await openTrFormAndFillCredentials()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.errors.invalidPin')).toBeInTheDocument()
    expect(screen.getByLabelText('sync.tr.phone')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.tr.tan')).not.toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledWith('/tr/auth/initiate', {
      phoneNumber: '+33612345678',
      pin: '1234',
    })
  })

  it('shows the mapped error, keeps the TAN step and clears the code when completion fails', async () => {
    apiPost.mockImplementation((url: string) => {
      if (url === '/tr/auth/initiate') {
        return Promise.resolve({ data: { processId: 'process-123', flow: 'otp', countdownInSeconds: 120 } })
      }
      if (url === '/tr/auth/complete') {
        return Promise.reject({
          response: { status: 422, data: { detail: 'VALIDATION_CODE_INVALID' } },
        })
      }
      return Promise.reject(new Error(`Unexpected POST ${url}`))
    })

    renderModal()
    await openTrFormAndFillCredentials()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    fireEvent.change(await screen.findByLabelText('sync.tr.tan'), {
      target: { value: '9876' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.errors.invalidTan')).toBeInTheDocument()
    const tanInput = screen.getByLabelText('sync.tr.tan')
    expect(tanInput).toBeInTheDocument()
    await waitFor(() => expect(tanInput).toHaveValue(''))
    expect(apiPost).toHaveBeenCalledWith(
      '/tr/auth/complete',
      { processId: 'process-123', tan: '9876' },
      expect.any(Object),
    )
  })

  it('shows the app prompt and completes without a code when the login is confirmed in the app', async () => {
    apiPost.mockImplementation((url: string) => {
      if (url === '/tr/auth/initiate') {
        return Promise.resolve({ data: { processId: 'process-123', flow: 'confirmInApp', countdownInSeconds: 120 } })
      }
      if (url === '/tr/auth/complete') return new Promise(() => {})
      return Promise.reject(new Error(`Unexpected POST ${url}`))
    })

    renderModal()
    await openTrFormAndFillCredentials()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.tr.tan')).not.toBeInTheDocument()
    await waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith('/tr/auth/complete', { processId: 'process-123' }, expect.any(Object)),
    )
  })

  it('keeps waiting when the phone drops the request, until the session says it is connected', async () => {
    apiPost.mockImplementation((url: string) => {
      if (url === '/tr/auth/initiate') {
        return Promise.resolve({
          data: { processId: 'process-123', flow: 'confirmInApp', countdownInSeconds: 120, startedAt: '2026-07-08T08:00:00Z' },
        })
      }
      return Promise.reject(new Error('Network Error'))
    })
    renderModal()
    await openTrFormAndFillCredentials()
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))
      expect(await screen.findByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
      await vi.advanceTimersByTimeAsync(3_000)
      expect(screen.getByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
      expect(screen.queryByText(/sync\.tr\.errors\./)).not.toBeInTheDocument()

      trStatus = { ...TR_NO_SESSION, isActive: true, syncStatus: 'RUNNING', connectedAt: '2026-07-08T08:01:00Z' }
      await vi.advanceTimersByTimeAsync(3_000)
      await waitFor(() => expect(screen.queryByText('sync.tr.appConfirmPrompt')).not.toBeInTheDocument())
      expect(screen.queryByText(/sync\.tr\.errors\./)).not.toBeInTheDocument()
      expect(apiPost.mock.calls.filter(([url]) => url === '/tr/auth/complete')).toHaveLength(1)
    } finally {
      vi.useRealTimers()
    }
  })

  it('leaves a new attempt alone when the wait of the abandoned one is over', async () => {
    const answers = [
      { processId: 'process-1', flow: 'confirmInApp', countdownInSeconds: 120, startedAt: '2026-07-08T08:00:00Z' },
      { processId: 'process-2', flow: 'otp', countdownInSeconds: 120, startedAt: '2026-07-08T08:01:00Z' },
    ]
    apiPost.mockImplementation((url: string) => url === '/tr/auth/initiate'
      ? Promise.resolve({ data: answers.shift() })
      : Promise.reject(new Error('Network Error')))
    renderModal()
    await openTrFormAndFillCredentials()
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))
      expect(await screen.findByText('sync.tr.appConfirmPrompt')).toBeInTheDocument()
      await vi.advanceTimersByTimeAsync(3_000)

      await openTrFormAndFillCredentials()
      fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))
      expect(await screen.findByLabelText('sync.tr.tan')).toBeInTheDocument()

      await vi.advanceTimersByTimeAsync(170_000)
      expect(screen.getByLabelText('sync.tr.tan')).toBeInTheDocument()
      expect(screen.queryByText(/sync\.tr\.errors\./)).not.toBeInTheDocument()
    } finally {
      vi.useRealTimers()
    }
  })

  it('moves to the TAN step without an error message when initiation succeeds', async () => {
    apiPost.mockResolvedValue({ data: { processId: 'process-123', flow: 'otp', countdownInSeconds: 120 } })

    renderModal()
    await openTrFormAndFillCredentials()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByLabelText('sync.tr.tan')).toBeInTheDocument()
    expect(screen.queryByText(/sync\.tr\.errors\./)).not.toBeInTheDocument()
  })
})

/**
 * The modal knew six provider types and the Sync page had nine tabs, so Amundi, Bourse Direct,
 * DEGIRO and IBKR were simply absent from "Sync accounts" — invisible to anyone who only ever
 * opens the dashboard. These pin the two halves of the rule that decides a row's presence.
 */
describe('SyncAllModal session providers', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    navigate.mockReset()
    resetFixtures()
    mockStatusEndpoints()
  })

  it('omits a provider that is neither connected nor holding accounts', async () => {
    renderModal()

    // Trade Republic proves the list rendered before asserting an absence.
    expect(await screen.findByText('Trade Republic')).toBeInTheDocument()
    expect(screen.queryByText('Amundi')).not.toBeInTheDocument()
    expect(screen.queryByText('Bourse Direct')).not.toBeInTheDocument()
    expect(screen.queryByText('DEGIRO')).not.toBeInTheDocument()
    expect(screen.queryByText('Interactive Brokers')).not.toBeInTheDocument()
    expect(screen.queryByText('SimpleFIN')).not.toBeInTheDocument()
    expect(screen.queryByText('Wise Jars')).not.toBeInTheDocument()
  })

  it('lists SimpleFIN when connected and syncs through its endpoint', async () => {
    simplefinStatus = { ...SIMPLEFIN_DISCONNECTED, connected: true, connectionId: 1, status: 'CONNECTED' }
    apiPost.mockResolvedValue({ data: [] })
    renderModal()

    const row = (await screen.findByText('SimpleFIN')).closest('li') as HTMLElement
    expect(row).not.toBeNull()
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/simplefin/sync'))
  })

  it('syncs a connected Yomoni row', async () => {
    yomoniStatus = { connected: true, status: 'CONNECTED', lastSyncedAt: '2026-12-06T08:00:00Z' }
    apiPost.mockResolvedValue({ data: { contracts: 1 } })
    renderModal()
    const row = (await screen.findByText('Yomoni')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/yomoni/sync'))
  })

  it('sends a Yomoni row requiring re-authentication to its tab instead of retrying it', async () => {
    yomoniStatus = { connected: true, status: 'REAUTH_REQUIRED', lastSyncedAt: '2026-12-06T08:00:00Z' }
    renderModal()
    const row = (await screen.findByText('Yomoni')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=yomoni'))
    expect(apiPost).not.toHaveBeenCalledWith('/yomoni/sync')
  })

  it('lists Wise Jars when connected and syncs through its endpoint', async () => {
    wiseStatus = { ...SIMPLEFIN_DISCONNECTED, connected: true, connectionId: 1, status: 'CONNECTED' }
    apiPost.mockResolvedValue({ data: [] })
    renderModal()

    const row = (await screen.findByText('Wise Jars')).closest('li') as HTMLElement
    expect(row).not.toBeNull()
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/wise/sync'))
  })

  it('sends a Wise Jars row whose token Wise refused to its tab instead of retrying it', async () => {
    wiseStatus = { ...SIMPLEFIN_DISCONNECTED, connected: true, connectionId: 1, status: 'REAUTH_REQUIRED' }
    renderModal()

    const row = (await screen.findByText('Wise Jars')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=wise'))
    expect(apiPost).not.toHaveBeenCalledWith('/wise/sync')
  })

  it('sends an Interactive Brokers row whose Flex token expired to its tab and says to reconnect', async () => {
    ibkrStatus = { ...SIMPLEFIN_DISCONNECTED, connected: true, connectionId: 1, status: 'REAUTH_REQUIRED' }
    renderModal()

    const row = (await screen.findByText('Interactive Brokers')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.failure.reconnect')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=ibkr'))
    expect(apiPost).not.toHaveBeenCalledWith('/ibkr/sync')
  })

  it('spins a row while its server-side sync job is queued or running', async () => {
    // A sidecar sync is accepted at once and runs on the server: the spinner must follow the
    // polled job state, not the request that started it.
    corumStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'RUNNING', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    renderModal()

    const corumRow = (await screen.findByText('CORUM')).closest('li') as HTMLElement
    const corumButton = within(corumRow).getByRole('button')
    expect(corumButton).toHaveAttribute('aria-disabled', 'true')
    expect(corumButton).toHaveAttribute('aria-busy', 'true')

    const amundiRow = screen.getByText('Amundi').closest('li') as HTMLElement
    expect(within(amundiRow).getByRole('button')).not.toHaveAttribute('aria-busy', 'true')
  })

  it('stays active while a server-side sync job runs so its completion still refreshes the views', async () => {
    corumStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'RUNNING', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    const onActiveSyncChange = vi.fn()
    renderModal(vi.fn(), onActiveSyncChange)

    await screen.findByText('CORUM')
    await waitFor(() => expect(onActiveSyncChange).toHaveBeenLastCalledWith(true))
  })

  it('lists a provider whose session is live', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    renderModal()

    expect(await screen.findByText('Amundi')).toBeInTheDocument()
  })

  /**
   * The case that made this a bug rather than a missing feature: the user had two live Amundi
   * accounts and no way to sync them from the dashboard. A dead session must not hide the row,
   * or there is nowhere to notice it needs reconnecting.
   */
  it('lists a provider with accounts even when its session has expired', async () => {
    accountsFixture = [TR_ACCOUNT, AMUNDI_ACCOUNT]
    renderModal()

    const amundiRow = (await screen.findByText('Amundi')).closest('li') as HTMLElement
    expect(amundiRow).not.toBeNull()
    expect(within(amundiRow).getByText('sync.all.sessionExpired')).toBeInTheDocument()
  })

  it('lists La Banque Postale when it holds accounts even if its session expired', async () => {
    accountsFixture = [TR_ACCOUNT, LBP_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('La Banque Postale')).closest('li') as HTMLElement
    expect(row).not.toBeNull()
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
  })

  it('lists La Banque Postale after a session existed even if every account is gone', async () => {
    lbpStatus = {
      ...AMUNDI_INACTIVE,
      savedIdentifier: '1234567890',
      unsupported: [],
      unsupportedCount: 0,
    }
    renderModal()

    const row = (await screen.findByText('La Banque Postale')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=lbp'))
  })

  it('syncs La Banque Postale through /lbp/sync when its session is live', async () => {
    lbpStatus = {
      ...AMUNDI_INACTIVE,
      isActive: true,
      syncStatus: 'SUCCESS',
      lastSyncCompletedAt: '2026-11-06T12:00:00Z',
      unsupported: [],
      unsupportedCount: 0,
      savedIdentifier: null,
    }
    accountsFixture = [TR_ACCOUNT, LBP_ACCOUNT]
    apiPost.mockResolvedValue({ data: lbpStatus })
    renderModal()

    const row = (await screen.findByText('La Banque Postale')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/lbp/sync'))
  })

  it('syncs through the provider endpoint when the session is live', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'IDLE' }
    apiPost.mockResolvedValue({ data: amundiStatus })
    renderModal()

    const amundiRow = (await screen.findByText('Amundi')).closest('li') as HTMLElement
    fireEvent.click(within(amundiRow).getByRole('button'))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
  })

  /**
   * An expired session cannot be repaired from this modal -- its provider needs credentials,
   * an MFA code or a Flex token. Firing the sync would only return a 401, so the row hands the
   * user to the tab that owns that form instead.
   */
  it('opens the provider tab instead of firing a doomed sync when the session has expired', async () => {
    accountsFixture = [TR_ACCOUNT, AMUNDI_ACCOUNT]
    renderModal()

    const amundiRow = (await screen.findByText('Amundi')).closest('li') as HTMLElement
    fireEvent.click(within(amundiRow).getByRole('button'))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=amundi'))
    expect(apiPost).not.toHaveBeenCalledWith('/amundi/sync')
  })

  /** An enabled button that quietly does nothing reads as a broken one. */
  it('disables "Sync all" when every row needs attention rather than a sync', async () => {
    accountsFixture = [AMUNDI_ACCOUNT]
    renderModal()

    await screen.findByText('Amundi')
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /sync\.all\.syncAll/ })).toHaveAttribute('aria-disabled', 'true'))
  })

  it('enables "Sync all" as soon as one row can actually be synced', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true }
    accountsFixture = [AMUNDI_ACCOUNT]
    renderModal()

    await screen.findByText('Amundi')
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /sync\.all\.syncAll/ })).not.toHaveAttribute('aria-disabled'))
  })

  /**
   * A live session whose last run errored used to render as "active". The failure is the one
   * thing worth surfacing there -- it is the state nobody thinks to go looking for.
   */
  it('reports a failed last run instead of showing the row as active', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INTERNAL_ERROR' }
    renderModal()

    const row = (await screen.findByText('Amundi')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.connectionStatus.FAILED')).toBeInTheDocument()
    expect(within(row).queryByText('sync.connectionStatus.active')).not.toBeInTheDocument()
  })

  it('syncs each registered sidecar once and releases every row after a batch', async () => {
    const ids = Object.values(SIDECAR_PROVIDER_TO_CONNECTOR_ID)
    const active = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    mockStatusEndpoints([], new Map(ids.map(id => [`/${id}/status`, active])))
    apiPost.mockResolvedValue({ data: active })
    renderModal()

    const rows = () => screen.getAllByRole('button', { name: 'sync.all.syncOne' })
    await waitFor(() => expect(rows()).toHaveLength(ids.length))
    // A bank holding several connections waits for its list before its row can sync.
    await waitFor(() => rows().forEach(button => expect(button).not.toHaveAttribute('aria-disabled')))
    fireEvent.click(screen.getByRole('button', { name: /sync\.all\.syncAll/ }))
    await waitFor(() => expect(apiPost).toHaveBeenCalledTimes(ids.length))
    for (const id of ids) expect(apiPost).toHaveBeenCalledWith(`/${id}/sync`)
    await waitFor(() => rows().forEach(button => expect(button).not.toHaveAttribute('aria-disabled')))
    expect(navigate).not.toHaveBeenCalled()
  })

  it('re-reads an unavailable status without attempting a login or a sync', async () => {
    accountsFixture = [AMUNDI_ACCOUNT]
    const normal = apiGet.getMockImplementation()!
    let offline = true
    apiGet.mockImplementation((url: string) => {
      if (offline && url === '/amundi/status') return Promise.reject(new Error('private bank detail'))
      return normal(url)
    })
    renderModal()
    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(await row.findByText('sync.failure.statusUnavailable')).toBeInTheDocument()
    expect(row.queryByText('sync.all.sessionExpired')).not.toBeInTheDocument()
    expect(row.queryByText(/private bank detail/)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /sync\.all\.syncAll/ })).toHaveAttribute('aria-disabled', 'true')
    offline = false
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    fireEvent.click(row.getByRole('button', { name: 'common.retry' }))
    // Healthy again: the row offers its sync and wears no badge.
    expect(await row.findByRole('button', { name: 'sync.all.syncOne' })).toBeInTheDocument()
    expect(row.queryByText('sync.failure.statusUnavailable')).not.toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalled()
    expect(navigate).not.toHaveBeenCalled()
  })

  it('routes a rejected session to its own tab and excludes it from later batches', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockRejectedValueOnce({ response: { status: 422, data: { code: 'SESSION_EXPIRED' } } })
    renderModal()
    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    fireEvent.click(row.getByRole('button', { name: 'sync.all.syncOne' }))
    expect(await row.findByText('sync.failure.reconnect')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /sync\.all\.syncAll/ })).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(row.getByRole('button', { name: 'sync.all.reconnect' }))
    expect(navigate).toHaveBeenCalledWith('/sync?tab=amundi')
    expect(apiPost).toHaveBeenCalledTimes(1)
  })

  it('shows the last successful sync separately from a later failed attempt', async () => {
    const success = '2026-08-09T08:00:00Z'
    const attempt = '2026-08-10T08:00:00Z'
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED',
      lastSuccessfulSyncAt: success, lastSyncCompletedAt: attempt, lastSyncError: 'PORTFOLIO_INCOMPLETE' }
    renderModal()
    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByLabelText('sync.all.lastSuccess')).toHaveAttribute('datetime', success)
    expect(row.getByLabelText('sync.failure.lastAttempt')).toHaveAttribute('datetime', attempt)
    expect(row.getByText('sync.failure.incomplete')).toBeInTheDocument()
  })

  it('never promotes a failed first attempt to a successful sync', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED',
      lastSyncCompletedAt: '2026-08-10T08:00:00Z', lastSyncError: 'UPSTREAM_UNAVAILABLE' }
    renderModal()
    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByLabelText('sync.failure.lastAttempt')).toHaveAttribute('datetime', '2026-08-10T08:00:00Z')
    expect(row.queryByLabelText('sync.all.lastSuccess')).not.toBeInTheDocument()
  })

  it.each(['QUEUED', 'RUNNING'])('retains the last successful sync while %s', async syncStatus => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus,
      lastSuccessfulSyncAt: '2026-08-09T08:00:00Z' }
    renderModal()
    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByLabelText('sync.all.lastSuccess')).toHaveAttribute('datetime', '2026-08-09T08:00:00Z')
    expect(row.queryByLabelText('sync.failure.lastAttempt')).not.toBeInTheDocument()
  })

  it('uses a confirmed success from older servers and keeps Trade Republic attempt dates separate', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS',
      lastSyncCompletedAt: '2026-08-09T08:00:00Z' }
    trStatus = { ...TR_NO_SESSION, isActive: true, syncStatus: 'FAILED',
      lastSuccessfulSyncAt: '2026-08-07T08:00:00Z', lastSyncCompletedAt: '2026-08-10T08:00:00Z',
      lastSyncError: 'UPSTREAM_UNAVAILABLE' }
    renderModal()
    const savings = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(savings.getByLabelText('sync.all.lastSuccess')).toHaveAttribute('datetime', '2026-08-09T08:00:00Z')
    const broker = within((await screen.findByText('Trade Republic')).closest('li') as HTMLElement)
    expect(broker.getByLabelText('sync.all.lastSuccess')).toHaveAttribute('datetime', '2026-08-07T08:00:00Z')
    expect(broker.getByLabelText('sync.failure.lastAttempt')).toHaveAttribute('datetime', '2026-08-10T08:00:00Z')
  })

  it('explains a background failure and reveals only its technical code on request', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED',
      lastSyncError: 'PORTFOLIO_INCOMPLETE', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    renderModal()

    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByText('sync.failure.incomplete')).toBeInTheDocument()
    expect(row.queryByText('PORTFOLIO_INCOMPLETE')).not.toBeInTheDocument()
    const details = row.getByRole('button', { name: 'sync.failure.code', expanded: false })
    fireEvent.click(details)
    expect(row.getByText('PORTFOLIO_INCOMPLETE')).toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalled()
    fireEvent.click(details)
    expect(row.queryByText('PORTFOLIO_INCOMPLETE')).not.toBeInTheDocument()
  })

  it('keeps a failed first import visible without echoing unexpected bank data', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, syncStatus: 'FAILED', lastSyncError: 'private bank detail' }
    renderModal()

    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByText('sync.failure.reconnect')).toBeInTheDocument()
    expect(row.queryByText(/private bank detail/)).not.toBeInTheDocument()
    expect(row.queryByText('sync.failure.code')).not.toBeInTheDocument()
    fireEvent.click(row.getByRole('button', { name: 'sync.all.reconnect' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=amundi'))
    expect(apiPost).not.toHaveBeenCalled()
  })

  it('replaces a failed job with the latest request error and clears it on a successful retry', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED', lastSyncError: 'UPSTREAM_UNAVAILABLE' }
    apiPost.mockRejectedValueOnce({ response: { status: 429, data: { detail: 'private bank detail' } } })
    renderModal()

    const row = within((await screen.findByText('Amundi')).closest('li') as HTMLElement)
    expect(row.getByText('sync.failure.unavailable')).toBeInTheDocument()
    fireEvent.click(row.getByRole('button', { name: 'sync.all.syncOne' }))
    expect(await row.findByText('sync.failure.rateLimited')).toBeInTheDocument()
    expect(row.queryByText('sync.failure.unavailable')).not.toBeInTheDocument()
    expect(row.queryByText(/private bank detail/)).not.toBeInTheDocument()
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValueOnce({ data: amundiStatus })
    fireEvent.click(row.getByRole('button', { name: 'sync.all.syncOne' }))
    await waitFor(() => expect(row.queryByText('sync.failure.rateLimited')).not.toBeInTheDocument())
    expect(row.queryByText('sync.connectionStatus.FAILED')).not.toBeInTheDocument()
  })

  /** A Flex outage or a rate limit clears on its own, so a failed-but-live row keeps its retry. */
  it('still allows a retry when the session is live and only the run failed', async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INTERNAL_ERROR' }
    apiPost.mockResolvedValue({ data: amundiStatus })
    renderModal()

    const row = (await screen.findByText('Amundi')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  it('lists and syncs a live American Express session', async () => {
    amexStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: amexStatus })
    renderModal()

    const row = (await screen.findByText('American Express')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amex/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  it('keeps an expired American Express row with its card and routes to its tab', async () => {
    accountsFixture = [TR_ACCOUNT, AMEX_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('American Express')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=amex'))
    expect(apiPost).not.toHaveBeenCalledWith('/amex/sync')
  })

  it("lists and syncs a live Caisse d'Epargne session", async () => {
    caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: caisseEpargneStatus })
    renderModal()

    const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
    await waitFor(() => expect(within(row).getByRole('button')).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  /** Its login is the bank's keypad plus a Sécur'Pass approval, which only its tab can run. */
  it("keeps an expired Caisse d'Epargne row with its accounts and routes to its tab", async () => {
    accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
    renderModal()

    const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=caisse-epargne'))
    expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
  })

  it('refreshes the account views when one Caisse d\'Epargne connection completes while another stays failed', async () => {
    // The aggregate status stays FAILED, so only each connection's own answer shows the completion.
    const connection = (id: number, syncStatus: string, completedAt: string | null) => ({
      id, syncStatus, lastSyncCompletedAt: completedAt, isActive: true,
    })
    const stuck = connection(2, 'FAILED', '2026-10-01T10:00:00Z')
    caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'RUNNING' }
    caisseEpargneConnections = [connection(1, 'RUNNING', null), stuck]
    const invalidate = vi.spyOn(QueryClient.prototype, 'invalidateQueries')
    try {
      renderModal()
      await screen.findByText("Caisse d'Epargne")
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      expect(invalidate).not.toHaveBeenCalledWith({ queryKey: ['accounts'] })

      caisseEpargneStatus = { ...caisseEpargneStatus, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' }
      caisseEpargneConnections = [connection(1, 'SUCCESS', '2026-10-02T10:00:00Z'), stuck]

      await waitFor(
        () => expect(invalidate).toHaveBeenCalledWith({ queryKey: ['accounts'] }),
        { timeout: 6_000 },
      )
    } finally {
      invalidate.mockRestore()
    }
  })

  it('still refreshes the account views when the dialog is closed while a connection runs and its sibling stays failed', async () => {
    // The dashboard mounts the modal only while it is open or reports an active sync, so the
    // connection list that shows the completion must be read before the modal can go.
    const connection = (id: number, syncStatus: string, completedAt: string | null) => ({
      id, syncStatus, lastSyncCompletedAt: completedAt, isActive: true,
    })
    const stuck = connection(2, 'FAILED', '2026-10-01T10:00:00Z')
    caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'RUNNING' }
    caisseEpargneConnections = [connection(1, 'RUNNING', null), stuck]
    const client = makeClient()
    function Dashboard() {
      const [open, setOpen] = useState(true)
      const [active, setActive] = useState(false)
      return (
        <QueryClientProvider client={client}>
          <TooltipProvider>
            <button type="button" onClick={() => setOpen(false)}>close dialog</button>
            {(open || active) && (
              <SyncAllModal open={open} onOpenChange={setOpen} onActiveSyncChange={setActive} />
            )}
          </TooltipProvider>
        </QueryClientProvider>
      )
    }
    const invalidate = vi.spyOn(QueryClient.prototype, 'invalidateQueries')
    try {
      render(<Dashboard />)
      await screen.findByText("Caisse d'Epargne")
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      fireEvent.click(screen.getByText('close dialog'))

      // The aggregate leaves RUNNING for FAILED and the list read that follows is slow.
      let release!: () => void
      const read = { promise: new Promise<void>((resolve) => { release = resolve }) }
      const answerOf = apiGet.getMockImplementation()!
      apiGet.mockImplementation((url: string, ...rest: unknown[]) =>
        url === '/caisse-epargne/sessions'
          ? read.promise.then(() => answerOf(url, ...rest))
          : answerOf(url, ...rest),
      )
      caisseEpargneStatus = { ...caisseEpargneStatus, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' }
      caisseEpargneConnections = [connection(1, 'SUCCESS', '2026-10-02T10:00:00Z'), stuck]
      await act(async () => {
        await client.refetchQueries({ queryKey: ['sync', 'caisse-epargne'], predicate: (q) => q.queryKey.length === 2 })
      })
      expect(invalidate).not.toHaveBeenCalledWith({ queryKey: ['accounts'] })

      release()

      await waitFor(() => expect(invalidate).toHaveBeenCalledWith({ queryKey: ['accounts'] }))
    } finally {
      invalidate.mockRestore()
    }
  })

  describe('Caisse d\'Epargne with several connections', () => {
    const connection = (id: number, syncStatus: string, lastSyncError: string | null = null) => ({
      id, syncStatus, lastSyncError, lastSyncCompletedAt: '2026-10-01T10:00:00Z', isActive: true,
    })
    const unreadable = { ...connection(2, 'FAILED', 'INVALID_SESSION_STATE') }

    it('syncs from its row and from Sync all while another connection works next to an unreadable one', async () => {
      accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
      caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INVALID_SESSION_STATE' }
      caisseEpargneConnections = [connection(1, 'SUCCESS'), unreadable]
      apiPost.mockResolvedValue({ data: caisseEpargneStatus })
      renderModal()

      const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      fireEvent.click(await within(row).findByRole('button', { name: /sync\.all\.syncOne/ }))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(navigate).not.toHaveBeenCalled()

      apiPost.mockClear()
      fireEvent.click(screen.getByText('sync.all.syncAll'))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
    })

    const unavailable = connection(3, 'FAILED', 'UPSTREAM_UNAVAILABLE')

    // The aggregate error is the first failed row's, so the row order must not change the routing.
    it.each([
      ['unreadable first', [unreadable, unavailable], 'INVALID_SESSION_STATE'],
      ['unavailable first', [unavailable, unreadable], 'UPSTREAM_UNAVAILABLE'],
    ])('offers Sync, not the login, when one connection is unreadable and another only failed upstream (%s)', async (_order, rows, aggregateError) => {
      accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
      caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'FAILED', lastSyncError: aggregateError }
      caisseEpargneConnections = rows
      apiPost.mockResolvedValue({ data: caisseEpargneStatus })
      renderModal()

      const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      fireEvent.click(await within(row).findByRole('button', { name: /sync\.all\.syncOne/ }))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(navigate).not.toHaveBeenCalled()
    })

    it('offers neither the login nor Sync all\'s exclusion while the connection list is still being read', async () => {
      accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
      caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INVALID_SESSION_STATE' }
      caisseEpargneConnections = [connection(1, 'SUCCESS'), unreadable]
      let release!: () => void
      const gate = new Promise<void>((resolve) => { release = resolve })
      caisseEpargneListAnswer = () => gate.then(() => ({ data: caisseEpargneConnections }))
      apiPost.mockResolvedValue({ data: caisseEpargneStatus })
      renderModal()

      const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      // Neither answer is known yet: no login, and nothing sent for the bank.
      expect(within(row).queryByRole('button', { name: 'sync.all.reconnect' })).not.toBeInTheDocument()
      fireEvent.click(screen.getByText('sync.all.syncAll'))
      await act(async () => {})
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
      expect(navigate).not.toHaveBeenCalled()

      await act(async () => { release() })
      await waitFor(() => expect(within(row).getByRole('button', { name: /sync\.all\.syncOne/ })).toBeEnabled())
      fireEvent.click(within(row).getByRole('button', { name: /sync\.all\.syncOne/ }))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
      expect(navigate).not.toHaveBeenCalled()
    })

    it('offers a retry, not the login, when the connection list could not be read', async () => {
      accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
      caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INVALID_SESSION_STATE' }
      caisseEpargneConnections = [connection(1, 'SUCCESS'), unreadable]
      let failing = true
      caisseEpargneListAnswer = () => failing
        ? Promise.reject(new Error('Network Error'))
        : Promise.resolve({ data: caisseEpargneConnections })
      apiPost.mockResolvedValue({ data: caisseEpargneStatus })
      renderModal()

      const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
      const retry = await within(row).findByRole('button', { name: 'common.retry' })
      expect(within(row).queryByRole('button', { name: 'sync.all.reconnect' })).not.toBeInTheDocument()

      failing = false
      fireEvent.click(retry)
      fireEvent.click(await within(row).findByRole('button', { name: /sync\.all\.syncOne/ }))
      await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/caisse-epargne/sync'))
    })

    it('still routes to the login when the unreadable connection is the only one', async () => {
      accountsFixture = [TR_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
      caisseEpargneStatus = { ...caisseEpargneStatus, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INVALID_SESSION_STATE' }
      caisseEpargneConnections = [unreadable]
      renderModal()

      const row = (await screen.findByText("Caisse d'Epargne")).closest('li') as HTMLElement
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/caisse-epargne/sessions', expect.anything()))
      fireEvent.click(await within(row).findByRole('button', { name: 'sync.all.reconnect' }))
      await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=caisse-epargne'))
      expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
    })
  })

  it('lists and syncs a live Banque Populaire session', async () => {
    banquePopulaireStatus = { ...banquePopulaireStatus, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: banquePopulaireStatus })
    renderModal()

    const row = (await screen.findByText('Banque Populaire')).closest('li') as HTMLElement
    await waitFor(() => expect(within(row).getByRole('button')).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/banque-populaire/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
    expect(navigate).not.toHaveBeenCalled()
  })

  /** Same BPCE keypad plus Sécur'Pass login as Caisse d'Epargne: only its tab can run it. */
  it('keeps an expired Banque Populaire row with its accounts and routes to its tab', async () => {
    accountsFixture = [TR_ACCOUNT, BANQUE_POPULAIRE_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('Banque Populaire')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=banque-populaire'))
    expect(apiPost).not.toHaveBeenCalledWith('/banque-populaire/sync')
  })

  /** One label per `BanquePopulaireRegion.institutionName()`. */
  it.each([
    'Banque Populaire Alsace Lorraine Champagne',
    'Banque Populaire Aquitaine Centre Atlantique',
    'Banque Populaire Auvergne Rhône Alpes',
    'Banque Populaire Bourgogne Franche-Comté',
    'BRED Banque Populaire',
    'Banque Populaire Grand Ouest',
    'Banque Populaire Méditerranée',
    'Banque Populaire du Nord',
    'Banque Populaire Occitane',
    'Banque Populaire Rives de Paris',
    'Banque Populaire du Sud',
    'Banque Populaire Val de France',
  ])('keeps an expired Banque Populaire row for an account labelled %s', async (provider) => {
    accountsFixture = [TR_ACCOUNT, { ...BANQUE_POPULAIRE_ACCOUNT, provider }]
    renderModal()

    const row = (await screen.findByText('Banque Populaire')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
  })

  it.each(['Banque Populaire Rives de Paris', 'Banque Populaire'])(
    'lists no Banque Populaire row for a manual account labelled %s',
    async (provider) => {
      // Picked from the bank catalog or typed: nothing ever connected it.
      accountsFixture = [TR_ACCOUNT, { ...BANQUE_POPULAIRE_ACCOUNT, provider, isManual: true }]
      renderModal()

      await screen.findByText('Trade Republic')
      expect(screen.queryByText('Banque Populaire')).not.toBeInTheDocument()
    },
  )

  it('lists no Banque Populaire row for an account of another bank whose name merely mentions it', async () => {
    accountsFixture = [TR_ACCOUNT, { ...BANQUE_POPULAIRE_ACCOUNT, provider: 'Banque Populaire Imaginaire' }]
    renderModal()

    await screen.findByText('Trade Republic')
    expect(screen.queryByText('Banque Populaire')).not.toBeInTheDocument()
  })

  /** The backend refuses a dead CE session (`SESSION_EXPIRED`), so the batch must skip the row. */
  it("leaves an expired Caisse d'Epargne row out of \"Sync all\"", async () => {
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'IDLE' }
    accountsFixture = [AMUNDI_ACCOUNT, CAISSE_EPARGNE_ACCOUNT]
    apiPost.mockResolvedValue({ data: amundiStatus })
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    await screen.findByText("Caisse d'Epargne")
    const button = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(button)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/caisse-epargne/sync')
    expect(navigate).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })

  it('lists and syncs a live Crédit Mutuel / CIC Épargne Salariale session', async () => {
    cmesStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: cmesStatus })
    renderModal()

    const row = (await screen.findByText('Crédit Mutuel / CIC Épargne Salariale')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/cmes/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  it('includes a live Crédit Mutuel / CIC Épargne Salariale session in "Sync all"', async () => {
    cmesStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: cmesStatus })
    renderModal()

    await screen.findByText('Crédit Mutuel / CIC Épargne Salariale')
    await screen.findByText('Amundi')
    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(syncAll).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(syncAll)
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/cmes/sync'))
    expect(apiPost).toHaveBeenCalledWith('/amundi/sync')
  })

  /** A first sync that expired before importing anything leaves a session but no account. */
  it('keeps an expired Crédit Mutuel / CIC Épargne Salariale session that has no account yet', async () => {
    cmesStatus = { ...AMUNDI_INACTIVE, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED' }
    renderModal()

    const row = (await screen.findByText('Crédit Mutuel / CIC Épargne Salariale')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.reconnect' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=cmes'))
    expect(apiPost).not.toHaveBeenCalledWith('/cmes/sync')
  })

  it('hides Crédit Mutuel / CIC Épargne Salariale with no session and no account', async () => {
    renderModal()

    expect(await screen.findByText('Trade Republic')).toBeInTheDocument()
    expect(screen.queryByText('Crédit Mutuel / CIC Épargne Salariale')).not.toBeInTheDocument()
  })

  /** Its login can need a code by SMS or a confirmation in the app, which only its tab can take. */
  it('keeps an expired Crédit Mutuel / CIC Épargne Salariale row with its accounts and routes to its tab', async () => {
    accountsFixture = [TR_ACCOUNT, CMES_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('Crédit Mutuel / CIC Épargne Salariale')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=cmes'))
    expect(apiPost).not.toHaveBeenCalledWith('/cmes/sync')
  })

  it('lists and syncs a live Natixis Interépargne session', async () => {
    natixisStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: natixisStatus })
    renderModal()

    const row = (await screen.findByText('Natixis Interépargne')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/natixis/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  // The sync request only queues the import, so the row stays busy until the status says it ran.
  it('keeps a row busy while its queued import runs, then frees it on SUCCESS', async () => {
    natixisStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockImplementation(() => Promise.resolve({ data: { ...natixisStatus, syncStatus: 'QUEUED' } }))
    renderModal()

    const row = (await screen.findByText('Natixis Interépargne')).closest('li') as HTMLElement
    const button = within(row).getByRole('button')
    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'))

    natixisStatus = { ...natixisStatus, syncStatus: 'QUEUED' }
    fireEvent.click(button)
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/natixis/sync'))
    await waitFor(() => expect(button).toHaveAttribute('aria-disabled', 'true'))
    expect(button).toHaveAttribute('aria-busy', 'true')

    // Sync all must not queue a second Natixis import while one is in flight.
    apiPost.mockClear()
    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    expect(syncAll).toHaveAttribute('aria-busy', 'true')
    expect(syncAll).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(syncAll)
    await new Promise(resolve => setTimeout(resolve, 50))
    expect(apiPost).not.toHaveBeenCalledWith('/natixis/sync')
    expect(button).toHaveAttribute('aria-disabled', 'true')

    // The hook polls every 1.5 s while QUEUED or RUNNING.
    natixisStatus = { ...natixisStatus, syncStatus: 'RUNNING' }
    await new Promise(resolve => setTimeout(resolve, 1_700))
    expect(button).toHaveAttribute('aria-disabled', 'true')
    expect(button).toHaveAttribute('aria-busy', 'true')

    natixisStatus = { ...natixisStatus, syncStatus: 'SUCCESS', lastSyncCompletedAt: '2026-08-10T08:00:00Z' }
    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'), { timeout: 4_000 })
    expect(button).not.toHaveAttribute('aria-busy', 'true')
  }, 15_000)

  it('lists and syncs a live CIC / Crédit Mutuel (livrets) session', async () => {
    cicStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: cicStatus })
    renderModal()

    const row = (await screen.findByText('CIC / Crédit Mutuel (livrets)')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/cic/sync'))
    expect(navigate).not.toHaveBeenCalled()
  })

  it('keeps an expired CIC session without accounts and reconnects with stored credentials', async () => {
    cicStatus = { ...AMUNDI_INACTIVE, syncStatus: 'FAILED', lastSyncError: 'SESSION_EXPIRED', canReconnect: true }
    renderModal()

    const title = await screen.findByText('CIC / Crédit Mutuel (livrets)')
    const row = title.closest('li')
    if (!(row instanceof HTMLElement)) throw new Error('Missing CIC connection card')
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.reconnect' }))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=cic&reconnect=1'))
    expect(apiPost).not.toHaveBeenCalledWith('/cic/sync')
  })

  it('hides CIC with no stored session and no account', async () => {
    renderModal()

    expect(await screen.findByText('Trade Republic')).toBeInTheDocument()
    expect(screen.queryByText('CIC / Crédit Mutuel (livrets)')).not.toBeInTheDocument()
  })

  /** CIC asks for a confirmation in its app at least once a day, which only its tab can wait for. */
  it('keeps an expired CIC / Crédit Mutuel (livrets) row with its accounts and routes to its tab', async () => {
    accountsFixture = [TR_ACCOUNT, CIC_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('CIC / Crédit Mutuel (livrets)')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=cic'))
    expect(apiPost).not.toHaveBeenCalledWith('/cic/sync')
  })

  /** Stored credentials only need the phone confirmation, so the tab starts the reconnect itself. */
  it('asks the CIC tab to reconnect at once when credentials are stored', async () => {
    cicStatus = { ...AMUNDI_INACTIVE, canReconnect: true }
    accountsFixture = [TR_ACCOUNT, CIC_ACCOUNT]
    renderModal()

    const row = (await screen.findByText('CIC / Crédit Mutuel (livrets)')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=cic&reconnect=1'))
  })

  it('reports a failed American Express run on a live session', async () => {
    amexStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'FAILED', lastSyncError: 'INTERNAL_ERROR' }
    renderModal()

    const row = (await screen.findByText('American Express')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.connectionStatus.FAILED')).toBeInTheDocument()
  })

  it('hides American Express with no session and no card', async () => {
    renderModal()

    expect(await screen.findByText('Trade Republic')).toBeInTheDocument()
    expect(screen.queryByText('American Express')).not.toBeInTheDocument()
  })

  it('lists and syncs a live Sofidy session', async () => {
    sofidyStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'SUCCESS' }
    apiPost.mockResolvedValue({ data: sofidyStatus })
    renderModal()

    const row = (await screen.findByText('Sofidy')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/sofidy/sync'))
  })

  it('hides CORUM and Sofidy when their sessions are inactive and no SCPI account is theirs', async () => {
    accountsFixture = [TR_ACCOUNT, { ...SCPI_ACCOUNT, provider: null }]
    renderModal()

    expect(await screen.findByText('Trade Republic')).toBeInTheDocument()
    expect(screen.queryByText('CORUM')).not.toBeInTheDocument()
    expect(screen.queryByText('Sofidy')).not.toBeInTheDocument()
  })

  it('lists CORUM when its session is live', async () => {
    corumStatus = { ...AMUNDI_INACTIVE, isActive: true }
    renderModal()

    expect(await screen.findByText('CORUM')).toBeInTheDocument()
  })

  /**
   * An expired SCPI session must stay listed and route to its tab, like every other session
   * connector: the reconciler stamps `provider` on the accounts it creates.
   */
  it.each([
    ['CORUM', 'corum'],
    ['Sofidy', 'sofidy'],
  ])('keeps an expired %s row with a reconnect action when it created an account', async (provider, tab) => {
    accountsFixture = [TR_ACCOUNT, { ...SCPI_ACCOUNT, provider }]
    renderModal()

    const row = (await screen.findByText(provider)).closest('li') as HTMLElement
    expect(within(row).getByText('sync.all.sessionExpired')).toBeInTheDocument()
    fireEvent.click(within(row).getByRole('button'))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith(`/sync?tab=${tab}`))
    expect(apiPost).not.toHaveBeenCalledWith(`/${tab}/sync`)
  })

  /** A manual SCPI the sync adopted keeps the provider the user typed; its fund code links it. */
  it.each([
    ['CORUM', 'corumFundCode'],
    ['Sofidy', 'sofidyFundCode'],
  ])('keeps an expired %s row for an adopted SCPI account', async (provider, fundCodeKey) => {
    accountsFixture = [TR_ACCOUNT, {
      ...SCPI_ACCOUNT, provider: 'Mon conseiller',
      scpi: { ...SCPI_ACCOUNT.scpi, [fundCodeKey]: 'F1' },
    }]
    renderModal()

    expect(await screen.findByText(provider)).toBeInTheDocument()
  })
})

describe('SyncAllModal exchange sync', () => {
  it('translates the region mismatch on the OKX row', async () => {
    mockStatusEndpoints([{ id: 7, exchangeType: 'OKX', status: 'CONNECTED', region: 'EEA' }])
    apiPost.mockReset().mockRejectedValueOnce({
      response: { status: 422, data: { code: 'OKX_REGION_MISMATCH', detail: 'Synthetic upstream diagnostic' } },
    })
    renderModal()

    const row = (await screen.findByText('OKX')).closest<HTMLElement>('li')!
    fireEvent.click(within(row).getByRole('button'))

    expect(await within(row).findByText('sync.exchanges.okxRegionMismatch')).toBeInTheDocument()
    expect(apiPost.mock.calls[0][0]).toBe('/crypto/exchange/7/sync')
  })
})

/**
 * #207: "Sync all" used to reach Revolut's navigate('/sync?tab=revolut') for a stored
 * session, closing the modal mid-batch. Revolut now syncs in place; only its own row button
 * (without an active Desktop session) opens the tab.
 */
describe('SyncAllModal Revolut and "Sync all"', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    navigate.mockReset()
    resetFixtures()
    // A second batch-syncable row next to Revolut.
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'IDLE' }
    accountsFixture = [TR_ACCOUNT, AMUNDI_ACCOUNT, REVOLUT_ACCOUNT]
    mockStatusEndpoints()
    apiPost.mockImplementation((url: string) => {
      if (url === '/revolut/sync') return Promise.resolve({ data: REVOLUT_RUNNING })
      if (url === '/revolut/sync/confirm') return Promise.resolve({ data: undefined })
      return Promise.resolve({ data: amundiStatus })
    })
  })

  async function clickSyncAll(onOpenChange: (open: boolean) => void) {
    renderModal(onOpenChange)
    await screen.findByText('Revolut')
    const button = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(button)
  }

  it('never navigates nor closes the modal when Revolut has a connected Desktop session', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    const onOpenChange = vi.fn()

    await clickSyncAll(onOpenChange)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync'))
    expect(navigate).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })

  it('never navigates nor closes the modal when Revolut has no session', async () => {
    revolutStatus = REVOLUT_DISCONNECTED
    const onOpenChange = vi.fn()

    await clickSyncAll(onOpenChange)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')
    expect(navigate).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })

  it('still opens the Revolut tab from the row button when there is no session', async () => {
    revolutStatus = REVOLUT_DISCONNECTED
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.openRevolut' }))

    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=revolut'))
    expect(onOpenChange).toHaveBeenCalledWith(false)
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')
  })

  it('sends a connected remote-browser Revolut row to its tab and leaves it out of "Sync all"', async () => {
    revolutStatus = REVOLUT_REMOTE_CONNECTED
    const onOpenChange = vi.fn()

    await clickSyncAll(onOpenChange)
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.openRevolut' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=revolut'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')
  })

  it('syncs a connected Desktop Revolut session in place: discover then auto-confirm everything', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync'))
    // The poll reports the finished job; voluntary=false so accounts the user deleted stay deleted.
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync/confirm', {
      selectedExternalIds: ['acc-1', 'acc-2'],
      voluntary: false,
    }))
    expect(navigate).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalled()
  })

  it('confirms accounts when discovery finishes before the start request returns', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    const immediateSuccess = { ...REVOLUT_DONE }
    apiPost.mockImplementation((url: string) => {
      if (url === '/revolut/sync') return Promise.resolve({ data: immediateSuccess })
      if (url === '/revolut/sync/confirm') return Promise.resolve({ data: undefined })
      return Promise.resolve({ data: amundiStatus })
    })
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync/confirm', {
      selectedExternalIds: ['acc-1', 'acc-2'],
      voluntary: false,
    }))
  })

  it('notifies onActiveSyncChange while Revolut discovery runs and still confirms after the dialog closes', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    const onActiveSyncChange = vi.fn()
    let finishDiscovery!: () => void
    const defaultGet = apiGet.getMockImplementation()!
    apiGet.mockImplementation((url: string) =>
      url === '/revolut/sync/progress'
        ? new Promise((resolve) => { finishDiscovery = () => resolve({ data: REVOLUT_DONE }) })
        : defaultGet(url),
    )

    const { rerender } = renderModal(vi.fn(), onActiveSyncChange)
    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))
    await waitFor(() => expect(onActiveSyncChange).toHaveBeenCalledWith(true))

    rerender(<SyncAllModal open={false} onOpenChange={vi.fn()} onActiveSyncChange={onActiveSyncChange} />)
    await waitFor(() => expect(finishDiscovery).toBeDefined())
    finishDiscovery()

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync/confirm', {
      selectedExternalIds: ['acc-1', 'acc-2'], voluntary: false,
    }))
    await waitFor(() => expect(onActiveSyncChange).toHaveBeenLastCalledWith(false))
  })

  it('shows an immediate discovery error without confirming accounts', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    apiPost.mockImplementation((url: string) => {
      if (url === '/revolut/sync') {
        return Promise.resolve({ data: { ...REVOLUT_DONE, error: 'REVOLUT_LOGIN_FAILED', discovered: [] } })
      }
      if (url === '/revolut/sync/confirm') return Promise.resolve({ data: undefined })
      return Promise.resolve({ data: amundiStatus })
    })
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    expect(await within(row).findByText('REVOLUT_LOGIN_FAILED')).toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync/confirm', expect.anything())
    await waitFor(() =>
      expect(apiGet.mock.calls.filter(([url]) => url === '/revolut/status')).toHaveLength(2))
  })

  it('clears the spinner and refreshes Revolut status when starting discovery fails', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    apiPost.mockImplementation((url: string) => {
      if (url === '/revolut/sync') return Promise.reject(new Error('offline'))
      return Promise.resolve({ data: amundiStatus })
    })
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    const button = within(row).getByRole('button')
    fireEvent.click(button)

    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'))
    await waitFor(() =>
      expect(apiGet.mock.calls.filter(([url]) => url === '/revolut/status')).toHaveLength(2))
  })

  it('finishes an immediate discovery with no accounts without confirming', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    apiPost.mockImplementation((url: string) => {
      if (url === '/revolut/sync') {
        return Promise.resolve({ data: { ...REVOLUT_DONE, discovered: [] } })
      }
      if (url === '/revolut/sync/confirm') return Promise.resolve({ data: undefined })
      return Promise.resolve({ data: amundiStatus })
    })
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    const button = within(row).getByRole('button')
    fireEvent.click(button)

    await waitFor(() => expect(button).not.toHaveAttribute('aria-disabled'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync/confirm', expect.anything())
  })

  it('shows a translated captcha message on the Revolut row, never the approval countdown', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    revolutProgress = {
      ...REVOLUT_DONE, phase: 'LOGGING_IN', discovered: [],
      error: 'English sentence', errorCode: 'HUMAN_VERIFICATION_REQUIRED',
    }
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    expect(await within(row).findByText('sync.revolut.errors.humanVerificationRequired')).toBeInTheDocument()
    expect(within(row).queryByText('English sentence')).not.toBeInTheDocument()
    expect(within(row).queryByText(/awaitingApproval/)).not.toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync/confirm', expect.anything())
  })

  it('shows the discovery error on the Revolut row and skips the confirm', async () => {
    revolutStatus = REVOLUT_DESKTOP_CONNECTED
    revolutProgress = { ...REVOLUT_DONE, error: 'REVOLUT_LOGIN_FAILED', discovered: [] }
    renderModal()

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.syncOne' }))

    expect(await within(row).findByText('REVOLUT_LOGIN_FAILED')).toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync/confirm', expect.anything())
    expect(navigate).not.toHaveBeenCalled()
  })

  it('treats a connected Desktop WebView Revolut session as ready and syncs it with "Sync all"', async () => {
    revolutStatus = {
      connected: true,
      lastSyncedAt: '2026-11-21T12:00:00Z',
      webviewLoginSupported: true,
    }
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    // Ready: no badge, and the row syncs in place.
    expect(within(row).queryByText('sync.revolut.notConnected')).not.toBeInTheDocument()
    expect(within(row).getByRole('button', { name: 'sync.all.syncOne' })).toBeInTheDocument()
    expect(within(row).queryByRole('button', { name: 'sync.all.whyManual' })).toBeNull()

    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(syncAll).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(syncAll)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/revolut/sync/confirm', {
      selectedExternalIds: ['acc-1', 'acc-2'],
      voluntary: false,
    }))
    expect(navigate).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
  })

  it('shows Revolut as not connected without credentials tooltip on Desktop after Forget', async () => {
    revolutStatus = {
      connected: false,
      lastSyncedAt: null,
      webviewLoginSupported: true,
    }
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.revolut.notConnected')).toBeInTheDocument()
    expect(within(row).queryByText('sync.connectionStatus.active')).not.toBeInTheDocument()
    expect(within(row).queryByRole('button', { name: 'sync.all.whyManual' })).toBeNull()

    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(syncAll).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(syncAll)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')

    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.openRevolut' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=revolut'))
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })

  it('keeps server-mode Revolut not ready with the manual tooltip even when connected is true without webviewLoginSupported', async () => {
    revolutStatus = { connected: true, lastSyncedAt: '2026-08-10T08:00:00Z' }
    const onOpenChange = vi.fn()
    renderModal(onOpenChange)

    const row = (await screen.findByText('Revolut')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.revolut.notConnected')).toBeInTheDocument()
    expect(within(row).queryByRole('button', { name: 'sync.all.whyManual' })).not.toBeNull()

    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(syncAll).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(syncAll)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/revolut/sync')

    fireEvent.click(within(row).getByRole('button', { name: 'sync.all.openRevolut' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/sync?tab=revolut'))
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('SyncAllModal Enable Banking NO_ACCOUNTS', () => {
  const NO_ACCOUNTS_BANK = {
    id: 11,
    institutionId: 'TestBank::FR::personal',
    institutionName: 'Test Bank',
    status: 'FAILED',
    errorCode: 'ENABLE_BANKING_NO_ACCOUNTS',
    lastSyncedAt: null,
  }

  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    navigate.mockReset()
    resetFixtures()
    accountsFixture = []
    mockStatusEndpoints()
  })

  it('explains restricted mode to the administrator who set Enable Banking up', async () => {
    useAuthStore.getState().login({ username: 'admin', role: 'ADMIN', memberId: 1, displayName: 'Admin' })
    try {
      banksFixture = [NO_ACCOUNTS_BANK]
      renderModal()
      const row = (await screen.findByText('Test Bank')).closest('li') as HTMLElement
      expect(within(row).getByText('sync.banks.noAccountsError')).toBeInTheDocument()
      expect(within(row).queryByText('sync.banks.noAccountsShort')).not.toBeInTheDocument()
    } finally {
      useAuthStore.getState().logout()
    }
  })

  it('renders NO_ACCOUNTS with Reconnect only and excludes it from "Sync all"', async () => {
    banksFixture = [NO_ACCOUNTS_BANK]
    renderModal()

    const row = (await screen.findByText('Test Bank')).closest('li') as HTMLElement
    expect(within(row).getByText('sync.connectionStatus.NO_ACCOUNTS')).toBeInTheDocument()
    expect(within(row).getAllByText('sync.banks.noAccountsShort')).toHaveLength(1)

    const buttons = within(row).getAllByRole('button')
    expect(buttons).toHaveLength(1)
    expect(within(row).getByRole('button', { name: 'sync.banks.reconnect' })).toBeInTheDocument()

    await waitFor(() =>
      expect(screen.getByRole('button', { name: /sync\.all\.syncAll/ })).toHaveAttribute('aria-disabled', 'true'))
  })

  it('skips a NO_ACCOUNTS bank row during "Sync all" while syncing active rows', async () => {
    banksFixture = [NO_ACCOUNTS_BANK]
    amundiStatus = { ...AMUNDI_INACTIVE, isActive: true, syncStatus: 'IDLE' }
    apiPost.mockResolvedValue({ data: amundiStatus })
    renderModal()

    await screen.findByText('Test Bank')
    await screen.findByText('Amundi')
    const syncAll = screen.getByRole('button', { name: /sync\.all\.syncAll/ })
    await waitFor(() => expect(syncAll).not.toHaveAttribute('aria-disabled'))
    fireEvent.click(syncAll)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amundi/sync'))
    expect(apiPost).not.toHaveBeenCalledWith('/sync/11/retry')
  })

  it('does not duplicate the no-accounts message when a retry transitions a FAILED row to NO_ACCOUNTS', async () => {
    banksFixture = [{ ...NO_ACCOUNTS_BANK, errorCode: null }]
    apiPost.mockImplementation((url: string) => {
      if (url === '/sync/11/retry') {
        banksFixture = [NO_ACCOUNTS_BANK]
        return Promise.reject({
          response: {
            status: 422,
            data: { code: 'ENABLE_BANKING_NO_ACCOUNTS', detail: 'raw backend message' },
          },
        })
      }
      return Promise.reject(new Error(`Unexpected POST ${url}`))
    })
    renderModal()

    const row = (await screen.findByText('Test Bank')).closest('li') as HTMLElement
    const retryButton = within(row).getByRole('button', { name: 'sync.all.syncOne' })
    fireEvent.click(retryButton)

    expect(await within(row).findByText('sync.connectionStatus.NO_ACCOUNTS')).toBeInTheDocument()
    expect(within(row).getAllByText('sync.banks.noAccountsShort')).toHaveLength(1)
  })

  it('clears a prior row error when Reconnect succeeds', async () => {
    banksFixture = [{ ...NO_ACCOUNTS_BANK, errorCode: null }]
    apiPost.mockImplementation((url: string) => {
      if (url === '/sync/11/retry') {
        return Promise.reject({ response: { status: 500, data: {} } })
      }
      if (url === '/sync/11/reconnect') {
        return Promise.resolve({ data: { requisitionId: 'auth-2', authLink: '' } })
      }
      return Promise.reject(new Error(`Unexpected POST ${url}`))
    })
    renderModal()

    const row = (await screen.findByText('Test Bank')).closest('li') as HTMLElement
    const retryButton = within(row).getByRole('button', { name: 'sync.all.syncOne' })
    fireEvent.click(retryButton)

    expect(await within(row).findByText('common.errors.serverError')).toBeInTheDocument()

    fireEvent.click(within(row).getByRole('button', { name: 'sync.banks.reconnect' }))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/sync/11/reconnect'))
    await waitFor(() =>
      expect(within(row).queryByText('common.errors.serverError')).not.toBeInTheDocument())
  })

  it('blocks a non-HTTP authLink returned on Reconnect and shows a row error', async () => {
    const originalLocation = window.location
    let assignedHref: string | null = null
    Object.defineProperty(window, 'location', {
      configurable: true, writable: true,
      value: { ...originalLocation, get href() { return assignedHref ?? 'http://localhost/' }, set href(v: string) { assignedHref = v } },
    })
    try {
      banksFixture = [{ ...NO_ACCOUNTS_BANK, errorCode: null }]
      apiPost.mockImplementation((url: string) => url === '/sync/11/reconnect'
        ? Promise.resolve({ data: { requisitionId: 'auth-2', authLink: 'javascript:alert(1)' } })
        : Promise.reject(new Error(`Unexpected POST ${url}`)))
      renderModal()
      const row = (await screen.findByText('Test Bank')).closest('li') as HTMLElement
      fireEvent.click(within(row).getByRole('button', { name: 'sync.banks.reconnect' }))
      expect(await within(row).findByText('sync.banks.initiateError')).toBeInTheDocument()
      expect(assignedHref).toBeNull()
    } finally {
      Object.defineProperty(window, 'location', { configurable: true, writable: true, value: originalLocation })
    }
  })
})
