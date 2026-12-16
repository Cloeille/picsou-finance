import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { ValueChart } from '@/components/shared/ValueChart'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { PERIODS, pointsInRange, type Period } from '@/lib/periods'
import { cn, formatPercent } from '@/lib/utils'

interface AccountsSummaryCardProps {
  /** What the figure is: net worth under "All", a total under a type, what is owed under debts. */
  label: string
  value: number
  /** The same amount over time, oldest first, in the sign shown; null while it loads. */
  history: readonly { date: string; total: number }[] | null
  /** A debt going down is good news: its change is not coloured as a loss. */
  isDebt?: boolean
  /** Value minus what was paid in, for a selection with a known cost basis. */
  gain?: { amount: number; percent: number | null } | null
  /** Today, injected so the period's first day is the same for the figure and its tests. */
  now: Date
}

/**
 * The selection's figure, how it moved over a period the member picks and its curve, in one card,
 * as on the home page. It replaces a "Total" whose variation named no period and was in fact the
 * unrealised gain, beside a "Gain" chart with one colour per account family and no legend: the
 * curve now draws the figure above it, and the gain is a labelled line of its own.
 */
export function AccountsSummaryCard({ label, value, history, isDebt = false, gain, now }: AccountsSummaryCardProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const [period, setPeriod] = useState<Period>('1Y')

  const points = useMemo(() => (history ? pointsInRange(history, period, now) : null), [history, period, now])
  // A change needs two readings: with one, or none, no change is claimed and no curve drawn.
  const first = points && points.length >= 2 ? points[0].total : null
  const delta = first != null ? value - first : null
  const deltaShare = first ? (value - first) / Math.abs(first) : null
  const sign = delta != null && delta > 0 ? '+' : delta != null && delta < 0 ? '-' : ''
  const deltaClass = isDebt ? '' : signedAmountClass(delta)
  const gainClass = gain ? signedAmountClass(gain.amount) : ''

  return (
    <Card padding={5}>
      <div className="@container flex flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1.5">
            <Text type="label" color="secondary">{label}</Text>
            <Text type="display-1" weight="semibold" hasTabularNumbers>{money.amount(value)}</Text>
            {delta != null && (
              <div className="flex items-center gap-1.5">
                {delta >= 0
                  ? <TrendUp aria-hidden className={cn('size-4 shrink-0', deltaClass || 'text-muted-foreground')} />
                  : <TrendDown aria-hidden className={cn('size-4 shrink-0', deltaClass || 'text-muted-foreground')} />}
                <Text>
                  <span className={cn('font-medium tabular-nums', deltaClass)}>
                    {sign}{money.amount(Math.abs(delta), undefined, { maximumFractionDigits: 0 })}
                    {deltaShare != null && ` (${formatPercent(deltaShare * 100, { signed: true })})`}
                  </span>
                  <Text color="secondary"> {t(`dashboard.periodChange.${period}`)}</Text>
                </Text>
              </div>
            )}
          </div>
          {/* Fills its own row once the card is too narrow to hold it beside the figure. */}
          <div className="w-full @[34rem]:w-[272px]">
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
          </div>
        </div>

        {points == null ? (
          <Skeleton height={220} />
        ) : points.length < 2 ? (
          <div className="flex h-[220px] items-center justify-center">
            <Text color="secondary">{t('dashboard.noHistoryForRange')}</Text>
          </div>
        ) : (
          <ValueChart points={points} label={label} />
        )}

        {/* Since the money went in, not over the period: its own line, named, so it is never
            read as the period's change. */}
        {gain && (
          <div className="flex flex-col gap-0.5 border-t border-border pt-4" data-testid="unrealised-gain">
            <div className="flex items-center gap-1.5">
              <Text type="supporting">{t(gain.amount < 0 ? 'accounts.unrealisedLoss' : 'accounts.unrealisedGain')}</Text>
              <InfoTip label={t('accounts.unrealisedGainHelpLabel')} content={t('accounts.unrealisedGainHelp')} />
            </div>
            <Text weight="semibold" size="lg" hasTabularNumbers>
              <span className={gainClass}>
                {gain.amount > 0 ? '+' : ''}{money.amount(gain.amount)}
                {gain.percent != null && ` (${formatPercent(gain.percent, { signed: true })})`}
              </span>
            </Text>
          </div>
        )}
      </div>
    </Card>
  )
}
