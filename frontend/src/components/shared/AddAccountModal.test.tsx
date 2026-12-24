import '@testing-library/jest-dom/vitest'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { useState } from 'react'
import { toast } from 'sonner'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import type { FinaryAccountMapping, FinaryPreviewResponse } from '@/types/api'

const { translate } = vi.hoisted(() => ({
  translate: { current: (key: string) => key },
}))

function lookupEn(key: string): string {
  let cur: unknown = en
  for (const part of key.split('.')) {
    if (cur && typeof cur === 'object' && part in (cur as Record<string, unknown>)) {
      cur = (cur as Record<string, unknown>)[part]
    } else {
      return key
    }
  }
  return typeof cur === 'string' ? cur : key
}

const enMoney = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('en') })

const { createAccount, updateDebtMetadata } = vi.hoisted(() => ({
  createAccount: vi.fn(),
  updateDebtMetadata: vi.fn(),
}))

const { initiateTrAuth, completeTrAuth, addCryptoExchange } = vi.hoisted(() => ({
  initiateTrAuth: vi.fn(),
  completeTrAuth: vi.fn(),
  addCryptoExchange: vi.fn(),
}))

/** Mutable so each test can seed the institution list the BankWizard renders. */
const { institutionSearch } = vi.hoisted(() => ({
  institutionSearch: {
    current: { data: undefined as unknown, isError: false, isLoading: false, error: null },
  },
}))

const { finaryStatus, previewFinaryApi, importFinary, executeFinaryApiSync } = vi.hoisted(() => ({
  finaryStatus: { current: { data: { connected: false } } as { data: { connected: boolean } } },
  previewFinaryApi: vi.fn(),
  importFinary: vi.fn(),
  executeFinaryApiSync: vi.fn(),
}))

/**
 * The account list the dialog reads. A mocked connector adds its account here before it reports
 * success, as a real one has stored its accounts by then.
 */
const { accounts, connectorAdds, refetchAccounts, toggleVisibility, initiateBankSync, connect } = vi.hoisted(() => {
  const accounts = { current: [] as Array<{ id: number; name: string; type: string; currency: string; currentBalance: number; hidden: boolean }> }
  // Off for a connector still importing when it reports success: nothing new in the list yet.
  const connectorAdds = { current: true }
  return {
    accounts,
    connectorAdds,
    refetchAccounts: vi.fn(),
    toggleVisibility: vi.fn(),
    initiateBankSync: vi.fn(),
    connect: (name: string, onConnected?: () => void) => {
      if (connectorAdds.current) {
        accounts.current = [
          ...accounts.current,
          { id: 900 + accounts.current.length, name: `${name} account`, type: 'CHECKING', currency: 'EUR', currentBalance: 10, hidden: false },
        ]
      }
      onConnected?.()
    },
  }
})

const { desktopUnavailable, navigate } = vi.hoisted(() => ({
  desktopUnavailable: vi.fn<(key: string) => boolean>(() => false),
  navigate: vi.fn(),
}))

vi.mock('react-router', async (orig) => ({
  ...(await orig<typeof import('react-router')>()),
  useNavigate: () => navigate,
}))

vi.mock('@/features/desktop/hooks', () => ({
  useDesktopUnavailable: () => desktopUnavailable,
}))

vi.mock('@/features/accounts/hooks', () => ({
  useCreateAccount: () => ({ mutateAsync: createAccount, isPending: false }),
  useUpdateDebtMetadata: () => ({ mutateAsync: updateDebtMetadata, isPending: false }),
  useAllAccounts: () => ({ data: accounts.current, refetch: refetchAccounts }),
  useToggleAccountVisibility: () => ({ mutate: toggleVisibility, isPending: false }),
}))

vi.mock('@/features/sync/hooks', () => ({
  useSearchInstitutions: () => institutionSearch.current,
  useBankCountries: () => ({ data: undefined }),
  useInitiateBankSync: () => ({ mutate: initiateBankSync, isPending: false }),
  useInitiateTrAuth: () => ({ mutate: initiateTrAuth, isPending: false }),
  useReconnectTrAuth: () => ({ mutate: vi.fn(), isPending: false }),
  useCompleteTrAuth: () => ({ mutate: completeTrAuth, isPending: false }),
  useLostTrConfirmation: () => vi.fn(),
  useAddCryptoExchange: () => ({ mutate: addCryptoExchange, isPending: false }),
  useAddCryptoWallet: () => ({ mutate: vi.fn(), isPending: false }),
  useFinaryConnectionStatus: () => finaryStatus.current,
  useFinaryLogin: () => ({ mutate: vi.fn(), isPending: false }),
  usePreviewFinaryFile: () => ({ mutate: vi.fn(), isPending: false }),
  usePreviewFinaryApi: () => ({ mutate: previewFinaryApi, isPending: false }),
  useImportFinary: () => ({ mutate: importFinary, isPending: false }),
  useExecuteFinaryApiSync: () => ({ mutate: executeFinaryApiSync, isPending: false }),
  useCheckFinaryTotp: () => ({ mutate: vi.fn(), isPending: false }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => translate.current(key),
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

vi.mock('@/components/sync/BourseDirectPanel', () => ({
  BourseDirectPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('bourse-direct', onConnected)}>bourse-direct-wizard</button>
  ),
}))

vi.mock('@/components/sync/AmundiPanel', () => ({
  AmundiPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('amundi', onConnected)}>amundi-wizard</button>
  ),
}))

vi.mock('@/components/sync/CaisseEpargnePanel', () => ({
  CaisseEpargnePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('caisse-epargne', onConnected)}>caisse-epargne-wizard</button>
  ),
}))

vi.mock('@/components/sync/BanquePopulairePanel', () => ({
  BanquePopulairePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('banque-populaire', onConnected)}>banque-populaire-wizard</button>
  ),
}))

vi.mock('@/components/sync/IbkrPanel', () => ({
  IbkrPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('ibkr', onConnected)}>ibkr-wizard</button>
  ),
}))

vi.mock('@/components/sync/SimplefinPanel', () => ({
  SimplefinPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('simplefin', onConnected)}>simplefin-wizard</button>
  ),
}))

vi.mock('@/components/sync/WisePanel', () => ({
  WisePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('wise', onConnected)}>wise-wizard</button>
  ),
}))

vi.mock('@/components/sync/YomoniPanel', () => ({
  YomoniPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('yomoni', onConnected)}>yomoni-wizard</button>
  ),
}))

vi.mock('@/components/sync/AmexPanel', () => ({
  AmexPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('amex', onConnected)}>amex-wizard</button>
  ),
}))

vi.mock('@/components/sync/CorumPanel', () => ({
  CorumPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('corum', onConnected)}>corum-wizard</button>
  ),
}))

vi.mock('@/components/sync/SofidyPanel', () => ({
  SofidyPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={() => connect('sofidy', onConnected)}>sofidy-wizard</button>
  ),
}))

vi.stubGlobal('ResizeObserver', class {
  observe() {}
  unobserve() {}
  disconnect() {}
})
Object.defineProperty(document, 'elementFromPoint', {
  configurable: true,
  value: vi.fn(() => document.body),
})

const { AddAccountModal } = await import('./AddAccountModal')

/**
 * A source row is an Astryx list item: one button named by its label, followed by its
 * description for the ways that are not a connection. A browser puts a space between the two
 * (their wrappers are blocks); jsdom has no stylesheet and runs them together.
 */
function sourceRow(labelKey: string) {
  return screen.getByRole('button', { name: (name) => name.startsWith(labelKey) })
}

function pickSource(labelKey: string) {
  fireEvent.click(sourceRow(labelKey))
}

/** The step the dialog's stepper marks as current. */
function currentStep() {
  return document.querySelector('[aria-current="step"]')
}

// jsdom has no matchMedia. The dialog asks it whether the pointer is coarse (a phone) before it
// focuses the search; Astryx's controls also listen to it, hence the listener methods.
function pointer(kind: 'fine' | 'coarse') {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: kind === 'coarse' && query.includes('coarse'),
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
}

beforeEach(() => {
  pointer('fine')
  accounts.current = [
    { id: 1, name: 'Existing account', type: 'CHECKING', currency: 'EUR', currentBalance: 5, hidden: false },
  ]
  refetchAccounts.mockReset()
  toggleVisibility.mockReset()
  initiateBankSync.mockReset()
})

function renderTradeRepublicWizard() {
  render(<AddAccountModal open onOpenChange={vi.fn()} />)
  pickSource('sync.tr.title')
}

function fillPhoneAndPin() {
  fireEvent.change(screen.getByLabelText('sync.tr.phone'), {
    target: { value: '+33612345678' },
  })
  fireEvent.change(screen.getByLabelText('sync.tr.pin'), { target: { value: '1234' } })
}

describe('AddAccountModal Trade Republic wizard', () => {
  beforeEach(() => {
    // A timer the wizard leaves behind (a field's focus or the app-confirmation
    // countdown) can fire after jsdom is torn down, throwing "window is not
    // defined" as an unhandled error that fails the whole vitest run. Fake
    // timers keep it under the test's control so afterEach drops it first.
    vi.useFakeTimers({ shouldAdvanceTime: true })
    createAccount.mockReset()
    updateDebtMetadata.mockReset()
    initiateTrAuth.mockReset()
    completeTrAuth.mockReset()
  })

  afterEach(() => {
    vi.clearAllTimers()
    vi.useRealTimers()
  })

  it('keeps the credentials form visible when initiation fails', async () => {
    initiateTrAuth.mockImplementation((_params, options: { onError: (error: unknown) => void }) => {
      options.onError({ response: { status: 500, data: { detail: 'PIN_INVALID' } } })
    })

    renderTradeRepublicWizard()
    fillPhoneAndPin()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.errors.invalidPin')).toBeInTheDocument()
    expect(screen.getByLabelText('sync.tr.phone')).toBeInTheDocument()
    expect(screen.queryByText('sync.tr.tan')).not.toBeInTheDocument()
    expect(completeTrAuth).not.toHaveBeenCalled()
  })

  it('moves focus to the TAN input once the PIN is accepted', async () => {
    initiateTrAuth.mockImplementation((_params, options: { onSuccess: (data: { processId: string; flow: string; countdownInSeconds: number }) => void }) => {
      options.onSuccess({ processId: 'process-123', flow: 'otp', countdownInSeconds: 120 })
    })

    renderTradeRepublicWizard()
    fillPhoneAndPin()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    const tanInput = await screen.findByLabelText('sync.tr.tan')
    await waitFor(() => expect(tanInput).toHaveFocus())
  })

  it('keeps the TAN form visible when completion fails', async () => {
    initiateTrAuth.mockImplementation((_params, options: { onSuccess: (data: { processId: string; flow: string; countdownInSeconds: number }) => void }) => {
      options.onSuccess({ processId: 'process-123', flow: 'otp', countdownInSeconds: 120 })
    })
    completeTrAuth.mockImplementation((_params, options: { onError: (error: unknown) => void }) => {
      options.onError({ response: { status: 500, data: { detail: 'VALIDATION_CODE_INVALID' } } })
    })

    renderTradeRepublicWizard()
    fillPhoneAndPin()
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    const tanInput = await screen.findByLabelText('sync.tr.tan')
    fireEvent.change(tanInput, { target: { value: '9876' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.tr.connect' }))

    expect(await screen.findByText('sync.tr.errors.invalidTan')).toBeInTheDocument()
    expect(screen.getByText('sync.tr.tan')).toBeInTheDocument()
    await waitFor(() => expect(tanInput).toHaveValue(''))
    expect(completeTrAuth).toHaveBeenCalledWith(
      { processId: 'process-123', tan: '9876' },
      expect.any(Object),
    )
  })
})

describe('AddAccountModal exchange wizard', () => {
  beforeEach(() => {
    addCryptoExchange.mockReset()
  })

  function openExchangeWizard() {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.exchanges.title')
  }

  const exchangeTrigger = () => screen.getByRole('combobox', { name: /^sync\.exchanges\.type/ })

  it('asks Meria for an API key only, and posts no secret', async () => {
    // The backend rejects a stray secret for a single-key exchange with a 400, so hiding the
    // field is what keeps that error unreachable.
    openExchangeWizard()
    await chooseSelectorOption(exchangeTrigger, 'Bitvavo')
    const key = screen.getByLabelText('sync.exchanges.apiKey')
    fireEvent.change(key, { target: { value: 'bitvavo-key' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    await chooseSelectorOption(exchangeTrigger, 'Meria')
    expect(key).toHaveValue('')
    fireEvent.change(key, { target: { value: 'k' } })

    expect(screen.queryByLabelText('sync.exchanges.apiSecret')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(addCryptoExchange).toHaveBeenCalledWith(
      { type: 'MERIA', apiKey: 'k', apiSecret: undefined },
      expect.any(Object),
    )
  })

  it.each(['Binance', 'Bitvavo', 'Kraken'])('sends both credentials for %s', async (name) => {
    openExchangeWizard()
    if (name !== 'Binance') await chooseSelectorOption(exchangeTrigger, name)

    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'k' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(addCryptoExchange).toHaveBeenCalledWith(
      { type: name.toUpperCase(), apiKey: 'k', apiSecret: 's' },
      expect.any(Object),
    )
  })
})

describe('AddAccountModal bank wizard', () => {
  function openBankWizardWith(institutions: unknown[]) {
    institutionSearch.current = { data: institutions, isError: false, isLoading: false, error: null }
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.banks.title')
    // The list only renders past the 2-character search gate.
    fireEvent.change(screen.getByPlaceholderText('sync.banks.searchPlaceholder'), {
      target: { value: 'swan' },
    })
  }

  afterEach(() => {
    institutionSearch.current = { data: undefined, isError: false, isLoading: false, error: null }
  })

  /** Swan and other BaaS providers are business-only; the row says so before the OAuth redirect. */
  it('says a business-only institution serves business accounts', () => {
    openBankWizardWith([
      { id: 'Swan::FR::business', name: 'Swan', bic: 'SWNBFR22', logoUrl: null, country: 'FR', psuType: 'business' },
    ])

    expect(screen.getByText('Swan')).toBeInTheDocument()
    expect(screen.getByText('sync.banks.proDescription')).toBeInTheDocument()
  })

  it('leaves a retail institution unmarked', () => {
    openBankWizardWith([
      {
        id: 'BNP Paribas::FR::personal',
        name: 'BNP Paribas',
        bic: 'BNPAFRPP',
        logoUrl: null,
        country: 'FR',
        psuType: 'personal',
      },
    ])

    expect(screen.getByText('BNP Paribas')).toBeInTheDocument()
    expect(screen.queryByText('sync.banks.proDescription')).not.toBeInTheDocument()
  })

  /**
   * resolvePsuType falls through to the provider's own first value when it offers
   * neither personal nor business, and a requisition written before PSU types were
   * modelled carries none at all. The mark claims a specific thing about a bank --
   * an unrecognised value is not evidence for it, so it stays off.
   */
  it('leaves an institution with an unknown PSU type unmarked', () => {
    openBankWizardWith([
      { id: 'Swan::FR::corporate', name: 'Swan', bic: 'SWNBFR22', logoUrl: null, country: 'FR', psuType: 'corporate' },
    ])

    expect(screen.getByText('Swan')).toBeInTheDocument()
    expect(screen.queryByText('sync.banks.proDescription')).not.toBeInTheDocument()
  })

  it('shows where the bank leads, and asks it for a link only on Continue', () => {
    openBankWizardWith([
      { id: 'Swan::FR::personal', name: 'Swan', bic: 'SWNBFR22', logoUrl: null, country: 'FR', psuType: 'personal' },
    ])
    expect(currentStep()).toHaveTextContent('addAccount.steps.source')

    fireEvent.click(screen.getByRole('button', { name: 'Swan' }))

    expect(screen.getByText('addAccount.authorize.title')).toBeInTheDocument()
    expect(currentStep()).toHaveTextContent('addAccount.steps.connect')
    expect(initiateBankSync).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'addAccount.authorize.continue' }))

    expect(initiateBankSync).toHaveBeenCalledWith(
      { institutionId: 'Swan::FR::personal', institutionName: 'Swan' },
      expect.any(Object),
    )
  })
})

describe('AddAccountModal Finary wizard', () => {
  const suggested: FinaryAccountMapping[] = [
    { finaryId: 'w1', finaryName: 'Ledger', finaryCategory: 'cryptos', action: 'MAP_EXISTING', targetAccountId: 10 },
  ]

  function preview(autoMapped: boolean): FinaryPreviewResponse {
    return {
      accounts: [
        {
          finaryId: 'w1',
          finaryName: 'Ledger',
          finaryInstitution: 'Ledger',
          finaryCategory: 'cryptos',
          suggestedType: 'CRYPTO',
          currentBalance: 1234.5,
          nativeCurrency: 'USD',
          transactionCount: 0,
        },
        {
          finaryId: 'c1',
          finaryName: 'Compte courant',
          finaryInstitution: 'LBP',
          finaryCategory: 'checkings',
          suggestedType: 'CHECKING',
          currentBalance: 50,
          nativeCurrency: 'EUR',
          transactionCount: 0,
        },
      ],
      existingPicsouAccounts: [
        { id: 10, name: 'Ledger', type: 'CRYPTO', currency: 'EUR', currentBalance: 0 },
        { id: 20, name: 'Courant', type: 'CHECKING', currency: 'EUR', currentBalance: 0 },
      ] as FinaryPreviewResponse['existingPicsouAccounts'],
      totalTransactionCount: 0,
      fileToken: 'sync-token',
      autoMapped,
      suggestedMappings: suggested,
    }
  }

  function syncWithPreview(data: FinaryPreviewResponse) {
    previewFinaryApi.mockImplementation((_totp, options: { onSuccess: (d: FinaryPreviewResponse) => void }) => {
      options.onSuccess(data)
    })
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.finary.title')
    fireEvent.click(screen.getByRole('button', { name: 'sync.finary.sync' }))
  }

  beforeEach(() => {
    finaryStatus.current = { data: { connected: true } }
    previewFinaryApi.mockReset()
    importFinary.mockReset()
    executeFinaryApiSync.mockReset()
  })

  afterEach(() => {
    finaryStatus.current = { data: { connected: false } }
  })

  it('keeps one Back while matching accounts: the step own, not the way out to institutions', () => {
    syncWithPreview(preview(false))

    expect(screen.getByRole('button', { name: 'sync.finary.back' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.back' })).not.toBeInTheDocument()
  })

  it('waits for the Finary status before drawing the sign-in, so it never flashes before Sync', () => {
    finaryStatus.current = { data: undefined, isLoading: true } as never
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.finary.title')

    expect(screen.getByText('common.loading')).toBeInTheDocument()
    expect(screen.queryByLabelText(/sync\.finary\.email/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'sync.finary.sync' })).not.toBeInTheDocument()
  })

  it('executes an auto-mapped API sync through the API endpoint, not the XLSX import', () => {
    syncWithPreview(preview(true))

    expect(executeFinaryApiSync).toHaveBeenCalledWith(
      { syncToken: 'sync-token', mappings: suggested },
      expect.any(Object),
    )
    expect(importFinary).not.toHaveBeenCalled()
  })

  it('shows each Finary balance in the currency the preview reports', () => {
    syncWithPreview(preview(false))

    expect(screen.getByText(enMoney.amount(1234.5, 'USD'))).toBeInTheDocument()
    expect(screen.queryByText(enMoney.amount(1234.5, 'EUR'))).not.toBeInTheDocument()
  })

  it('does not offer a Picsou account that another Finary row already maps onto', async () => {
    syncWithPreview(preview(false))

    fireEvent.click(screen.getAllByRole('radio', { name: 'sync.finary.mapExisting' })[1])

    const pickers = () => screen.getAllByRole('combobox', { name: /^sync\.finary\.target/ })
    const offered = async (trigger: () => HTMLElement) => {
      const list = await openSelector(trigger)
      const names = within(list).getAllByRole('option').map((option) => option.textContent ?? '')
      fireEvent.keyDown(list, { key: 'Escape' })
      return names
    }
    expect(await offered(() => pickers()[0])).toEqual([expect.stringMatching(/^Ledger/), expect.stringMatching(/^Courant/)])
    expect(await offered(() => pickers()[1])).toEqual([expect.stringMatching(/^Courant/)])
  })
})

describe.each([
  ['sync.bourseDirect.title', 'bourse-direct'],
  ['sync.amundi.title', 'amundi'],
  ['sync.ibkr.title', 'ibkr'],
  ['sync.caisseEpargne.title', 'caisse-epargne'],
  ['sync.banquePopulaire.title', 'banque-populaire'],
  ['sync.simplefin.title', 'simplefin'],
  ['sync.wise.title', 'wise'],
  ['sync.amex.title', 'amex'],
  ['sync.corum.title', 'corum'],
  ['sync.sofidy.title', 'sofidy'],
  ['sync.yomoni.title', 'yomoni'],
])('AddAccountModal %s', (title, panel) => {
  it('opens the connector, then lists only the accounts it brought until Done', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    pickSource(title)
    fireEvent.click(screen.getByRole('button', { name: `${panel}-wizard` }))

    expect(screen.getByText('addAccount.chooseAccounts.intro')).toBeInTheDocument()
    expect(screen.getByText(`${panel} account`)).toBeInTheDocument()
    expect(screen.queryByText('Existing account')).not.toBeInTheDocument()
    expect(onOpenChange).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'addAccount.chooseAccounts.done' }))
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal accounts step', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  function connectAmundi() {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.amundi.title')
    fireEvent.click(screen.getByRole('button', { name: 'amundi-wizard' }))
  }

  it('turns the switch off at once, before the save lands', () => {
    connectAmundi()
    const shown = screen.getByRole('switch', { name: 'addAccount.chooseAccounts.show' })
    expect(shown).toBeChecked()

    fireEvent.click(shown)

    expect(toggleVisibility).toHaveBeenCalledWith({ id: 901, hidden: true }, expect.any(Object))
    expect(shown).not.toBeChecked()
  })

  it('turns the switch back on when the save fails', () => {
    toggleVisibility.mockImplementation((_vars, options: { onError: (err: unknown) => void }) => {
      options.onError(new Error('offline'))
    })
    connectAmundi()
    const shown = screen.getByRole('switch', { name: 'addAccount.chooseAccounts.show' })

    fireEvent.click(shown)

    expect(shown).toBeChecked()
  })

  it('asks for the accounts again on arrival, since a panel reports success from its own status', () => {
    connectAmundi()
    expect(refetchAccounts).toHaveBeenCalled()
  })

  it('says no account came once it has waited for one', () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    connectorAdds.current = false
    connectAmundi()
    connectorAdds.current = true

    expect(screen.getByRole('status', { name: 'addAccount.chooseAccounts.looking' })).toBeInTheDocument()
    act(() => {
      vi.advanceTimersByTime(20_000)
    })
    expect(screen.getByText('addAccount.chooseAccounts.none')).toBeInTheDocument()
  })

  it('reaches the accounts step from an exchange that connects', () => {
    addCryptoExchange.mockImplementation((_vars, options: { onSuccess: () => void }) => {
      connect('binance', options.onSuccess)
    })
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.exchanges.title')
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'k' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(screen.getByText('binance account')).toBeInTheDocument()
    expect(currentStep()).toHaveTextContent('addAccount.steps.accounts')
  })
})

describe('AddAccountModal source list', () => {
  it('groups the sources, the ways that are not a connection last', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
      'sync.categories.banks',
      'sync.categories.investing',
      'sync.categories.cryptoAndWealth',
      'addAccount.otherWays',
    ])
    expect(screen.getByRole('list', { name: 'addAccount.otherWays' })).toHaveTextContent('sync.finary.title')
  })

  it('describes the other ways only, since a connector name says what it adds', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    expect(screen.queryByText('addAccount.desc.caisseEpargne')).not.toBeInTheDocument()
    expect(screen.getByText('addAccount.desc.manual')).toBeInTheDocument()
    expect(screen.getByText('addAccount.desc.finary')).toBeInTheDocument()
  })

  it('offers the European bank search with what the member typed', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Crédit Agricole' } })

    pickSource('addAccount.searchEuropeanBanks')

    expect(screen.getByPlaceholderText('sync.banks.searchPlaceholder')).toHaveValue('Crédit Agricole')
  })

  it('opens at the source list again after closing on a later step', () => {
    const { rerender } = render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.amundi.title')
    expect(screen.getByRole('button', { name: 'amundi-wizard' })).toBeInTheDocument()

    rerender(<AddAccountModal open={false} onOpenChange={vi.fn()} />)
    rerender(<AddAccountModal open onOpenChange={vi.fn()} />)

    expect(screen.queryByRole('button', { name: 'amundi-wizard' })).not.toBeInTheDocument()
    expect(screen.getByRole('searchbox')).toBeInTheDocument()
  })
})

describe('AddAccountModal manual entry', () => {
  beforeEach(() => {
    createAccount.mockReset()
    updateDebtMetadata.mockReset()
    institutionSearch.current = { data: undefined, isError: false, isLoading: false, error: null }
  })

  // The source list closes as the form opens, as it does in the app.
  function Harness() {
    const [open, setOpen] = useState(true)
    return <AddAccountModal open={open} onOpenChange={setOpen} />
  }

  function openManualForm() {
    render(<Harness />)
    pickSource('addAccount.manualSource')
  }

  it('says a refused creation in the form, which keeps what was typed', async () => {
    createAccount.mockRejectedValue({ response: { status: 400, data: { detail: 'Ce nom est déjà pris.' } } })
    openManualForm()

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Livret' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect(await screen.findByText('Ce nom est déjà pris.')).toBeInTheDocument()
    expect(screen.getByLabelText('accounts.accountName')).toHaveValue('Livret')
  })

  it('closes on a loan whose terms were not saved, and says where to enter them', async () => {
    const toastError = vi.spyOn(toast, 'error')
    createAccount.mockResolvedValue({ id: 5 })
    updateDebtMetadata.mockRejectedValue(new Error('boom'))
    openManualForm()

    await chooseSelectorOption(() => screen.getByRole('button', { name: /accounts\.accountType/ }), 'accountTypes.loan')
    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Prêt immo' } })
    fireEvent.change(screen.getByLabelText(/debt\.borrowedAmount/), { target: { value: '200000' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(toastError).toHaveBeenCalledWith('addAccount.loanTermsFailed'))
    expect(updateDebtMetadata).toHaveBeenCalledWith(
      expect.objectContaining({ id: 5, data: expect.objectContaining({ borrowedAmount: 200000 }) }),
    )
    await waitFor(() => expect(screen.queryByLabelText('accounts.accountName')).not.toBeInTheDocument())
  })
})

describe('AddAccountModal focus on open', () => {
  it('puts the cursor in the search with a mouse', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    expect(screen.getByRole('searchbox')).toHaveFocus()
  })

  it('leaves the focus in the bank search the next step opens on', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.banks.title')
    expect(screen.getByPlaceholderText('sync.banks.searchPlaceholder')).toHaveFocus()
  })

  it('moves the focus to the title of a step with no field of its own', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    pickSource('sync.amundi.title')
    expect(screen.getByRole('heading', { name: 'sync.amundi.title' })).toHaveFocus()
  })

  it('focuses the title on a phone, so the keyboard does not cover the list', async () => {
    pointer('coarse')
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('heading', { name: 'addAccount.title' })).toHaveFocus())
    expect(screen.getByRole('searchbox')).not.toHaveFocus()
  })
})

describe('AddAccountModal on desktop', () => {
  it('marks a bank the desktop app does not ship and does not open it', () => {
    desktopUnavailable.mockImplementation((key: string) => key === 'amex')
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    // Astryx keeps a disabled row focusable, so screen readers still reach and announce it.
    const amex = sourceRow('sync.amex.title')
    expect(amex).toHaveAttribute('aria-disabled', 'true')
    expect(amex.closest('li')).toHaveTextContent('desktop.unavailable')
    expect(sourceRow('sync.bourso.title')).not.toHaveAttribute('aria-disabled')

    fireEvent.click(amex)
    expect(screen.queryByRole('button', { name: 'amex-wizard' })).not.toBeInTheDocument()
    desktopUnavailable.mockImplementation(() => false)
  })
})

describe('AddAccountModal source search', () => {
  beforeEach(() => {
    translate.current = lookupEn
  })

  afterEach(() => {
    translate.current = (key: string) => key
  })

  it.each(['ibkr', 'IBKR', 'IbKr'])('finds Interactive Brokers when searching "%s"', (query) => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: query } })

    expect(screen.getByText('Interactive Brokers')).toBeInTheDocument()
    expect(screen.queryByText('DEGIRO')).not.toBeInTheDocument()
  })

  it.each([
    ['boursorama', 'BoursoBank'],
    ['transferwise', 'Wise Jars'],
  ])('finds a connector by alias keyword "%s"', (query, expectedName) => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: query } })

    expect(screen.getByText(expectedName)).toBeInTheDocument()
  })

  it('matches text from the connector description', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'setup token' } })

    expect(screen.getByText('SimpleFIN')).toBeInTheDocument()
    expect(screen.queryByText('Interactive Brokers')).not.toBeInTheDocument()
  })
})
