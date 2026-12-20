import { useTranslation } from 'react-i18next'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import type { CashflowPeriod } from '@/types/api'
import { FALLBACK_COLOR } from './budget-meta'

/**
 * Shared presentational helpers for the Budget module. Static lookup tables live in
 * the component-free `budget-meta.ts` so this file exports only components (Fast Refresh).
 */

/** A small round colour swatch — used next to category names everywhere. */
export function ColorDot({ color, className }: { color?: string | null; className?: string }) {
  return (
    <span
      className={className ?? 'inline-block size-2.5 shrink-0 rounded-full'}
      style={{ backgroundColor: color || FALLBACK_COLOR }}
    />
  )
}

/**
 * Cycle / year-to-date choice, shared by the month's spending, a category's page and the
 * savings allocation. A choice between two views of the same data, so a SegmentedControl
 * (radios), not tabs.
 */
export function PeriodToggle({
  value,
  onChange,
}: {
  value: CashflowPeriod
  onChange: (period: CashflowPeriod) => void
}) {
  const { t } = useTranslation()
  return (
    <SegmentedControl
      label={t('budget.period.label')}
      value={value}
      onChange={(v) => onChange(v as CashflowPeriod)}
      size="sm"
    >
      <SegmentedControlItem value="CYCLE" label={t('budget.period.cycle')} />
      <SegmentedControlItem value="YTD" label={t('budget.period.ytd')} />
    </SegmentedControl>
  )
}
