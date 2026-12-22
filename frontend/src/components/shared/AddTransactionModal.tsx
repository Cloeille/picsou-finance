import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { DateField } from '@/components/shared/DateField'
import { Dialog } from '@astryxdesign/core/Dialog'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { editableAmount, localeFromLanguage, parseAmount, toLocalIsoDate } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import { extractErrorMessage } from '@/lib/errors'
import type { AccountType, TransactionRequest } from '@/types/api'
import { INVESTMENT_ACCOUNT_TYPES } from '@/lib/constants'
import { useHoldingsWithLivePrices, usePreciousMetals } from '@/features/accounts/hooks'
import { useCategories } from '@/features/budget/hooks'
import { categoryOptions } from '@/pages/budget/operations'

type InitialValues = TransactionRequest & { id?: number }

/** The Selector's value for "no category": Astryx options need a value, and no id is empty. */
const NO_CATEGORY = 'none'

type FieldErrors = Partial<Record<'date' | 'ticker' | 'quantity' | 'price' | 'fees' | 'description' | 'amount', string>>

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

interface AddTransactionModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  accountId: number
  accountType: AccountType
  onSubmit: (data: TransactionRequest) => Promise<void>
  isLoading?: boolean
  initialValues?: InitialValues
}

export function AddTransactionModal({ open, onOpenChange, initialValues, ...rest }: AddTransactionModalProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Remount a fresh form each time the dialog opens (key changes per
          edited transaction) so initial state derives straight from
          `initialValues` — no populate/reset effect needed. */}
      {open && (
        <TransactionForm
          key={initialValues?.id ?? 'new'}
          onOpenChange={onOpenChange}
          initialValues={initialValues}
          {...rest}
        />
      )}
    </Dialog>
  )
}

interface TransactionFormProps {
  onOpenChange: (open: boolean) => void
  accountId: number
  accountType: AccountType
  onSubmit: (data: TransactionRequest) => Promise<void>
  isLoading?: boolean
  initialValues?: InitialValues
}

function TransactionForm({ onOpenChange, accountId, accountType, onSubmit, isLoading, initialValues }: TransactionFormProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const money = useMoney()
  const isInvestmentTx = initialValues?.txType === 'BUY' || initialValues?.txType === 'SELL'
  // A line that is not a trade (deposit, withdrawal, dividend, fee) keeps the cash form when
  // edited on an investment account: the buy/sell form would save it as a trade.
  const isInvestment = INVESTMENT_ACCOUNT_TYPES.includes(accountType) && (!initialValues || isInvestmentTx)
  const isPreciousMetals = accountType === 'PRECIOUS_METALS'

  const { data: holdings } = useHoldingsWithLivePrices(accountId, isInvestment && !!accountId)

  const { data: preciousMetals, isError: catalogueFailed, refetch: retryCatalogue } = usePreciousMetals(isPreciousMetals)

  const { data: categories } = useCategories()

  // Shared state — initialized from initialValues (edit) or sensible defaults (add)
  const [date, setDate] = useState(() => (initialValues?.date ? String(initialValues.date) : toLocalIsoDate()))
  const [description, setDescription] = useState(() => (!isInvestmentTx ? (initialValues?.description ?? '') : ''))
  const [categoryId, setCategoryId] = useState<number | ''>(() => initialValues?.categoryId ?? '')
  const [error, setError] = useState<string | null>(null)
  // Each mistake shows on its own field, and clears as soon as that field changes.
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const clearError = (field: keyof FieldErrors) =>
    setFieldErrors(prev => (prev[field] ? { ...prev, [field]: undefined } : prev))

  // Cash fields
  const initialDirection: 'deposit' | 'withdrawal' =
    !isInvestmentTx && initialValues?.amount != null && Number(initialValues.amount) < 0 ? 'withdrawal' : 'deposit'
  const [txDirection, setTxDirection] = useState(initialDirection)
  // A cash line typed otherwise (interest, dividend, fee) keeps its type while its direction does:
  // saved as a plain deposit, transfer pairing could take it again (#1309).
  const keptCashType = !isInvestmentTx && initialValues?.txType != null
    && initialValues.txType !== 'DEPOSIT' && initialValues.txType !== 'WITHDRAWAL'
    ? initialValues.txType
    : null
  const [cashAmount, setCashAmount] = useState(() =>
    !isInvestmentTx && initialValues?.amount != null ? editableAmount(Math.abs(Number(initialValues.amount)), locale) : ''
  )

  // Investment fields
  const [investType, setInvestType] = useState<'BUY' | 'SELL'>(() => (isInvestmentTx ? (initialValues!.txType as 'BUY' | 'SELL') : 'BUY'))
  const [ticker, setTicker] = useState(() => (isInvestmentTx ? (initialValues?.ticker ?? '') : ''))
  const [name, setName] = useState(() => (isInvestmentTx ? (initialValues?.name ?? '') : ''))
  const [quantity, setQuantity] = useState(() => (isInvestmentTx && initialValues?.quantity != null ? editableAmount(initialValues.quantity, locale) : ''))
  const [pricePerUnit, setPricePerUnit] = useState(() => (isInvestmentTx && initialValues?.pricePerUnit != null ? editableAmount(initialValues.pricePerUnit, locale) : ''))
  const [fees, setFees] = useState(() => (isInvestmentTx && initialValues?.fees != null ? editableAmount(initialValues.fees, locale) : ''))

  // Auto-fill the name from an existing holding when the ticker matches —
  // done in the change handler (not an effect) so it stays out of render.
  function handleTickerChange(value: string) {
    setTicker(value)
    clearError('ticker')
    if (holdings && value) {
      const match = holdings.find(h => h.ticker.toUpperCase() === value.toUpperCase())
      if (match?.name) setName(match.name)
    }
  }

  // The catalogue product drives both the ticker and the display name, and the unit the
  // quantity is counted in.
  function handleProductChange(value: string) {
    const product = preciousMetals?.find(p => p.ticker === value)
    setTicker(value)
    clearError('ticker')
    setName(product?.name ?? '')
  }

  // A stored ticker may differ from the catalogue's spelling by case or padding; the catalogue's
  // wins. One that is not in the catalogue at all stays visible as an extra option, so opening
  // the editor never silently blanks the field (the backend still refuses to save it).
  const catalogueTicker = ticker.trim().toUpperCase()
  const selectedProduct = isPreciousMetals ? preciousMetals?.find(p => p.ticker === catalogueTicker) : undefined
  const productValue = selectedProduct?.ticker ?? ticker
  const quantityLabel = selectedProduct?.unit === 'GRAM'
    ? t('accounts.quantityGrams')
    : selectedProduct?.unit === 'COIN'
      ? t('accounts.quantityCoins')
      : t('holdings.quantity')

  const total = quantity && pricePerUnit
    ? parseAmount(quantity) * parseAmount(pricePerUnit)
    : null

  const products = useMemo<SelectorOptionType[]>(() => [
    ...(preciousMetals ?? []).map(p => ({ value: p.ticker, label: p.name })),
    ...(ticker.trim() !== '' && !selectedProduct ? [{ value: ticker, label: ticker }] : []),
  ], [preciousMetals, selectedProduct, ticker])

  const categoryChoices = useMemo<SelectorOptionType[]>(() => [
    { value: NO_CATEGORY, label: t('budget.recurring.noCategory') },
    { type: 'divider' },
    ...categoryOptions(categories, t),
  ], [categories, t])

  /** What the fields say is wrong, before anything is sent: the browser's own checks are off. */
  function validate(): FieldErrors {
    const errors: FieldErrors = {}
    if (!date) errors.date = t('accounts.transactionForm.dateRequired')
    if (isInvestment) {
      if (!ticker.trim()) {
        errors.ticker = t(isPreciousMetals ? 'accounts.transactionForm.productRequired' : 'accounts.transactionForm.tickerRequired')
      }
      const qty = parseAmount(quantity)
      if (!Number.isFinite(qty) || qty <= 0) errors.quantity = t('holdings.quantityInvalid')
      const price = parseAmount(pricePerUnit)
      if (!Number.isFinite(price) || price < 0) errors.price = t('accounts.transactionForm.priceInvalid')
      // Empty fees are none; anything typed must read as a positive number.
      if (fees.trim() !== '' && !(parseAmount(fees) >= 0)) errors.fees = t('accounts.transactionForm.feesInvalid')
    } else {
      if (!description.trim()) errors.description = t('accounts.transactionForm.descriptionRequired')
      const raw = parseAmount(cashAmount)
      if (!Number.isFinite(raw) || raw === 0) errors.amount = t('accounts.transactionForm.amountInvalid')
    }
    return errors
  }

  async function handleSubmit() {
    setError(null)
    const errors = validate()
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return
    let data: TransactionRequest

    if (isInvestment) {
      const qty = parseAmount(quantity)
      const price = parseAmount(pricePerUnit)
      const feeVal = parseAmount(fees) || 0
      const normalizedTicker = ticker.trim().toUpperCase()
      const normalizedName = name.trim()
      // Sign convention mirrors the backend TransactionAmountCalculator: fees add to a BUY's
      // cash outflow and reduce a SELL's proceeds, and fold into the PMP cost basis.
      const amount = investType === 'BUY' ? -(qty * price + feeVal) : (qty * price - feeVal)
      data = {
        date,
        description: normalizedName || normalizedTicker,
        amount,
        txType: investType,
        ticker: normalizedTicker,
        name: normalizedName || undefined,
        quantity: qty,
        pricePerUnit: price,
        fees: feeVal || undefined,
      }
    } else {
      const raw = parseAmount(cashAmount)
      const amount = txDirection === 'deposit' ? Math.abs(raw) : -Math.abs(raw)
      data = {
        date,
        description: description.trim(),
        amount,
        txType: keptCashType && txDirection === initialDirection
          ? keptCashType
          : txDirection === 'deposit' ? 'DEPOSIT' : 'WITHDRAWAL',
        categoryId: categoryId !== '' ? categoryId : undefined,
      }
    }

    try {
      await onSubmit(data)
      onOpenChange(false)
    } catch (err) {
      setError(extractErrorMessage(err, t('common.error')))
    }
  }

  return (
    <DialogForm
      title={initialValues ? t('accounts.editTransaction') : t('accounts.addTransaction')}
      onClose={() => onOpenChange(false)}
      onSubmit={() => void handleSubmit()}
      submitLabel={initialValues ? t('common.save') : t('common.create')}
      submitting={isLoading}
      error={error}
    >
      {isInvestment ? (
        <SegmentedControl
          label={t('accounts.transactionForm.side')}
          value={investType}
          onChange={value => setInvestType(value as 'BUY' | 'SELL')}
          layout="fill"
        >
          <SegmentedControlItem value="BUY" label={t('accounts.buy')} />
          <SegmentedControlItem value="SELL" label={t('accounts.sell')} />
        </SegmentedControl>
      ) : (
        <SegmentedControl
          label={t('accounts.transactionForm.direction')}
          value={txDirection}
          onChange={value => setTxDirection(value as 'deposit' | 'withdrawal')}
          layout="fill"
        >
          <SegmentedControlItem value="deposit" label={t('accounts.deposit')} />
          <SegmentedControlItem value="withdrawal" label={t('accounts.withdrawal')} />
        </SegmentedControl>
      )}

      <DateField
        label={t('accounts.transactionDate')}
        // The state holds the local calendar day, already in the YYYY-MM-DD shape Astryx reads.
        value={(date || undefined) as ISODateString | undefined}
        onChange={value => { setDate(value ?? ''); clearError('date') }}
        status={errorStatus(fieldErrors.date)}
        width="100%"
      />

      {isInvestment ? (
        <>
          {isPreciousMetals ? (
            <div className="flex flex-col items-start gap-2">
              <Selector
                label={t('accounts.preciousMetalProduct')}
                width="100%"
                presentation="adaptive"
                options={products}
                value={productValue || undefined}
                onChange={handleProductChange}
                isLoading={!preciousMetals && !catalogueFailed}
                placeholder={preciousMetals || catalogueFailed ? t('accounts.preciousMetalProductPlaceholder') : t('accounts.preciousMetalCatalogueLoading')}
                status={catalogueFailed
                  ? { type: 'error', message: t('accounts.preciousMetalCatalogueError') }
                  : errorStatus(fieldErrors.ticker)}
              />
              {catalogueFailed && (
                <Button label={t('common.retry')} variant="secondary" size="sm" onClick={() => void retryCatalogue()} className="picsou-touch-hit" />
              )}
            </div>
          ) : (
            <>
              <TextInput
                label={t('accounts.tickerOrIsin')}
                placeholder={t('accounts.tickerOrIsinPlaceholder')}
                value={ticker}
                onChange={handleTickerChange}
                autoComplete="off"
                hasSpellCheck={false}
                status={errorStatus(fieldErrors.ticker)}
              />
              <TextInput
                label={t('holdings.name')}
                placeholder={t('accounts.assetNamePlaceholder')}
                value={name}
                onChange={setName}
                isOptional
                autoComplete="off"
              />
            </>
          )}
          <div className="grid gap-4 sm:grid-cols-2">
            <PrivateAmountField
              label={quantityLabel}
              value={quantity}
              onChange={value => { setQuantity(value); clearError('quantity') }}
              status={errorStatus(fieldErrors.quantity)}
            />
            <NumericField
              label={t('holdings.unitPrice')}
              value={pricePerUnit}
              onChange={value => { setPricePerUnit(value); clearError('price') }}
              status={errorStatus(fieldErrors.price)}
            />
          </div>
          <PrivateAmountField
            label={t('accounts.fees')}
            value={fees}
            onChange={value => { setFees(value); clearError('fees') }}
            isOptional
            status={errorStatus(fieldErrors.fees)}
          />
          {/* Shown once both factors are typed, and masked with the amounts: the quantity of an
              edited trade is masked, and quantity times a public price would give it back. */}
          {total != null && Number.isFinite(total) && (
            <Text color="secondary" hasTabularNumbers>
              {t('common.labelColon', { label: t('accounts.total') })} {money.amount(total, 'EUR')}
            </Text>
          )}
        </>
      ) : (
        <>
          <TextInput
            label={t('accounts.description')}
            value={description}
            onChange={value => { setDescription(value); clearError('description') }}
            autoComplete="off"
            status={errorStatus(fieldErrors.description)}
          />
          <PrivateAmountField
            label={t('accounts.amount')}
            value={cashAmount}
            onChange={value => { setCashAmount(value); clearError('amount') }}
            status={errorStatus(fieldErrors.amount)}
          />
          <Selector
            label={t('budget.recurring.category')}
            isOptional
            width="100%"
            presentation="adaptive"
            hasSearch
            searchPlaceholder={t('common.search')}
            emptySearchText={t('common.noResults')}
            options={categoryChoices}
            value={categoryId === '' ? NO_CATEGORY : String(categoryId)}
            onChange={value => setCategoryId(value === NO_CATEGORY ? '' : Number(value))}
          />
        </>
      )}
    </DialogForm>
  )
}
