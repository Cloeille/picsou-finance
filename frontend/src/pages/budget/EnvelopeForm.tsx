import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Selector } from '@astryxdesign/core/Selector'
import { DialogForm } from '@/components/shared/DialogForm'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useBudgets, useCategories, useCreateBudget, useUpdateBudget } from '@/features/budget/hooks'
import { formatApiError } from '@/lib/errors'
import { editableAmount, localeFromLanguage, parseAmount } from '@/lib/utils'
import type { Budget } from '@/types/api'
import { envelopeCategoryOptions } from './envelope-view'

type FieldErrors = Partial<Record<'category' | 'limit', string>>

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

interface EnvelopeFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  editing?: Budget | null
}

/**
 * Add an envelope, or change the cap of one. An envelope belongs to its category for good: editing
 * changes the cap only, and the category is named in the title rather than offered as a choice.
 */
export function EnvelopeForm({ open, onOpenChange, editing = null }: EnvelopeFormProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={440} padding={6} purpose="form">
      {/* Mounted per opening, so the fields start from the envelope as it is now and not from the
          last attempt. */}
      {open && <EnvelopeFields key={editing?.id ?? 'new'} editing={editing} onOpenChange={onOpenChange} />}
    </Dialog>
  )
}

function EnvelopeFields({ editing, onOpenChange }: { editing: Budget | null; onOpenChange: (open: boolean) => void }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n?.resolvedLanguage ?? i18n?.language)
  const { data: categories } = useCategories()
  const { data: budgets } = useBudgets()
  const createBudget = useCreateBudget()
  const updateBudget = useUpdateBudget()
  const mutation = editing ? updateBudget : createBudget

  const [categoryId, setCategoryId] = useState<string | undefined>(editing ? String(editing.categoryId) : undefined)
  const [limit, setLimit] = useState(editing ? editableAmount(editing.monthlyLimit, locale) : '')
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})

  const options = useMemo(() => envelopeCategoryOptions(categories, budgets, t), [categories, budgets, t])

  function submit() {
    const errors: FieldErrors = {}
    if (!editing && categoryId == null) errors.category = t('budget.envelope.categoryRequired')
    const parsed = parseAmount(limit)
    // A cap of zero is refused too: the server takes it, but every euro would then read as overspent.
    if (!Number.isFinite(parsed) || parsed <= 0) errors.limit = t('budget.envelope.limitInvalid')
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean)) return
    const data = { categoryId: Number(editing?.categoryId ?? categoryId), monthlyLimit: parsed }
    const onSuccess = () => onOpenChange(false)
    if (editing) updateBudget.mutate({ id: editing.id, data }, { onSuccess })
    else createBudget.mutate(data, { onSuccess })
  }

  return (
    <DialogForm
      title={editing ? t('budget.envelope.editTitle', { name: editing.categoryName }) : t('budget.envelope.add')}
      onClose={() => onOpenChange(false)}
      onSubmit={submit}
      submitLabel={editing ? t('common.save') : t('budget.envelope.create')}
      submitting={mutation.isPending}
      error={mutation.error ? formatApiError(mutation.error, t, 'common.error') : null}
    >
      {!editing && (
        <Selector
          label={t('budget.envelope.category')}
          placeholder={t('budget.envelope.selectCategory')}
          width="100%"
          presentation="adaptive"
          hasSearch
          searchPlaceholder={t('common.search')}
          emptySearchText={t('common.noResults')}
          options={options}
          value={categoryId}
          onChange={(value) => { setCategoryId(value); setFieldErrors((e) => ({ ...e, category: undefined })) }}
          status={errorStatus(fieldErrors.category)}
        />
      )}
      <PrivateAmountField
        label={t('budget.envelope.monthlyLimit')}
        value={limit}
        onChange={(value) => { setLimit(value); setFieldErrors((e) => ({ ...e, limit: undefined })) }}
        status={errorStatus(fieldErrors.limit)}
        isSaved={editing != null}
      />
    </DialogForm>
  )
}
