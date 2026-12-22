import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { DateField } from '@/components/shared/DateField'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { DialogForm } from '@/components/shared/DialogForm'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { editableAmount, localeFromLanguage, parseAmount, toLocalIsoDate } from '@/lib/utils'
import type { PeerLoanRepayment, PeerLoanRepaymentRequest } from '@/types/api'

/** The note column holds 255 characters. */
const NOTE_MAX = 255

interface PeerLoanRepaymentDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  initial?: PeerLoanRepayment | null
  /** Shown as a hint: the interest this loan has accrued but not yet received. */
  accruedInterest: number
  /** Shown as a hint: what is still owed, the most one repayment can take today. */
  remainingDue: number
  /** The account the money comes back to, named in the cash-movement choice. */
  linkedAccountName?: string | null
  /** Rejects with the API error, which the dialog says while it stays open for a retry. */
  onSubmit: (data: PeerLoanRepaymentRequest) => Promise<void> | void
  loading?: boolean
}

/**
 * One repayment, one amount. The calculator applies the accrued interest first and the
 * remainder to the capital; the ledger row shows that split without asking for it.
 */
export function PeerLoanRepaymentDialog({ open, onOpenChange, ...props }: PeerLoanRepaymentDialogProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Mounted while open only, so each opening starts from the row edited, or from today. */}
      {open && <RepaymentForm {...props} onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

type FieldErrors = Partial<Record<'paidOn' | 'amount' | 'note', string>>

function RepaymentForm({
  initial,
  accruedInterest,
  remainingDue,
  linkedAccountName,
  onSubmit,
  loading,
  onClose,
}: Omit<PeerLoanRepaymentDialogProps, 'open' | 'onOpenChange'> & { onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  // The local calendar day: a repayment typed late in the evening belongs to today, not to UTC's.
  const today = toLocalIsoDate()
  const [paidOn, setPaidOn] = useState(initial?.paidOn ?? today)
  const [amount, setAmount] = useState(() =>
    initial ? editableAmount(initial.amount, localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)) : '',
  )
  const [note, setNote] = useState(initial?.note ?? '')
  const [withCashLeg, setWithCashLeg] = useState(initial?.hasCashLeg ?? true)
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const [error, setError] = useState<string | null>(null)

  const clearError = (field: keyof FieldErrors) =>
    setFieldErrors((errors) => (errors[field] ? { ...errors, [field]: undefined } : errors))
  const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

  async function handleSubmit() {
    setError(null)
    const amountValue = parseAmount(amount)
    const errors: FieldErrors = {}
    if (!paidOn) errors.paidOn = t('peerLoan.validation.paidOn')
    if (!Number.isFinite(amountValue) || amountValue <= 0) errors.amount = t('peerLoan.validation.amount')
    if (note.trim().length > NOTE_MAX) errors.note = t('peerLoan.validation.noteTooLong', { max: NOTE_MAX })
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return
    try {
      await onSubmit({ paidOn, amount: amountValue, note: note.trim() || null, withCashLeg })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={initial ? t('peerLoan.editRepayment') : t('peerLoan.addRepayment')}
      // Under the title rather than under the amount: the date beside it would sit a line higher.
      subtitle={t('peerLoan.repaymentHint.remaining', { amount: money.amount(remainingDue) })}
      onClose={onClose}
      onSubmit={handleSubmit}
      submitLabel={t('common.save')}
      submitting={loading}
      error={error}
    >
      <Text type="supporting" color="secondary">
        {accruedInterest > 0
          ? t('peerLoan.repaymentHint.withAccrued', { amount: money.amount(accruedInterest) })
          : t('peerLoan.repaymentHint.single')}
      </Text>
      <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
        <DateField
          label={t('peerLoan.fields.paidOn')}
          value={(paidOn || undefined) as ISODateString | undefined}
          onChange={(value) => { setPaidOn(value ?? ''); clearError('paidOn') }}
          // The server refuses a repayment dated after today: the calendar does too.
          max={today as ISODateString}
          status={errorStatus(fieldErrors.paidOn)}
          width="100%"
        />
        <PrivateAmountField
          label={t('peerLoan.fields.amount')}
          value={amount}
          onChange={(value) => { setAmount(value); clearError('amount') }}
          status={errorStatus(fieldErrors.amount)}
        />
      </div>
      <TextInput
        label={t('peerLoan.fields.note')}
        value={note}
        onChange={(value) => { setNote(value); clearError('note') }}
        isOptional
        autoComplete="off"
        status={errorStatus(fieldErrors.note)}
      />
      {/* Unticked, the loan goes down and no account receives anything: a netting, or a payment
          already recorded elsewhere. The default keeps net worth honest. */}
      <CheckboxInput
        label={linkedAccountName
          ? t('peerLoan.cashLeg.into', { account: linkedAccountName })
          : t('peerLoan.cashLeg.intoLinked')}
        description={withCashLeg ? undefined : t('peerLoan.repaymentHint.noCashLeg')}
        value={withCashLeg}
        onChange={setWithCashLeg}
      />
    </DialogForm>
  )
}
