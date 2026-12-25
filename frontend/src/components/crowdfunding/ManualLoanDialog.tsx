import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Selector } from '@astryxdesign/core/Selector'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { DateField } from '@/components/shared/DateField'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { formatApiError } from '@/lib/errors'
import { editableAmount, localeFromLanguage, parseAmount } from '@/lib/utils'
import type { CrowdfundingLoanDetail, ManualLoanRequest } from '@/types/api'

/** The name column holds 255 characters. */
const NAME_MAX = 255

const REPAYMENTS: ManualLoanRequest['repayment'][] = ['BULLET', 'MONTHLY', 'MONTHLY_INTEREST']

interface ManualLoanDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** The loan edited; absent to record a new one. */
  initial?: CrowdfundingLoanDetail | null
  /** Rejects with the API error, which the dialog says while it stays open for a retry. */
  onSubmit: (data: ManualLoanRequest) => Promise<unknown>
  loading?: boolean
}

/** A loan entered by hand: its terms. Picsou generates the schedule from them. */
export function ManualLoanDialog({ open, onOpenChange, ...props }: ManualLoanDialogProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Mounted while open only, so each opening starts from the loan edited, or empty. */}
      {open && <LoanForm {...props} onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

/**
 * The repayment is not stored: one instalment reads as bullet; several with capital in the last
 * one only as monthly interest; any other as monthly.
 */
function repaymentOf(loan: CrowdfundingLoanDetail): ManualLoanRequest['repayment'] {
  const lines = loan.instalments
  if (lines.length <= 1) return 'BULLET'
  return lines.slice(0, -1).every(line => !line.capitalEur) ? 'MONTHLY_INTEREST' : 'MONTHLY'
}

type Field = 'name' | 'invested' | 'rate' | 'startOn' | 'maturityOn' | 'bonus'
const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

function LoanForm({ initial, onSubmit, loading, onClose }: Omit<ManualLoanDialogProps, 'open' | 'onOpenChange'> & { onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const editable = (value: number | null | undefined) => (value == null ? '' : editableAmount(value, locale))
  const [name, setName] = useState(initial?.name ?? '')
  const [invested, setInvested] = useState(editable(initial?.investedEur))
  const [rate, setRate] = useState(editable(initial?.ratePercent))
  const [startOn, setStartOn] = useState(initial?.collectedOn ?? '')
  const [maturityOn, setMaturityOn] = useState(initial?.maturityOn ?? '')
  const [repayment, setRepayment] = useState<ManualLoanRequest['repayment']>(initial ? repaymentOf(initial) : 'BULLET')
  // The loan's `bonusEur` counts paid instalments only: the bonus waits on the last one, still owed.
  const initialBonus = initial?.instalments.reduce((sum, line) => sum + (line.bonusEur ?? 0), 0) ?? 0
  const [bonus, setBonus] = useState(initialBonus !== 0 ? editable(initialBonus) : '')
  const [fieldErrors, setFieldErrors] = useState<Partial<Record<Field, string>>>({})
  const [error, setError] = useState<string | null>(null)

  const clearError = (field: Field) =>
    setFieldErrors((errors) => (errors[field] ? { ...errors, [field]: undefined } : errors))

  async function handleSubmit() {
    setError(null)
    const investedValue = parseAmount(invested)
    const rateValue = parseAmount(rate)
    const bonusValue = bonus.trim() === '' ? null : parseAmount(bonus)
    const errors: Partial<Record<Field, string>> = {}
    if (!name.trim()) errors.name = t('crowdfunding.manual.validation.name')
    else if (name.trim().length > NAME_MAX) errors.name = t('crowdfunding.manual.validation.nameTooLong', { max: NAME_MAX })
    if (!Number.isFinite(investedValue) || investedValue <= 0) errors.invested = t('crowdfunding.manual.validation.invested')
    if (!Number.isFinite(rateValue) || rateValue < 0 || rateValue > 100) errors.rate = t('crowdfunding.manual.validation.rate')
    if (!startOn) errors.startOn = t('crowdfunding.manual.validation.startOn')
    if (!maturityOn) errors.maturityOn = t('crowdfunding.manual.validation.maturityOn')
    else if (startOn && maturityOn <= startOn) errors.maturityOn = t('crowdfunding.manual.validation.maturityAfterStart')
    if (bonusValue != null && (!Number.isFinite(bonusValue) || bonusValue < 0)) errors.bonus = t('crowdfunding.manual.validation.bonus')
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return
    try {
      await onSubmit({ name: name.trim(), investedEur: investedValue, ratePercent: rateValue, startOn, maturityOn, repayment, bonusEur: bonusValue })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={initial ? t('crowdfunding.manual.edit') : t('crowdfunding.manual.add')}
      subtitle={initial ? t('crowdfunding.manual.editHint') : t('crowdfunding.manual.addHint')}
      onClose={onClose}
      onSubmit={handleSubmit}
      submitLabel={t('common.save')}
      submitting={loading}
      error={error}
    >
      <TextInput
        label={t('crowdfunding.manual.fields.name')}
        value={name}
        onChange={(value) => { setName(value); clearError('name') }}
        autoComplete="off"
        status={errorStatus(fieldErrors.name)}
      />
      <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
        <PrivateAmountField
          label={t('crowdfunding.invested')}
          value={invested}
          onChange={(value) => { setInvested(value); clearError('invested') }}
          status={errorStatus(fieldErrors.invested)}
        />
        <NumericField
          label={t('crowdfunding.manual.fields.ratePercent')}
          value={rate}
          onChange={(value) => { setRate(value); clearError('rate') }}
          status={errorStatus(fieldErrors.rate)}
        />
        <DateField
          label={t('crowdfunding.manual.fields.startOn')}
          value={(startOn || undefined) as ISODateString | undefined}
          onChange={(value) => { setStartOn(value ?? ''); clearError('startOn') }}
          status={errorStatus(fieldErrors.startOn)}
          width="100%"
        />
        <DateField
          label={t('crowdfunding.sheet.maturityOn')}
          value={(maturityOn || undefined) as ISODateString | undefined}
          onChange={(value) => { setMaturityOn(value ?? ''); clearError('maturityOn') }}
          status={errorStatus(fieldErrors.maturityOn)}
          width="100%"
        />
      </div>
      {/* A list, not a segmented control: three labels side by side are cut on a phone. */}
      <Selector
        label={t('crowdfunding.manual.fields.repayment')}
        description={t('crowdfunding.manual.repaymentHint')}
        options={REPAYMENTS.map((value) => ({ value, label: t(`crowdfunding.manual.repayment.${value}`) }))}
        value={repayment}
        onChange={(value) => { if (value) setRepayment(value as ManualLoanRequest['repayment']) }}
        presentation="adaptive"
        width="100%"
      />
      <PrivateAmountField
        label={t('crowdfunding.manual.fields.bonus')}
        value={bonus}
        onChange={(value) => { setBonus(value); clearError('bonus') }}
        isOptional
        status={errorStatus(fieldErrors.bonus)}
      />
    </DialogForm>
  )
}
