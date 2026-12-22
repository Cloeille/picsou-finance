import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { ErrorState } from '@/components/shared/ErrorState'
import { PeriodChange } from '@/components/shared/PeriodChange'
import { RefreshFailed } from '@/components/shared/RefreshFailed'
import { SlowLoadingNotice } from '@/components/shared/SlowLoadingNotice'
import { ValueChart } from '@/components/shared/ValueChart'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { PERIODS, pointsInRange, type Period } from '@/lib/periods'
import { cn } from '@/lib/utils'

/** One figure under the curve that the headline does not already give: a gain, what is still owed. */
export interface SummaryFact {
  /** Stable across renders and languages. */
  id: string
  label: string
  /** Already formatted. */
  value: string
  /** Its share, in brackets after it and in its colour: "+12.3 %". */
  percent?: string
  /** The amount whose sign colours the figure as a gain or a loss; left out, it stays neutral. */
  sign?: number
  /** A short note under the figure: what share of the total a debt is. */
  detail?: string
  help?: { label: string; content: string }
}

interface AccountsSummaryCardProps {
  /** What the figure is: net worth under "All", a total under a type, what is owed under debts. */
  label: string
  value: number
  /** The same amount over time, oldest first, in the sign shown; null while it loads. */
  history: readonly { date: string; total: number }[] | null
  /** Reads the history again, given when that failed: said over the curve, or in its place. */
  onRetryHistory?: () => unknown
  /** A debt or a loan to a relative going down is repayment, not a loss: its change is not coloured. */
  neutralChange?: boolean
  /** The selection's own figures (its gain, a property's debt and equity), in that order. */
  facts?: readonly SummaryFact[]
  /** A caveat on those figures, under them. */
  footnote?: string
  /** Today, injected so the period's first day is the same for the figure and its tests. */
  now: Date
  /**
   * Whether the figure has a curve, with its period and change. A current account's or a card's
   * balance is a saw over the month: its page shows the month's movements instead.
   */
  showsCurve?: boolean
  /**
   * A second view of the same period beside the curve, offered by a toggle: what a crowdfunding
   * account's loans paid back each month. Left out, the card shows its curve alone.
   */
  secondView?: { label: string; curveLabel: string; render: (period: Period) => ReactNode }
  /**
   * In place of the change since the period's first reading: what a crowdfunding account earned,
   * whose value moves with the money lent rather than with a gain. Null shows none.
   */
  renderChange?: (period: Period) => ReactNode
}

/**
 * The selection's figure, how it moved over a period the member picks and its curve, in one card,
 * as on the home page. It replaces a "Total" whose variation named no period and was in fact the
 * unrealised gain, beside a "Gain" chart with one colour per account family and no legend: the
 * curve now draws the figure above it, and the gain is a labelled figure of its own.
 *
 * Under it, the figures only this selection has. A property's debt and equity, or the interest
 * a relative owes, had a card each below, which repeated the total and the list's amounts.
 */
export function AccountsSummaryCard({
  label,
  value,
  history,
  onRetryHistory,
  neutralChange = false,
  facts = [],
  footnote,
  now,
  showsCurve = true,
  secondView,
  renderChange,
}: AccountsSummaryCardProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const [period, setPeriod] = useState<Period>('1Y')
  const [view, setView] = useState<'curve' | 'second'>('curve')

  const points = useMemo(
    () => (showsCurve && history ? pointsInRange(history, period, now) : null),
    [showsCurve, history, period, now],
  )
  // A change needs two readings: with one, or none, no change is claimed and no curve drawn.
  const first = points && points.length >= 2 ? points[0].total : null
  const delta = first != null ? value - first : null
  const deltaShare = first ? (value - first) / Math.abs(first) : null

  return (
    <Card padding={5}>
      <div className="@container flex flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1.5">
            <Text type="label" color="secondary">{label}</Text>
            <Text type="display-1" weight="semibold" hasTabularNumbers>{money.amount(value)}</Text>
            {renderChange ? renderChange(period) : delta != null && (
              <PeriodChange
                delta={delta}
                share={deltaShare}
                period={t(`dashboard.periodChange.${period}`)}
                neutral={neutralChange}
                wholeUnits
              />
            )}
          </div>
          {/* Fills its own row once the card is too narrow to hold it beside the figure. */}
          {showsCurve && <div className="w-full @[34rem]:w-[272px]">
            <SegmentedControl
              label={t('dashboard.period')}
              value={period}
              onChange={(v) => setPeriod(v as Period)}
              size="sm"
              layout="fill"
            >
              {PERIODS.map((p) => (
                <SegmentedControlItem key={p} value={p} label={t(`dashboard.periods.${p}`)} />
              ))}
            </SegmentedControl>
          </div>}
        </div>

        {showsCurve && secondView && (
          <SegmentedControl label={label} value={view} onChange={(v) => setView(v as 'curve' | 'second')} layout="fill">
            <SegmentedControlItem value="curve" label={secondView.curveLabel} />
            <SegmentedControlItem value="second" label={secondView.label} />
          </SegmentedControl>
        )}

        {showsCurve && onRetryHistory && points != null && <RefreshFailed onRetry={onRetryHistory} />}

        {showsCurve && secondView && view === 'second' ? secondView.render(period) : !showsCurve ? null : onRetryHistory && points == null ? (
          <ErrorState title={t('common.error')} onRetry={() => void onRetryHistory()} />
        ) : points == null ? (
          <div>
            <SlowLoadingNotice />
            <Skeleton height={220} />
          </div>
        ) : points.length < 2 ? (
          <div className="flex h-[220px] items-center justify-center">
            <Text color="secondary">{t('dashboard.noHistoryForRange')}</Text>
          </div>
        ) : (
          <ValueChart points={points} label={label} />
        )}

        {/* The selection's own figures, below the curve and named: a gain counts since the money
            went in, not over the period, and must never read as the period's change. */}
        {facts.length > 0 && (
          <div className="border-t border-border pt-2.5">
            {/* One fact a line, as a table: in columns, a gain beside a debt beside an equity
                read as one run of numbers whose labels the eye had to pair up. A gain's share
                stays in brackets after it, as the change above the curve reads. */}
            <FactTable>
              {facts.map((fact) => {
                const tone = cn(fact.sign != null && signedAmountClass(fact.sign))
                return (
                  <FactRow
                    key={fact.id}
                    id={fact.id}
                    label={fact.label}
                    help={fact.help}
                    value={
                      <span className="whitespace-nowrap">
                        <span className={tone}>{fact.value}</span>
                        {fact.percent && <span className={tone}>{` (${fact.percent})`}</span>}
                      </span>
                    }
                    detail={fact.detail}
                  />
                )
              })}
            </FactTable>
            {footnote && (
              <p className="mt-3">
                <Text type="supporting" color="secondary">{footnote}</Text>
              </p>
            )}
          </div>
        )}
      </div>
    </Card>
  )
}
