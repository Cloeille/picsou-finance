import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { DialogForm, DialogLayout } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useEssentialExpenseEstimate, useSaveAllocationTargets } from '@/features/analysis/hooks'
import { useRecurring } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { recurringSummary } from '@/pages/budget/recurring-summary'
import { formatPercent, parseAmount } from '@/lib/utils'
import { extractErrorMessage } from '@/lib/errors'
import type { AllocationTargets, AllocationTargetsRequest, WealthTier } from '@/types/api'

/** The four tiers that carry a percentage target; the safety net is an absolute amount. */
const TARGET_TIERS = ['REAL_ESTATE', 'EQUITY', 'CRYPTO', 'ALTERNATIVE'] as const
type TargetTier = (typeof TARGET_TIERS)[number]
const EMPTY_CALENDAR: never[] = []
const UNUSED_TODAY = new Date(0)
/** The bounds the API enforces on the safety net, in whole months. */
const MIN_MONTHS = 1
const MAX_MONTHS = 24

type ExpenseSuggestion =
  | { source: 'estimate'; amount: number; monthsObserved: number }
  | { source: 'recurring'; amount: number }

/**
 * A tier's share: empty reads as 0, so a member who holds no crypto can leave it blank; anything
 * else must be a number from 0 to 100. Null marks the field as wrong.
 */
function parseShare(raw: string): number | null {
  if (raw.trim() === '') return 0
  const parsed = parseAmount(raw)
  return Number.isFinite(parsed) && parsed >= 0 && parsed <= 100 ? parsed : null
}

/**
 * Whole months only: the API stores them as a small integer and refuses "6,5" outright, so the
 * form says so under the field rather than after a failed save.
 */
function parseMonths(raw: string): number | null {
  const trimmed = raw.trim()
  if (!/^\d+$/.test(trimmed)) return null
  const months = Number(trimmed)
  return months >= MIN_MONTHS && months <= MAX_MONTHS ? months : null
}

/** A percentage as short as it can be: "20 %", or "12,5 %" when the tenths count. */
function shortPercent(value: number): string {
  const tenths = Math.round(value * 10) / 10
  return formatPercent(tenths, { fractionDigits: Number.isInteger(tenths) ? 0 : 1 })
}

function FormSection({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        <Heading level={3}>{title}</Heading>
        {hint && <Text type="supporting" color="secondary">{hint}</Text>}
      </div>
      {children}
    </section>
  )
}

/**
 * The form, mounted only while the dialog is open and keyed on the loaded targets.
 *
 * Every field seeds from props through a lazy `useState` initializer rather than an
 * `useEffect(…, [open])`, which is what the React Compiler's `set-state-in-effect` rule requires
 * and what the rest of the codebase's modals already do.
 */
function TargetsForm({
  targets,
  saving,
  error,
  focusExpenses,
  onSubmit,
  onClose,
}: {
  targets: AllocationTargets
  saving: boolean
  error: string | null
  focusExpenses: boolean
  onSubmit: (body: AllocationTargetsRequest) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const estimate = useEssentialExpenseEstimate(true)
  const recurring = useRecurring()
  const euros = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })

  const hasSavedExpenses = targets.monthlyEssentialExpenses != null
  const estimatePending = Boolean(estimate.isPending || estimate.isLoading)
  const estimatedExpenses = useMemo(() => {
    const raw = estimate.data?.estimate
    if (raw == null || !Number.isFinite(raw)) return null
    const rounded = Math.round(raw)
    return rounded > 0 ? rounded : null
  }, [estimate.data?.estimate])
  const recurringExpenses = useMemo(() => {
    if (!recurring.data) return null
    const rounded = Math.round(
      recurringSummary(recurring.data, EMPTY_CALENDAR, UNUSED_TODAY).monthlyExpenses,
    )
    return rounded > 0 ? rounded : null
  }, [recurring.data])

  // Single suggestion source: transaction-derived estimate first; recurring series only as a
  // fallback once the estimate query has settled without a figure.
  const suggestion: ExpenseSuggestion | null =
    estimatedExpenses !== null
      ? {
          source: 'estimate',
          amount: estimatedExpenses,
          monthsObserved: estimate.data?.monthsObserved ?? 0,
        }
      : !estimatePending && recurringExpenses !== null
        ? { source: 'recurring', amount: recurringExpenses }
        : null

  // null until the user edits the field or applies a suggestion: lets an empty field pick up
  // the active suggestion as soon as its query resolves, without a setState-in-effect and
  // without overwriting anything the user already typed.
  const [expensesDraft, setExpensesDraft] = useState<string | null>(null)
  const prefilled = !hasSavedExpenses && expensesDraft === null && suggestion !== null
  const expenses =
    expensesDraft !== null
      ? expensesDraft
      : hasSavedExpenses
        ? String(targets.monthlyEssentialExpenses)
        : suggestion !== null
          ? String(suggestion.amount)
          : ''
  const [months, setMonths] = useState(() => String(targets.safetyNetMonths))
  const [shares, setShares] = useState<Record<TargetTier, string>>(() => ({
    REAL_ESTATE: String(targets.realEstatePct),
    EQUITY: String(targets.equityPct),
    CRYPTO: String(targets.cryptoPct),
    ALTERNATIVE: String(targets.alternativePct),
  }))

  // An empty field means "I do not know", which the backend stores as null and the score reads
  // as "unrated". A typed value must be a finite amount of 0 or more (the backend's constraint).
  const rawExpenses = expenses.trim() === '' ? null : parseAmount(expenses)
  const expensesValid = rawExpenses === null || (Number.isFinite(rawExpenses) && rawExpenses >= 0)
  const parsedExpenses = expensesValid ? rawExpenses : null
  const parsedMonths = parseMonths(months)

  const parsedShares = TARGET_TIERS.map((tier) => parseShare(shares[tier]))
  const sharesValid = parsedShares.every((share) => share !== null)
  const sum = parsedShares.reduce<number>((acc, share) => acc + (share ?? 0), 0)
  // Under half a hundredth from 100 is 100: "33,33 + 33,33 + 33,34" must not read as a gap.
  const gap = Math.round((100 - sum) * 100) / 100
  const balanced = sharesValid && gap === 0

  const matchesSuggestion =
    suggestion !== null && parsedExpenses !== null && Math.round(parsedExpenses) === suggestion.amount
  const showSuggestion = suggestion !== null && !matchesSuggestion
  const total = formatPercent(100, { fractionDigits: 0 })

  function submit() {
    // Save stays pressable: every field already says under it what is wrong, and the total
    // what is missing, so a press that cannot save does nothing more.
    if (parsedMonths === null || !balanced || !expensesValid) return
    const [realEstatePct, equityPct, cryptoPct, alternativePct] = parsedShares as number[]
    onSubmit({
      monthlyEssentialExpenses: parsedExpenses,
      safetyNetMonths: parsedMonths,
      realEstatePct,
      equityPct,
      cryptoPct,
      alternativePct,
    })
  }

  return (
    <DialogForm
      // No subtitle: the two section titles already say what the dialog sets, and without it
      // the form fits a laptop screen with no scrolling.
      title={t('analysis.targets.title')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={saving}
      error={error}
    >
      <FormSection title={t('analysis.tiers.SAFETY_NET')}>
        <div className="flex flex-col gap-2">
          <PrivateAmountField
            label={t('analysis.targets.expenses')}
            description={t('analysis.targets.expensesHint')}
            value={expenses}
            onChange={setExpensesDraft}
            // From the scenario that needs the expenses, the member lands where they type them.
            hasAutoFocus={focusExpenses}
            status={expensesValid ? undefined : { type: 'error', message: t('analysis.targets.expensesInvalid') }}
            width="100%"
          />
          {prefilled && suggestion !== null && (
            <Text type="supporting" color="secondary">
              {suggestion.source === 'estimate'
                ? t('analysis.targets.estimatePrefillHint', { count: suggestion.monthsObserved })
                : t('analysis.targets.recurringPrefillHint')}
            </Text>
          )}
          {showSuggestion && suggestion !== null && (
            <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
              <Text type="supporting" color="secondary">
                {suggestion.source === 'estimate' ? (
                  <>
                    {t('analysis.targets.suggestion')}{' '}
                    <Text type="supporting" weight="medium">{euros(suggestion.amount)}</Text>{' '}
                    {t('analysis.targets.suggestionBasis', { count: suggestion.monthsObserved })}
                  </>
                ) : (
                  <>
                    {t('analysis.targets.recurringSuggestion')}{' '}
                    <Text type="supporting" weight="medium">{euros(suggestion.amount)}</Text>
                  </>
                )}
              </Text>
              <Button
                label={t('analysis.targets.useSuggestion')}
                variant="secondary"
                size="sm"
                onClick={() => setExpensesDraft(String(suggestion.amount))}
                className="picsou-touch-hit"
              />
            </div>
          )}
        </div>
        <NumericField
          label={t('analysis.targets.months')}
          description={t('analysis.targets.monthsHint')}
          value={months}
          onChange={setMonths}
          inputMode="numeric"
          status={parsedMonths === null ? { type: 'error', message: t('analysis.targets.monthsInvalid') } : undefined}
          width="100%"
        />
        {/* What the two fields make together, so the member sees the amount they are setting. */}
        {parsedMonths !== null && expensesValid && (
          <Text>
            {parsedExpenses !== null && parsedExpenses > 0
              ? t('analysis.targets.safetyNetTarget', { amount: euros(parsedExpenses * parsedMonths) })
              : t('analysis.targets.safetyNetNoTarget')}
          </Text>
        )}
      </FormSection>

      <FormSection title={t('analysis.targets.allocation')} hint={t('analysis.targets.allocationHint')}>
        <div className="grid items-start gap-3 sm:grid-cols-2">
          {TARGET_TIERS.map((tier, index) => (
            <NumericField
              key={tier}
              label={t('analysis.targets.tierField', { label: t(`analysis.tiers.${tier satisfies WealthTier}`) })}
              value={shares[tier]}
              onChange={(value) => setShares((current) => ({ ...current, [tier]: value }))}
              status={parsedShares[index] === null ? { type: 'error', message: t('analysis.targets.tierInvalid') } : undefined}
              width="100%"
            />
          ))}
        </div>
        {/* Read out as it changes, politely: the member is still typing. Only a total over 100
            is an overrun, the one case the destructive colour is for. */}
        {sharesValid && (
          <Text
            role="status"
            color={gap < 0 ? 'inherit' : gap > 0 ? 'primary' : 'secondary'}
            className={gap < 0 ? 'text-destructive' : undefined}
          >
            {gap === 0
              ? t('analysis.targets.sumOk', { total })
              : gap > 0
                ? t('analysis.targets.sumMissing', { value: shortPercent(gap), total })
                : t('analysis.targets.sumOver', { value: shortPercent(-gap), total })}
          </Text>
        )}
      </FormSection>
    </DialogForm>
  )
}

export type AllocationTargetsFocusField = 'expenses'

export function AllocationTargetsModal({
  open,
  onOpenChange,
  targets,
  initialFocus,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  targets: AllocationTargets | undefined
  initialFocus?: AllocationTargetsFocusField
}) {
  const { t } = useTranslation()
  // Same reason as HoldingClassificationModal: saving invalidates ['analysis'], the refetch
  // changes the remount key, the form unmounts, and TanStack Query then drops the callbacks
  // passed to mutate(). Owning the mutation here keeps a listener alive to close the dialog.
  const save = useSaveAllocationTargets()
  const close = () => {
    save.reset?.()
    onOpenChange(false)
  }

  return (
    <Dialog isOpen={open} onOpenChange={(next) => { if (!next) close() }} width={520} padding={6} purpose="form">
      {open && targets ? (
        <TargetsForm
          key={JSON.stringify(targets)}
          targets={targets}
          saving={save.isPending}
          error={save.error ? extractErrorMessage(save.error, t('common.error')) : null}
          focusExpenses={initialFocus === 'expenses'}
          onSubmit={(body) => save.mutate(body, { onSuccess: close })}
          onClose={close}
        />
      ) : open ? (
        // The page only offers the dialog once the targets are loaded; a refetch in between
        // still gets a frame rather than an empty box.
        <DialogLayout title={t('analysis.targets.title')} onClose={close}>
          <div className="flex flex-col gap-5" aria-busy>
            <Skeleton height={56} />
            <Skeleton height={56} />
          </div>
        </DialogLayout>
      ) : null}
    </Dialog>
  )
}
