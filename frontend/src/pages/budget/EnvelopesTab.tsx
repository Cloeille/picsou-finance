import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PencilSimple, Plus, Trash, Wallet } from '@phosphor-icons/react'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { useBudgetSettings, useBudgets, useCreateBudget, useDeleteBudget } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { extractErrorMessage } from '@/lib/errors'
import { NEGATIVE_AMOUNT_CLASS } from '@/lib/money'
import { formatLocalDate, getLocale, localeFromLanguage, toLocalIsoDate } from '@/lib/utils'
import type { Budget } from '@/types/api'
import { CardHeader } from '@/components/shared/CardHeader'
import { EnvelopeForm } from './EnvelopeForm'
import { daysLeft, sortEnvelopes } from './envelope-view'
import { UNDO_TOAST_MS } from './operations'
import { cycleRange, monthLabel } from './period-navigator-helpers'

/** A name and what goes with it at the end of the line, which keeps to one line. */
function SplitLine({ start, end }: { start: ReactNode; end: ReactNode }) {
  return (
    <span className="flex items-baseline justify-between gap-3">
      <span className="min-w-0">{start}</span>
      <span className="shrink-0 text-right">{end}</span>
    </span>
  )
}

/**
 * One envelope: its category, what is left or by how much it is overspent, a bar green while it
 * holds and red once overspent, then what was spent of the cap. The row opens the category's
 * spending; its menu edits or deletes the envelope.
 */
function EnvelopeRow({ budget, onEdit, onDelete }: { budget: Budget; onEdit: () => void; onDelete: () => void }) {
  const { t } = useTranslation()
  const money = useMoney()
  const status = budget.overBudget
    ? t('budget.envelope.over', { amount: money.amount(Math.abs(budget.remaining)) })
    : t('budget.envelope.left', { amount: money.amount(Math.max(budget.remaining, 0)) })
  const spentOfLimit = t('budget.envelope.spentOfLimit', { spent: money.amount(budget.spent), limit: money.amount(budget.monthlyLimit) })

  return (
    <ListItem
      align="first-line"
      href={`/budget/spending/${budget.categoryId}`}
      label={
        <SplitLine
          start={<Text weight="medium" maxLines={2}>{budget.categoryName}</Text>}
          end={
            <Text weight="semibold" hasTabularNumbers className={budget.overBudget ? NEGATIVE_AMOUNT_CLASS : undefined}>
              {status}
            </Text>
          }
        />
      }
      description={
        <span className="mt-2 flex flex-col gap-1.5">
          {/* Hidden from screen readers: the row is one link, named by its words, which already
              say where the envelope stands; the bar would read its name and status a second time. */}
          <span aria-hidden="true">
            <ProgressBar
              label={budget.categoryName}
              isLabelHidden
              value={Math.min(budget.percent, 100)}
              variant={budget.overBudget ? 'error' : 'accent'}
            />
          </span>
          {/* What was spent of the cap, and what the cap counts, at either end of the line: joined
              by « · », the two read as one run. */}
          <span className="flex flex-wrap items-baseline justify-between gap-x-3">
            <Text type="supporting" color="secondary" hasTabularNumbers>{spentOfLimit}</Text>
            {budget.rollup && (
              // Whole: "Sous-" alone at a line's end reads as a word cut short.
              <Text type="supporting" color="secondary" className="whitespace-nowrap">{t('budget.envelope.includesSubcategories')}</Text>
            )}
          </span>
        </span>
      }
      endContent={
        <MoreMenu
          label={t('common.actionsFor', { name: budget.categoryName })}
          items={[
            { label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: onEdit },
            { type: 'divider' as const },
            { label: t('common.delete'), icon: <Icon icon={Trash} />, variant: 'destructive' as const, onClick: onDelete },
          ]}
          size="sm"
          alignment="end"
          presentation="adaptive"
        />
      }
    />
  )
}

/**
 * `/budget/envelopes`: a cap per expense category, scored against the cycle under way. The month
 * heads the page, since the envelopes count that cycle and no other; the most used ones come first.
 */
export function EnvelopesTab() {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n?.resolvedLanguage ?? i18n?.language ?? getLocale())
  const { data: budgets, isLoading, isError, refetch } = useBudgets()
  const { data: settings } = useBudgetSettings()
  const createBudget = useCreateBudget()
  const deleteBudget = useDeleteBudget()
  const [form, setForm] = useState<{ open: boolean; editing: Budget | null }>({ open: false, editing: null })
  const today = toLocalIsoDate()

  // The server's cycle when an envelope carries it, else the same cut from the settings: the page
  // names its month even before the first envelope.
  const cycle = budgets?.[0]
    ? { from: budgets[0].cycleStart, to: budgets[0].cycleEnd }
    : settings
      ? cycleRange(today, settings.cycleStartDay)
      : null
  const spent = (budgets ?? []).reduce((sum, b) => sum + b.spent, 0)
  const limit = (budgets ?? []).reduce((sum, b) => sum + b.monthlyLimit, 0)

  // Deleting is a gesture easily undone: the envelope goes at once, and Undo creates it again with
  // the same cap. Its spending is read from the operations, so nothing is lost meanwhile.
  const remove = (budget: Budget) =>
    deleteBudget.mutateAsync(budget.id).then(
      () =>
        toast.success(t('budget.envelope.deleted', { name: budget.categoryName }), {
          duration: UNDO_TOAST_MS,
          action: {
            label: t('common.undo'),
            onClick: () =>
              void createBudget
                .mutateAsync({ categoryId: budget.categoryId, monthlyLimit: budget.monthlyLimit })
                .catch((err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))),
          },
        }),
      (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
    )

  const hint = cycle
    ? [
        t('budget.envelope.daysLeft', { count: daysLeft(today, cycle.to), date: formatLocalDate(cycle.to, locale) }),
        budgets && budgets.length > 0
          ? t('budget.envelope.summary', { spent: money.amount(spent), limit: money.amount(limit) })
          : null,
      ].filter(Boolean).join(' ')
    : undefined

  return (
    <Card padding={5}>
      <CardHeader
        title={cycle ? monthLabel(cycle.from, locale) : t('budget.tab.envelopes')}
        hint={hint}
        actions={
          <Button
            label={t('budget.envelope.add')}
            icon={<Icon icon={Plus} />}
            variant="primary"
            onClick={() => setForm({ open: true, editing: null })}
          />
        }
      />

      {isLoading && <Skeleton height={200} />}
      {!isLoading && isError && <ErrorState message={t('budget.envelope.error')} onRetry={() => void refetch()} />}
      {budgets && budgets.length === 0 && (
        <EmptyState
          className="py-8"
          icon={<Wallet className="size-8" />}
          title={t('budget.envelope.empty')}
          description={t('budget.envelope.emptyHint')}
        />
      )}
      {budgets && budgets.length > 0 && (
        <List edge="outset" hasDividers className="picsou-list-ends-card">
          {sortEnvelopes(budgets).map((b) => (
            <EnvelopeRow
              key={b.id}
              budget={b}
              onEdit={() => setForm({ open: true, editing: b })}
              onDelete={() => void remove(b)}
            />
          ))}
        </List>
      )}

      {/* The list owns the dialog: an Astryx dialog draws where it is mounted, and a row's menu
          closes as the dialog opens. */}
      <EnvelopeForm
        open={form.open}
        onOpenChange={(open) => setForm((f) => ({ ...f, open }))}
        editing={form.editing}
      />
    </Card>
  )
}
