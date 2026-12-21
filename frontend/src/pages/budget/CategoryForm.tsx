import { useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { ColorPicker } from '@/components/shared/ColorPicker'
import { DialogForm } from '@/components/shared/DialogForm'
import { useCategories, useCreateCategory, useUpdateCategory } from '@/features/budget/hooks'
import { ACCOUNT_COLORS } from '@/lib/constants'
import { formatApiError } from '@/lib/errors'
import type { Category, CategoryKind } from '@/types/api'
import { KIND_META } from './budget-meta'
import { NO_PARENT, parentOptions } from './manage-view'
import { KIND_ORDER } from './operations'

interface CategoryFormProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  editing: Category | null
}

/** Add or edit one category: its name, its kind, the parent it sits under, its colour. */
export function CategoryForm({ open, onOpenChange, editing }: CategoryFormProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="form">
      {/* Mounted per opening, so the fields start from the category as it is now and not from
          the last attempt. */}
      {open && <CategoryFields key={editing?.id ?? 'new'} editing={editing} onOpenChange={onOpenChange} />}
    </Dialog>
  )
}

function CategoryFields({ editing, onOpenChange }: { editing: Category | null; onOpenChange: (open: boolean) => void }) {
  const { t } = useTranslation()
  const kindHintId = useId()
  const colorLabelId = useId()
  const { data: categories } = useCategories()
  const createCategory = useCreateCategory()
  const updateCategory = useUpdateCategory()
  const mutation = editing ? updateCategory : createCategory

  const [name, setName] = useState(editing?.name ?? '')
  const [kind, setKind] = useState<CategoryKind>(editing?.kind ?? 'EXPENSE')
  const [color, setColor] = useState(editing?.color ?? ACCOUNT_COLORS[0]!)
  const [parentId, setParentId] = useState<number | null>(editing?.parentId ?? null)
  const [nameError, setNameError] = useState<string | null>(null)

  // The server refuses to nest a category that has sub-categories of its own.
  const hasChildren = editing != null && (categories ?? []).some((c) => c.parentId === editing.id)
  const parents = useMemo(() => parentOptions(categories, kind, editing?.id ?? null, t), [categories, kind, editing, t])

  function submit() {
    if (name.trim() === '') {
      setNameError(t('budget.category.nameRequired'))
      return
    }
    const data = { name: name.trim(), kind, color, parentId }
    const onSuccess = () => onOpenChange(false)
    if (editing) updateCategory.mutate({ id: editing.id, data }, { onSuccess })
    else createCategory.mutate(data, { onSuccess })
  }

  return (
    <DialogForm
      title={editing ? t('budget.category.edit') : t('budget.category.add')}
      onClose={() => onOpenChange(false)}
      onSubmit={submit}
      submitLabel={editing ? t('common.save') : t('budget.category.create')}
      submitting={mutation.isPending}
      error={mutation.error ? formatApiError(mutation.error, t, 'common.error') : null}
    >
      <TextInput
        label={t('budget.category.name')}
        placeholder={t('budget.category.namePlaceholder')}
        value={name}
        onChange={(value) => { setName(value); setNameError(null) }}
        autoComplete="off"
        status={nameError ? { type: 'error', message: nameError } : undefined}
      />

      <div className="flex flex-col gap-1">
        {/* Shown for sight, as an Astryx field label is drawn and spaced; the control carries
            the same words as its name. */}
        <Text weight="medium" color="secondary" aria-hidden>{t('budget.category.kind')}</Text>
        <SegmentedControl
          label={t('budget.category.kind')}
          value={kind}
          onChange={(value) => {
            setKind(value as CategoryKind)
            // A parent must share the kind: the one chosen no longer fits.
            setParentId(null)
          }}
          layout="fill"
          // Kept as created: another kind would recount every row already filed under it.
          isDisabled={editing != null}
          // The reason sits under the control, in sight, rather than in a tooltip.
          aria-describedby={kindHintId}
        >
          {KIND_ORDER.map((k) => <SegmentedControlItem key={k} value={k} label={t(KIND_META[k].labelKey)} />)}
        </SegmentedControl>
        <Text id={kindHintId} type="supporting" color="secondary">
          {editing ? t('budget.category.kindLocked') : t('budget.category.formHint')}
        </Text>
      </div>

      <Selector
        label={t('budget.category.parent')}
        description={hasChildren ? t('budget.category.parentLocked') : t('budget.category.parentHint')}
        width="100%"
        presentation="adaptive"
        options={parents}
        value={parentId == null ? NO_PARENT : String(parentId)}
        onChange={(value) => setParentId(value === NO_PARENT ? null : Number(value))}
        // The reason is the field's description, in sight, rather than in a tooltip.
        isDisabled={hasChildren}
      />

      <div role="group" aria-labelledby={colorLabelId} className="flex flex-col gap-2">
        <Text id={colorLabelId} weight="medium">{t('budget.category.color')}</Text>
        <ColorPicker value={color} onChange={setColor} />
      </div>
    </DialogForm>
  )
}
