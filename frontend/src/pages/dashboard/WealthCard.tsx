import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { ValueChart } from '@/components/shared/ValueChart'
import { useHistory } from '@/features/history/hooks'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { historyMonths, pointsInRange, type Period } from '@/lib/periods'
import { cn, formatPercent } from '@/lib/utils'
import type { DashboardData } from '@/types/api'
import { accountIdsForMode, MODE_LABEL_KEY, valueForMode, WEALTH_MODES, type WealthMode } from './wealth-mode'

function Metric({ label, value, className }: { label: string; value: string; className?: string }) {
  return (
    <div className={cn('flex flex-col gap-0.5', className)}>
      <Text type="supporting">{label}</Text>
      <Text weight="semibold" size="lg" hasTabularNumbers>{value}</Text>
    </div>
  )
}

interface WealthCardProps {
  data: DashboardData
  mode: WealthMode
  onModeChange: (mode: WealthMode) => void
  range: Period
  /** Today, injected so the period's first day is the same for the figure and its tests. */
  now: Date
}

/**
 * The figure the member came for, how it moved over the chosen period and the curve that shows
 * it, in one card. The movement is the change of the figure itself, named with its period: the
 * old hero set an investment performance under the whole wealth, unlabelled, and read as a rise
 * of everything.
 */
export function WealthCard({ data, mode, onModeChange, range, now }: WealthCardProps) {
  const { t } = useTranslation()
  const money = useMoney()

  const ids = useMemo(() => accountIdsForMode(data, mode), [data, mode])
  // The dashboard payload carries twelve months of net worth. Only everything, or another mode,
  // needs `/api/history`; up to a year, net worth switches period without a request.
  const remote = mode !== 'net' || range === 'ALL'
  const { data: remoteHistory } = useHistory(ids, historyMonths(range), false, remote)
  const points = useMemo(() => {
    // `useHistory` stays idle on an empty selection (financial mode without any investment):
    // that is an empty curve, not one still loading.
    const history = remote ? (ids.length === 0 ? [] : remoteHistory) : data.netWorthHistory
    return history ? pointsInRange(history, range, now) : null
  }, [remote, ids, remoteHistory, data.netWorthHistory, range, now])

  const value = valueForMode(data, mode)
  // A change needs two readings: with one, or none, the curve is not drawn and no change is
  // claimed.
  const first = points && points.length >= 2 ? points[0].total : null
  const delta = first != null ? value - first : null
  const deltaShare = first ? (value - first) / Math.abs(first) : null
  const label = t(MODE_LABEL_KEY[mode])
  const totalLiabilities = data.totalLiabilities ?? 0
  const sign = delta != null && delta > 0 ? '+' : delta != null && delta < 0 ? '-' : ''

  return (
    // The padding of every home card: stacked on a phone, their contents line up.
    <Card padding={5} height="100%">
      <div className="flex flex-col gap-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1.5">
            <div className="flex items-center gap-1.5">
              <Text type="label" color="secondary">{label}</Text>
              <InfoTip label={t('dashboard.modeHelpLabel')} content={t('dashboard.modeHelp')} />
            </div>
            <Text type="display-1" weight="semibold" hasTabularNumbers>{money.amount(value)}</Text>
            {delta != null && (
              <div className="flex items-center gap-1.5">
                {delta >= 0
                  ? <TrendUp aria-hidden className={cn('size-4 shrink-0', signedAmountClass(delta) || 'text-muted-foreground')} />
                  : <TrendDown aria-hidden className={cn('size-4 shrink-0', signedAmountClass(delta))} />}
                <Text>
                  <span className={cn('font-medium tabular-nums', signedAmountClass(delta))}>
                    {sign}{money.amount(Math.abs(delta), undefined, { maximumFractionDigits: 0 })}
                    {deltaShare != null && ` (${formatPercent(deltaShare * 100, { signed: true })})`}
                  </span>
                  <Text color="secondary"> {t(`dashboard.periodChange.${range}`)}</Text>
                </Text>
              </div>
            )}
          </div>
          <SegmentedControl
            label={t('dashboard.amountShown')}
            value={mode}
            onChange={(v) => onModeChange(v as WealthMode)}
            size="sm"
          >
            {WEALTH_MODES.map((m) => (
              <SegmentedControlItem key={m} value={m} label={t(`dashboard.modes.${m}`)} />
            ))}
          </SegmentedControl>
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

        {/* The balance sheet behind the figure, whatever the mode: shown only when there is
            debt, since without it "you own" repeats the net worth. */}
        {totalLiabilities > 0 && (
          <div className="grid grid-cols-2 gap-x-8 gap-y-3 border-t border-border pt-4 sm:flex sm:flex-wrap">
            <Metric
              label={t('dashboard.owned')}
              value={money.amount(data.totalNetWorth + totalLiabilities, undefined, { maximumFractionDigits: 0 })}
            />
            <Metric label={t('dashboard.owed')} value={money.amount(totalLiabilities, undefined, { maximumFractionDigits: 0 })} />
            {data.totalMonthlyPayment != null && data.totalMonthlyPayment > 0 && (
              <Metric
                // Its own row on a phone: in half the card, "1 337 € par mois" breaks in two.
                className="col-span-2"
                label={t('dashboard.repayments')}
                value={t('dashboard.perMonth', {
                  amount: money.amount(data.totalMonthlyPayment, undefined, { maximumFractionDigits: 0 }),
                })}
              />
            )}
          </div>
        )}
      </div>
    </Card>
  )
}
