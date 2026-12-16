import { Text } from '@astryxdesign/core/Text'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent } from '@/lib/utils'

/**
 * How an amount moved over the period a chart shows, under its figure: an arrow, the signed
 * change with its share in brackets, then the period in words ("over 12 months"), since a change
 * that names no period reads as a gain since the start. Green up, red down, unless `neutral`: a
 * debt coming down is repayment, not a loss.
 */
export function PeriodChange({
  delta,
  share,
  period,
  neutral = false,
  wholeUnits = false,
}: {
  delta: number
  /** The change over the first amount, 0.12 for 12 %; null when that amount was zero. */
  share: number | null
  /** The period, already worded: "over 12 months", "since 1 January". */
  period: string
  neutral?: boolean
  /** Whole euros, for a household's wealth; a share's price keeps its cents. */
  wholeUnits?: boolean
}) {
  const money = useMoney()
  const tone = neutral ? '' : signedAmountClass(delta)
  const sign = delta > 0 ? '+' : delta < 0 ? '-' : ''
  const Arrow = delta >= 0 ? TrendUp : TrendDown
  return (
    <div className="flex items-center gap-1.5">
      <Arrow aria-hidden className={cn('size-4 shrink-0', tone || 'text-muted-foreground')} />
      <Text>
        <span className={cn('font-medium tabular-nums', tone)}>
          {sign}{money.amount(Math.abs(delta), undefined, wholeUnits ? { maximumFractionDigits: 0 } : undefined)}
          {share != null && ` (${formatPercent(share * 100, { signed: true })})`}
        </span>
        <Text color="secondary"> {period}</Text>
      </Text>
    </div>
  )
}
