import '@testing-library/jest-dom/vitest'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { SHOWN } from '@/test/visible-text'

const { apiPost } = vi.hoisted(() => ({ apiPost: vi.fn() }))

vi.mock('@/lib/api-client', () => ({
  api: { post: apiPost },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options && 'added' in options ? `${key} ${options.added}/${options.deleted}/${options.moved}` : key,
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number, currency: string) => `${value} ${currency}` }),
}))

const { ActualBudgetTab } = await import('./ActualBudgetTab')

const importButton = () => screen.getByRole('button', { name: 'sync.actual.import' })
// The dialog's button is named Import too: it is found inside the dialog.
const confirmButton = async () => within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'sync.actual.import' })
const combobox = (name: string, index = 0) => () => screen.getAllByRole('combobox', { name })[index]

/** The confirmation's parts, each found inside the dialog as a text of its own. */
async function expectDialogTexts(...texts: string[]) {
  const dialog = await screen.findByRole('alertdialog')
  for (const text of texts) expect(within(dialog).getByText(text)).toBeInTheDocument()
}

/** What a Selector offers, as each option reads (label, then description), closed again. */
async function selectorOptions(trigger: () => HTMLElement) {
  const list = await openSelector(trigger)
  const labels = within(list).getAllByRole('option').map((option) => option.textContent ?? '')
  fireEvent.keyDown(list, { key: 'Escape' })
  return labels
}

const preview = {
  fileToken: 'token-1',
  currency: 'EUR',
  accounts: [{
    sourceId: 'acc-1', name: 'Everyday', offBudget: false, closed: false,
    suggestedType: 'CHECKING', balance: 2915.66, transactionCount: 7, importedAccountId: null,
  }],
  categories: [{ sourceId: 'cat-1', name: 'Groceries', groupName: 'Food', income: false, transactionCount: 2 }],
  existingAccounts: [],
  actualAccountIds: [],
  existingCategories: [],
  sampleTransactions: [
    {
      sourceId: 'tx-1', accountSourceId: 'acc-1', date: '2024-01-02', amount: -12.34,
      payee: 'Market', notes: 'Weekly shop', categorySourceId: 'cat-1', kind: 'REGULAR',
    },
    {
      sourceId: 'tx-2', accountSourceId: 'acc-1', date: '2024-01-15', amount: -500,
      payee: 'Rainy day', notes: null, categorySourceId: null, kind: 'TRANSFER',
    },
  ],
  totalTransactions: 8,
  transferTransactions: 3,
}

const plan = { transactionsToAdd: 8, transactionsToDelete: 0, transactionsToMove: 0, warnings: [], largeDeletion: false }

const result = {
  accountsCreated: 1, accountsMapped: 0, accountsSkipped: 0, categoriesCreated: 2,
  transactionsImported: 8, transactionsSkipped: 0, transactionsDeleted: 0, transactionsMoved: 0, warnings: [],
}

function renderTab() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  render(<ActualBudgetTab />, { wrapper: Wrapper })
}

async function uploadPreview(response: unknown = preview) {
  apiPost.mockResolvedValueOnce({ data: response })
  const file = new File(['PK'], 'My Budget.zip', { type: 'application/zip' })
  fireEvent.change(screen.getByLabelText('sync.actual.file'), { target: { files: [file] } })
  fireEvent.click(screen.getByRole('button', { name: 'sync.actual.preview' }))
  return file
}

async function confirmImport() {
  apiPost.mockResolvedValueOnce({ data: plan }).mockResolvedValueOnce({ data: result })
  fireEvent.click(importButton())
  fireEvent.click(await confirmButton())
  await screen.findByText('sync.actual.transactionsImported')
  return apiPost.mock.calls[2]
}

describe('ActualBudgetTab', () => {
  beforeEach(() => {
    apiPost.mockReset()
  })

  it('previews the file, then imports only after confirmation with the chosen mappings', async () => {
    renderTab()
    const file = await uploadPreview()
    await screen.findByText('Weekly shop')

    const [url, body] = apiPost.mock.calls[0]
    expect(url).toBe('/actual/import/preview')
    expect(body.get('file')).toBe(file)
    expect(screen.getByText('-12.34 EUR')).toBeInTheDocument()
    expect(screen.getByText('2915.66 EUR')).toBeInTheDocument()
    expect(screen.getByText('sync.actual.transfer')).toBeInTheDocument()
    expect(screen.getByText('sync.actual.transfersNeutral')).toBeInTheDocument()
    expect(screen.queryByRole('combobox', { name: 'sync.actual.currency' })).not.toBeInTheDocument()

    apiPost.mockResolvedValueOnce({ data: plan })
    fireEvent.click(importButton())
    await expectDialogTexts('sync.actual.planSummary 8/0/0', 'sync.actual.confirmDescription')
    expect(apiPost).toHaveBeenCalledTimes(2)
    const [planUrl, planRequest] = apiPost.mock.calls[1]
    expect(planUrl).toBe('/actual/import/plan')

    apiPost.mockResolvedValueOnce({ data: result })
    fireEvent.click(await confirmButton())
    await screen.findByText('sync.actual.transactionsImported')
    const [executeUrl, request] = apiPost.mock.calls[2]
    expect(executeUrl).toBe('/actual/import')
    expect(request).toEqual(planRequest)
    expect(request).toEqual({
      fileToken: 'token-1',
      currency: 'EUR',
      acknowledgeLargeDeletion: false,
      accountMappings: [{
        sourceId: 'acc-1', action: 'CREATE_NEW',
        newAccount: { name: 'Everyday', type: 'CHECKING', currency: 'EUR', color: '#6366f1' },
      }],
      categoryMappings: [{ sourceId: 'cat-1', action: 'CREATE_NEW', name: 'Groceries' }],
    })
  })

  it('shows what a re-import deletes, moves and keeps before confirming, then reports it', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByText('Weekly shop')
    const warnings = [{ reason: 'KEPT_MISSING', count: 2 }, { reason: 'KEPT_MOVED', count: 1 }]
    apiPost.mockResolvedValueOnce({ data: { ...plan, transactionsToAdd: 3, transactionsToDelete: 1, transactionsToMove: 4, warnings } })

    fireEvent.click(importButton())

    await expectDialogTexts('sync.actual.planSummary 3/1/4', 'sync.actual.warnings.KEPT_MISSING',
      'sync.actual.warnings.KEPT_MOVED', 'sync.actual.confirmDescription')
    expect(screen.queryByText('sync.actual.largeDeletionTitle')).not.toBeInTheDocument()
    apiPost.mockResolvedValueOnce({ data: { ...result, transactionsDeleted: 1, transactionsMoved: 4, warnings } })
    fireEvent.click(await confirmButton())
    expect(await screen.findByText('sync.actual.transactionsDeleted')).toBeInTheDocument()
    expect(screen.getByText('sync.actual.transactionsMoved')).toBeInTheDocument()
    expect(screen.getAllByRole('status').map((node) => node.textContent)).toEqual(
      expect.arrayContaining(['sync.actual.warnings.KEPT_MISSING', 'sync.actual.warnings.KEPT_MOVED']))
  })

  it('makes the user type the row count before confirming a large deletion, then acknowledges it', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByText('Weekly shop')
    apiPost.mockResolvedValueOnce({ data: { ...plan, transactionsToAdd: 0, transactionsToDelete: 250, largeDeletion: true } })

    fireEvent.click(importButton())

    await expectDialogTexts('sync.actual.largeDeletionTitle', 'sync.actual.largeDeletion',
      'sync.actual.planSummary 0/250/0', 'sync.actual.confirmDescription')
    const confirm = await confirmButton()
    // Never greyed out: pressed before the count is typed, it says what to type and deletes nothing.
    const calls = apiPost.mock.calls.length
    fireEvent.click(confirm)
    expect(apiPost).toHaveBeenCalledTimes(calls)
    expect(screen.getAllByText('common.confirmPhraseMismatch').length).toBeGreaterThan(0)
    fireEvent.change(screen.getByPlaceholderText('250'), { target: { value: '250' } })
    apiPost.mockResolvedValueOnce({ data: { ...result, transactionsDeleted: 250 } })
    fireEvent.click(confirm)
    await screen.findByText('sync.actual.transactionsDeleted')
    expect(apiPost.mock.calls[1][1].acknowledgeLargeDeletion).toBe(false)
    expect(apiPost.mock.calls[2][1].acknowledgeLargeDeletion).toBe(true)
  })

  it('shows the backend reason when the dry run refuses the mappings and opens no confirmation', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByText('Weekly shop')
    apiPost.mockRejectedValueOnce({
      response: { status: 400, data: { detail: 'Loan accounts cannot receive Actual Budget transactions' } },
    })

    fireEvent.click(importButton())

    expect(await screen.findByRole('alert')).toHaveTextContent('Loan accounts cannot receive Actual Budget transactions')
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  })

  it('never offers a loan as a new account type', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByRole('combobox', { name: 'sync.actual.accountType' })

    const offered = await selectorOptions(combobox('sync.actual.accountType'))
    expect(offered).toContain('accountTypes.checking')
    expect(offered).not.toContain('accountTypes.loan')
  })

  it('asks for the currency when the budget does not record one', async () => {
    renderTab()
    await uploadPreview({ ...preview, currency: null })
    await screen.findByRole('combobox', { name: 'sync.actual.currency' })

    await chooseSelectorOption(combobox('sync.actual.currency'), 'USD')
    const [, request] = await confirmImport()

    expect(request.currency).toBe('USD')
    expect(request.accountMappings[0].newAccount.currency).toBe('USD')
  })

  it('pre-maps exact matches and only offers compatible targets', async () => {
    renderTab()
    await uploadPreview({
      ...preview,
      existingAccounts: [
        { id: 31, name: 'Everyday', currency: 'EUR', type: 'CHECKING' },
        { id: 32, name: 'Everyday', currency: 'USD', type: 'CHECKING' },
        { id: 33, name: 'PEA', currency: 'EUR', type: 'PEA' },
        { id: 34, name: 'Mortgage', currency: 'EUR', type: 'LOAN' },
      ],
      existingCategories: [
        { id: 41, name: 'Groceries', kind: 'EXPENSE', archived: false },
        { id: 42, name: 'Groceries', kind: 'INCOME', archived: false },
        { id: 43, name: 'Old groceries', kind: 'EXPENSE', archived: true },
      ],
    })

    // Only the same-currency ledger is offered, and chosen already; the request says which.
    await screen.findByRole('combobox', { name: 'sync.actual.targetAccount' })
    expect(combobox('sync.actual.targetAccount')()).toHaveTextContent('Everyday')
    expect(await selectorOptions(combobox('sync.actual.targetAccount'))).toHaveLength(1)
    expect(combobox('sync.actual.targetCategory')()).toHaveTextContent('Groceries')
    expect(await selectorOptions(combobox('sync.actual.targetCategory'))).toEqual(['Groceries'])

    const [, request] = await confirmImport()
    expect(request.accountMappings).toEqual([{ sourceId: 'acc-1', action: 'MAP_EXISTING', targetAccountId: 31 }])
    expect(request.categoryMappings).toEqual([{ sourceId: 'cat-1', action: 'MAP_EXISTING', targetCategoryId: 41 }])
  })

  it('targets the account an earlier import created over a same-name account', async () => {
    renderTab()
    await uploadPreview({
      ...preview,
      accounts: [{ ...preview.accounts[0], importedAccountId: 35 }],
      existingAccounts: [
        { id: 31, name: 'Everyday', currency: 'EUR', type: 'CHECKING' },
        { id: 35, name: 'Everyday (Actual)', currency: 'EUR', type: 'CHECKING' },
      ],
      actualAccountIds: [35],
    })

    await screen.findByRole('combobox', { name: 'sync.actual.targetAccount' })
    const account = combobox('sync.actual.targetAccount')
    expect(account()).toHaveTextContent('Everyday (Actual)')
    expect((await selectorOptions(account)).map((option) => option.split('accountTypes')[0])).toEqual(['Everyday', 'Everyday (Actual)'])
    expect(screen.getByText('sync.actual.previouslyImported')).toBeInTheDocument()
    await chooseSelectorOption(account, /^Everyday(?! \(Actual\))/)
    expect(screen.queryByText('sync.actual.previouslyImported')).not.toBeInTheDocument()
    await chooseSelectorOption(account, /Everyday \(Actual\)/)

    const [, request] = await confirmImport()
    expect(request.accountMappings).toEqual([{ sourceId: 'acc-1', action: 'MAP_EXISTING', targetAccountId: 35 }])
  })

  it('offers an account an import created only to the Actual account it was created for', async () => {
    renderTab()
    await uploadPreview({
      ...preview,
      accounts: [
        { ...preview.accounts[0], importedAccountId: 36 },
        { ...preview.accounts[0], sourceId: 'b2-checking', importedAccountId: null },
      ],
      existingAccounts: [
        { id: 36, name: 'Everyday', currency: 'EUR', type: 'CHECKING' },
        { id: 31, name: 'Everyday', currency: 'EUR', type: 'CHECKING' },
      ],
      actualAccountIds: [36],
    })

    await screen.findAllByRole('combobox', { name: 'sync.actual.targetAccount' })
    // Both are named Everyday: the counts and the request tell them apart.
    expect(await selectorOptions(combobox('sync.actual.targetAccount', 0))).toHaveLength(2)
    expect(await selectorOptions(combobox('sync.actual.targetAccount', 1))).toHaveLength(1)
    const [, request] = await confirmImport()
    expect(request.accountMappings).toEqual([
      { sourceId: 'acc-1', action: 'MAP_EXISTING', targetAccountId: 36 },
      { sourceId: 'b2-checking', action: 'MAP_EXISTING', targetAccountId: 31 },
    ])
  })

  it('creates a new account rather than reuse another budget\'s imported account of the same name', async () => {
    renderTab()
    await uploadPreview({
      ...preview,
      existingAccounts: [{ id: 36, name: 'Everyday', currency: 'EUR', type: 'CHECKING' }],
      actualAccountIds: [36],
    })
    await screen.findByText('Weekly shop')

    const [, request] = await confirmImport()
    expect(request.accountMappings).toEqual([{
      sourceId: 'acc-1', action: 'CREATE_NEW',
      newAccount: { name: 'Everyday', type: 'CHECKING', currency: 'EUR', color: '#6366f1' },
    }])
  })

  it('blocks the import until a mapped category has a target', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByRole('combobox', { name: 'sync.actual.categoryAction' })
    const action = combobox('sync.actual.categoryAction')

    await chooseSelectorOption(action, 'sync.actual.mapExistingCategory')
    const calls = apiPost.mock.calls.length
    fireEvent.click(importButton())
    expect(apiPost).toHaveBeenCalledTimes(calls)
    expect(screen.getAllByText('sync.actual.incomplete').length).toBeGreaterThan(0)
    await chooseSelectorOption(action, 'sync.actual.uncategorized')
    expect(screen.queryByText('sync.actual.incomplete', SHOWN)).not.toBeInTheDocument()

    const [, request] = await confirmImport()
    expect(request.categoryMappings).toEqual([{ sourceId: 'cat-1', action: 'UNCATEGORIZED' }])
  })

  it('holds Import while every account is skipped, and says why', async () => {
    renderTab()
    await uploadPreview()
    await screen.findByText('Weekly shop')
    fireEvent.click(screen.getByRole('radio', { name: 'sync.actual.skip' }))
    fireEvent.click(importButton())
    expect(screen.getAllByText('sync.actual.nothingToImport').length).toBeGreaterThan(0)
    expect(apiPost).toHaveBeenCalledTimes(1)
  })

  it('shows the backend reason when a file is rejected', async () => {
    renderTab()
    apiPost.mockRejectedValueOnce({
      response: { status: 400, data: { detail: 'The Actual Budget archive contains an unsafe path' } },
    })
    fireEvent.change(screen.getByLabelText('sync.actual.file'), { target: { files: [new File(['PK'], 'evil.zip')] } })
    fireEvent.click(screen.getByRole('button', { name: 'sync.actual.preview' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('The Actual Budget archive contains an unsafe path')
  })

  it('refuses an empty demo-mode response instead of rendering it', async () => {
    renderTab()
    await uploadPreview({})

    expect(await screen.findByRole('alert')).toHaveTextContent('sync.actual.errors.invalidPreview')
  })
})
