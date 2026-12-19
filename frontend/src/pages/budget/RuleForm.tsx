import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { RadioList, RadioListItem } from '@astryxdesign/core/RadioList'
import { Selector } from '@astryxdesign/core/Selector'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DialogForm } from '@/components/shared/DialogForm'
import { useCategories, useCreateRule, useUpdateRule } from '@/features/budget/hooks'
import { formatApiError } from '@/lib/errors'
import type { CategorizationRule, RuleMatchType } from '@/types/api'
import { ruleCategoryChoices } from './manage-view'

/** The criteria offered for a new rule. The multi-word ones come from the rule made on a row. */
const MATCH_TYPES: RuleMatchType[] = ['COUNTERPARTY', 'KEYWORD']

type FieldErrors = Partial<Record<'pattern' | 'category', string>>

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

interface RuleFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  editing: CategorizationRule | null
}

/** Add or edit one categorization rule: the text to find, where to find it, the category. */
export function RuleForm({ open, onOpenChange, editing }: RuleFormProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Mounted per opening, so the fields start from the rule as it is now and not from the
          last attempt. */}
      {open && <RuleFields key={editing?.id ?? 'new'} editing={editing} onOpenChange={onOpenChange} />}
    </Dialog>
  )
}

function RuleFields({ editing, onOpenChange }: { editing: CategorizationRule | null; onOpenChange: (open: boolean) => void }) {
  const { t } = useTranslation()
  const { data: categories } = useCategories()
  const createRule = useCreateRule()
  const updateRule = useUpdateRule()
  const mutation = editing ? updateRule : createRule

  const [matchType, setMatchType] = useState<RuleMatchType>(editing?.matchType ?? 'COUNTERPARTY')
  const [pattern, setPattern] = useState(editing?.pattern ?? '')
  const [categoryId, setCategoryId] = useState<number | null>(editing?.categoryId ?? null)
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const clearError = (field: keyof FieldErrors) => setFieldErrors((errors) => ({ ...errors, [field]: undefined }))

  // A multi-word rule keeps its own criterion on offer, or editing it would quietly change it.
  const matchTypes = editing && !MATCH_TYPES.includes(editing.matchType) ? [...MATCH_TYPES, editing.matchType] : MATCH_TYPES
  const categoryChoices = useMemo(() => ruleCategoryChoices(categories, editing, t), [categories, editing, t])

  function submit() {
    const errors: FieldErrors = {}
    if (pattern.trim() === '') errors.pattern = t('budget.rule.patternRequired')
    if (categoryId == null) errors.category = t('budget.rule.categoryRequired')
    setFieldErrors(errors)
    if (Object.values(errors).some(Boolean) || categoryId == null) return
    const data = { matchType, pattern: pattern.trim(), categoryId }
    const onSuccess = () => onOpenChange(false)
    if (editing) updateRule.mutate({ id: editing.id, data }, { onSuccess })
    else createRule.mutate(data, { onSuccess })
  }

  return (
    <DialogForm
      title={editing ? t('budget.rule.edit') : t('budget.rule.add')}
      onClose={() => onOpenChange(false)}
      onSubmit={submit}
      submitLabel={editing ? t('common.save') : t('budget.rule.confirm')}
      submitting={mutation.isPending}
      error={mutation.error ? formatApiError(mutation.error, t, 'common.error') : null}
    >
      <TextInput
        label={t('budget.rule.pattern')}
        // A merchant's name, written as the member would: matching ignores case.
        placeholder={t('budget.rule.patternPlaceholder')}
        value={pattern}
        onChange={(value) => { setPattern(value); clearError('pattern') }}
        autoComplete="off"
        hasSpellCheck={false}
        status={errorStatus(fieldErrors.pattern)}
      />

      <RadioList label={t('budget.rule.matchType')} value={matchType} onChange={(value) => setMatchType(value as RuleMatchType)}>
        {matchTypes.map((type) => (
          <RadioListItem
            key={type}
            value={type}
            label={t(`budget.rule.match.${type.toLowerCase()}`)}
            description={t(`budget.rule.matchHint.${type.toLowerCase()}`)}
          />
        ))}
      </RadioList>

      <Selector
        label={t('budget.rule.category')}
        placeholder={t('budget.categorize.selectCategory')}
        width="100%"
        presentation="adaptive"
        hasSearch
        searchPlaceholder={t('common.search')}
        emptySearchText={t('common.noResults')}
        options={categoryChoices}
        value={categoryId == null ? undefined : String(categoryId)}
        onChange={(value) => { setCategoryId(Number(value)); clearError('category') }}
        status={errorStatus(fieldErrors.category)}
      />
    </DialogForm>
  )
}
