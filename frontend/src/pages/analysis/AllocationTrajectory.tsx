import { useTranslation } from 'react-i18next'
import { Area, AreaChart, CartesianGrid, XAxis, YAxis } from 'recharts'
import { Text } from '@astryxdesign/core/Text'
import { ChartContainer, ChartTooltip, ChartTooltipContent, type ChartConfig } from '@/components/ui/chart'
import { useProjectionDateLabel } from '@/features/analysis/hooks'
import { useMoney } from '@/hooks/use-money'
import { sliceColor } from '@/lib/chart-palette'
import { formatPercent } from '@/lib/utils'
import type { AllocationPoint, WealthTier } from '@/types/api'
import { AXIS_PROPS, AXIS_PROPS_FLUSH } from '@/lib/chart-axis'
import { roundProjected } from './projection-rounding'

/** Bottom to top, heaviest first — the order the pyramid itself reads in. */
const TIER_ORDER: WealthTier[] = [
  'SAFETY_NET',
  'REAL_ESTATE',
  'EQUITY',
  'CRYPTO',
  'ALTERNATIVE',
]

/**
 * Steps of the slice ramp spread over its whole length, deepest at the bottom: five stacked bands
 * need two or three steps between neighbours to stay apart, and the order of the greens follows
 * the order of the stack. The tier's name in the table beside each swatch carries its identity.
 */
const TIER_STEP = [0, 2, 4, 7, 9]
const TIER_COLOR: Record<WealthTier, string> = Object.fromEntries(
  TIER_ORDER.map((tier, i) => [tier, sliceColor(TIER_STEP[i])]),
) as Record<WealthTier, string>

/**
 * Where the recurring plans take the mix, against the member's own targets.
 *
 * <p>The wealth curve answers "how much"; the pyramid answers "in what, today". Neither could say
 * whether the plans close the gap or widen it, because one has no notion of time and the other
 * has no notion of allocation. This is the join.
 *
 * <p>Shares rather than euros: a stacked euro chart is dominated by whichever tier is already
 * largest, which is exactly the tier a member is trying to see past.
 */
export function AllocationTrajectory({ allocation }: { allocation: AllocationPoint[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  // Above the early return: hooks must run unconditionally.
  const dateLabel = useProjectionDateLabel()
  if (allocation.length === 0) return null

  const config = Object.fromEntries(
    TIER_ORDER.map((tier) => [
      tier,
      { label: t(`analysis.tiers.${tier}`), color: TIER_COLOR[tier] },
    ]),
  ) as ChartConfig

  const rows = allocation.map((point) => {
    const row: Record<string, string | number> = { date: point.date }
    for (const share of point.tiers) row[share.tier] = share.percent
    return row
  })

  const last = allocation[allocation.length - 1]
  const first = allocation[0]
  const step = allocation.length - 1 <= 10 ? 2 : 5
  const ticks = rows.filter((_, i) => i % step === 0).map((row) => String(row.date))

  return (
    <div className="flex flex-col gap-4">
      <ChartContainer config={config} className="aspect-auto h-[260px] w-full sm:h-[320px]">
        <AreaChart data={rows} margin={{ left: 0, right: 20, top: 8, bottom: 0 }}>
          <CartesianGrid vertical={false} strokeDasharray="3 3" />
          <XAxis
            dataKey="date"
            {...AXIS_PROPS}
            ticks={ticks}
            interval={0}
            tickFormatter={(value: string) => value.slice(0, 4)}
          />
          <YAxis
            {...AXIS_PROPS_FLUSH}
            width={44}
            domain={[0, 100]}
            ticks={[0, 25, 50, 75, 100]}
            tickFormatter={(value: number) => formatPercent(value, { fractionDigits: 0 })}
          />
          <ChartTooltip
            content={
              <ChartTooltipContent
                indicator="line"
                labelFormatter={(value) => dateLabel(String(value))}
                formatter={(value, name, item) => (
                  <>
                    <span className="w-1 self-stretch rounded-[2px]" style={{ backgroundColor: item.color }} />
                    <span className="flex flex-1 items-center justify-between gap-3 leading-none">
                      <span className="text-muted-foreground">{config[String(name)]?.label}</span>
                      <span className="font-medium text-foreground tabular-nums">
                        {formatPercent(Number(value))}
                      </span>
                    </span>
                  </>
                )}
              />
            }
          />
          {/* Full bands with a card-coloured edge: translucent greens stacked on each other
              would blend into shades that belong to no tier. */}
          {TIER_ORDER.map((tier) => (
            <Area
              key={tier}
              type="monotone"
              dataKey={tier}
              stackId="mix"
              stroke="var(--card)"
              fill={TIER_COLOR[tier]}
              fillOpacity={1}
              strokeWidth={1.5}
              dot={false}
            />
          ))}
        </AreaChart>
      </ChartContainer>

      {/* The numbers the chart is too coarse to read: where each tier lands, and how far that is
          from the target. A share on a stacked area is legible to within a few points at best. */}
      {/* On a phone today's share moves under the tier's name: four columns do not fit, and a
          sideways scroll would hide the horizon and the target, the two columns the table is for. */}
      <div className="overflow-x-auto">
        <table className="w-full border-collapse">
          <thead>
            <tr>
              <th scope="col" className="pb-2 text-left font-normal">
                <Text type="supporting" color="secondary">{t('analysis.projection.tier')}</Text>
              </th>
              <th scope="col" className="hidden pb-2 text-right font-normal sm:table-cell">
                <Text type="supporting" color="secondary">{t('analysis.projection.today')}</Text>
              </th>
              <th scope="col" className="pb-2 text-right font-normal">
                <Text type="supporting" color="secondary">
                  {t('analysis.projection.atHorizon', { count: allocation.length - 1 })}
                </Text>
              </th>
              <th scope="col" className="pb-2 text-right font-normal">
                <Text type="supporting" color="secondary">{t('analysis.projection.target')}</Text>
              </th>
            </tr>
          </thead>
          <tbody>
            {TIER_ORDER.map((tier) => {
              const now = first.tiers.find((s) => s.tier === tier)
              const then = last.tiers.find((s) => s.tier === tier)
              if (!now || !then) return null
              return (
                <tr key={tier} className="border-t border-border">
                  <th scope="row" className="py-2 pr-2 text-left font-normal">
                    <span className="flex items-start gap-2">
                      <span
                        className="mt-1 size-3 shrink-0 rounded-[3px]"
                        style={{ backgroundColor: TIER_COLOR[tier] }}
                        aria-hidden="true"
                      />
                      <span className="flex flex-col">
                        <Text>{t(`analysis.tiers.${tier}`)}</Text>
                        <Text type="supporting" color="secondary" hasTabularNumbers className="sm:hidden">
                          {t('analysis.projection.todayValue', { value: formatPercent(now.percent) })}
                        </Text>
                      </span>
                    </span>
                  </th>
                  <td className="hidden py-2 pl-2 text-right sm:table-cell">
                    <Text color="secondary" hasTabularNumbers>{formatPercent(now.percent)}</Text>
                  </td>
                  <td className="py-2 pl-2 text-right">
                    <span className="flex flex-col items-end">
                      <Text weight="medium" hasTabularNumbers>{formatPercent(then.percent)}</Text>
                      <Text type="supporting" color="secondary" hasTabularNumbers>
                        {money.amount(roundProjected(then.valueEur), undefined, { maximumFractionDigits: 0 })}
                      </Text>
                    </span>
                  </td>
                  <td className="whitespace-nowrap py-2 pl-2 text-right">
                    {/* The cushion is measured in euros against an absolute target, not as a
                        share, so it has no percentage to compare against.

                        Loose equality, and it is not a style choice: the API omits null fields
                        entirely, so this arrives as undefined and `=== null` was false — .toFixed
                        then threw and took the whole tab down. Demo mode sends an explicit null,
                        which is why the fixtures were happy. */}
                    <Text color="secondary" hasTabularNumbers>
                      {then.targetPercent == null
                        ? tier === 'SAFETY_NET'
                          ? t('analysis.projection.targetInEuros')
                          : t('analysis.projection.noTarget')
                        : formatPercent(then.targetPercent, { fractionDigits: 0 })}
                    </Text>
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </div>
  )
}
