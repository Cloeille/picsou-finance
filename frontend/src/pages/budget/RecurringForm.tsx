import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NumericInput } from '@/components/shared/NumericInput'
import { DateInput } from '@/components/shared/DateInput'
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { useCategories, useCreateRecurring, useUpdateRecurring } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { parseAmount } from '@/lib/utils'
import type { RecurringCadence, RecurringSeries } from '@/types/api'
import { CADENCE_LABEL_KEY } from './budget-meta'

const CADENCES: RecurringCadence[] = ['WEEKLY', 'BIWEEKLY', 'MONTHLY', 'QUARTERLY', 'YEARLY']

/**
 * Add or edit one recurring series. With `editing`, the fields start from that series and
 * saving replaces it (PUT); its status stays as it is. The state is read from `editing` only
 * when the form mounts, so a caller that edits a series mounts the form when it opens.
 */
export function RecurringForm({ open, onOpenChange, editing = null }: {
  open: boolean
  onOpenChange: (open: boolean) => void
  editing?: RecurringSeries | null
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const { data: categories } = useCategories()
  const createRecurring = useCreateRecurring()
  const updateRecurring = useUpdateRecurring()
  const mutation = editing ? updateRecurring : createRecurring

  const [label, setLabel] = useState(editing?.label ?? '')
  const [counterparty, setCounterparty] = useState(editing?.counterparty ?? '')
  const [amount, setAmount] = useState(editing ? String(editing.expectedAmount) : '')
  // Only the input sees the mask. Editing a label must preserve the amount in the PUT.
  const [revealed, setRevealed] = useState(false)
  const privateAmount = editing != null && money.hidden
  const masked = privateAmount && !revealed
  const [cadence, setCadence] = useState<RecurringCadence>(editing?.cadence ?? 'MONTHLY')
  const [nextDueDate, setNextDueDate] = useState(editing?.nextDueDate ?? '')
  // False while the date field shows text that is not a date (31/02/2027): nextDueDate still
  // holds the last good date then, and saving would quietly keep it.
  const [dueDateValid, setDueDateValid] = useState(true)
  const [categoryId, setCategoryId] = useState<number | ''>(editing?.categoryId ?? '')

  const parsedAmount = parseAmount(amount)
  const amountValid = amount.trim() !== '' && Number.isFinite(parsedAmount) && parsedAmount !== 0
  // An archived category is hidden from new choices, but the series being edited may still
  // point at one: keep it listed, or the select would show "no category" while saving the old id.
  const categoryOptions = (categories ?? []).filter(
    (c) => !c.archived || (editing != null && c.id === editing.categoryId),
  )

  const canSave = label.trim() !== '' && amountValid && dueDateValid

  function submit() {
    if (!canSave) return
    // Every field is sent, empty ones as undefined: the backend PUT clears what is left out,
    // which is how an edit removes a counterparty, a due date or a category.
    const data = {
      label: label.trim(),
      counterparty: counterparty.trim() || undefined,
      expectedAmount: parsedAmount,
      cadence,
      nextDueDate: nextDueDate || undefined,
      categoryId: categoryId === '' ? undefined : Number(categoryId),
    }
    const onSuccess = () => onOpenChange(false)
    if (editing) updateRecurring.mutate({ id: editing.id, data }, { onSuccess })
    else createRecurring.mutate(data, { onSuccess })
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent size="sm" aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{editing ? t('budget.recurring.edit') : t('budget.recurring.add')}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="rec-label">{t('budget.recurring.label')}</Label>
            <Input id="rec-label" value={label} onChange={(e) => setLabel(e.target.value)}
              placeholder="Netflix" />
          </div>
          <div className="space-y-2">
            <Label htmlFor="rec-cp">{t('budget.recurring.counterparty')}</Label>
            <Input id="rec-cp" value={counterparty} onChange={(e) => setCounterparty(e.target.value)}
              placeholder="NETFLIX.COM" />
          </div>
          <div className="grid grid-cols-2 items-end gap-4">
            <div className="min-w-0 space-y-2">
              <Label htmlFor="rec-amount">{t('budget.recurring.amount')}</Label>
              <div className="relative">
                <NumericInput id="rec-amount" inputMode="text" autoComplete="off"
                  className={privateAmount ? 'pr-10' : undefined}
                  value={masked ? money.quantity(amount) : amount} readOnly={masked}
                  aria-describedby="rec-amount-hint"
                  onChange={masked ? undefined : (e) => setAmount(e.target.value)} />
                {privateAmount && (
                  <Button type="button" size="icon-xs" variant="ghost"
                    className="absolute right-1 top-1/2 -translate-y-1/2"
                    aria-label={t(masked ? 'budget.recurring.showAmount' : 'budget.recurring.hideAmount')}
                    onClick={() => setRevealed((value) => !value)}>
                    {masked ? <Eye aria-hidden="true" /> : <EyeSlash aria-hidden="true" />}
                  </Button>
                )}
              </div>
            </div>
            <div className="min-w-0 space-y-2">
              <Label htmlFor="rec-cadence">{t('budget.recurring.cadence')}</Label>
              <NativeSelect id="rec-cadence" value={cadence}
                onChange={(e) => setCadence(e.target.value as RecurringCadence)}
                className="flex h-9 w-full rounded-md border border-input bg-transparent px-3 py-1 text-sm">
                {CADENCES.map((c) => (
                  <option key={c} value={c}>{t(CADENCE_LABEL_KEY[c])}</option>
                ))}
              </NativeSelect>
            </div>
          </div>
          <p id="rec-amount-hint" className="-mt-2 text-sm text-muted-foreground">{t('budget.recurring.amountHint')}</p>
          <div className="grid grid-cols-2 items-end gap-4">
            <div className="min-w-0 space-y-2">
              <Label htmlFor="rec-due">{t('budget.recurring.nextDue')}</Label>
              <DateInput id="rec-due" value={nextDueDate} onChange={setNextDueDate}
                onValidityChange={setDueDateValid} />
            </div>
            <div className="min-w-0 space-y-2">
              <Label htmlFor="rec-cat">{t('budget.recurring.category')}</Label>
              <NativeSelect id="rec-cat" value={categoryId}
                onChange={(e) => setCategoryId(e.target.value === '' ? '' : Number(e.target.value))}
                className="flex h-9 w-full rounded-md border border-input bg-transparent px-3 py-1 text-sm">
                <option value="">{t('budget.recurring.noCategory')}</option>
                {categoryOptions.map((c) => (
                  <option key={c.id} value={c.id}>{c.name}</option>
                ))}
              </NativeSelect>
            </div>
          </div>
          {mutation.error && (
            <p role="alert" className="text-sm text-destructive">
              {formatApiError(mutation.error, t, 'common.error')}
            </p>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}
            disabled={mutation.isPending}>
            {t('common.cancel')}
          </Button>
          <Button onClick={submit}
            disabled={mutation.isPending || !canSave}>
            {mutation.isPending ? t('common.loading') : t('common.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
