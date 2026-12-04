import { useEffect, useMemo, useRef } from 'react'
import { useForm, useWatch, Controller } from 'react-hook-form'
import { zodResolver } from '@hookform/resolvers/zod'
import { z } from 'zod'
import { useTranslation } from 'react-i18next'
import type { Account, AccountType } from '@/types/api'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { NumericInput } from '@/components/shared/NumericInput'
import { DateInput } from '@/components/shared/DateInput'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { Label } from '@/components/ui/label'
import { ColorPicker } from '@/components/shared/ColorPicker'
import { LogoPicker } from '@/components/shared/LogoPicker'
import { BankPicker } from '@/components/shared/BankPicker'
import { INSURER_ACCOUNT_TYPES } from '@/lib/provider-logos'
import { parseAmount, getLocale } from '@/lib/utils'
import { ACCOUNT_TYPES, NON_LEDGER_ACCOUNT_TYPES, SUPPORTED_CURRENCIES } from '@/lib/constants'

/** RHF setValueAs: empty → undefined (optional), else comma-tolerant number. */
const toOptionalNumber = (v: unknown): number | undefined =>
  v === '' || v == null ? undefined : parseAmount(String(v))
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'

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
  currentBalance: z.number().finite().min(0).optional(),
  isManual: z.boolean(),
  color: z.string(),
  ticker: z.string().max(20).optional(),
  logoKey: z.string().optional(),
  // Not an account field: the id of the bank picked in BankPicker, forwarded to the backend
  // once so it can resolve that bank's logo server-side. Undefined for a hand-typed name.
  institutionId: z.string().optional(),
  // Loan-only fields (validated as numbers but optional at the form level — required-ness is enforced at submit when type=LOAN)
  borrowedAmount: z.number().finite().min(0).optional(),
  interestRatePct: z.number().finite().min(0).max(100).optional(),
  monthlyPayment: z.number().finite().min(0).optional(),
  insuranceMonthly: z.number().finite().min(0).optional(),
  fileFees: z.number().finite().min(0).optional(),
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

export type AccountFormData = z.infer<typeof accountSchema>

interface AccountFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  onSubmit: (data: AccountFormData) => void
  defaultValues?: Partial<AccountFormData>
  /** True when editing a synced account the backend allows taking over by hand (#560). */
  canTakeOver?: boolean
  title?: string
  loading?: boolean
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

export function AccountForm({ open, onOpenChange, onSubmit, defaultValues, canTakeOver, title, loading, accounts = [] }: AccountFormProps) {
  const { t } = useTranslation()

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{title ?? t('accounts.addAccount')}</DialogTitle>
          <DialogDescription />
        </DialogHeader>
        {/* Mount the form only while open so initial values come straight from props —
            a background account refetch while editing cannot reset unsaved fields. */}
        {open && (
          <AccountFormBody
            onOpenChange={onOpenChange}
            onSubmit={onSubmit}
            defaultValues={defaultValues}
            canTakeOver={canTakeOver}
            loading={loading}
            accounts={accounts}
          />
        )}
      </DialogContent>
    </Dialog>
  )
}

interface AccountFormBodyProps {
  onOpenChange: (open: boolean) => void
  onSubmit: (data: AccountFormData) => void
  defaultValues?: Partial<AccountFormData>
  canTakeOver?: boolean
  loading?: boolean
  accounts: Account[]
}

function AccountFormBody({ onOpenChange, onSubmit, defaultValues, canTakeOver, loading, accounts }: AccountFormBodyProps) {
  const { t } = useTranslation()
  const propertyAccounts = accounts.filter(a => a.type === 'REAL_ESTATE')
  const { register, handleSubmit, setValue, control, formState: { errors } } = useForm<AccountFormData>({
    resolver: zodResolver(accountSchema),
    defaultValues: { ...EMPTY_DEFAULTS, ...defaultValues },
  })

  const selectedColor = useWatch({ control, name: 'color' })
  // Doubles as the "does this account get a logo choice at all" test: only an on-chain wallet
  // is created with a key (WalletSyncService), and the picker only ever swaps one key for
  // another, so an account that has none never grows one here.
  const selectedLogoKey = useWatch({ control, name: 'logoKey' })
  const selectedType = useWatch({ control, name: 'type' })
  const selectedProvider = useWatch({ control, name: 'provider' })
  const selectedCurrency = useWatch({ control, name: 'currency' })

  // Build the currency dropdown options. Labels are resolved live via Intl.DisplayNames
  // (locale-aware, e.g. "EUR — Euro"). If the account being edited carries a code not in
  // the curated list (a legacy or previously-invalid value), prepend it so opening the
  // form for edit never silently rewrites the account's currency — issue #9.
  const currencyOptions = useMemo(() => {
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
      return { code, label: name && name !== code ? `${code} — ${name}` : code }
    })
  }, [selectedCurrency])

  // Zod runs before submit. A negative balance left in a now-hidden field would block the
  // save, and a non-euro currency would be converted a second time on the withdrawal value.
  const previousType = useRef(selectedType)
  useEffect(() => {
    if ((selectedType === 'SCPI' || selectedType === 'PEER_LOAN') && previousType.current !== selectedType) {
      setValue('currentBalance', undefined, { shouldValidate: true })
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
    if (isEditingSynced && !(canTakeOver === true && isCashLedgerType(data.type))) {
      // If Manual was ticked before switching to a non-ledger type, do not submit it unmounted.
      onSubmit({ ...data, isManual: false })
      return
    }
    onSubmit(data)
  }

  const firstErrorField = Object.keys(errors)[0] as keyof AccountFormData | undefined

  return (
    <form onSubmit={handleSubmit(handleFormSubmit)} className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="name">
              {selectedType === 'PEER_LOAN' ? t('accounts.beneficiary') : t('accounts.accountName')}
            </Label>
            <Input
              id="name"
              aria-invalid={Boolean(errors.name)}
              {...register('name')}
              placeholder={selectedType === 'PEER_LOAN'
                ? t('accounts.beneficiaryPlaceholder')
                : 'PEA Boursorama'}
            />
            {errors.name && (
              <p role="alert" className="text-sm text-destructive">{t('common.error')}</p>
            )}
          </div>

          <div className="space-y-2">
            <Label htmlFor="type">{t('accounts.accountType')}</Label>
            <Controller
              name="type"
              control={control}
              render={({ field }) => (
                <NativeSelect
                  id="type"
                  value={field.value}
                  onChange={(e) => field.onChange(e.target.value)}
                >
                  {ACCOUNT_TYPES.map((at) => (
                    <option key={at.value} value={at.value}>
                      {t(at.labelKey)}
                    </option>
                  ))}
                </NativeSelect>
              )}
            />
          </div>

          {selectedType !== 'PEER_LOAN' && (
            <div className="grid items-end grid-cols-2 gap-4">
              <div className="space-y-2">
                <Label htmlFor="currency">{t('common.currency')}</Label>
                <Controller
                  name="currency"
                  control={control}
                  render={({ field }) => (
                    <NativeSelect
                      id="currency"
                      value={field.value}
                      onChange={(e) => field.onChange(e.target.value)}
                      disabled={selectedType === 'SCPI'}
                    >
                      {currencyOptions.map((c) => (
                        <option key={c.code} value={c.code}>
                          {c.label}
                        </option>
                      ))}
                    </NativeSelect>
                  )}
                />
              </div>
              {selectedType !== 'SCPI' && (
                <div className="space-y-2">
                  <Label htmlFor="balance">
                    {selectedType === 'LOAN'
                      ? t('debt.remaining')
                      : selectedType === 'CREDIT_CARD' ? t('accounts.currentDebt') : t('accounts.balance')}
                  </Label>
                  <NumericInput
                    id="balance"
                    aria-invalid={Boolean(errors.currentBalance)}
                    {...register('currentBalance', { setValueAs: toOptionalNumber })}
                  />
                  {errors.currentBalance && (
                    <p role="alert" className="text-sm text-destructive">{t('common.error')}</p>
                  )}
                </div>
              )}
            </div>
          )}

          {selectedType === 'PEER_LOAN' && (
            <p className="text-sm text-muted-foreground">{t('accounts.peerLoanSetupHint')}</p>
          )}

          {OPENING_DATE_TYPES.includes(selectedType) && (
            <div className="space-y-2">
              <Label htmlFor="openedAt">{t('accounts.openedAt')}</Label>
              <Controller
                name="openedAt"
                control={control}
                render={({ field }) => (
                  <DateInput id="openedAt" value={field.value ?? ''} onChange={field.onChange} />
                )}
              />
              <p className="text-sm text-muted-foreground">{t('accounts.openedAtHint')}</p>
            </div>
          )}

          {selectedType !== 'REAL_ESTATE' && selectedType !== 'LOAN' && selectedType !== 'SCPI'
            && selectedType !== 'PEER_LOAN' && (
            <div className="grid items-end grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="min-w-0 space-y-2">
                <Label htmlFor="provider">{t('accounts.provider')}</Label>
                <BankPicker
                  id="provider"
                  value={selectedProvider ?? ''}
                  accountType={selectedType}
                  placeholder={INSURER_ACCOUNT_TYPES.has(selectedType) ? t('accounts.insurerPlaceholder') : 'Boursorama'}
                  onChange={handleBankChange}
                />
              </div>
              <div className="min-w-0 space-y-2">
                <Label htmlFor="ticker">{t('accounts.ticker')}</Label>
                <Input id="ticker" {...register('ticker')} placeholder="BTC" />
              </div>
            </div>
          )}

          {selectedType === 'LOAN' && (
            <>
              <div className="space-y-2">
                <Label htmlFor="provider">{t('debt.lenderName')}</Label>
                <BankPicker
                  id="provider"
                  value={selectedProvider ?? ''}
                  placeholder={t('debt.lenderName')}
                  onChange={handleBankChange}
                />
              </div>
              {propertyAccounts.length > 0 && (
                <div className="space-y-2">
                  <Label htmlFor="linkedAccountId">{t('debt.linkedAccount')}</Label>
                  <Controller
                    name="linkedAccountId"
                    control={control}
                    render={({ field }) => (
                      <NativeSelect
                        id="linkedAccountId"
                        value={field.value != null ? String(field.value) : ''}
                        onChange={(e) =>
                          field.onChange(e.target.value === '' ? undefined : Number(e.target.value))
                        }
                      >
                        <option value="">{t('debt.noLinkedAsset')}</option>
                        {propertyAccounts.map(property => (
                          <option key={property.id} value={property.id}>{property.name}</option>
                        ))}
                      </NativeSelect>
                    )}
                  />
                  <p className="text-sm text-muted-foreground">{t('debt.linkedAssetHint')}</p>
                </div>
              )}
              <div className="grid items-end grid-cols-1 sm:grid-cols-2 gap-4">
                <div className="space-y-2">
                  <Label htmlFor="borrowedAmount">{t('debt.borrowedAmount')}</Label>
                  <NumericInput
                    id="borrowedAmount"
                    {...register('borrowedAmount', { setValueAs: toOptionalNumber })}
                    placeholder="100000"
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="interestRatePct">{t('debt.interestRate')} (%)</Label>
                  <NumericInput
                    id="interestRatePct"
                    {...register('interestRatePct', { setValueAs: toOptionalNumber })}
                    placeholder="1.5"
                  />
                </div>
              </div>
              <div className="grid items-end grid-cols-1 sm:grid-cols-2 gap-4">
                <div className="space-y-2">
                  <Label htmlFor="monthlyPayment">{t('debt.monthlyPayment')}</Label>
                  <NumericInput
                    id="monthlyPayment"
                    {...register('monthlyPayment', { setValueAs: toOptionalNumber })}
                    placeholder="394.40"
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="insuranceMonthly">{t('debt.insuranceMonthly')}</Label>
                  <NumericInput
                    id="insuranceMonthly"
                    {...register('insuranceMonthly', { setValueAs: toOptionalNumber })}
                    placeholder="0"
                  />
                </div>
              </div>
              <div className="grid items-end grid-cols-1 sm:grid-cols-2 gap-4">
                <div className="space-y-2">
                  <Label htmlFor="fileFees">{t('debt.fileFees')}</Label>
                  <NumericInput
                    id="fileFees"
                    {...register('fileFees', { setValueAs: toOptionalNumber })}
                    placeholder="0"
                  />
                </div>
                <div className="space-y-2">
                  {/* spacer to keep grid aligned */}
                </div>
              </div>
              <div className="grid items-end grid-cols-1 sm:grid-cols-2 gap-4">
                <div className="space-y-2">
                  <Label htmlFor="startDate">{t('debt.startDate')}</Label>
                  <Controller
                    control={control}
                    name="startDate"
                    render={({ field }) => (
                      <DateInput id="startDate" value={field.value ?? ''} onChange={field.onChange} />
                    )}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="endDate">{t('debt.endDate')}</Label>
                  <Controller
                    control={control}
                    name="endDate"
                    render={({ field }) => (
                      <DateInput id="endDate" value={field.value ?? ''} onChange={field.onChange} />
                    )}
                  />
                </div>
              </div>
            </>
          )}

          <div className="space-y-2">
            <Label>{t('accounts.color')}</Label>
            <ColorPicker value={selectedColor} onChange={(c) => setValue('color', c)} />
          </div>

          {/* Also gated on the type: AccountService keeps a key only on a crypto account that
              already stores one, so the picker has to disappear the moment the type changes
              rather than offer a choice the save is about to discard. */}
          {selectedLogoKey && selectedType === 'CRYPTO' && (
            <div className="space-y-2">
              <Label>{t('accounts.logo')}</Label>
              <LogoPicker value={selectedLogoKey} onChange={(k) => setValue('logoKey', k)} />
            </div>
          )}

          {showManualToggle && (
            <div className="space-y-1">
              <div className="flex min-h-10 items-center gap-2">
                <input id="isManual" type="checkbox" {...register('isManual')} className="h-5 w-5 rounded accent-primary" />
                <Label htmlFor="isManual">{t('accounts.manual')}</Label>
              </div>
              {/* A synced Enable Banking cash account ticked manual is taken over by hand (#560). */}
              {showTakeOver && (
                <p className="text-sm text-muted-foreground">{t('accounts.takeOverHint')}</p>
              )}
            </div>
          )}

          {firstErrorField && firstErrorField !== 'name' && firstErrorField !== 'currentBalance' && (
            <p role="alert" className="text-sm text-destructive">{t('common.error')}</p>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)} disabled={loading}>
              {t('common.cancel')}
            </Button>
            <Button type="submit" disabled={loading}>
              {loading ? t('common.loading') : t('common.save')}
            </Button>
          </DialogFooter>
    </form>
  )
}
