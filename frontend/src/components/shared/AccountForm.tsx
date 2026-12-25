import { useEffect, useMemo, useRef } from 'react'
import { useForm, useWatch, Controller, type Resolver } from 'react-hook-form'
import { zodResolver } from '@hookform/resolvers/zod'
import { z } from 'zod'
import { useTranslation } from 'react-i18next'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { DateField } from '@/components/shared/DateField'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Field } from '@astryxdesign/core/Field'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import type { Account, AccountType } from '@/types/api'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { LogoPicker } from '@/components/shared/LogoPicker'
import { BankPicker } from '@/components/shared/BankPicker'
import { ASSET_GROUP_OF, ASSET_GROUP_ORDER, assetGroupLabelKey } from '@/features/accounts/asset-groups'
import { INSURER_ACCOUNT_TYPES } from '@/lib/provider-logos'
import { editableAmount, getLocale, localeFromLanguage, parseAmount } from '@/lib/utils'
import { ACCOUNT_TYPES, LIABILITY_ACCOUNT_TYPES, NON_LEDGER_ACCOUNT_TYPES, SUPPORTED_CURRENCIES } from '@/lib/constants'

/**
 * An amount field: the text typed, read like every amount in Picsou (a comma or a point), and
 * blank for no value. The form holds the text so a half-typed "12," stays on screen.
 */
const amount = (schema: z.ZodNumber) =>
  z.preprocess(
    (v) => (v === '' || v == null ? undefined : typeof v === 'number' ? v : parseAmount(String(v))),
    schema.optional(),
  )

/** The linked-property Selector's value for no property: Astryx options need one. */
const NO_PROPERTY = 'none'

const MANUAL_ONLY_TYPES: readonly AccountType[] = ['REAL_ESTATE', 'LOAN', 'SCPI', 'PEER_LOAN']

const accountSchema = z.object({
  name: z.string().trim().min(1).max(100),
  type: z.enum([
    'LEP', 'LIVRET_A', 'LDDS', 'LIVRET_JEUNE', 'PEL', 'CEL',
    'PEA', 'COMPTE_TITRES', 'CRYPTO', 'CHECKING', 'SAVINGS',
    'ASSURANCE_VIE', 'PER', 'PRECIOUS_METALS', 'BROKERAGE', 'REAL_ESTATE', 'SCPI', 'LOAN', 'CREDIT_CARD',
    'PEER_LOAN', 'CROWDFUNDING', 'EMPLOYEE_SAVINGS', 'OTHER',
  ]),
  provider: z.string().max(100).optional(),
  currency: z.string().min(1),
  currentBalance: amount(z.number().finite().min(0)),
  isManual: z.boolean(),
  // Carried from the stored account, with no field: accounts are drawn in neutral tones now, so a
  // colour picked here would change nothing on screen.
  color: z.string(),
  ticker: z.string().max(20).optional(),
  logoKey: z.string().optional(),
  // Not an account field: the id of the bank picked in BankPicker, forwarded to the backend
  // once so it can resolve that bank's logo server-side. Undefined for a hand-typed name.
  institutionId: z.string().optional(),
  // Loan-only fields, all optional: the callers save a loan's terms only when it has a borrowed
  // amount, so a loan entered without them is a balance and nothing more.
  borrowedAmount: amount(z.number().finite().min(0)),
  interestRatePct: amount(z.number().finite().min(0).max(100)),
  monthlyPayment: amount(z.number().finite().min(0)),
  insuranceMonthly: amount(z.number().finite().min(0)),
  fileFees: amount(z.number().finite().min(0)),
  startDate: z.string().optional(),
  endDate: z.string().optional(),
  // Ties a mortgage to the property it finances, which is what makes gross vs net
  // property equity computable.
  linkedAccountId: z.number().optional(),
  // ISO date. Offered only for the wrappers whose tax treatment is a function of their age.
  openedAt: z.string().optional(),
})

/**
 * Account types that carry an opening date, because their taxation turns on the plan's age: a
 * PEA's gains escape income tax at five years, an assurance-vie's at eight, and a PER stays
 * locked until retirement.
 *
 * `createdAt` cannot stand in for it — a PEA opened in 2014 and typed into Picsou last month has
 * a decade between the two, and the whole point of the field is that decade.
 */
const OPENING_DATE_TYPES: AccountType[] = ['PEA', 'ASSURANCE_VIE', 'PER']

/** What the form hands its caller: amounts as numbers. */
export type AccountFormData = z.output<typeof accountSchema>

/** The amount fields, held as the text typed while the form is open. */
const AMOUNT_FIELDS = [
  'currentBalance', 'borrowedAmount', 'interestRatePct', 'monthlyPayment', 'insuranceMonthly', 'fileFees',
] as const
type AmountField = typeof AMOUNT_FIELDS[number]
type AccountFormValues = Omit<AccountFormData, AmountField> & Partial<Record<AmountField, string>>

interface AccountFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  onSubmit: (data: AccountFormData) => void
  defaultValues?: Partial<AccountFormData>
  /** The bank name the server preserves on edit. A loan's lender remains independent. */
  fixedProvider?: string
  /** An exchange wallet tracks owned assets even after a category change. */
  allowLiabilities?: boolean
  /** True when editing a synced account the backend allows taking over by hand (#560). */
  canTakeOver?: boolean
  title?: string
  loading?: boolean
  /** What a failed save said; the form stays open on it so the member can retry. */
  error?: string | null
  /**
   * The caller's account list, used to offer a property to link a loan to.
   *
   * Passed in rather than fetched here: this form is also rendered by AddAccountModal, and a
   * shared presentational component that issues its own query forces every consumer (and
   * every test) to provide a QueryClient. The bank field is the one exception — searching a
   * catalog as the user types cannot be answered by a prop — and it keeps its query inside
   * BankPicker rather than lifting it here, so only the field that needs it pays for it.
   */
  accounts?: Account[]
}

const EMPTY_DEFAULTS: AccountFormData = {
  name: '',
  type: 'CHECKING',
  provider: '',
  currency: 'EUR',
  currentBalance: undefined,
  isManual: false,
  color: '#6366f1',
  ticker: '',
  logoKey: '',
  institutionId: undefined,
  borrowedAmount: undefined,
  interestRatePct: undefined,
  monthlyPayment: undefined,
  insuranceMonthly: undefined,
  fileFees: undefined,
  startDate: '',
  endDate: '',
}

export function AccountForm({ open, onOpenChange, onSubmit, defaultValues, fixedProvider, allowLiabilities = true, canTakeOver, title, loading, error, accounts = [] }: AccountFormProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={640} padding={6} purpose="form">
      {/* Mount the form only while open so initial values come straight from props —
          a background account refetch while editing cannot reset unsaved fields. */}
      {open && (
        <AccountFormBody
          title={title}
          onOpenChange={onOpenChange}
          onSubmit={onSubmit}
          defaultValues={defaultValues}
          fixedProvider={fixedProvider}
          allowLiabilities={allowLiabilities}
          canTakeOver={canTakeOver}
          loading={loading}
          error={error}
          accounts={accounts}
        />
      )}
    </Dialog>
  )
}

interface AccountFormBodyProps {
  title?: string
  onOpenChange: (open: boolean) => void
  onSubmit: (data: AccountFormData) => void
  defaultValues?: Partial<AccountFormData>
  fixedProvider?: string
  allowLiabilities: boolean
  canTakeOver?: boolean
  loading?: boolean
  error?: string | null
  accounts: Account[]
}

/** The stored values as the fields show them: amounts in the member's notation. */
function formValues(values: AccountFormData, locale: string): AccountFormValues {
  const out = { ...values } as AccountFormValues
  for (const key of AMOUNT_FIELDS) {
    const value = values[key]
    out[key] = value == null ? '' : editableAmount(value, locale)
  }
  return out
}

function AccountFormBody({ title, onOpenChange, onSubmit, defaultValues, fixedProvider, allowLiabilities, canTakeOver, loading, error, accounts }: AccountFormBodyProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const propertyAccounts = accounts.filter(a => a.type === 'REAL_ESTATE')
  const { handleSubmit, setValue, control, formState: { errors } } = useForm<AccountFormValues, unknown, AccountFormData>({
    // The schema reads the typed text into numbers; the form keeps the text.
    resolver: zodResolver(accountSchema) as unknown as Resolver<AccountFormValues, unknown, AccountFormData>,
    defaultValues: formValues({ ...EMPTY_DEFAULTS, ...defaultValues }, locale),
  })

  // Doubles as the "does this account get a logo choice at all" test: only an on-chain wallet
  // is created with a key (WalletSyncService), and the picker only ever swaps one key for
  // another, so an account that has none never grows one here.
  const selectedLogoKey = useWatch({ control, name: 'logoKey' })
  const selectedType = useWatch({ control, name: 'type' })
  const selectedProvider = useWatch({ control, name: 'provider' })
  const selectedCurrency = useWatch({ control, name: 'currency' })

  // The types grouped as the Accounts page groups them, so a member finds "Livret A" under
  // savings books rather than in a list of twenty-three.
  const typeOptions = useMemo<SelectorOptionType[]>(() => ASSET_GROUP_ORDER.flatMap((group) => {
    const options = ACCOUNT_TYPES
      .filter((at) => ASSET_GROUP_OF[at.value] === group)
      .filter((at) => allowLiabilities || !LIABILITY_ACCOUNT_TYPES.includes(at.value))
      .map((at) => ({ value: at.value, label: t(at.labelKey) }))
    return options.length > 0 ? [{ type: 'section' as const, title: t(assetGroupLabelKey(group)), options }] : []
  }), [allowLiabilities, t])

  // Build the currency dropdown options. Labels are resolved live via Intl.DisplayNames
  // (locale-aware, e.g. "EUR — Euro"). If the account being edited carries a code not in
  // the curated list (a legacy or previously-invalid value), prepend it so opening the
  // form for edit never silently rewrites the account's currency — issue #9.
  const currencyOptions = useMemo<SelectorOptionType[]>(() => {
    const codes =
      selectedCurrency && !(SUPPORTED_CURRENCIES as readonly string[]).includes(selectedCurrency)
        ? [selectedCurrency, ...SUPPORTED_CURRENCIES]
        : [...SUPPORTED_CURRENCIES]
    const display = new Intl.DisplayNames([getLocale()], { type: 'currency' })
    return codes.map((code) => {
      let name: string | undefined
      try {
        name = display.of(code)
      } catch {
        name = undefined
      }
      return { value: code, label: name && name !== code ? `${code} — ${name}` : code }
    })
  }, [selectedCurrency])

  const propertyOptions = useMemo<SelectorOptionType[]>(() => [
    { value: NO_PROPERTY, label: t('debt.noLinkedAsset') },
    { type: 'divider' },
    ...propertyAccounts.map((property) => ({ value: String(property.id), label: property.name })),
  ], [propertyAccounts, t])

  // Zod runs before submit. A negative balance left in a now-hidden field would block the
  // save, and a non-euro currency would be converted a second time on the withdrawal value.
  const previousType = useRef(selectedType)
  useEffect(() => {
    if ((selectedType === 'SCPI' || selectedType === 'PEER_LOAN') && previousType.current !== selectedType) {
      setValue('currentBalance', '', { shouldValidate: true })
      setValue('currency', 'EUR', { shouldValidate: true })
    }
    previousType.current = selectedType
  }, [selectedType, setValue])

  // The lender field and the provider field are the same form value: a loan's provider IS its
  // bank, and it gets a logo on the same terms as any other account.
  function handleBankChange(bankName: string, institutionId?: string) {
    setValue('provider', bankName)
    setValue('institutionId', institutionId)
  }

  const isEditingSynced = defaultValues?.isManual === false
  const isCashLedgerType = (type: AccountType) => !NON_LEDGER_ACCOUNT_TYPES.includes(type) && type !== 'LOAN'
  const showTakeOver = isEditingSynced && canTakeOver === true && isCashLedgerType(selectedType)
  const showManualToggle = !MANUAL_ONLY_TYPES.includes(selectedType) && (!isEditingSynced || showTakeOver)

  function handleFormSubmit(data: AccountFormData) {
    if (data.type === 'SCPI' || data.type === 'PEER_LOAN') {
      // Unmounted fields keep their last value. A balance typed before the type change must not be
      // saved; on edit of a synced account, never force isManual=true from the form (the backend
      // enforces SCPI/PEER_LOAN invariants itself).
      onSubmit({ ...data, isManual: !isEditingSynced, currentBalance: undefined, currency: 'EUR' })
      return
    }
    if (MANUAL_ONLY_TYPES.includes(data.type)) {
      // Editing a synced account keeps it synced; only new or already-manual accounts force isManual.
      onSubmit({ ...data, isManual: !isEditingSynced })
      return
    }
    // A temporary switch to Loan may have left its lender and logo selection in the form.
    const submission = fixedProvider == null ? data : { ...data, provider: fixedProvider, institutionId: undefined }
    if (isEditingSynced && !(canTakeOver === true && isCashLedgerType(data.type))) {
      // If Manual was ticked before switching to a non-ledger type, do not submit it unmounted.
      onSubmit({ ...submission, isManual: false })
      return
    }
    onSubmit(submission)
  }

  const amountStatus = (field: AmountField) => {
    if (!errors[field]) return undefined
    return {
      type: 'error' as const,
      message: field === 'interestRatePct' ? t('accounts.form.rateInvalid') : t('accounts.form.amountInvalid'),
    }
  }

  /**
   * An amount field bound to the form: the text it shows, and the check it failed. A balance or a
   * loan's figures are masked with the amounts; the rate gives no amount away.
   */
  const amountField = (field: AmountField, label: string, extra?: { isOptional?: boolean }) => {
    const Field = field === 'interestRatePct' ? NumericField : PrivateAmountField
    return (
    <Controller
      name={field}
      control={control}
      render={({ field: f }) => (
        <Field
          ref={f.ref}
          label={label}
          value={f.value ?? ''}
          onChange={f.onChange}
          onBlur={f.onBlur}
          isOptional={extra?.isOptional}
          status={amountStatus(field)}
        />
      )}
    />
    )
  }

  const dateField = (name: 'openedAt' | 'startDate' | 'endDate', label: string, extra?: { description?: string }) => (
    <Controller
      name={name}
      control={control}
      render={({ field }) => (
        <DateField
          label={label}
          value={(field.value || undefined) as ISODateString | undefined}
          onChange={(value) => field.onChange(value ?? '')}
          description={extra?.description}
          isOptional
          width="100%"
        />
      )}
    />
  )

  const isPeerLoan = selectedType === 'PEER_LOAN'
  const balanceLabel = selectedType === 'LOAN'
    ? t('debt.remaining')
    : selectedType === 'CREDIT_CARD' ? t('accounts.currentDebt') : t('accounts.balance')

  return (
    <DialogForm
      title={title ?? t('accounts.addAccount')}
      onClose={() => onOpenChange(false)}
      onSubmit={handleSubmit(handleFormSubmit)}
      submitLabel={t('common.save')}
      submitting={loading}
      error={error}
    >
      <Controller
        name="name"
        control={control}
        render={({ field }) => (
          <TextInput
            ref={field.ref}
            label={isPeerLoan ? t('accounts.beneficiary') : t('accounts.accountName')}
            value={field.value}
            onChange={field.onChange}
            onBlur={field.onBlur}
            placeholder={isPeerLoan ? t('accounts.beneficiaryPlaceholder') : 'PEA Boursorama'}
            autoComplete="off"
            status={errors.name
              ? {
                  type: 'error',
                  message: errors.name.type === 'too_big' ? t('accounts.form.nameTooLong') : t('accounts.form.nameRequired'),
                }
              : undefined}
          />
        )}
      />

      <Controller
        name="type"
        control={control}
        render={({ field }) => (
          <Selector
            label={t('accounts.accountType')}
            options={typeOptions}
            value={field.value}
            onChange={(value) => field.onChange(value as AccountType)}
            hasSearch
            searchPlaceholder={t('common.search')}
            presentation="adaptive"
            width="100%"
          />
        )}
      />

      {!isPeerLoan && (
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <Controller
            name="currency"
            control={control}
            render={({ field }) => (
              <Selector
                label={t('common.currency')}
                options={currencyOptions}
                value={field.value}
                onChange={field.onChange}
                hasSearch
                searchPlaceholder={t('common.search')}
                presentation="adaptive"
                width="100%"
                isDisabled={selectedType === 'SCPI'}
                description={selectedType === 'SCPI' ? t('accounts.form.scpiInEuros') : undefined}
              />
            )}
          />
          {selectedType !== 'SCPI' && amountField('currentBalance', balanceLabel)}
        </div>
      )}

      {isPeerLoan && <Text type="supporting" color="secondary">{t('accounts.peerLoanSetupHint')}</Text>}

      {OPENING_DATE_TYPES.includes(selectedType)
        && dateField('openedAt', t('accounts.openedAt'), { description: t('accounts.openedAtHint') })}

      {selectedType !== 'REAL_ESTATE' && selectedType !== 'LOAN' && selectedType !== 'SCPI' && !isPeerLoan && (
        <>
          {fixedProvider != null ? (
            <TextInput
              label={t('accounts.provider')}
              value={fixedProvider}
              isReadOnly
              description={t('accounts.providerFromSync')}
            />
          ) : (
            <BankPicker
              label={t('accounts.provider')}
              isOptional
              value={selectedProvider ?? ''}
              accountType={selectedType}
              placeholder={INSURER_ACCOUNT_TYPES.has(selectedType) ? t('accounts.insurerPlaceholder') : 'Boursorama'}
              onChange={handleBankChange}
            />
          )}
          {/* Half a row, on the form's two columns. */}
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <Controller
              name="ticker"
              control={control}
              render={({ field }) => (
                <TextInput
                  label={t('accounts.ticker')}
                  isOptional
                  value={field.value ?? ''}
                  onChange={field.onChange}
                  placeholder="BTC"
                  autoComplete="off"
                  hasSpellCheck={false}
                />
              )}
            />
          </div>
        </>
      )}

      {selectedType === 'LOAN' && (
        <>
          <BankPicker
            label={t('debt.lenderName')}
            isOptional
            value={selectedProvider ?? ''}
            placeholder="Crédit Agricole"
            onChange={handleBankChange}
          />
          {propertyAccounts.length > 0 && (
            <Controller
              name="linkedAccountId"
              control={control}
              render={({ field }) => (
                <Selector
                  label={t('debt.linkedAccount')}
                  description={t('debt.linkedAssetHint')}
                  isOptional
                  options={propertyOptions}
                  value={field.value != null ? String(field.value) : NO_PROPERTY}
                  onChange={(value) => field.onChange(value === NO_PROPERTY ? undefined : Number(value))}
                  presentation="adaptive"
                  width="100%"
                />
              )}
            />
          )}
          <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
            {amountField('borrowedAmount', t('debt.borrowedAmount'), { isOptional: true })}
            {amountField('interestRatePct', `${t('debt.interestRate')} (%)`, { isOptional: true })}
            {amountField('monthlyPayment', t('debt.monthlyPayment'), { isOptional: true })}
            {amountField('insuranceMonthly', t('debt.insuranceMonthly'), { isOptional: true })}
            {amountField('fileFees', t('debt.fileFees'), { isOptional: true })}
          </div>
          <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
            {dateField('startDate', t('debt.startDate'))}
            {dateField('endDate', t('debt.endDate'))}
          </div>
        </>
      )}

      {/* Also gated on the type: AccountService keeps a key only on a crypto account that
          already stores one, so the picker has to disappear the moment the type changes
          rather than offer a choice the save is about to discard. */}
      {selectedLogoKey && selectedType === 'CRYPTO' && (
        <Field label={t('accounts.logo')} inputID="account-logo" labelID="account-logo-label" isGroupLabel>
          <div id="account-logo" role="group" aria-labelledby="account-logo-label">
            <LogoPicker value={selectedLogoKey} onChange={(k) => setValue('logoKey', k)} />
          </div>
        </Field>
      )}

      {showManualToggle && (
        <Controller
          name="isManual"
          control={control}
          render={({ field }) => (
            <CheckboxInput
              label={t('accounts.manual')}
              value={field.value}
              onChange={field.onChange}
              // A synced Enable Banking cash account ticked manual is taken over by hand (#560).
              description={showTakeOver ? t('accounts.takeOverHint') : undefined}
            />
          )}
        />
      )}
    </DialogForm>
  )
}
