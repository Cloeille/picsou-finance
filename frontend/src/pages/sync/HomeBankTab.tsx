import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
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
import { formatDate } from '@/lib/utils'
import { extractErrorMessage } from '@/lib/errors'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { FileDropZone } from '@/components/shared/FileDropZone'
import { useImportHomeBank, usePreviewHomeBank } from '@/features/homebank/hooks'
import type {
  HomeBankAccountMapping,
  HomeBankAccountMappingAction,
  HomeBankAccountPreview,
  HomeBankCategoryMapping,
  HomeBankCategoryPreview,
  HomeBankPreviewResponse,
} from '@/features/homebank/types'
import type { AccountType } from '@/types/api'

const allowedAccountTypes = ACCOUNT_TYPES.filter(({ value }) => !NON_LEDGER_ACCOUNT_TYPES.includes(value))
const intlSupportedValuesOf = (Intl as typeof Intl & { supportedValuesOf?: (key: 'currency') => string[] }).supportedValuesOf
const validCurrencyCodes = new Set(intlSupportedValuesOf?.call(Intl, 'currency') ?? SUPPORTED_CURRENCIES)

function isValidCurrencyCode(code: string) {
  return validCurrencyCodes.has(code)
}

const ACCOUNT_ACTIONS: { value: HomeBankAccountMappingAction; labelKey: string }[] = [
  { value: 'SKIP', labelKey: 'sync.homebank.skip' },
  { value: 'MAP_EXISTING', labelKey: 'sync.homebank.mapExisting' },
  { value: 'CREATE_NEW', labelKey: 'sync.homebank.createNew' },
]

/** What a new account starts as when the member picks Create: the file's own name and kind. */
function newAccountFor(account: HomeBankAccountPreview, color?: string): NonNullable<HomeBankAccountMapping['newAccount']> {
  const type = allowedAccountTypes.some(item => item.value === account.suggestedType) ? account.suggestedType : 'OTHER'
  return { name: account.name, type, provider: account.institution || undefined, currency: account.currency, color }
}

export function HomeBankTab() {
  const { t } = useTranslation()
  const money = useMoney()
  const previewMutation = usePreviewHomeBank()
  const importMutation = useImportHomeBank()
  const previewInFlightRef = useRef(false)
  const [file, setFile] = useState<File | null>(null)
  // Preview and Import are never greyed out for something missing: a press says what, under
  // the file for the first, over the buttons for the second.
  const [fileAttempted, setFileAttempted] = useState(false)
  const [importAttempted, setImportAttempted] = useState(false)
  const [password, setPassword] = useState('')
  const [currency, setCurrency] = useState('')
  const [preview, setPreview] = useState<HomeBankPreviewResponse | null>(null)
  const [accountMappings, setAccountMappings] = useState<HomeBankAccountMapping[]>([])
  const [categoryMappings, setCategoryMappings] = useState<HomeBankCategoryMapping[]>([])
  const [error, setError] = useState<string | null>(null)
  const [confirmOpen, setConfirmOpen] = useState(false)
  const [result, setResult] = useState<Awaited<ReturnType<typeof importMutation.mutateAsync>> | null>(null)

  async function handlePreview() {
    const isQif = file?.name.toLowerCase().endsWith('.qif') ?? false
    const normalizedCurrency = currency.trim().toUpperCase()
    if (previewInFlightRef.current || previewMutation.isPending) return
    if (!file || (isQif && !isValidCurrencyCode(normalizedCurrency))) {
      setFileAttempted(true)
      return
    }
    previewInFlightRef.current = true
    setError(null)
    try {
      const data = await previewMutation.mutateAsync({ file, password: isQif ? undefined : password || undefined, currency: isQif ? normalizedCurrency : undefined })
      if (!data || typeof data.fileToken !== 'string' || !Array.isArray(data.accounts) || !Array.isArray(data.categories)
        || !Array.isArray(data.existingAccounts) || !Array.isArray(data.existingCategories) || !Array.isArray(data.sampleTransactions)
        || typeof data.totalTransactions !== 'number' || typeof data.forecastTransactions !== 'number') {
        throw new Error(t('sync.homebank.errors.invalidPreview'))
      }
      setPreview(data)
      setPassword('')
      setAccountMappings(data.accounts.map((account, index) => {
        const exact = data.existingAccounts.find(item => item.name === account.name && item.currency === account.currency && isLedgerType(item.type))
        return exact
          ? { sourceId: account.sourceId, action: 'MAP_EXISTING', targetAccountId: exact.id }
          : { sourceId: account.sourceId, action: 'CREATE_NEW', newAccount: newAccountFor(account, ACCOUNT_COLORS[index % ACCOUNT_COLORS.length]) }
      }))
      setCategoryMappings(data.categories.map(category => {
        const parent = data.categories.find(item => item.sourceId === category.parentSourceId)
        const parentKindMismatch = !!parent && parent.income !== category.income && !category.kindInferred
        const exact = data.existingCategories.find(item => item.name === category.name && kindAccepts(category, item.kind) && !item.archived)
        return exact && !parentKindMismatch
          ? { sourceId: category.sourceId, action: 'MAP_EXISTING', targetCategoryId: exact.id }
          : { sourceId: category.sourceId, action: 'CREATE_NEW', name: category.name }
      }))
    } catch (cause) {
      setError(extractErrorMessage(cause, t('sync.homebank.errors.previewFailed')))
    } finally {
      previewInFlightRef.current = false
    }
  }

  function isLedgerType(type: AccountType) {
    return !NON_LEDGER_ACCOUNT_TYPES.includes(type)
  }

  function updateAccount(index: number, patch: Partial<HomeBankAccountMapping>) {
    setAccountMappings(current => current.map((mapping, itemIndex) => itemIndex === index ? { ...mapping, ...patch } : mapping))
  }

  function setAccountAction(index: number, account: HomeBankAccountPreview, action: HomeBankAccountMappingAction) {
    const mapping = accountMappings[index]
    if (action === 'SKIP') updateAccount(index, { action, targetAccountId: undefined, newAccount: undefined })
    else if (action === 'MAP_EXISTING') updateAccount(index, { action, newAccount: undefined })
    // Back to Create keeps what was typed for this account before, if anything.
    else updateAccount(index, { action, targetAccountId: undefined, newAccount: mapping.newAccount ?? newAccountFor(account) })
  }

  function updateCategory(index: number, patch: Partial<HomeBankCategoryMapping>) {
    setCategoryMappings(current => current.map((mapping, itemIndex) => itemIndex === index ? { ...mapping, ...patch } : mapping))
  }

  function hasParentKindMismatch(sourceId: string) {
    const category = preview?.categories.find(item => item.sourceId === sourceId)
    const parent = preview?.categories.find(item => item.sourceId === category?.parentSourceId)
    return !!category && !!parent && category.income !== parent.income && !category.kindInferred
  }

  function kindAccepts(category: HomeBankCategoryPreview, kind: string) {
    return category.kindInferred ? kind === 'INCOME' || kind === 'EXPENSE' : kind === (category.income ? 'INCOME' : 'EXPENSE')
  }

  async function executeImport() {
    if (!preview || importMutation.isPending) return
    setError(null)
    try {
      const imported = await importMutation.mutateAsync({ fileToken: preview.fileToken, accountMappings, categoryMappings })
      setResult(imported)
      setConfirmOpen(false)
    } catch (cause) {
      setError(extractErrorMessage(cause, t('sync.homebank.errors.importFailed')))
      setConfirmOpen(false)
    }
  }

  function resetWizard() {
    if (previewInFlightRef.current || importMutation.isPending) return
    setFileAttempted(false)
    setImportAttempted(false)
    previewMutation.reset()
    importMutation.reset()
    setFile(null)
    setPassword('')
    setCurrency('')
    setPreview(null)
    setAccountMappings([])
    setCategoryMappings([])
    setResult(null)
    setError(null)
    setConfirmOpen(false)
  }

  function selectFile(selected: File | undefined) {
    if (!selected || previewInFlightRef.current || importMutation.isPending) return
    previewMutation.reset()
    importMutation.reset()
    setFile(selected)
    setPassword('')
    setCurrency('')
    setPreview(null)
    setResult(null)
    setError(null)
  }

  const busy = previewMutation.isPending || importMutation.isPending
  const isQif = file?.name.toLowerCase().endsWith('.qif') ?? false
  const normalizedCurrency = currency.trim().toUpperCase()
  const qifCurrencyValid = isValidCurrencyCode(normalizedCurrency)
  const hasWork = accountMappings.some(mapping => mapping.action !== 'SKIP')
  const mappingsValid = accountMappings.every(mapping => mapping.action === 'SKIP' || (mapping.action === 'MAP_EXISTING' ? mapping.targetAccountId != null : !!mapping.newAccount?.name.trim()))
    && categoryMappings.every(mapping => mapping.action === 'UNCATEGORIZED' || (mapping.action === 'MAP_EXISTING' ? mapping.targetCategoryId != null : !!mapping.name?.trim() && !hasParentKindMismatch(mapping.sourceId)))

  const held = !hasWork || !mappingsValid
  // The reason shown under the review, most specific first: a flagged category left on Create is
  // fixed differently from a missing choice.
  const heldReason = !hasWork
    ? 'sync.homebank.nothingToImport'
    : categoryMappings.some(mapping => mapping.action === 'CREATE_NEW' && hasParentKindMismatch(mapping.sourceId))
      ? 'sync.homebank.kindMismatchPending'
      : 'sync.homebank.incomplete'

  return (
    <div className="flex flex-col gap-5">
      {error && <Banner status="error" role="alert" title={error} />}

      {!preview && !result && (
        <div className="flex flex-col gap-4">
          <FileDropZone
            title={t('sync.homebank.upload')}
            hint={t('sync.homebank.uploadHint')}
            chooseLabel={t('sync.homebank.chooseFile')}
            accept=".hbk,.hbexport,.qif"
            inputLabel={t('sync.homebank.file')}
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
          {/* A QIF names no currency, so it is asked for; an iOS backup may be locked by a password. */}
          {isQif ? (
            <>
              <TextInput
                {...({ maxLength: 3 } as Record<string, unknown>)}
                id="homebank-currency"
                label={t('sync.homebank.currency')}
                isRequired
                autoComplete="off"
                autoCapitalize="characters"
                placeholder={t('sync.homebank.currencyPlaceholder')}
                value={currency}
                onChange={(value) => setCurrency(value.toUpperCase().replace(/[^A-Z]/g, '').slice(0, 3))}
                status={fileAttempted && !qifCurrencyValid
                  ? { type: 'error', message: t('sync.homebank.currencyInvalid') }
                  : undefined}
              />
              <Text type="supporting" color="secondary">{t('sync.homebank.qifLimitations')}</Text>
            </>
          ) : (
            <TextInput
              id="homebank-password"
              type="password"
              label={t('sync.homebank.password')}
              // Only a locked backup has one: Astryx says so beside the label.
              isOptional
              autoComplete="new-password"
              value={password}
              onChange={setPassword}
            />
          )}
          <Button
            label={t('sync.homebank.preview')}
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
            <Text>{t('sync.homebank.summary', { count: preview.totalTransactions })}</Text>
            {preview.forecastTransactions > 0 && (
              <p role="status">
                <Text type="supporting" color="secondary">
                  {t('sync.homebank.forecastsSkipped', { count: preview.forecastTransactions })}
                </Text>
              </p>
            )}
          </div>

          <section aria-labelledby="homebank-accounts" className="flex flex-col gap-3">
            <Heading level={2} id="homebank-accounts">{t('sync.homebank.accounts')}</Heading>
            <Text color="secondary">{t('sync.homebank.accountsIntro')}</Text>
            <ul className="flex flex-col divide-y divide-border">
              {preview.accounts.map((account, index) => {
                const mapping = accountMappings[index]
                const compatible = preview.existingAccounts.filter(item => item.currency === account.currency && isLedgerType(item.type))
                const actionId = `homebank-action-${index}`
                return (
                  <li key={account.sourceId} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                    <div className="flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        {/* Two lines before the cut: the name is what tells the rows apart. */}
                        <Text weight="medium" display="block" maxLines={2}>{account.name}</Text>
                        <Text type="supporting" color="secondary" display="block">
                          {[account.institution, account.currency, t('sync.homebank.operations', { count: account.transactionCount })]
                            .filter(Boolean).join(' · ')}
                        </Text>
                        {/* Under the name rather than beside the balance, so a phone leaves the
                            name the width it needs. */}
                        <Text type="supporting" color="secondary" display="block" hasTabularNumbers>
                          {t('common.labelColon', { label: t('sync.homebank.initialBalance') })} {money.amount(account.initialBalance, account.currency)}
                        </Text>
                      </div>
                      <Text weight="semibold" hasTabularNumbers className="shrink-0">{money.amount(account.balance, account.currency)}</Text>
                    </div>

                    <Field
                      label={t('sync.homebank.accountAction', { name: account.name })}
                      isLabelHidden
                      inputID={actionId}
                      labelID={`${actionId}-label`}
                      isGroupLabel
                    >
                      <SegmentedControl
                        id={actionId}
                        label={t('sync.homebank.accountAction', { name: account.name })}
                        value={mapping.action}
                        onChange={(value) => setAccountAction(index, account, value as HomeBankAccountMappingAction)}
                        layout="fill"
                      >
                        {ACCOUNT_ACTIONS.map(({ value, labelKey }) => (
                          <SegmentedControlItem key={value} value={value} label={t(labelKey)} />
                        ))}
                      </SegmentedControl>
                    </Field>

                    {mapping.action === 'MAP_EXISTING' && (
                      <Selector
                        id={`homebank-target-${index}`}
                        label={t('sync.homebank.targetAccount')}
                        placeholder={t('sync.homebank.chooseAccount')}
                        options={compatible.map(item => ({
                          value: String(item.id),
                          label: item.name,
                          // On a line of its own: the kind and the balance tell apart two accounts
                          // of the same name, and a phone would cut a long line.
                          description: `${t(accountTypeLabelKey(item.type))} · ${money.amount(item.currentBalance, item.currency)}`,
                        }))}
                        value={mapping.targetAccountId != null ? String(mapping.targetAccountId) : undefined}
                        onChange={(value) => updateAccount(index, { targetAccountId: value ? Number(value) : undefined })}
                        presentation="adaptive"
                        width="100%"
                      />
                    )}

                    {mapping.action === 'CREATE_NEW' && mapping.newAccount && (
                      <div className="grid gap-3 sm:grid-cols-2">
                        <TextInput
                          id={`homebank-new-name-${index}`}
                          label={t('sync.homebank.accountName')}
                          value={mapping.newAccount.name}
                          onChange={(value) => updateAccount(index, { newAccount: { ...mapping.newAccount!, name: value } })}
                        />
                        <Selector
                          id={`homebank-new-type-${index}`}
                          label={t('sync.homebank.accountType')}
                          options={allowedAccountTypes.map(type => ({ value: type.value, label: t(type.labelKey) }))}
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

          <section aria-labelledby="homebank-categories" className="flex flex-col gap-3">
            <Heading level={2} id="homebank-categories">{t('sync.homebank.categories')}</Heading>
            <Text color="secondary">{t('sync.homebank.categoriesIntro')}</Text>
            <ul className="flex flex-col divide-y divide-border">
              {preview.categories.map((category, index) => {
                const mapping = categoryMappings[index]
                return (
                  <li key={category.sourceId} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                    <div className="min-w-0">
                      <Text weight="medium" display="block" maxLines={2}>{category.name}</Text>
                      <Text type="supporting" color="secondary" display="block">
                        {t(category.income ? 'sync.homebank.income' : 'sync.homebank.expense')} · {t('sync.homebank.operations', { count: category.transactionCount })}
                      </Text>
                    </div>
                    {/* Only while the row still says Create: once the member has chosen another
                        way, the warning has done its job. */}
                    {mapping.action === 'CREATE_NEW' && hasParentKindMismatch(category.sourceId) && (
                      <Banner
                        status="warning"
                        role="alert"
                        title={t('sync.homebank.categoryParentKindMismatchTitle')}
                        description={t('sync.homebank.categoryParentKindMismatch', { parent: preview.categories.find(item => item.sourceId === category.parentSourceId)?.name })}
                      />
                    )}
                    {/* The row names the category: its fields need no visible label of their own. */}
                    <div className="grid gap-3 sm:grid-cols-2">
                      <Selector
                        id={`homebank-category-action-${index}`}
                        label={t('sync.homebank.categoryAction', { name: category.name })}
                        isLabelHidden
                        options={[
                          { value: 'CREATE_NEW', label: t('sync.homebank.createCategory') },
                          { value: 'MAP_EXISTING', label: t('sync.homebank.mapExistingCategory') },
                          { value: 'UNCATEGORIZED', label: t('sync.homebank.uncategorized') },
                        ]}
                        value={mapping.action}
                        onChange={(value) => updateCategory(index, {
                          action: value as HomeBankCategoryMapping['action'],
                          targetCategoryId: undefined,
                          name: value === 'CREATE_NEW' ? mapping.name ?? category.name : undefined,
                        })}
                        presentation="adaptive"
                        width="100%"
                      />
                      {mapping.action === 'CREATE_NEW' && (
                        <TextInput
                          id={`homebank-category-name-${index}`}
                          label={t('sync.homebank.categoryName', { name: category.name })}
                          isLabelHidden
                          value={mapping.name ?? category.name}
                          onChange={(value) => updateCategory(index, { name: value })}
                        />
                      )}
                      {mapping.action === 'MAP_EXISTING' && (
                        <Selector
                          id={`homebank-category-target-${index}`}
                          label={t('sync.homebank.targetCategory', { name: category.name })}
                          isLabelHidden
                          placeholder={t('sync.homebank.chooseCategory')}
                          options={preview.existingCategories
                            .filter(item => kindAccepts(category, item.kind) && !item.archived)
                            .map(item => ({ value: String(item.id), label: item.name }))}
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

          <section aria-labelledby="homebank-samples" className="flex flex-col gap-3">
            <Heading level={2} id="homebank-samples">{t('sync.homebank.sampleTransactions')}</Heading>
            <ul className="flex flex-col divide-y divide-border">
              {preview.sampleTransactions.map(transaction => (
                <li key={transaction.sourceId} className="flex items-start justify-between gap-3 py-3 first:pt-0 last:pb-0">
                  <div className="min-w-0">
                    <Text weight="medium" display="block">{transaction.payee || t('sync.homebank.noPayee')}</Text>
                    {transaction.notes && <Text type="supporting" color="secondary" display="block">{transaction.notes}</Text>}
                    <Text type="supporting" color="secondary" display="block">
                      {formatDate(transaction.date)} · {transaction.currency}{transaction.transfer ? ` · ${t('sync.homebank.transfer')}` : ''}
                    </Text>
                  </div>
                  <Text hasTabularNumbers className="shrink-0">{money.amount(transaction.amount, transaction.currency)}</Text>
                </li>
              ))}
            </ul>
          </section>

          {/* What holds the import back, said once Import is pressed, where the member looks. */}
          {importAttempted && held && <FieldStatus type="error" variant="detached" message={t(heldReason)} />}

          {/* After the review, where it ends, as the Finary import. */}
          <div className="flex justify-between gap-2">
            <Button
              label={t('sync.homebank.restart')}
              icon={<Icon icon={ArrowLeft} />}
              variant="secondary"
              isDisabled={busy}
              onClick={resetWizard}
            />
            <Button
              label={t('sync.homebank.import')}
              variant="primary"
              isDisabled={busy}
              onClick={() => (held ? setImportAttempted(true) : setConfirmOpen(true))}
            />
          </div>
        </div>
      )}

      {result && (
        <div className="flex flex-col gap-5">
          {/* Counts, not money: one ink for all, the labels say which is which. Rows rather than
              tiles, so a label that wraps on a phone never pushes its number out of line. */}
          <dl className="flex flex-col divide-y divide-border">
            {(['accountsCreated', 'accountsMapped', 'accountsSkipped', 'categoriesCreated', 'transactionsImported', 'transactionsSkipped'] as const).map(key => (
              <div key={key} className="flex items-baseline justify-between gap-3 py-2 first:pt-0">
                <dt><Text color="secondary">{t(`sync.homebank.${key}`)}</Text></dt>
                <dd><Text weight="semibold" hasTabularNumbers>{result[key]}</Text></dd>
              </div>
            ))}
          </dl>
          <div>
            <Button label={t('sync.homebank.done')} variant="primary" onClick={resetWizard} />
          </div>
        </div>
      )}

      {/* The button names what it does, as the one that opened the dialog. */}
      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={t('sync.homebank.confirmTitle')}
        description={t('sync.homebank.confirmDescription')}
        confirmLabel={t('sync.homebank.import')}
        onConfirm={executeImport}
        loading={importMutation.isPending}
        variant="default"
      />
    </div>
  )
}
