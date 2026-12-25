import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Text } from '@astryxdesign/core/Text'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { editableAmount, localeFromLanguage, parseAmount } from '@/lib/utils'
import { formatApiError } from '@/lib/errors'
import { totalFromAvg, avgFromTotal } from '@/features/accounts/cost-basis'
import type { HoldingResponse } from '@/types/api'
import { isGroupamaFund, lineCodeOrName, shownTicker } from '@/lib/line-code'

interface EditHoldingModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  holding: HoldingResponse | null
  onSubmit: (ticker: string, quantity: number, averageBuyIn?: number) => Promise<void>
  isLoading?: boolean
  /**
   * When true the quantity is owned by an external sync (an on-chain wallet or
   * exchange), so it is shown read-only — the user only corrects the cost basis.
   * Editing it would be overwritten on the next sync.
   */
  quantityReadOnly?: boolean
}

export function EditHoldingModal({ open, onOpenChange, holding, onSubmit, isLoading, quantityReadOnly }: EditHoldingModalProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={480} padding={6} purpose="form">
      {/* Mounted per opening and per holding, so the fields start from the saved values. */}
      {open && holding && (
        <HoldingForm
          key={holding.ticker}
          holding={holding}
          onOpenChange={onOpenChange}
          onSubmit={onSubmit}
          isLoading={isLoading}
          quantityReadOnly={quantityReadOnly}
        />
      )}
    </Dialog>
  )
}

interface HoldingFormProps {
  holding: HoldingResponse
  onOpenChange: (open: boolean) => void
  onSubmit: (ticker: string, quantity: number, averageBuyIn?: number) => Promise<void>
  isLoading?: boolean
  quantityReadOnly?: boolean
}

/** parseAmount but returns null instead of NaN for empty/invalid input. */
function parseFinite(value: string): number | null {
  const n = parseAmount(value)
  return Number.isFinite(n) ? n : null
}

function HoldingForm({ holding, onOpenChange, onSubmit, isLoading, quantityReadOnly }: HoldingFormProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Derived values carry up to 8 decimals, the backend's `average_buy_in` scale, so a small
  // per-unit price for a micro-cap token is not rounded to "0" (which would zero the cost basis).
  const fmt = (n: number | null) => editableAmount(n, locale)
  const [quantity, setQuantity] = useState(() => editableAmount(holding.quantity, locale))
  const [averageBuyIn, setAverageBuyIn] = useState(() => editableAmount(holding.averageBuyIn, locale))
  const [totalInvested, setTotalInvested] = useState(() =>
    fmt(totalFromAvg(holding.averageBuyIn, holding.quantity)),
  )
  // A field's own mistake shows on that field; what the server said, under the fields.
  const [quantityError, setQuantityError] = useState<string | null>(null)
  const [costError, setCostError] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  // The quantity used to keep the two cost-basis fields in sync. When it's
  // read-only it's authoritative (the synced balance); otherwise track the input.
  const effectiveQty = quantityReadOnly ? holding.quantity : parseFinite(quantity)

  function onAvgChange(value: string) {
    setAverageBuyIn(value)
    setCostError(null)
    setTotalInvested(fmt(totalFromAvg(parseFinite(value), effectiveQty)))
  }

  function onTotalChange(value: string) {
    setTotalInvested(value)
    setCostError(null)
    setAverageBuyIn(fmt(avgFromTotal(parseFinite(value), effectiveQty)))
  }

  function onQuantityChange(value: string) {
    setQuantity(value)
    setQuantityError(null)
    // Keep the average buy-in as the source of truth; refresh the total display.
    setTotalInvested(fmt(totalFromAvg(parseFinite(averageBuyIn), parseFinite(value))))
  }

  async function handleSubmit() {
    setError(null)

    // Validate before hitting the API: parseAmount returns NaN for empty/invalid,
    // which must never be sent to the backend as a quantity or cost basis.
    const qty = quantityReadOnly ? holding.quantity : parseFinite(quantity)
    if (qty == null || qty <= 0) {
      setQuantityError(t('holdings.quantityInvalid'))
      return
    }
    const avg = averageBuyIn ? parseFinite(averageBuyIn) : null
    if (averageBuyIn && (avg == null || avg < 0)) {
      setCostError(t('holdings.costBasisInvalid'))
      return
    }

    try {
      await onSubmit(holding.ticker, qty, avg ?? undefined)
      onOpenChange(false)
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  const BuyInField = isGroupamaFund(holding.ticker) ? PrivateAmountField : NumericField
  return (
    <DialogForm
      title={t('holdings.editTitle', { ticker: lineCodeOrName(holding.ticker, holding.name) })}
      subtitle={holding.name && holding.name !== holding.ticker && shownTicker(holding.ticker) ? holding.name : undefined}
      onClose={() => onOpenChange(false)}
      onSubmit={() => void handleSubmit()}
      submitLabel={t('common.save')}
      submitting={isLoading}
      error={error}
    >
      <PrivateAmountField
        label={t('holdings.quantity')}
        value={quantity}
        onChange={onQuantityChange}
        // Read-only rather than disabled: the synced quantity stays legible at full contrast, on the
        // tinted surface index.css gives read-only fields.
        isReadOnly={quantityReadOnly}
        description={quantityReadOnly ? t('holdings.quantitySyncedHint') : undefined}
        status={quantityError ? { type: 'error', message: quantityError } : undefined}
      />
      <div className="flex flex-col gap-2">
        <div className="grid gap-4 sm:grid-cols-2">
          <BuyInField
            label={t('holdings.avgBuyIn')}
            value={averageBuyIn}
            onChange={onAvgChange}
            isOptional
            status={costError ? { type: 'error', message: costError } : undefined}
          />
          <PrivateAmountField
            label={t('holdings.totalInvested')}
            value={totalInvested}
            onChange={onTotalChange}
            isOptional
          />
        </div>
        <Text type="supporting" color="secondary">{t('holdings.costBasisHint')}</Text>
      </div>
    </DialogForm>
  )
}
