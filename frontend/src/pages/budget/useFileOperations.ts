import { useCallback } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { useCategorizeMany } from '@/features/budget/hooks'
import { extractErrorMessage } from '@/lib/errors'
import type { Category, Transaction } from '@/types/api'
import { categoryIdOf, operationLabel, UNDO_TOAST_MS } from './operations'

/**
 * Files operations under a category at once, then says where they went with "Undo" for ten
 * seconds: the Operations table, its bulk action and an operation's details, on the Budget and on
 * an account's page alike. The previous category of each row is read before the change, so the
 * undo restores a mixed selection exactly. `onFiled` runs once the change went through.
 */
export function useFileOperations(categories: readonly Category[] | undefined, onFiled?: () => void) {
  const { t } = useTranslation()
  const { mutateAsync: categorizeMany } = useCategorizeMany()

  const file = useCallback(async (items: readonly Transaction[], target: Category) => {
    const changed = items.filter((tx) => categoryIdOf(tx, categories) !== target.id)
    if (changed.length === 0) return
    const previous = changed.map((tx) => ({ id: tx.id, categoryId: categoryIdOf(tx, categories) }))
    try {
      await categorizeMany(changed.map((tx) => ({ id: tx.id, categoryId: target.id })))
    } catch (err) {
      toast.error(extractErrorMessage(err, t('common.error')))
      return
    }
    onFiled?.()
    const message = changed.length === 1
      ? t('budget.operations.filed', { label: operationLabel(changed[0], t), category: target.name })
      : t('budget.operations.filedMany', { count: changed.length, category: target.name })
    toast.success(message, {
      duration: UNDO_TOAST_MS,
      action: {
        label: t('common.undo'),
        onClick: () => {
          categorizeMany(previous).then(
            () => toast.success(t('budget.operations.undone')),
            (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
          )
        },
      },
    })
  }, [categories, categorizeMany, onFiled, t])

  /** As `file`, by the category's id as a Selector gives it; an unknown id files nothing. */
  const fileById = useCallback((items: readonly Transaction[], id: string | null) => {
    const target = categories?.find((c) => String(c.id) === id)
    if (target) void file(items, target)
  }, [categories, file])

  return { file, fileById }
}
