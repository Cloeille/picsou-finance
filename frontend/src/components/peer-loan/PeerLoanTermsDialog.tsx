import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { DateField } from '@/components/shared/DateField'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Field } from '@astryxdesign/core/Field'
import { Heading } from '@astryxdesign/core/Heading'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { editableAmount, localeFromLanguage, parseAmount, toLocalIsoDate } from '@/lib/utils'
import { extractErrorMessage, formatApiError } from '@/lib/errors'
import { useMoney } from '@/hooks/use-money'
import { usePeerLoanSimulation } from '@/features/peer-loans/hooks'
import type {
  Account,
  PeerLoanDetail,
  PeerLoanRatePeriod,
  PeerLoanSimulationResponse,
  PeerLoanTermsRequest,
} from '@/types/api'

/** The note column holds 500 characters. */
const NOTE_MAX = 500

interface PeerLoanTermsDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  initial?: PeerLoanDetail | null
  /** The spendable accounts the money can leave from and come back to. */
  cashAccounts: Account[]
  /** Rejects with the API error, which the dialog says while it stays open for a retry. */
  onSubmit: (data: PeerLoanTermsRequest) => Promise<void> | void
  loading?: boolean
}

/**
 * The loan's conditions plus the forecast calculator. Both directions of the annuity
 * are available: a duration fills the monthly amount, a monthly amount fills the
 * duration. The result is a forecast only — it never creates a repayment.
 */
export function PeerLoanTermsDialog({ open, onOpenChange, ...props }: PeerLoanTermsDialogProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={640} padding={6} purpose="form">
      {/* Mounted while open only, so each opening starts from the saved terms. */}
      {open && <TermsForm {...props} onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

type Field = 'principal' | 'rate' | 'lentAt' | 'linkedAccount' | 'months' | 'monthly' | 'note'
type FieldErrors = Partial<Record<Field, string>>

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

function TermsForm({
  initial,
  cashAccounts,
  onSubmit,
  loading,
  onClose,
}: Omit<PeerLoanTermsDialogProps, 'open' | 'onOpenChange'> & { onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const simulate = usePeerLoanSimulation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Figures as the member types them: "2,9" in French, never 2.9000000000000004.
  const editable = (value: number | null | undefined) =>
    value == null || !Number.isFinite(value) ? '' : editableAmount(Number(value.toFixed(6)), locale)

  const initialPeriod = initial?.ratePeriod ?? 'ANNUAL'
  const [principal, setPrincipal] = useState(() => editable(initial?.principal))
  // The local calendar day: a loan typed late in the evening belongs to today, not to UTC's.
  const [lentAt, setLentAt] = useState(initial?.lentAt ?? toLocalIsoDate())
  const [expectedBack, setExpectedBack] = useState(initial?.expectedBack ?? '')
  const [ratePeriod, setRatePeriod] = useState<PeerLoanRatePeriod>(initialPeriod)
  // The rate is stored annual; shown as agreed, so a monthly rate reads monthly.
  const [ratePct, setRatePct] = useState(() =>
    initial?.annualRate == null
      ? ''
      : editable(initialPeriod === 'MONTHLY' ? initial.annualRate * 100 / 12 : initial.annualRate * 100))
  const [months, setMonths] = useState(initial?.plannedMonths != null ? String(initial.plannedMonths) : '')
  const [monthly, setMonthly] = useState(() => editable(initial?.plannedMonthlyAmount))
  const [linkedAccountId, setLinkedAccountId] = useState(initial?.linkedAccountId != null ? String(initial.linkedAccountId) : '')
  const [note, setNote] = useState(initial?.note ?? '')
  const [alreadyBooked, setAlreadyBooked] = useState(false)
  const [simulation, setSimulation] = useState<PeerLoanSimulationResponse | null>(null)
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const [error, setError] = useState<string | null>(null)
  // Both plan fields usually hold a value (the calculator fills the other one), so the
  // field the member typed in last is what decides which direction the next run takes.
  const [lastEdited, setLastEdited] = useState<'months' | 'monthly' | null>(null)

  const clearError = (field: Field) =>
    setFieldErrors((errors) => (errors[field] ? { ...errors, [field]: undefined } : errors))

  const numberOrNull = (value: string): number | null => {
    const trimmed = value.trim()
    if (trimmed === '') return null
    const parsed = parseAmount(trimmed)
    return Number.isFinite(parsed) ? parsed : null
  }

  const selectedCashAccount = cashAccounts.find((account) => String(account.id) === linkedAccountId)
  // A synced account's provider imports the outflow itself: Picsou writes nothing there anyway.
  const syncedAccount = selectedCashAccount?.isManual === false

  /** The normalized annual fraction, whatever period the field is displayed in. */
  const annualRate = (): number => {
    const pct = numberOrNull(ratePct) ?? 0
    // Round here too so the request reads cleanly, but the backend rounds again: a client
    // can always send a double, and the column stores six decimals.
    return Number(((ratePeriod === 'MONTHLY' ? pct * 12 : pct) / 100).toFixed(6))
  }

  /** What the principal and the rate say is wrong; both feed the calculator and the save. */
  function checkAmounts(): FieldErrors {
    const errors: FieldErrors = {}
    const principalValue = numberOrNull(principal)
    if (principalValue == null || principalValue <= 0) errors.principal = t('peerLoan.validation.principal')
    // The backend only rejects a negative rate; short-term loans may carry high ones.
    if (ratePct.trim() !== '' && (numberOrNull(ratePct) == null || annualRate() < 0)) {
      errors.rate = t('peerLoan.validation.rateNegative')
    }
    return errors
  }

  /** Converts the visible value when the member switches period, so 6 %/yr reads 0.5 %/mo. */
  function handlePeriodChange(next: PeerLoanRatePeriod) {
    const value = numberOrNull(ratePct)
    if (value != null) setRatePct(editable(next === 'MONTHLY' ? value / 12 : value * 12))
    setRatePeriod(next)
  }

  /**
   * Fills the plan field the member did not type, from the one they did. Returns the plan, or
   * null with the reason on the fields or under the form.
   */
  async function runSimulation(): Promise<{ months: number; monthly: number } | null> {
    const errors = checkAmounts()
    const monthCount = numberOrNull(months)
    const monthlyValue = numberOrNull(monthly)
    const hasMonths = monthCount != null && monthCount > 0
    const hasMonthly = monthlyValue != null && monthlyValue > 0
    if (!hasMonths && !hasMonthly) errors.months = t('peerLoan.validation.plan')
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return null
    // When the payment is the last field the member touched, it wins even though the
    // duration still carries the value filled by the previous run.
    const usePayment = lastEdited === 'monthly' ? hasMonthly : !hasMonths && hasMonthly
    const principalValue = numberOrNull(principal)!
    try {
      const result = usePayment
        ? await simulate.mutateAsync({ principal: principalValue, annualRate: annualRate(), monthlyPayment: monthlyValue! })
        : await simulate.mutateAsync({ principal: principalValue, annualRate: annualRate(), months: monthCount! })
      setMonths(String(result.months))
      setMonthly(editable(result.monthlyPayment))
      setSimulation(result)
      return { months: result.months, monthly: result.monthlyPayment }
    } catch (err) {
      setError(extractErrorMessage(err, t('peerLoan.validation.simulation')))
      return null
    }
  }

  async function handleSimulate() {
    setError(null)
    await runSimulation()
  }

  async function handleSubmit() {
    setError(null)
    const errors = checkAmounts()
    if (!lentAt) errors.lentAt = t('peerLoan.validation.lentAt')
    if (!linkedAccountId) errors.linkedAccount = t('peerLoan.validation.linkedAccount')
    if (note.trim().length > NOTE_MAX) errors.note = t('peerLoan.validation.noteTooLong', { max: NOTE_MAX })
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return

    let monthCount = numberOrNull(months)
    let monthlyValue = numberOrNull(monthly)
    // A plan needs both figures. With one typed, the calculator supplies the other rather than
    // sending the member back to press it.
    if ((monthCount == null) !== (monthlyValue == null)) {
      const plan = await runSimulation()
      if (!plan) return
      monthCount = plan.months
      monthlyValue = plan.monthly
    }
    try {
      await onSubmit({
        principal: numberOrNull(principal)!,
        lentAt,
        expectedBack: expectedBack || null,
        annualRate: annualRate(),
        ratePeriod,
        plannedMonthlyAmount: monthlyValue,
        plannedMonths: monthCount,
        linkedAccountId: Number(linkedAccountId),
        note: note.trim() || null,
        withCashLeg: !alreadyBooked,
      })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={initial?.configured ? t('peerLoan.editTerms') : t('peerLoan.configure')}
      onClose={onClose}
      onSubmit={handleSubmit}
      submitLabel={t('common.save')}
      submitting={loading}
      error={error}
    >
      {/* The money that left, then where from, then its cost: the order a member tells the loan in.
          Two columns from 640 px, each row a pair, so the fields line up across. */}
      <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
        <PrivateAmountField
          label={t('peerLoan.fields.principal')}
          value={principal}
          onChange={(value) => { setPrincipal(value); clearError('principal') }}
          status={errorStatus(fieldErrors.principal)}
        />
        <DateField
          label={t('peerLoan.fields.lentAt')}
          value={(lentAt || undefined) as ISODateString | undefined}
          onChange={(value) => { setLentAt(value ?? ''); clearError('lentAt') }}
          status={errorStatus(fieldErrors.lentAt)}
          width="100%"
        />
      </div>

      <Selector
        label={t('peerLoan.fields.linkedAccount')}
        placeholder={t('peerLoan.fields.selectLinkedAccount')}
        description={t('peerLoan.termsHint.linkedAccount')}
        options={cashAccounts.map((account) => ({ value: String(account.id), label: account.name }))}
        value={linkedAccountId || undefined}
        onChange={(value) => { setLinkedAccountId(value ?? ''); clearError('linkedAccount') }}
        hasSearch={cashAccounts.length > 8}
        searchPlaceholder={t('common.search')}
        presentation="adaptive"
        width="100%"
        status={errorStatus(fieldErrors.linkedAccount)}
      />

      {/* A first configuration on a manual account can double-count the outflow: the typed
          balance may already include a loan recorded after the fact. The option shows before an
          account is picked, so it is found; a synced account's provider owns the movement. */}
      {!initial?.configured && (
        <CheckboxInput
          label={t('peerLoan.fields.outflowAlreadyBooked')}
          description={syncedAccount
            ? t('peerLoan.termsHint.syncedAccount')
            : alreadyBooked ? t('peerLoan.termsHint.noCashLeg') : undefined}
          value={alreadyBooked && !syncedAccount}
          onChange={setAlreadyBooked}
          isDisabled={syncedAccount}
        />
      )}

      <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
        <NumericField
          label={t('peerLoan.fields.ratePct')}
          value={ratePct}
          onChange={(value) => { setRatePct(value); clearError('rate') }}
          isOptional
          status={errorStatus(fieldErrors.rate)}
        />
        {/* A visible label, as the rate beside it has: the control alone names itself to screen
            readers only, and would sit a label's height above the field it pairs with. */}
        <Field label={t('peerLoan.fields.ratePeriod')} inputID="peer-rate-period" labelID="peer-rate-period-label" isGroupLabel>
          <SegmentedControl
            id="peer-rate-period"
            label={t('peerLoan.fields.ratePeriod')}
            value={ratePeriod}
            onChange={(value) => handlePeriodChange(value as PeerLoanRatePeriod)}
            layout="fill"
          >
            <SegmentedControlItem value="ANNUAL" label={t('peerLoan.ratePeriod.ANNUAL')} />
            <SegmentedControlItem value="MONTHLY" label={t('peerLoan.ratePeriod.MONTHLY')} />
          </SegmentedControl>
        </Field>
        <DateField
          label={t('peerLoan.fields.expectedBack')}
          value={(expectedBack || undefined) as ISODateString | undefined}
          onChange={(value) => setExpectedBack(value ?? '')}
          isOptional
          width="100%"
        />
        <TextInput
          label={t('peerLoan.fields.note')}
          value={note}
          onChange={(value) => { setNote(value); clearError('note') }}
          isOptional
          autoComplete="off"
          status={errorStatus(fieldErrors.note)}
        />
      </div>

      <section className="flex flex-col gap-3" aria-labelledby="peer-loan-plan">
        <div className="flex flex-col gap-1">
          <Heading level={3} id="peer-loan-plan">{t('peerLoan.forecast.planTitle')}</Heading>
          <Text type="supporting" color="secondary">{t('peerLoan.forecast.planHint')}</Text>
        </div>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <NumericField
            label={t('peerLoan.fields.plannedMonths')}
            inputMode="numeric"
            value={months}
            onChange={(value) => { setMonths(value); setLastEdited('months'); clearError('months') }}
            isOptional
            status={errorStatus(fieldErrors.months)}
          />
          <PrivateAmountField
            label={t('peerLoan.fields.plannedMonthly')}
            value={monthly}
            onChange={(value) => { setMonthly(value); setLastEdited('monthly'); clearError('months') }}
            isOptional
          />
        </div>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <Button
            label={t('peerLoan.actions.simulate')}
            variant="secondary"
            size="sm"
            onClick={() => void handleSimulate()}
            isLoading={simulate.isPending}
            className="picsou-touch-hit"
          />
          {simulation && (
            // Announced: the fields it filled change under the member's eyes.
            <Text type="supporting" color="secondary" role="status">
              {t('peerLoan.forecast.simulationResult', {
                months: simulation.months,
                monthlyPayment: money.amount(simulation.monthlyPayment),
                interest: money.amount(simulation.totalInterest),
              })}
            </Text>
          )}
        </div>
      </section>
    </DialogForm>
  )
}
