import '@testing-library/jest-dom/vitest'
import { openSelector } from '@/test/astryx-selector'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import type { FinaryAccountMapping, FinaryPreviewResponse } from '@/types/api'

const enMoney = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('en') })

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, delete: apiDelete },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

const { FinaryTab } = await import('./FinaryTab')

const TOTP_REQUIRED_STATUS = {
  connected: true,
  sessionId: 1,
  status: 'TOTP_REQUIRED',
  lastSyncedAt: null,
  maskedEmail: 'u***@example.com',
}

const SUGGESTED: FinaryAccountMapping[] = [
  {
    finaryId: 'w1',
    finaryName: 'Ledger',
    finaryCategory: 'cryptos',
    action: 'MAP_EXISTING',
    targetAccountId: 10,
  },
]

function previewResponse(partial: Partial<FinaryPreviewResponse>): FinaryPreviewResponse {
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
    suggestedMappings: SUGGESTED,
    ...partial,
  }
}

const IMPORT_RESULT = {
  accountsCreated: 0,
  accountsMapped: 1,
  accountsSkipped: 0,
  transactionsImported: 0,
  importedAccounts: [],
}

function renderTab() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<FinaryTab />, { wrapper: Wrapper })
}

async function submitTotp() {
  const totpInput = await screen.findByLabelText('sync.finary.totp')
  fireEvent.change(totpInput, { target: { value: '123456' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.finary.verify' }))
}

function servePreview(preview: FinaryPreviewResponse) {
  apiPost.mockImplementation((url: string) => {
    if (url.startsWith('/finary/api-sync/preview')) return Promise.resolve({ data: preview })
    if (url === '/finary/api-sync/execute') return Promise.resolve({ data: IMPORT_RESULT })
    return Promise.reject(new Error(`unexpected POST ${url}`))
  })
}

/** The accounts a target picker offers, by name; Escape closes it again for the next one. */
async function offeredTargets(trigger: () => HTMLElement): Promise<string[]> {
  const list = await openSelector(trigger)
  const names = within(list).getAllByRole('option').map((option) => option.textContent ?? '')
  fireEvent.keyDown(list, { key: 'Escape' })
  return names
}

describe('FinaryTab', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    apiGet.mockResolvedValue({ data: TOTP_REQUIRED_STATUS })
  })

  it('executes an auto-mapped API sync through the API endpoint, not the XLSX import', async () => {
    servePreview(previewResponse({ autoMapped: true }))

    renderTab()
    await submitTotp()

    expect(await screen.findByText('sync.finary.accountsMapped')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledWith('/finary/api-sync/execute', {
      syncToken: 'sync-token',
      mappings: SUGGESTED,
    })
    expect(apiPost).not.toHaveBeenCalledWith('/finary/import', expect.anything())
  })

  it('shows each Finary balance in the currency the preview reports', async () => {
    servePreview(previewResponse({ autoMapped: false }))

    renderTab()
    await submitTotp()

    expect(
      await screen.findByText(enMoney.amount(1234.5, 'USD')),
    ).toBeInTheDocument()
    expect(
      screen.queryByText(enMoney.amount(1234.5, 'EUR')),
    ).not.toBeInTheDocument()
  })

  it('does not offer a Picsou account that another Finary row already maps onto', async () => {
    servePreview(previewResponse({ autoMapped: false }))

    renderTab()
    await submitTotp()

    const mapChoices = await screen.findAllByRole('radio', { name: 'sync.finary.mapExisting' })
    fireEvent.click(mapChoices[1])

    const pickers = () => screen.getAllByRole('combobox', { name: /^sync\.finary\.target/ })
    expect(await offeredTargets(() => pickers()[0])).toEqual([expect.stringMatching(/^Ledger/), expect.stringMatching(/^Courant/)])
    expect(await offeredTargets(() => pickers()[1])).toEqual([expect.stringMatching(/^Courant/)])
  })

  const REFUSED = {
    response: { status: 422, data: { detail: 'Invalid Finary credentials. Please check your email and password.' } },
  }

  it('shows why Finary refused the login and keeps the form', async () => {
    apiGet.mockResolvedValue({ data: { connected: false } })
    apiPost.mockRejectedValue(REFUSED)
    renderTab()

    fireEvent.change(await screen.findByLabelText('sync.finary.email'), { target: { value: 'user@example.com' } })
    fireEvent.change(screen.getByLabelText('sync.finary.password'), { target: { value: 'wrong' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.finary.login' }))

    expect(await screen.findByText(REFUSED.response.data.detail)).toBeInTheDocument()
    expect(screen.getByLabelText('sync.finary.password')).toBeInTheDocument()
    expect(apiPost).not.toHaveBeenCalledWith('/finary/api-sync/preview', expect.anything())
  })

  it('brings the login form back once a sync forgets refused credentials', async () => {
    apiGet.mockResolvedValue({ data: { ...TOTP_REQUIRED_STATUS, status: 'CONNECTED' } })
    apiPost.mockImplementation((url: string) => {
      if (url === '/finary/api-sync/auto') {
        // The backend deleted the session along with the refusal.
        apiGet.mockResolvedValue({ data: { connected: false } })
        return Promise.reject(REFUSED)
      }
      return Promise.reject(new Error(`unexpected POST ${url}`))
    })
    renderTab()

    fireEvent.click(await screen.findByRole('button', { name: 'sync.finary.sync' }))

    expect(await screen.findByText(REFUSED.response.data.detail)).toBeInTheDocument()
    expect(await screen.findByLabelText('sync.finary.password')).toBeInTheDocument()
  })

  it('names the password visibility toggle with aria-label', async () => {
    apiGet.mockResolvedValue({ data: { connected: false } })
    renderTab()

    const toggle = await screen.findByRole('button', { name: 'auth.showPassword' })
    expect(screen.getByLabelText(/^sync\.finary\.password/)).toHaveAttribute('type', 'password')
    fireEvent.click(toggle)
    expect(screen.getByRole('button', { name: 'auth.hidePassword' })).toBeInTheDocument()
    expect(screen.getByLabelText(/^sync\.finary\.password/)).toHaveAttribute('type', 'text')
  })

  it('asks for the code in place of Sync while Finary waits for one, without grabbing focus', async () => {
    renderTab()

    const code = await screen.findByLabelText('sync.finary.totp')
    expect(code).not.toHaveFocus()
    // Never greyed out: a press with no code says so under the field.
    expect(screen.getByRole('button', { name: 'sync.finary.verify' })).not.toHaveAttribute('aria-disabled')
    expect(screen.queryByRole('button', { name: 'sync.finary.sync' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'sync.finary.deleteConnection' })).toBeInTheDocument()
  })
})
