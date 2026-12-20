import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Field } from '@astryxdesign/core/Field'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { ArrowLeft, FileText } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { ACCOUNT_COLORS, ACCOUNT_TYPES, NON_LEDGER_ACCOUNT_TYPES, SUPPORTED_CURRENCIES, accountTypeLabelKey } from '@/lib/constants'
import { extractErrorMessage } from '@/lib/errors'
import { formatDate } from '@/lib/utils'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { FileDropZone } from '@/components/shared/FileDropZone'
import { useImportActualBudget, usePlanActualImport, usePreviewActualBudget } from '@/features/actual/hooks'
import type {
  ActualAccountMapping,
  ActualAccountPreview,
  ActualCategoryMapping,
  ActualImportPlan,
  ActualImportRequest,
  ActualImportResult,
  ActualImportWarning,
  ActualPreviewResponse,
} from '@/features/actual/types'
import type { AccountType } from '@/types/api'

/**
 * Actual holds cash ledgers, so it cannot target a non-ledger account. A loan is refused too: it
 * is stored as the positive amount owed, so Actual's negative ledger would count as wealth.
 */
const NON_LEDGER_TYPES: AccountType[] = [...NON_LEDGER_ACCOUNT_TYPES, 'LOAN']
const LEDGER_ACCOUNT_TYPES = ACCOUNT_TYPES.filter(({ value }) => !NON_LEDGER_TYPES.includes(value))
const RESULT_KEYS = ['accountsCreated', 'accountsMapped', 'accountsSkipped', 'categoriesCreated', 'transactionsImported', 'transactionsSkipped', 'transactionsDeleted', 'transactionsMoved'] as const
const ACCOUNT_ACTIONS: { value: ActualAccountMapping['action']; labelKey: string }[] = [
  { value: 'SKIP', labelKey: 'sync.actual.skip' },
  { value: 'MAP_EXISTING', labelKey: 'sync.actual.mapExisting' },
  { value: 'CREATE_NEW', labelKey: 'sync.actual.createNew' },
]
/** Names the field's 100-character limit, which Astryx's TextInput takes through its rest props. */
const NAME_LIMIT = { maxLength: 100 } as Record<string, unknown>

function isPreview(data: unknown): data is ActualPreviewResponse {
  const value = data as Partial<ActualPreviewResponse> | null
  return !!value && typeof value.fileToken === 'string' && Array.isArray(value.accounts)
    && Array.isArray(value.categories) && Array.isArray(value.existingAccounts)
    && Array.isArray(value.actualAccountIds) && Array.isArray(value.existingCategories)
    && Array.isArray(value.sampleTransactions) && typeof value.totalTransactions === 'number'
}

function isPlan(data: unknown): data is ActualImportPlan {
  const value = data as Partial<ActualImportPlan> | null
  return !!value && typeof value.transactionsToAdd === 'number' && typeof value.transactionsToDelete === 'number'
    && typeof value.transactionsToMove === 'number' && Array.isArray(value.warnings)
    && typeof value.largeDeletion === 'boolean'
}

/**
 * An account an Actual import created belongs to the source account it was created for: offered
 * to another source, a re-import of its own file would treat that source's rows as its ledger.
 */
function compatibleAccounts(preview: ActualPreviewResponse, account: ActualAccountPreview, currency: string) {
  const actualAccountIds = new Set(preview.actualAccountIds)
  return preview.existingAccounts.filter((item) => item.currency === currency && !NON_LEDGER_TYPES.includes(item.type)
    && (!actualAccountIds.has(item.id) || item.id === account.importedAccountId))
}

function initialAccountMappings(preview: ActualPreviewResponse, currency: string): ActualAccountMapping[] {
  return preview.accounts.map((account, index) => {
    const compatible = compatibleAccounts(preview, account, currency)
    // The account an earlier import created for this very source wins over a same-name account.
    const match = compatible.find((item) => item.id === account.importedAccountId)
      ?? compatible.find((item) => item.name === account.name)
    // newAccount is kept even when mapping to an existing account, so switching back to
    // "create" restores the suggested details; the request strips it for other actions.
    return {
      sourceId: account.sourceId,
      action: match ? 'MAP_EXISTING' : 'CREATE_NEW',
      targetAccountId: match?.id,
      newAccount: {
        name: account.name.slice(0, 100),
        type: account.suggestedType,
        currency,
        color: ACCOUNT_COLORS[index % ACCOUNT_COLORS.length],
      },
    }
  })
}

function initialCategoryMappings(preview: ActualPreviewResponse): ActualCategoryMapping[] {
  return preview.categories.map((category) => {
    const kind = category.income ? 'INCOME' : 'EXPENSE'
    const match = preview.existingCategories.find((item) => item.name === category.name && item.kind === kind && !item.archived)
    return match
      ? { sourceId: category.sourceId, action: 'MAP_EXISTING', targetCategoryId: match.id }
      : { sourceId: category.sourceId, action: 'CREATE_NEW', name: category.name.slice(0, 100) }
  })
}

export function ActualBudgetTab() {
  const { t } = useTranslation()
  const money = useMoney()
  const previewMutation = usePreviewActualBudget()
  const planMutation = usePlanActualImport()
  const importMutation = useImportActualBudget()
  const [file, setFile] = useState<File | null>(null)
  // Preview and Import are never greyed out for something missing: a press says what, under
  // the file for the first, over the buttons for the second.
  const [fileAttempted, setFileAttempted] = useState(false)
  const [importAttempted, setImportAttempted] = useState(false)
  const [preview, setPreview] = useState<ActualPreviewResponse | null>(null)
  const [currency, setCurrency] = useState('EUR')
  const [accountMappings, setAccountMappings] = useState<ActualAccountMapping[]>([])
  const [categoryMappings, setCategoryMappings] = useState<ActualCategoryMapping[]>([])
  const [error, setError] = useState<string | null>(null)
  const [confirmOpen, setConfirmOpen] = useState(false)
  const [plan, setPlan] = useState<ActualImportPlan | null>(null)
  const [result, setResult] = useState<ActualImportResult | null>(null)

  const busy = previewMutation.isPending || planMutation.isPending || importMutation.isPending

  function selectFile(selected: File | undefined) {
    if (!selected || busy) return
    setFile(selected)
    setError(null)
  }

  async function handlePreview() {
    if (busy) return
    if (!file) {
      setFileAttempted(true)
      return
    }
    setError(null)
    try {
      const data = await previewMutation.mutateAsync(file)
      if (!isPreview(data)) throw new Error(t('sync.actual.errors.invalidPreview'))
      const budgetCurrency = data.currency ?? 'EUR'
      setPreview(data)
      setCurrency(budgetCurrency)
      setAccountMappings(initialAccountMappings(data, budgetCurrency))
      setCategoryMappings(initialCategoryMappings(data))
    } catch (cause) {
      setError(extractErrorMessage(cause, t('sync.actual.errors.previewFailed')))
    }
  }

  function changeCurrency(next: string) {
    setCurrency(next)
    setAccountMappings((current) => current.map((mapping) => ({
      ...mapping,
      targetAccountId: undefined,
      newAccount: mapping.newAccount && { ...mapping.newAccount, currency: next },
    })))
  }

  function updateAccount(index: number, patch: Partial<ActualAccountMapping>) {
    setAccountMappings((current) => current.map((mapping, i) => (i === index ? { ...mapping, ...patch } : mapping)))
  }

  function updateCategory(index: number, patch: Partial<ActualCategoryMapping>) {
    setCategoryMappings((current) => current.map((mapping, i) => (i === index ? { ...mapping, ...patch } : mapping)))
  }

  function buildRequest(fileToken: string, acknowledgeLargeDeletion: boolean): ActualImportRequest {
    return {
      fileToken,
      currency,
      acknowledgeLargeDeletion,
      accountMappings: accountMappings.map((mapping) => ({
        sourceId: mapping.sourceId,
        action: mapping.action,
        ...(mapping.action === 'MAP_EXISTING' && { targetAccountId: mapping.targetAccountId }),
        ...(mapping.action === 'CREATE_NEW' && { newAccount: mapping.newAccount }),
      })),
      categoryMappings: categoryMappings.map((mapping) => ({
        sourceId: mapping.sourceId,
        action: mapping.action,
        ...(mapping.action === 'MAP_EXISTING' && { targetCategoryId: mapping.targetCategoryId }),
        ...(mapping.action === 'CREATE_NEW' && { name: mapping.name?.trim() }),
      })),
    }
  }

  /** The dry run tells the user what a re-import deletes and moves before they confirm. */
  async function reviewImport() {
    if (!preview || busy) return
    setError(null)
    try {
      const data = await planMutation.mutateAsync(buildRequest(preview.fileToken, false))
      if (!isPlan(data)) throw new Error(t('sync.actual.errors.importFailed'))
      setPlan(data)
      setConfirmOpen(true)
    } catch (cause) {
      setError(extractErrorMessage(cause, t('sync.actual.errors.importFailed')))
    }
  }

  async function executeImport() {
    if (!preview || importMutation.isPending) return
    setError(null)
    try {
      // The dialog only confirms a large deletion once the user typed its row count.
      setResult(await importMutation.mutateAsync(buildRequest(preview.fileToken, !!plan?.largeDeletion)))
    } catch (cause) {
      setError(extractErrorMessage(cause, t('sync.actual.errors.importFailed')))
    } finally {
      setConfirmOpen(false)
    }
  }

  function warningText(warning: ActualImportWarning) {
    return t(`sync.actual.warnings.${warning.reason}`, { count: warning.count })
  }

  function reset() {
    if (busy) return
    setFileAttempted(false)
    setImportAttempted(false)
    previewMutation.reset()
    planMutation.reset()
    importMutation.reset()
    setFile(null)
    setPreview(null)
    setAccountMappings([])
    setCategoryMappings([])
    setResult(null)
    setError(null)
  }

  const hasWork = accountMappings.some((mapping) => mapping.action !== 'SKIP')
  const mappingsValid = accountMappings.every((mapping) =>
    mapping.action === 'SKIP'
    || (mapping.action === 'MAP_EXISTING' ? mapping.targetAccountId != null : !!mapping.newAccount?.name.trim()))
    && categoryMappings.every((mapping) =>
      mapping.action === 'UNCATEGORIZED'
      || (mapping.action === 'MAP_EXISTING' ? mapping.targetCategoryId != null : !!mapping.name?.trim()))
  const held = !hasWork || !mappingsValid
  const accountNames = new Map(preview?.accounts.map((account) => [account.sourceId, account.name]))

  return (
    <div className="flex flex-col gap-5">
      {error && <Banner status="error" role="alert" title={error} />}

      {!preview && !result && (
        <div className="flex flex-col gap-4">
          <FileDropZone
            title={t('sync.actual.upload')}
            hint={t('sync.actual.uploadHint')}
            chooseLabel={t('sync.actual.chooseFile')}
            accept=".zip,.sqlite,application/zip"
            inputLabel={t('sync.actual.file')}
            disabled={busy}
            onFile={selectFile}
          />
          {file && (
            <span className="flex min-w-0 items-center gap-2">
              <span aria-hidden className="flex shrink-0 text-muted-foreground"><Icon icon={FileText} size="sm" /></span>
              <Text maxLines={1}>{file.name}</Text>
            </span>
          )}
          {fileAttempted && !file && (
            <FieldStatus type="error" variant="detached" message={t('sync.fileMissing')} />
          )}
          <Button
            label={t('sync.actual.preview')}
            variant="primary"
            width="100%"
            isLoading={previewMutation.isPending}
            isDisabled={busy}
            onClick={() => void handlePreview()}
          />
        </div>
      )}

      {preview && !result && (
        <div className="flex flex-col gap-6">
          <div className="flex flex-col gap-1">
            <Text>{t('sync.actual.summary', { count: preview.totalTransactions })}</Text>
            {preview.transferTransactions > 0 && (
              <p role="status">
                <Text type="supporting" color="secondary">
                  {t('sync.actual.transfersNeutral', { count: preview.transferTransactions })}
                </Text>
              </p>
            )}
            {preview.currency && (
              <Text type="supporting" color="secondary">
                {t('common.labelColon', { label: t('sync.actual.currency') })} {preview.currency}
              </Text>
            )}
          </div>

          {/* A budget that records no currency is asked for one: it sets the new accounts' and
              narrows the accounts offered for matching. */}
          {!preview.currency && (
            <Selector
              id="actual-currency"
              label={t('sync.actual.currency')}
              description={t('sync.actual.currencyHint')}
              options={SUPPORTED_CURRENCIES.map((code) => ({ value: code, label: code }))}
              value={currency}
              onChange={changeCurrency}
              presentation="adaptive"
              width="100%"
            />
          )}

          <section aria-labelledby="actual-accounts" className="flex flex-col gap-3">
            <Heading level={2} id="actual-accounts">{t('sync.actual.accounts')}</Heading>
            <Text color="secondary">{t('sync.actual.accountsIntro')}</Text>
            <ul className="flex flex-col divide-y divide-border">
              {preview.accounts.map((account, index) => {
                const mapping = accountMappings[index]
                const compatible = compatibleAccounts(preview, account, currency)
                const actionId = `actual-action-${index}`
                return (
                  <li key={account.sourceId} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                    <div className="flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        {/* Two lines before the cut: the name is what tells the rows apart. */}
                        <Text weight="medium" display="block" maxLines={2}>{account.name}</Text>
                        {/* One fact a line: joined by « · », they read as one run. */}
                        {[
                          t('sync.actual.operations', { count: account.transactionCount }),
                          account.offBudget && t('sync.actual.offBudget'),
                          account.closed && t('sync.actual.closed'),
                        ].filter((line): line is string => Boolean(line)).map((line) => (
                          <Text key={line} type="supporting" color="secondary" display="block">{line}</Text>
                        ))}
                      </div>
                      <Text weight="semibold" hasTabularNumbers className="shrink-0">{money.amount(account.balance, currency)}</Text>
                    </div>

                    <Field
                      label={t('sync.actual.accountAction', { name: account.name })}
                      isLabelHidden
                      inputID={actionId}
                      labelID={`${actionId}-label`}
                      isGroupLabel
                    >
                      <SegmentedControl
                        id={actionId}
                        label={t('sync.actual.accountAction', { name: account.name })}
                        value={mapping.action}
                        onChange={(value) => updateAccount(index, { action: value as ActualAccountMapping['action'] })}
                        layout="fill"
                      >
                        {ACCOUNT_ACTIONS.map(({ value, labelKey }) => (
                          <SegmentedControlItem key={value} value={value} label={t(labelKey)} />
                        ))}
                      </SegmentedControl>
                    </Field>

                    {mapping.action === 'MAP_EXISTING' && (
                      <Selector
                        id={`actual-target-${index}`}
                        label={t('sync.actual.targetAccount')}
                        placeholder={t('sync.actual.chooseAccount')}
                        options={compatible.map((item) => ({
                          value: String(item.id),
                          label: item.name,
                          // On a line of its own: the kind and the balance tell apart two accounts
                          // of the same name, and a phone would cut a long line.
                          description: `${t(accountTypeLabelKey(item.type))} · ${money.amount(item.currentBalance, item.currency)}`,
                        }))}
                        value={mapping.targetAccountId != null ? String(mapping.targetAccountId) : undefined}
                        onChange={(value) => updateAccount(index, { targetAccountId: value ? Number(value) : undefined })}
                        description={account.importedAccountId != null && mapping.targetAccountId === account.importedAccountId
                          ? t('sync.actual.previouslyImported')
                          : undefined}
                        presentation="adaptive"
                        width="100%"
                      />
                    )}

                    {mapping.action === 'CREATE_NEW' && mapping.newAccount && (
                      <div className="grid gap-3 sm:grid-cols-2">
                        <TextInput
                          {...NAME_LIMIT}
                          id={`actual-account-name-${index}`}
                          label={t('sync.actual.accountName')}
                          value={mapping.newAccount.name}
                          onChange={(value) => updateAccount(index, { newAccount: { ...mapping.newAccount!, name: value } })}
                        />
                        <Selector
                          id={`actual-account-type-${index}`}
                          label={t('sync.actual.accountType')}
                          options={LEDGER_ACCOUNT_TYPES.map((type) => ({ value: type.value, label: t(type.labelKey) }))}
                          value={mapping.newAccount.type}
                          onChange={(value) => updateAccount(index, { newAccount: { ...mapping.newAccount!, type: value as AccountType } })}
                          presentation="adaptive"
                          width="100%"
                        />
                      </div>
                    )}
                  </li>
                )
              })}
            </ul>
          </section>

          <section aria-labelledby="actual-categories" className="flex flex-col gap-3">
            <Heading level={2} id="actual-categories">{t('sync.actual.categories')}</Heading>
            <Text color="secondary">{t('sync.actual.categoriesIntro')}</Text>
            <ul className="flex flex-col divide-y divide-border">
              {preview.categories.map((category, index) => {
                const mapping = categoryMappings[index]
                const kind = category.income ? 'INCOME' : 'EXPENSE'
                return (
                  <li key={category.sourceId} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                    <div className="min-w-0">
                      <Text weight="medium" display="block" maxLines={2}>{category.name}</Text>
                      {/* Its group and kind in two words, then the count on a line of its own. */}
                      <Text type="supporting" color="secondary" display="block">
                        {[category.groupName, t(category.income ? 'sync.actual.income' : 'sync.actual.expense')].filter(Boolean).join(' · ')}
                      </Text>
                      <Text type="supporting" color="secondary" display="block">
                        {t('sync.actual.operations', { count: category.transactionCount })}
                      </Text>
                    </div>
                    {/* The row names the category: its fields need no visible label of their own. */}
                    <div className="grid gap-3 sm:grid-cols-2">
                      <Selector
                        id={`actual-category-action-${index}`}
                        label={t('sync.actual.categoryAction', { name: category.name })}
                        isLabelHidden
                        options={[
                          { value: 'CREATE_NEW', label: t('sync.actual.createCategory') },
                          { value: 'MAP_EXISTING', label: t('sync.actual.mapExistingCategory') },
                          { value: 'UNCATEGORIZED', label: t('sync.actual.uncategorized') },
                        ]}
                        value={mapping.action}
                        onChange={(value) => updateCategory(index, {
                          action: value as ActualCategoryMapping['action'],
                          targetCategoryId: undefined,
                          name: mapping.name ?? category.name.slice(0, 100),
                        })}
                        presentation="adaptive"
                        width="100%"
                      />
                      {mapping.action === 'CREATE_NEW' && (
                        <TextInput
                          {...NAME_LIMIT}
                          id={`actual-category-name-${index}`}
                          label={t('sync.actual.categoryName', { name: category.name })}
                          isLabelHidden
                          value={mapping.name ?? ''}
                          onChange={(value) => updateCategory(index, { name: value })}
                        />
                      )}
                      {mapping.action === 'MAP_EXISTING' && (
                        <Selector
                          id={`actual-category-target-${index}`}
                          label={t('sync.actual.targetCategory', { name: category.name })}
                          isLabelHidden
                          placeholder={t('sync.actual.chooseCategory')}
                          options={preview.existingCategories
                            .filter((item) => item.kind === kind && !item.archived)
                            .map((item) => ({ value: String(item.id), label: item.name }))}
                          value={mapping.targetCategoryId != null ? String(mapping.targetCategoryId) : undefined}
                          onChange={(value) => updateCategory(index, { targetCategoryId: value ? Number(value) : undefined })}
                          presentation="adaptive"
                          width="100%"
                        />
                      )}
                    </div>
                  </li>
                )
              })}
            </ul>
          </section>

          <section aria-labelledby="actual-samples" className="flex flex-col gap-3">
            <Heading level={2} id="actual-samples">{t('sync.actual.sampleTransactions')}</Heading>
            <ul className="flex flex-col divide-y divide-border">
              {preview.sampleTransactions.map((transaction) => (
                <li key={transaction.sourceId} className="flex items-start justify-between gap-3 py-3 first:pt-0 last:pb-0">
                  <div className="flex min-w-0 flex-col items-start">
                    <span className="flex flex-wrap items-center gap-2">
                      <Text weight="medium">{transaction.payee || t('sync.actual.noPayee')}</Text>
                      {/* Said once, beside the payee: these rows never count as income or spending. */}
                      {transaction.kind === 'TRANSFER' && <Badge label={t('sync.actual.transfer')} />}
                      {transaction.kind === 'STARTING_BALANCE' && <Badge label={t('sync.actual.startingBalance')} />}
                    </span>
                    {transaction.notes && <Text type="supporting" color="secondary" display="block">{transaction.notes}</Text>}
                    <Text type="supporting" color="secondary" display="block">
                      {formatDate(transaction.date)} · {accountNames.get(transaction.accountSourceId)}
                    </Text>
                  </div>
                  <Text hasTabularNumbers className="shrink-0">{money.amount(transaction.amount, currency)}</Text>
                </li>
              ))}
            </ul>
          </section>

          {/* What holds the import back, said once Import is pressed, where the member looks. */}
          {importAttempted && held && (
            <FieldStatus
              type="error"
              variant="detached"
              message={t(!hasWork ? 'sync.actual.nothingToImport' : 'sync.actual.incomplete')}
            />
          )}

          {/* After the review, where it ends, as the Finary and HomeBank imports. */}
          <div className="flex justify-between gap-2">
            <Button
              label={t('sync.actual.restart')}
              icon={<Icon icon={ArrowLeft} />}
              variant="secondary"
              isDisabled={busy}
              onClick={reset}
            />
            <Button
              label={t('sync.actual.import')}
              variant="primary"
              isLoading={planMutation.isPending}
              isDisabled={busy}
              onClick={() => (held ? setImportAttempted(true) : void reviewImport())}
            />
          </div>
        </div>
      )}

      {result && (
        <div className="flex flex-col gap-5">
          {/* Counts, not money: one ink for all, the labels say which is which. Rows rather than
              tiles, so a label that wraps on a phone never pushes its number out of line. */}
          <dl className="flex flex-col divide-y divide-border">
            {RESULT_KEYS.map((key) => (
              <div key={key} className="flex items-baseline justify-between gap-3 py-2 first:pt-0">
                <dt><Text color="secondary">{t(`sync.actual.${key}`)}</Text></dt>
                <dd><Text weight="semibold" hasTabularNumbers>{result[key]}</Text></dd>
              </div>
            ))}
          </dl>
          {/* Information, not an alarm: nothing was changed for these rows. */}
          {result.warnings.map((warning) => (
            <p key={warning.reason} role="status">
              <Text type="supporting" color="secondary">{warningText(warning)}</Text>
            </p>
          ))}
          <div>
            <Button label={t('sync.actual.done')} variant="primary" onClick={reset} />
          </div>
        </div>
      )}

      {/* The button names what it does, as the one that opened the dialog. */}
      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={t('sync.actual.confirmTitle')}
        // What the answer rests on: the warning when the import erases much of a ledger, then the
        // dry run's figures. The rows kept aside and the rules behind it all follow the phrase field.
        description={plan ? (
          <>
            {plan.largeDeletion && (
              <Banner
                status="warning"
                title={t('sync.actual.largeDeletionTitle')}
                description={t('sync.actual.largeDeletion', { count: plan.transactionsToDelete })}
              />
            )}
            <Text display="block">
              {t('sync.actual.planSummary', {
                added: plan.transactionsToAdd,
                deleted: plan.transactionsToDelete,
                moved: plan.transactionsToMove,
              })}
            </Text>
          </>
        ) : ''}
        details={plan && (
          <>
            {plan.warnings.map((warning) => (
              <Text key={warning.reason} type="supporting" color="secondary" display="block">{warningText(warning)}</Text>
            ))}
            <Text type="supporting" color="secondary" display="block">{t('sync.actual.confirmDescription')}</Text>
          </>
        )}
        confirmLabel={t('sync.actual.import')}
        onConfirm={executeImport}
        loading={importMutation.isPending}
        variant={plan?.largeDeletion ? 'destructive' : 'default'}
        confirmPhrase={plan?.largeDeletion ? String(plan.transactionsToDelete) : undefined}
      />
    </div>
  )
}
