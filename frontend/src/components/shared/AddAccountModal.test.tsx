import '@testing-library/jest-dom/vitest'
import { getSelectOptionValues } from '@/test/radix-select'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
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
}))

vi.mock('@/features/sync/hooks', () => ({
  useSearchInstitutions: () => institutionSearch.current,
  useBankCountries: () => ({ data: undefined }),
  useInitiateBankSync: () => ({ mutate: vi.fn(), isPending: false }),
  useInitiateTrAuth: () => ({ mutate: initiateTrAuth, isPending: false }),
  useReconnectTrAuth: () => ({ mutate: vi.fn(), isPending: false }),
  useCompleteTrAuth: () => ({ mutate: completeTrAuth, isPending: false }),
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
    <button onClick={onConnected}>bourse-direct-wizard</button>
  ),
}))

vi.mock('@/components/sync/AmundiPanel', () => ({
  AmundiPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>amundi-wizard</button>
  ),
}))

vi.mock('@/components/sync/CaisseEpargnePanel', () => ({
  CaisseEpargnePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>caisse-epargne-wizard</button>
  ),
}))

vi.mock('@/components/sync/BanquePopulairePanel', () => ({
  BanquePopulairePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>banque-populaire-wizard</button>
  ),
}))

vi.mock('@/components/sync/IbkrPanel', () => ({
  IbkrPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>ibkr-wizard</button>
  ),
}))

vi.mock('@/components/sync/SimplefinPanel', () => ({
  SimplefinPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>simplefin-wizard</button>
  ),
}))

vi.mock('@/components/sync/WisePanel', () => ({
  WisePanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>wise-wizard</button>
  ),
}))

vi.mock('@/components/sync/YomoniPanel', () => ({
  YomoniPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>yomoni-wizard</button>
  ),
}))

vi.mock('@/components/sync/AmexPanel', () => ({
  AmexPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>amex-wizard</button>
  ),
}))

vi.mock('@/components/sync/CorumPanel', () => ({
  CorumPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>corum-wizard</button>
  ),
}))

vi.mock('@/components/sync/SofidyPanel', () => ({
  SofidyPanel: ({ onConnected }: { onConnected?: () => void }) => (
    <button onClick={onConnected}>sofidy-wizard</button>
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

function renderTradeRepublicWizard() {
  render(<AddAccountModal open onOpenChange={vi.fn()} />)
  fireEvent.click(screen.getByText('sync.tr.title'))
}

function fillPhoneAndPin() {
  fireEvent.change(screen.getByLabelText('sync.tr.phone'), {
    target: { value: '+33612345678' },
  })
  fireEvent.change(screen.getByLabelText('sync.tr.pin'), { target: { value: '1234' } })
}

describe('AddAccountModal Trade Republic wizard', () => {
  beforeEach(() => {
    // The OTP/PIN field (input-otp) schedules an internal setTimeout that it
    // does not cancel on unmount. With real timers it can fire after jsdom is
    // torn down, throwing "window is not defined" as an unhandled error that
    // fails the whole vitest run (all assertions still pass). Fake timers keep
    // that callback under our control so afterEach can drop it before teardown.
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
    fireEvent.click(screen.getByText('sync.exchanges.title'))
  }

  it('asks Meria for an API key only, and posts no secret', () => {
    // The backend rejects a stray secret for a single-key exchange with a 400, so hiding the
    // field is what keeps that error unreachable.
    openExchangeWizard()
    fireEvent.click(screen.getByRole('button', { name: 'BITVAVO' }))
    const key = screen.getByLabelText('sync.exchanges.apiKey')
    fireEvent.change(key, { target: { value: 'bitvavo-key' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    fireEvent.click(screen.getByRole('button', { name: 'MERIA' }))
    expect(key).toHaveValue('')
    fireEvent.change(key, { target: { value: 'k' } })

    expect(screen.queryByLabelText('sync.exchanges.apiSecret')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(addCryptoExchange).toHaveBeenCalledWith(
      { type: 'MERIA', apiKey: 'k', apiSecret: undefined },
      expect.any(Object),
    )
  })

  it.each(['BINANCE', 'BITVAVO', 'KRAKEN'])('sends both credentials for %s', (type) => {
    openExchangeWizard()
    if (type !== 'BINANCE') fireEvent.click(screen.getByRole('button', { name: type }))

    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'k' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(addCryptoExchange).toHaveBeenCalledWith(
      { type, apiKey: 'k', apiSecret: 's' },
      expect.any(Object),
    )
  })
})

describe('AddAccountModal bank wizard', () => {
  function openBankWizardWith(institutions: unknown[]) {
    institutionSearch.current = { data: institutions, isError: false, isLoading: false, error: null }
    render(<AddAccountModal open onOpenChange={vi.fn()} />)
    fireEvent.click(screen.getByText('sync.banks.title'))
    // The list only renders past the 2-character search gate.
    fireEvent.change(screen.getByPlaceholderText('sync.banks.searchPlaceholder'), {
      target: { value: 'swan' },
    })
  }

  afterEach(() => {
    institutionSearch.current = { data: undefined, isError: false, isLoading: false, error: null }
  })

  /** Swan and other BaaS providers are business-only; the badge warns before the OAuth redirect. */
  it('marks a business-only institution with a Pro badge', () => {
    openBankWizardWith([
      { id: 'Swan::FR::business', name: 'Swan', bic: 'SWNBFR22', logoUrl: null, country: 'FR', psuType: 'business' },
    ])

    expect(screen.getByText('Swan')).toBeInTheDocument()
    expect(screen.getByText('sync.banks.proBadge')).toBeInTheDocument()
  })

  it('leaves a retail institution unbadged', () => {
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
    expect(screen.queryByText('sync.banks.proBadge')).not.toBeInTheDocument()
  })

  /**
   * resolvePsuType falls through to the provider's own first value when it offers
   * neither personal nor business, and a requisition written before PSU types were
   * modelled carries none at all. The badge claims a specific thing about a bank --
   * an unrecognised value is not evidence for it, so it stays off.
   */
  it('leaves an institution with an unknown PSU type unbadged', () => {
    openBankWizardWith([
      { id: 'Swan::FR::corporate', name: 'Swan', bic: 'SWNBFR22', logoUrl: null, country: 'FR', psuType: 'corporate' },
    ])

    expect(screen.getByText('Swan')).toBeInTheDocument()
    expect(screen.queryByText('sync.banks.proBadge')).not.toBeInTheDocument()
  })
})

describe('AddAccountModal Bourse Direct wizard', () => {
  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.bourseDirect.title'))
    fireEvent.click(screen.getByRole('button', { name: 'bourse-direct-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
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
    fireEvent.click(screen.getByText('sync.finary.title'))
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

  it('does not offer a Picsou account that another Finary row already maps onto', () => {
    syncWithPreview(preview(false))

    fireEvent.click(screen.getAllByRole('button', { name: 'sync.finary.mapExisting' })[1])

    const [ledgerPicker, courantPicker] = screen.getAllByRole('combobox')
    const offered = (select: HTMLElement) =>
      getSelectOptionValues(select).filter(Boolean)
    expect(offered(ledgerPicker)).toEqual(['10', '20'])
    expect(offered(courantPicker)).toEqual(['20'])
  })
})

describe('AddAccountModal Amundi wizard', () => {
  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.amundi.title'))
    fireEvent.click(screen.getByRole('button', { name: 'amundi-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal IBKR wizard', () => {
  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.ibkr.title'))
    fireEvent.click(screen.getByRole('button', { name: 'ibkr-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal Caisse d\'Epargne wizard', () => {
  it('lists the source with its own description', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    expect(screen.getByText('sync.caisseEpargne.title')).toBeInTheDocument()
    expect(screen.getByText('addAccount.desc.caisseEpargne')).toBeInTheDocument()
  })

  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.caisseEpargne.title'))
    fireEvent.click(screen.getByRole('button', { name: 'caisse-epargne-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal Banque Populaire wizard', () => {
  it('lists the source with its own description', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    expect(screen.getByText('sync.banquePopulaire.title')).toBeInTheDocument()
    expect(screen.getByText('addAccount.desc.banquePopulaire')).toBeInTheDocument()
  })

  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.banquePopulaire.title'))
    fireEvent.click(screen.getByRole('button', { name: 'banque-populaire-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal source rows', () => {
  // jsdom does no layout, so the real geometry is covered by e2e/add-account-source-list.spec.ts;
  // this pins the classes that keep a long description inside its row and the arrow in place.
  it('lets a long description wrap in the row and keeps the arrow fixed-size', () => {
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    const description = screen.getByText('addAccount.desc.caisseEpargne')
    expect(description).toHaveClass('line-clamp-2')
    expect(description).toHaveAttribute('title', 'addAccount.desc.caisseEpargne')

    const column = description.parentElement!
    expect(column).toHaveClass('min-w-0', 'flex-1', 'whitespace-normal')

    const row = column.parentElement!
    expect(row.querySelector('svg[data-slot="source-arrow"]')).toHaveClass('shrink-0')
  })
})

describe('AddAccountModal SimpleFIN wizard', () => {
  it('opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText('sync.simplefin.title'))
    fireEvent.click(screen.getByRole('button', { name: 'simplefin-wizard' }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe.each(['wise', 'amex', 'corum', 'sofidy', 'yomoni'])('AddAccountModal %s wizard', (key) => {
  it('lists the source, opens the connector and closes after authentication', () => {
    const onOpenChange = vi.fn()
    render(<AddAccountModal open onOpenChange={onOpenChange} />)

    fireEvent.click(screen.getByText(`sync.${key}.title`))
    fireEvent.click(screen.getByRole('button', { name: `${key}-wizard` }))

    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})

describe('AddAccountModal on desktop', () => {
  it('marks a bank the desktop app does not ship and does not open it', () => {
    desktopUnavailable.mockImplementation((key: string) => key === 'amex')
    render(<AddAccountModal open onOpenChange={vi.fn()} />)

    const amex = screen.getByText('sync.amex.title').closest('button')!
    expect(amex).toBeDisabled()
    expect(amex).toHaveTextContent('desktop.unavailable')
    expect(screen.getByText('sync.bourso.title').closest('button')).not.toBeDisabled()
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
