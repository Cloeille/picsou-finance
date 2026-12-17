import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { CategorizeTab } from './CategorizeTab'
import { OperationsTab } from './OperationsTab'

type Shown = 'all' | 'toReview'

/**
 * `/budget/transactions` — the operations, and the ones still to classify as a filter of the
 * same tab (`?show=toReview`) rather than a tab of their own: they are operations too, and the
 * count on the tab already says when some wait.
 */
export function BudgetTransactionsPage() {
  const { t } = useTranslation()
  const [searchParams, setSearchParams] = useSearchParams()
  const shown: Shown = searchParams.get('show') === 'toReview' ? 'toReview' : 'all'

  const filter = (
    <SegmentedControl
      label={t('budget.transactions.shown')}
      value={shown}
      onChange={(next) => setSearchParams(next === 'toReview' ? { show: 'toReview' } : {}, { replace: true })}
      size="sm"
    >
      <SegmentedControlItem value="all" label={t('budget.transactions.all')} />
      {/* No count here: the tab above already carries it. */}
      <SegmentedControlItem value="toReview" label={t('budget.transactions.toReview')} />
    </SegmentedControl>
  )

  // The operations put the filter on the line of their period; the queue to classify has no period.
  return shown === 'toReview' ? (
    <div className="flex flex-col gap-4">
      <div className="self-start">{filter}</div>
      <CategorizeTab />
    </div>
  ) : (
    <OperationsTab leading={filter} />
  )
}
