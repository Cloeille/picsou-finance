import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import type { DateInputEntryError } from '@astryxdesign/core/DateInput'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { DateField } from '@/components/shared/DateField'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { useCategories, useCreateRecurring, useUpdateRecurring } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { editableAmount, localeFromLanguage, parseAmount } from '@/lib/utils'
import type { RecurringCadence, RecurringSeries } from '@/types/api'
import { CADENCE_LABEL_KEY } from './budget-meta'
import { categoryOptions } from './operations'

const CADENCES: RecurringCadence[] = ['WEEKLY', 'BIWEEKLY', 'MONTHLY', 'QUARTERLY', 'YEARLY']

/** The Selector's value for "no category": Astryx options need a value, and no id is empty. */
const NO_CATEGORY = 'none'

type FieldErrors = Partial<Record<'label' | 'amount' | 'date', string>>

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

interface RecurringFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  editing?: RecurringSeries | null
}

/**
 * Add or edit one recurring series. With `editing`, the fields start from that series and
 * saving replaces it (PUT); its status stays as it is.
 */
export function RecurringForm({ open, onOpenChange, editing = null }: RecurringFormProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Mounted per opening, so the fields start from the series as it is now and not from the
          last attempt. */}
      {open && <SeriesFields key={editing?.id ?? 'new'} editing={editing} onOpenChange={onOpenChange} />}
    </Dialog>
  )
}

function SeriesFields({ editing, onOpenChange }: { editing: RecurringSeries | null; onOpenChange: (open: boolean) => void }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n?.resolvedLanguage ?? i18n?.language)
  const { data: categories } = useCategories()
  const createRecurring = useCreateRecurring()
  const updateRecurring = useUpdateRecurring()
  const mutation = editing ? updateRecurring : createRecurring

  // The sign is a choice of its own rather than a minus to type: the amount field takes what the
  // statement shows.
  const [direction, setDirection] = useState<'expense' | 'income'>(
    editing && editing.expectedAmount > 0 ? 'income' : 'expense',
  )
  const [label, setLabel] = useState(editing?.label ?? '')
  const [counterparty, setCounterparty] = useState(editing?.counterparty ?? '')
  const [amount, setAmount] = useState(editing ? editableAmount(Math.abs(editing.expectedAmount), locale) : '')
  // With amounts hidden, the saved one stays out of the field until revealed; the rest of the
  // series can be edited without it, and the PUT still carries it.
  const [revealed, setRevealed] = useState(false)
  const privateAmount = editing != null && money.hidden
  const masked = privateAmount && !revealed
  const [cadence, setCadence] = useState<RecurringCadence>(editing?.cadence ?? 'MONTHLY')
  const [nextDueDate, setNextDueDate] = useState(editing?.nextDueDate ?? '')
  // Text in the date field that is not a date (31/02/2027): `nextDueDate` still holds the last
  // good one then, and saving would quietly keep it.
  const [dateEntryError, setDateEntryError] = useState<DateInputEntryError | null>(null)
  const [categoryId, setCategoryId] = useState<number | ''>(editing?.categoryId ?? '')
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const clearError = (field: keyof FieldErrors) => setFieldErrors((errors) => ({ ...errors, [field]: undefined }))

  const categoryChoices = useMemo<SelectorOptionType[]>(() => {
    const listed = categoryOptions(categories, t)
    // An archived category is out of new choices, but the series may still point at one: it
    // stays offered, or the field would show "no category" while saving the old id.
    const archived = editing?.categoryId != null && (categories ?? []).some((c) => c.id === editing.categoryId && c.archived)
      ? [{ value: String(editing.categoryId), label: editing.categoryName ?? String(editing.categoryId) }]
      : []
    return [{ value: NO_CATEGORY, label: t('budget.recurring.noCategory') }, ...archived, { type: 'divider' }, ...listed]
  }, [categories, editing, t])

  function validate(): FieldErrors {
    const errors: FieldErrors = {}
    if (label.trim() === '') errors.label = t('budget.recurring.labelRequired')
    const parsed = parseAmount(amount)
    if (!Number.isFinite(parsed) || parsed === 0) errors.amount = t('budget.recurring.amountInvalid')
    if (dateEntryError) errors.date = t('budget.recurring.dateInvalid')
    return errors
  }

  function submit() {
    const errors = validate()
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return
    const magnitude = Math.abs(parseAmount(amount))
    // Every field is sent, empty ones as undefined: the backend PUT clears what is left out,
    // which is how an edit removes a counterparty, a due date or a category.
    const data = {
      label: label.trim(),
      counterparty: counterparty.trim() || undefined,
      expectedAmount: direction === 'expense' ? -magnitude : magnitude,
      cadence,
      nextDueDate: nextDueDate || undefined,
      categoryId: categoryId === '' ? undefined : Number(categoryId),
    }
    const onSuccess = () => onOpenChange(false)
    if (editing) updateRecurring.mutate({ id: editing.id, data }, { onSuccess })
    else createRecurring.mutate(data, { onSuccess })
  }

  return (
    <DialogForm
      title={editing ? t('budget.recurring.edit') : t('budget.recurring.addTitle')}
      onClose={() => onOpenChange(false)}
      onSubmit={submit}
      submitLabel={editing ? t('common.save') : t('budget.recurring.add')}
      submitting={mutation.isPending}
      error={mutation.error ? formatApiError(mutation.error, t, 'common.error') : null}
    >
      <SegmentedControl
        label={t('budget.recurring.direction')}
        value={direction}
        onChange={(value) => setDirection(value as 'expense' | 'income')}
        layout="fill"
      >
        <SegmentedControlItem value="expense" label={t('budget.kind.expense')} />
        <SegmentedControlItem value="income" label={t('budget.kind.income')} />
      </SegmentedControl>

      <TextInput
        label={t('budget.recurring.label')}
        value={label}
        onChange={(value) => { setLabel(value); clearError('label') }}
        autoComplete="off"
        status={errorStatus(fieldErrors.label)}
      />

      {/* The eye sits beside the field rather than in an InputGroup, whose label would be read twice. */}
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <NumericField
            label={t('budget.recurring.amount')}
            value={masked ? money.quantity(amount) : amount}
            isReadOnly={masked}
            onChange={(value) => { setAmount(value); clearError('amount') }}
            status={errorStatus(fieldErrors.amount)}
          />
        </div>
        {privateAmount && (
          // Lined up with the box under the label: Astryx's label line (1rem) plus the field's gap
          // (0.5rem), measured. Not items-end, which would follow an error shown under the box.
          <span className="mt-6 flex">
            <Button
              label={t(masked ? 'budget.recurring.showAmount' : 'budget.recurring.hideAmount')}
              icon={<Icon icon={masked ? Eye : EyeSlash} />}
              isIconOnly
              variant="secondary"
              onClick={() => setRevealed((shown) => !shown)}
            />
          </span>
        )}
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <Selector
          label={t('budget.recurring.cadence')}
          width="100%"
          presentation="adaptive"
          options={CADENCES.map((c) => ({ value: c, label: t(CADENCE_LABEL_KEY[c]) }))}
          value={cadence}
          onChange={(value) => setCadence(value as RecurringCadence)}
        />
        <DateField
          label={t('budget.recurring.nextDue')}
          isOptional
          // The state holds the local calendar day, already in the YYYY-MM-DD shape Astryx reads.
          value={(nextDueDate || undefined) as ISODateString | undefined}
          onChange={(value) => { setNextDueDate(value ?? ''); clearError('date') }}
          onEntryErrorChange={(error) => { setDateEntryError(error); clearError('date') }}
          status={errorStatus(fieldErrors.date)}
          width="100%"
          hasClear
        />
      </div>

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
        onChange={(value) => setCategoryId(value === NO_CATEGORY ? '' : Number(value))}
      />

      <TextInput
        label={t('budget.recurring.counterparty')}
        description={t('budget.recurring.counterpartyHint')}
        isOptional
        value={counterparty}
        onChange={setCounterparty}
        autoComplete="off"
        hasSpellCheck={false}
      />
    </DialogForm>
  )
}
