import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Archive, ArrowCounterClockwise, PencilSimple, Plus } from '@phosphor-icons/react'
import { ErrorState } from '@/components/shared/ErrorState'
import { useArchiveCategory, useCategories, useUnarchiveCategory } from '@/features/budget/hooks'
import { extractErrorMessage } from '@/lib/errors'
import type { Category } from '@/types/api'
import { ColorDot } from './budget-utils'
import { CardHeader } from '@/components/shared/CardHeader'
import { CategoryForm } from './CategoryForm'
import { categoryTree, type CategoryBranch } from './manage-view'
import { KIND_ORDER, KIND_TITLE, UNDO_TOAST_MS } from './operations'

interface RowActions {
  onEdit: (category: Category) => void
  onArchive: (category: Category) => void
  onRestore: (category: Category) => void
}

function CategoryRow({ category, nested, actions }: { category: Category; nested: boolean; actions: RowActions }) {
  const { t } = useTranslation()
  return (
    <ListItem
      startContent={
        <span className="flex items-center">
          {/* A sub-category sits in under its parent, so the pair reads as one. */}
          {nested && <span aria-hidden className="block w-5 shrink-0" />}
          <ColorDot color={category.color} className="block size-3 shrink-0 rounded-full" />
        </span>
      }
      // A node, not a string: Astryx cuts a string label on one line.
      label={<span className="break-words">{category.name}</span>}
      endContent={
        <MoreMenu
          label={t('common.actionsFor', { name: category.name })}
          items={[
            { label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => actions.onEdit(category) },
            category.archived
              ? { label: t('budget.category.unarchive'), icon: <Icon icon={ArrowCounterClockwise} />, onClick: () => actions.onRestore(category) }
              : { label: t('budget.category.archive'), icon: <Icon icon={Archive} />, onClick: () => actions.onArchive(category) },
          ]}
          size="sm"
          alignment="end"
          presentation="adaptive"
        />
      }
    />
  )
}

function branchRows(branches: CategoryBranch[], actions: RowActions) {
  return branches.flatMap(({ category, children }) => [
    <CategoryRow key={category.id} category={category} nested={false} actions={actions} />,
    ...children.map((child) => <CategoryRow key={child.id} category={child} nested actions={actions} />),
  ])
}

/**
 * The member's categories, by kind, each parent followed by its sub-categories. Archiving takes
 * one out of every choice at once, with Undo; the archived ones fold away at the end, where each
 * can be restored.
 */
export function CategoriesCard() {
  const { t } = useTranslation()
  const { data: categories, isLoading, isError, refetch } = useCategories()
  const archive = useArchiveCategory()
  const unarchive = useUnarchiveCategory()
  const [form, setForm] = useState<{ open: boolean; editing: Category | null }>({ open: false, editing: null })

  const failed = (err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))
  const restore = (category: Category) =>
    unarchive.mutateAsync(category.id).then(() => toast.success(t('budget.category.restored', { name: category.name })), failed)

  const actions: RowActions = {
    onEdit: (category) => setForm({ open: true, editing: category }),
    // Archiving takes the direct sub-categories along, on the server: the notice says how many.
    onArchive: (category) => {
      const children = (categories ?? []).filter((c) => c.parentId === category.id && !c.archived).length
      void archive.mutateAsync(category.id).then(
        () =>
          toast.success(
            children > 0
              ? t('budget.category.archivedWithChildren', { name: category.name, count: children })
              : t('budget.category.archived', { name: category.name }),
            {
              duration: UNDO_TOAST_MS,
              action: { label: t('common.undo'), onClick: () => void unarchive.mutateAsync(category.id).catch(failed) },
            },
          ),
        failed,
      )
    },
    onRestore: (category) => void restore(category),
  }

  const active = (categories ?? []).filter((c) => !c.archived)
  const archived = (categories ?? []).filter((c) => c.archived)

  return (
    <Card padding={5}>
      <CardHeader
        title={t('budget.category.title')}
        hint={t('budget.category.hint')}
        actions={
          // Secondary: the settings page has no one action above the others.
          <Button
            label={t('budget.category.add')}
            icon={<Icon icon={Plus} />}
            variant="secondary"
            onClick={() => setForm({ open: true, editing: null })}
          />
        }
      />
      {isLoading && <Skeleton height={200} />}
      {!isLoading && isError && !categories && (
        <ErrorState message={t('budget.category.error')} onRetry={() => void refetch()} />
      )}
      {categories && (
        <div className="flex flex-col gap-5">
          {KIND_ORDER.map((kind) => {
            const branches = categoryTree(active, kind)
            if (branches.length === 0) return null
            return (
              // Compact: a name on one line, and a list that runs to a dozen rows or more.
              <List
                key={kind}
                density="compact"
                edge="outset"
                hasDividers
                header={<Text type="label" color="secondary">{t(KIND_TITLE[kind])}</Text>}
              >
                {branchRows(branches, actions)}
              </List>
            )
          })}
        </div>
      )}
      {archived.length > 0 && (
        <div className="mt-4 border-t border-border pt-3">
          <Collapsible
            defaultIsOpen={false}
            trigger={<Text color="secondary">{t('budget.category.archivedCount', { count: archived.length })}</Text>}
          >
            <div className="flex flex-col gap-2 pt-1">
              <Text type="supporting" color="secondary">{t('budget.category.archivedHint')}</Text>
              <List density="compact" edge="outset" hasDividers>
                {KIND_ORDER.flatMap((kind) => branchRows(categoryTree(archived, kind), actions))}
              </List>
            </div>
          </Collapsible>
        </div>
      )}

      {/* The card owns the dialog: an Astryx dialog draws where it is mounted, and a row's menu
          closes as the dialog opens. */}
      <CategoryForm open={form.open} onOpenChange={(open) => setForm((f) => ({ ...f, open }))} editing={form.editing} />
    </Card>
  )
}
