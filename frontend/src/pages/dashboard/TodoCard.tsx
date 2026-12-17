import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CheckCircle, CreditCard, Repeat, Tag, Target, WarningCircle } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { formatDate } from '@/lib/utils'
import { TO_REVIEW_PATH, budgetPath } from '@/pages/budget/budget-nav'
import { CardTitleRow } from '@/components/shared/CardTitleRow'
import type { TodoItem } from './home-todo'

function TodoIcon({ children }: { children: ReactNode }) {
  return (
    <span aria-hidden className="flex size-8 items-center justify-center rounded-full bg-muted text-lg">
      {children}
    </span>
  )
}

interface TodoCardProps {
  items: readonly TodoItem[]
  /** Opens the sync dialog, where a failed connection is reconnected. */
  onFixBanks: () => void
}

/**
 * Everything that needs a decision, in one place: before, a failed sync was a banner on this
 * page and the transactions to categorise sat in the fifth tab of the Budget.
 */
export function TodoCard({ items, onFixBanks }: TodoCardProps) {
  const { t } = useTranslation()
  const money = useMoney()
  // Through Astryx's Icon, which takes the list's icon size: a bare Phosphor glyph in a slot
  // keeps its own 1em and collapses there.
  const chevron = <Icon icon="chevronRight" color="secondary" />
  // A plain string description is cut to one line; wrapped in an element, it may take two, which
  // a goal's catch-up needs in German on a phone.
  const line = (text: string) => <span>{text}</span>

  return (
    <Card padding={5}>
      <CardTitleRow title={t('dashboard.todo.title')} />
      {items.length === 0 ? (
        <div className="flex items-center gap-2">
          <CheckCircle aria-hidden className="size-5 shrink-0 text-primary" />
          <Text color="secondary">{t('dashboard.todo.empty')}</Text>
        </div>
      ) : (
        <List density="compact" edge="outset" hasDividers className="picsou-list-ends-card">
          {items.map((item) => {
            switch (item.kind) {
              case 'bank':
                return (
                  <ListItem
                    key={item.key}
                    onClick={onFixBanks}
                    startContent={<TodoIcon><WarningCircle className="text-destructive" /></TodoIcon>}
                    label={<Text weight="medium">{t('dashboard.todo.bank', { count: item.connectionCount, institution: item.institution })}</Text>}
                    description={line(t('dashboard.todo.bankHint'))}
                    endContent={chevron}
                  />
                )
              case 'review':
                return (
                  <ListItem
                    key={item.key}
                    href={TO_REVIEW_PATH}
                    startContent={<TodoIcon><Tag /></TodoIcon>}
                    label={<Text weight="medium">{t('dashboard.todo.review', { count: item.count })}</Text>}
                    description={line(t('dashboard.todo.reviewHint'))}
                    endContent={chevron}
                  />
                )
              case 'recurring':
                return (
                  <ListItem
                    key={item.key}
                    href={budgetPath('subscriptions')}
                    startContent={<TodoIcon><Repeat /></TodoIcon>}
                    label={<Text weight="medium">{t('dashboard.todo.recurring', { count: item.count })}</Text>}
                    description={line(t('dashboard.todo.recurringHint', { count: item.count }))}
                    endContent={chevron}
                  />
                )
              case 'card':
                return (
                  <ListItem
                    key={item.key}
                    href={`/accounts/${item.accountId}`}
                    startContent={<TodoIcon><CreditCard /></TodoIcon>}
                    label={
                      <Text weight="medium">
                        {t('dashboard.todo.card', { amount: money.amount(item.amount), date: formatDate(item.dueDate) })}
                      </Text>
                    }
                    description={line(item.name)}
                    endContent={chevron}
                  />
                )
              case 'goal':
                return (
                  <ListItem
                    key={item.key}
                    href={`/goals/${item.goalId}`}
                    startContent={<TodoIcon><Target /></TodoIcon>}
                    label={<Text weight="medium">{t('dashboard.todo.goal', { name: item.name })}</Text>}
                    description={line(
                      item.monthlyNeeded
                        ? t('dashboard.todo.goalHint', {
                            amount: money.amount(item.monthlyNeeded, undefined, { maximumFractionDigits: 0 }),
                          })
                        : t('dashboard.todo.goalHintNoAmount'),
                    )}
                    endContent={chevron}
                  />
                )
            }
          })}
        </List>
      )}
    </Card>
  )
}
