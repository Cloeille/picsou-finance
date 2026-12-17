import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { SHOWN } from '@/test/visible-text'

const { apiPost } = vi.hoisted(() => ({ apiPost: vi.fn() }))

vi.mock('@/lib/api-client', () => ({
  api: { post: apiPost },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string, options?: { count?: number }) => key === 'sync.homebank.forecastsSkipped' ? `${key} ${options?.count}` : key }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number, currency: string) => `${value} ${currency}` }),
}))

const { HomeBankTab } = await import('./HomeBankTab')

// Astryx buttons stay focusable when off and say so with aria-disabled.
// Preview and Import are never greyed out: a press that cannot go ahead sends nothing and opens
// no confirmation; the reason is said beside the button.
const off = (el: HTMLElement) => {
  expect(el).not.toHaveAttribute('aria-disabled')
  const calls = apiPost.mock.calls.length
  fireEvent.click(el)
  expect(apiPost).toHaveBeenCalledTimes(calls)
  expect(screen.queryByText('sync.homebank.confirmDescription')).not.toBeInTheDocument()
}
const on = (el: HTMLElement) => expect(el).not.toHaveAttribute('aria-disabled', 'true')
// The label also carries Astryx's "required" marker, so it is matched by its start.
const CURRENCY_LABEL = /^sync\.homebank\.currency/
// The same for the password and its "optional" marker.
const PASSWORD_LABEL = /^sync\.homebank\.password/
const importButton = () => screen.getByRole('button', { name: 'sync.homebank.import' })
const confirmButton = () => within(screen.getByRole('alertdialog')).getByRole('button', { name: 'sync.homebank.import' })
const combobox = (name: string, index = 0) => () => screen.getAllByRole('combobox', { name })[index]

/** The labels a Selector offers, read from its open list and closed again. */
async function selectorOptions(trigger: () => HTMLElement) {
  const list = await openSelector(trigger)
  const labels = within(list).getAllByRole('option').map(option => option.textContent)
  fireEvent.keyDown(list, { key: 'Escape' })
  return labels
}

const preview = {
  fileToken: 'token-1',
  accounts: [{
    sourceId: 'account-1', name: 'Everyday', institution: 'Bank', sourceType: 'checking',
    suggestedType: 'CHECKING', currency: 'EUR', initialBalance: 10, balance: 20,
    transactionCount: 1, closed: false,
  }],
  categories: [{ sourceId: 'food', name: 'Food', income: false, transactionCount: 1 }],
  existingAccounts: [],
  existingCategories: [],
  sampleTransactions: [{
    sourceId: 'tx-1', accountSourceId: 'account-1', date: '2025-01-02', amount: -3.25,
    currency: 'EUR', payee: 'Market', notes: 'Fresh produce', categorySourceId: 'food', transfer: false,
  }],
  totalTransactions: 1,
  forecastTransactions: 2,
}

function renderTab(onClient?: (client: QueryClient) => void) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  onClient?.(client)
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<HomeBankTab />, { wrapper: Wrapper })
}

async function uploadPreview() {
  const file = new File(['encrypted hbk data'], 'archive.hbk')
  fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [file] } })
  fireEvent.change(screen.getByLabelText(PASSWORD_LABEL), { target: { value: 'open sesame' } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))
  await screen.findByText('Fresh produce')
  return file
}

describe('HomeBankTab', () => {
  beforeEach(() => {
    apiPost.mockReset()
    apiPost.mockResolvedValueOnce({ data: preview })
  })

  it('uploads the password only with preview, shows source transaction details, and executes only after confirmation', async () => {
    renderTab()
    const file = await uploadPreview()

    const [url, body] = apiPost.mock.calls[0]
    expect(url).toBe('/homebank/import/preview')
    expect(body).toBeInstanceOf(FormData)
    expect(body.get('file')).toBe(file)
    expect(body.get('password')).toBe('open sesame')
    expect(body.get('currency')).toBeNull()
    expect(screen.getByText('Market')).toBeInTheDocument()
    expect(screen.getByText('Fresh produce')).toBeInTheDocument()
    expect(screen.getByText('-3.25 EUR')).toBeInTheDocument()
    expect(screen.getByText(/2025/)).toBeInTheDocument()
    expect(screen.getByText('sync.homebank.forecastsSkipped 2')).toBeInTheDocument()
    expect(await selectorOptions(combobox('sync.homebank.categoryAction'))).toEqual(
      expect.arrayContaining(['sync.homebank.createCategory', 'sync.homebank.mapExistingCategory']),
    )
    expect(screen.queryByLabelText(PASSWORD_LABEL)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.import' }))
    expect(screen.getByText('sync.homebank.confirmDescription')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledTimes(1)

    apiPost.mockResolvedValueOnce({ data: {
      accountsCreated: 1, accountsMapped: 0, accountsSkipped: 0, categoriesCreated: 1,
      transactionsImported: 1, transactionsSkipped: 0,
    } })
    fireEvent.click(confirmButton())

    await screen.findByText('sync.homebank.transactionsImported')
    const [executeUrl, request] = apiPost.mock.calls[1]
    expect(executeUrl).toBe('/homebank/import')
    expect(request.fileToken).toBe('token-1')
    expect(request.accountMappings[0]).toMatchObject({
      sourceId: 'account-1', action: 'CREATE_NEW',
      newAccount: { name: 'Everyday', type: 'CHECKING', provider: 'Bank', currency: 'EUR' },
    })
    expect(request.categoryMappings[0]).toEqual({ sourceId: 'food', action: 'CREATE_NEW', name: 'Food' })
    expect(JSON.stringify(request)).not.toContain('open sesame')
  })

  it('keeps the file and password available to retry after a failed preview', async () => {
    apiPost.mockReset()
    apiPost.mockRejectedValueOnce({ response: { status: 400, data: { detail: 'Wrong file password' } } })
      .mockResolvedValueOnce({ data: preview })
    renderTab()
    const file = new File(['encrypted hbk data'], 'archive.hbk')
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [file] } })
    fireEvent.change(screen.getByLabelText(PASSWORD_LABEL), { target: { value: 'open sesame' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Wrong file password')
    expect(screen.getByLabelText('sync.homebank.file')).toHaveValue('')
    expect(screen.getByLabelText(PASSWORD_LABEL)).toHaveValue('open sesame')
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))

    expect(await screen.findByText('Fresh produce')).toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledTimes(2)
    expect(apiPost.mock.calls[0][1].get('file')).toBe(file)
    expect(apiPost.mock.calls[1][1].get('file')).toBe(file)
  })

  it('requires an explicit ISO currency for QIF and sends it with preview', async () => {
    renderTab()
    const file = new File(['qif content'], 'history.qif')
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [file] } })
    expect(screen.getByLabelText('sync.homebank.file')).toHaveAttribute('accept', '.hbk,.hbexport,.qif')

    const currency = screen.getByLabelText(CURRENCY_LABEL)
    expect(currency).toBeRequired()
    expect(screen.queryByLabelText(PASSWORD_LABEL)).not.toBeInTheDocument()
    const previewButton = screen.getByRole('button', { name: 'sync.homebank.preview' })
    off(previewButton)
    fireEvent.change(currency, { target: { value: 'EU' } })
    off(previewButton)
    fireEvent.change(currency, { target: { value: 'ABC' } })
    off(previewButton)
    expect(apiPost).not.toHaveBeenCalled()
    fireEvent.change(currency, { target: { value: 'eur' } })
    expect(currency).toHaveValue('EUR')
    on(previewButton)
    fireEvent.click(previewButton)

    await screen.findByText('Fresh produce')
    const body = apiPost.mock.calls[0][1] as FormData
    expect(body.get('file')).toBe(file)
    expect(body.get('currency')).toBe('EUR')
    expect(body.get('password')).toBeNull()
  })

  it('clears QIF currency when switching to an iOS file', () => {
    renderTab()
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['qif'], 'history.qif')] } })
    fireEvent.change(screen.getByLabelText(CURRENCY_LABEL), { target: { value: 'USD' } })
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['ios'], 'archive.hbk')] } })
    expect(screen.queryByLabelText(CURRENCY_LABEL)).not.toBeInTheDocument()
    expect(screen.getByLabelText(PASSWORD_LABEL)).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['qif'], 'again.qif')] } })
    expect(screen.getByLabelText(CURRENCY_LABEL)).toHaveValue('')
  })

  it.each(['success', 'error'] as const)('removes the password from TanStack mutation variables after %s', async outcome => {
    apiPost.mockReset()
    if (outcome === 'error') apiPost.mockRejectedValueOnce(new Error('failed'))
    else apiPost.mockResolvedValueOnce({ data: preview })
    let client: QueryClient | undefined
    renderTab(value => { client = value })
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['encrypted'], 'archive.hbk')] } })
    fireEvent.change(screen.getByLabelText(PASSWORD_LABEL), { target: { value: 'cache-secret' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))
    if (outcome === 'success') await screen.findByText('Fresh produce')
    else await screen.findByRole('alert')
    const variables = client!.getMutationCache().getAll().map(mutation => mutation.state.variables)
    expect(JSON.stringify(variables)).not.toContain('cache-secret')
  })

  it('preserves a suggested LOAN type in the create mapping', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {
      ...preview,
      accounts: [{ ...preview.accounts[0], suggestedType: 'LOAN' }],
    } })
    renderTab()
    await uploadPreview()
    const accountType = combobox('sync.homebank.accountType')
    expect(accountType()).toHaveTextContent('accountTypes.loan')
    expect(await selectorOptions(accountType)).toContain('accountTypes.loan')
    apiPost.mockResolvedValueOnce({ data: {
      accountsCreated: 1, accountsMapped: 0, accountsSkipped: 0, categoriesCreated: 1,
      transactionsImported: 1, transactionsSkipped: 0,
    } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.import' }))
    fireEvent.click(confirmButton())
    await screen.findByText('sync.homebank.transactionsImported')
    expect(apiPost.mock.calls[1][1].accountMappings[0].newAccount.type).toBe('LOAN')
  })

  it('allows restarting a preview to upload a new file', async () => {
    renderTab()
    await uploadPreview()
    apiPost.mockResolvedValueOnce({ data: { ...preview, fileToken: 'token-2' } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.restart' }))
    expect(screen.getByLabelText('sync.homebank.file')).toBeInTheDocument()
    await uploadPreview()
    expect(apiPost).toHaveBeenCalledTimes(2)
  })

  it('ignores a file change while preview is in flight', async () => {
    apiPost.mockReset()
    let resolvePreview!: (value: { data: typeof preview }) => void
    apiPost.mockImplementationOnce(() => new Promise(resolve => { resolvePreview = resolve }))
    renderTab()
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['one'], 'one.hbk')] } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['two'], 'two.hbk')] } })
    await waitFor(() => expect(resolvePreview).toBeTypeOf('function'))
    resolvePreview({ data: preview })
    await screen.findByText('Fresh produce')
    expect(screen.queryByText('two.hbk')).not.toBeInTheDocument()
    expect(apiPost).toHaveBeenCalledTimes(1)
  })

  it('rejects an empty demo preview response without rendering it as valid data', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {} })
    renderTab()
    fireEvent.change(screen.getByLabelText('sync.homebank.file'), { target: { files: [new File(['x'], 'empty.hbk')] } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.homebank.preview' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('sync.homebank.errors.invalidPreview')
  })

  it('suggests exact compatible account/category matches and excludes incompatible category targets', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {
      ...preview,
      existingAccounts: [
        { id: 31, name: 'Everyday', currency: 'EUR', type: 'CHECKING' },
        { id: 32, name: 'Everyday', currency: 'USD', type: 'CHECKING' },
        { id: 33, name: 'Everyday', currency: 'EUR', type: 'PEA' },
      ],
      existingCategories: [
        { id: 41, name: 'Food', kind: 'EXPENSE', archived: false },
        { id: 42, name: 'Food', kind: 'INCOME', archived: false },
        { id: 43, name: 'Food', kind: 'EXPENSE', archived: true },
        { id: 44, name: 'Food', kind: 'TRANSFER', archived: false },
      ],
    } })
    renderTab()
    await uploadPreview()

    // The exact matches are chosen already; the account list offers only compatible ledgers.
    expect(combobox('sync.homebank.targetAccount')()).toHaveTextContent('Everyday')
    expect(await selectorOptions(combobox('sync.homebank.targetAccount'))).toHaveLength(1)
    expect(combobox('sync.homebank.targetCategory')()).toHaveTextContent('Food')
    // Archived, income and transfer categories of the same name are never offered.
    expect(await selectorOptions(combobox('sync.homebank.targetCategory'))).toEqual(['Food'])
  })

  it('warns on a parent kind mismatch and requires an explicit compatible category mapping', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {
      ...preview,
      categories: [
        { sourceId: 'parent', name: 'Parent', income: false, transactionCount: 0 },
        { sourceId: 'child-income', name: 'Child income', parentSourceId: 'parent', income: true, transactionCount: 1 },
      ],
      existingCategories: [
        { id: 51, name: 'Income target', kind: 'INCOME', archived: false },
        { id: 52, name: 'Expense target', kind: 'EXPENSE', archived: false },
      ],
    } })
    renderTab()
    await uploadPreview()

    expect(screen.getByText('sync.homebank.categoryParentKindMismatch')).toBeInTheDocument()
    off(importButton())
    expect(screen.getAllByText('sync.homebank.kindMismatchPending').length).toBeGreaterThan(0)
    const action = combobox('sync.homebank.categoryAction', 1)
    expect(await selectorOptions(action)).toContain('sync.homebank.uncategorized')

    await chooseSelectorOption(action, 'sync.homebank.uncategorized')
    on(importButton())
    expect(screen.queryByText('sync.homebank.kindMismatchPending', SHOWN)).not.toBeInTheDocument()
    expect(screen.queryByText('sync.homebank.categoryParentKindMismatch')).not.toBeInTheDocument()
    await chooseSelectorOption(action, 'sync.homebank.mapExistingCategory')
    off(importButton())
    // Matched but with no target yet: a missing choice, not the kind problem.
    expect(screen.getAllByText('sync.homebank.incomplete').length).toBeGreaterThan(0)
    const target = combobox('sync.homebank.targetCategory')
    expect(await selectorOptions(target)).toEqual(['Income target'])
    await chooseSelectorOption(target, 'Income target')
    on(importButton())

    apiPost.mockResolvedValueOnce({ data: {
      accountsCreated: 1, accountsMapped: 0, accountsSkipped: 0, categoriesCreated: 0,
      transactionsImported: 1, transactionsSkipped: 0,
    } })
    fireEvent.click(importButton())
    fireEvent.click(confirmButton())
    await screen.findByText('sync.homebank.transactionsImported')
    expect(apiPost.mock.calls[1][1].categoryMappings).toEqual([
      { sourceId: 'parent', action: 'CREATE_NEW', name: 'Parent' },
      { sourceId: 'child-income', action: 'MAP_EXISTING', targetCategoryId: 51 },
    ])
  })

  it('lets a sign-inferred category keep its parent and map onto either income or expense targets', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {
      ...preview,
      categories: [
        { sourceId: 'parent', name: 'Parent', income: false, kindInferred: true, transactionCount: 0 },
        { sourceId: 'child', name: 'Refunds', parentSourceId: 'parent', income: true, kindInferred: true, transactionCount: 1 },
      ],
      existingCategories: [
        { id: 51, name: 'Income target', kind: 'INCOME', archived: false },
        { id: 52, name: 'Refunds', kind: 'EXPENSE', archived: false },
        { id: 53, name: 'Transfers', kind: 'TRANSFER', archived: false },
      ],
    } })
    renderTab()
    await uploadPreview()

    expect(screen.queryByText('sync.homebank.categoryParentKindMismatch')).not.toBeInTheDocument()
    expect(combobox('sync.homebank.targetCategory')()).toHaveTextContent('Refunds')
    expect(await selectorOptions(combobox('sync.homebank.targetCategory'))).toEqual(['Income target', 'Refunds'])
    on(importButton())
  })

  it('holds Import while every account is skipped, and says why', async () => {
    renderTab()
    await uploadPreview()
    on(importButton())
    fireEvent.click(screen.getByRole('radio', { name: 'sync.homebank.skip' }))
    off(importButton())
    expect(screen.getAllByText('sync.homebank.nothingToImport').length).toBeGreaterThan(0)
    fireEvent.click(importButton())
    expect(screen.queryByText('sync.homebank.confirmDescription')).not.toBeInTheDocument()
  })

  it('holds Import until a matched account names its target, then sends the choice', async () => {
    apiPost.mockReset().mockResolvedValueOnce({ data: {
      ...preview,
      existingAccounts: [{ id: 31, name: 'Main account', currency: 'EUR', type: 'CHECKING', currentBalance: 5 }],
    } })
    renderTab()
    await uploadPreview()
    fireEvent.click(screen.getByRole('radio', { name: 'sync.homebank.mapExisting' }))
    off(importButton())
    expect(screen.getAllByText('sync.homebank.incomplete').length).toBeGreaterThan(0)
    await chooseSelectorOption(combobox('sync.homebank.targetAccount'), /Main account/)
    on(importButton())

    apiPost.mockResolvedValueOnce({ data: {
      accountsCreated: 0, accountsMapped: 1, accountsSkipped: 0, categoriesCreated: 1,
      transactionsImported: 1, transactionsSkipped: 0,
    } })
    fireEvent.click(importButton())
    fireEvent.click(confirmButton())
    await screen.findByText('sync.homebank.transactionsImported')
    expect(apiPost.mock.calls[1][1].accountMappings[0]).toEqual({ sourceId: 'account-1', action: 'MAP_EXISTING', targetAccountId: 31 })
  })
})
