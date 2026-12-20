import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PeriodChange } from '@/components/shared/PeriodChange'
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
  /** Its share, on the line under it and in its colour: "+12.3 %". */
  percent?: string
  /** The amount whose sign colours the figure as a gain or a loss; left out, it stays neutral. */
  sign?: number
  /** A short line under the figure: what share of the total a debt is. */
  detail?: string
  help?: { label: string; content: string }
}

interface AccountsSummaryCardProps {
  /** What the figure is: net worth under "All", a total under a type, what is owed under debts. */
  label: string
  value: number
  /** The same amount over time, oldest first, in the sign shown; null while it loads. */
  history: readonly { date: string; total: number }[] | null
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
 * A fact's label, its help icon kept with the last word. In a phone's half-width column the label
 * wraps, and the icon must not wrap alone: no-break characters do not hold in Chrome against an
 * inline-flex box, so the last word and the icon share one unbreakable run.
 */
function FactLabel({ label, help }: Pick<SummaryFact, 'label' | 'help'>) {
  if (!help) return <Text type="supporting">{label}</Text>
  const cut = label.lastIndexOf(' ') + 1
  return (
    <>
      {cut > 0 && <Text type="supporting">{label.slice(0, cut)}</Text>}
      <span className="whitespace-nowrap">
        <Text type="supporting">{label.slice(cut)}</Text>
        <span className="ms-1.5 inline-flex align-middle">
          <InfoTip label={help.label} content={help.content} />
        </span>
      </span>
    </>
  )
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

        {showsCurve && secondView && view === 'second' ? secondView.render(period) : !showsCurve ? null : points == null ? (
          <Skeleton height={220} />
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
          <div className="border-t border-border pt-4">
            {/* Two a row on a phone (a gain with its share takes one), four from a 34rem card.
                A wrapping row rather than a grid:
                a fact never narrows below its figure, so a seven-digit amount takes a row of its
                own instead of spilling into its neighbour, and a fact left alone on its row grows
                to fill it instead of wrapping its label beside an empty column. */}
            <dl className="flex flex-wrap gap-x-6 gap-y-4">
              {facts.map((fact) => (
                <div
                  key={fact.id}
                  className={cn(
                    'flex grow flex-col gap-0.5 @[34rem]:basis-[calc(25%-1.125rem)]',
                    fact.percent ? 'basis-full' : 'basis-[calc(50%-0.75rem)]',
                  )}
                  data-fact={fact.id}
                >
                  <dt>
                    <FactLabel label={fact.label} help={fact.help} />
                  </dt>
                  {/* A gain's share beside it in brackets, on its line, as the change above the
                      curve reads; such a fact has a phone's row to itself to keep it there. A
                      debt's part of the value is a sentence, on the line under it. */}
                  <dd className="flex flex-col gap-0.5">
                    <Text weight="semibold" size="lg" hasTabularNumbers>
                      <span className="whitespace-nowrap">
                        <span className={cn(fact.sign != null && signedAmountClass(fact.sign))}>{fact.value}</span>
                        {fact.percent && (
                          <>
                            {' '}
                            <span className={cn(fact.sign != null && signedAmountClass(fact.sign))}>({fact.percent})</span>
                          </>
                        )}
                      </span>
                    </Text>
                    {fact.detail && <Text type="supporting" color="secondary">{fact.detail}</Text>}
                  </dd>
                </div>
              ))}
            </dl>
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
