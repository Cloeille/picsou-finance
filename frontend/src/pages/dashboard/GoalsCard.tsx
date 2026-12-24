import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { Plus } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { formatPercent } from '@/lib/utils'
import type { GoalProgress } from '@/types/api'
import { CardTitleRow, CardLink } from '@/components/shared/CardTitleRow'

const SHOWN = 3

/**
 * The savings targets closest to done, each with its state: the old card showed amounts in
 * large type and never said whether a goal was keeping pace.
 */
export function GoalsCard({ goals }: { goals: readonly GoalProgress[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  // Savings targets only: the backend already leaves recurring plans out of the summaries, and
  // every line below is built on a completion percentage.
  const targets = goals
    .filter(g => g.percentComplete != null && g.targetAmount != null)
    .sort((a, b) => (b.percentComplete ?? 0) - (a.percentComplete ?? 0))

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('dashboard.goals')}
        action={targets.length > 0
          // Past three, the link says how many more there are.
          ? <CardLink label={targets.length > SHOWN ? t('dashboard.otherGoals', { count: targets.length - SHOWN }) : t('dashboard.goalsCard.all')} href="/goals" />
          : undefined}
      />
      {targets.length === 0 ? (
        <div className="flex flex-col items-start gap-3">
          <Text color="secondary">{t('dashboard.noGoals')}</Text>
          <Button label={t('goals.addGoal')} variant="secondary" size="sm" icon={<Icon icon={Plus} />} href="/goals" />
        </div>
      ) : (
        <List density="compact" edge="outset" hasDividers className="picsou-list-ends-card">
          {targets.slice(0, SHOWN).map(goal => {
            const percent = goal.percentComplete ?? 0
            // Without a deadline there is no pace to keep: the backend's `isOnTrack` is a default
            // there, so no state is claimed.
            const state = goal.deadline == null ? null : goal.isOnTrack ? 'onTrack' : 'late'
            return (
              <ListItem
                key={goal.id}
                href={`/goals/${goal.id}`}
                // The state sits in the label row rather than in the item's end column: an end
                // column takes each row's own width, so the bars below would end at a different
                // place on every row.
                label={
                  <span className="flex items-baseline justify-between gap-3">
                    <span className="min-w-0">{goal.name}</span>
                    {state && (
                      <span className="flex shrink-0 items-center gap-1.5 self-center">
                        {/* The visible word names the state; the dot only repeats it in colour,
                            red for a goal behind its pace: a delay is one of red's three uses. */}
                        <span aria-hidden className="flex">
                          <StatusDot variant={state === 'onTrack' ? 'success' : 'error'} label={t(`dashboard.goalsCard.${state}`)} />
                        </span>
                        <Text type="supporting">{t(`dashboard.goalsCard.${state}`)}</Text>
                      </span>
                    )}
                  </span>
                }
                description={
                  <span className="mt-1.5 flex flex-col gap-1.5">
                    <ProgressBar
                      label={t('dashboard.goalsCard.progressLabel', { name: goal.name })}
                      value={Math.min(100, percent)}
                      isLabelHidden
                    />
                    <span className="flex items-baseline justify-between gap-3">
                      <Text color="secondary" hasTabularNumbers>
                        {t('dashboard.goalsCard.progress', { current: whole(goal.currentTotal), target: whole(goal.targetAmount ?? 0) })}
                      </Text>
                      <Text color="secondary" hasTabularNumbers>{formatPercent(percent, { fractionDigits: 0 })}</Text>
                    </span>
                  </span>
                }
              />
            )
          })}
        </List>
      )}
    </Card>
  )
}
