import { useTranslation } from 'react-i18next'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { formatPercent, translateInsightLabel } from '@/lib/utils'
import type { DiversificationSecurity, DiversificationSlice } from '@/types/api'
import { shownTicker } from '@/lib/line-code'

// Aggregates of whole holdings: cents would only lengthen every amount on the tab.
const WHOLE = { maximumFractionDigits: 0 }

/**
 * The holdings behind one slice: the answer to "why is France 8.4 %?".
 *
 * A panel rather than only a tooltip: a tooltip cannot be reached on a touch screen, and the
 * list is the part worth reading slowly. In the list view it opens under its row, which already
 * names the slice; under a donut or a treemap it names the slice itself, with its colour, so the
 * panel stays tied to the shape that opened it.
 */
export function SliceContributors({
  slice,
  securities,
  labelNs,
  color,
}: {
  slice: DiversificationSlice
  securities: DiversificationSecurity[]
  labelNs: string
  /** The slice's colour in a chart; absent under a list row, which carries the name already. */
  color?: string
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const byTicker = new Map(securities.map((s) => [s.ticker, s]))
  const language = i18n?.resolvedLanguage ?? i18n?.language

  return (
    <div className="flex flex-col gap-2 rounded-lg bg-muted p-3">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        {color && (
          <span className="flex items-center gap-2">
            <span className="size-2 shrink-0 rounded-[2px]" style={{ backgroundColor: color }} aria-hidden="true" />
            <Text weight="medium">{translateInsightLabel(t, labelNs, slice.label, language)}</Text>
          </span>
        )}
        <Text type="supporting" color="secondary" hasTabularNumbers>
          {/* The share is on the row or the legend entry that opened this panel already. */}
          {money.amount(slice.valueEur, undefined, WHOLE)}{' '}
          {t('analysis.drilldown.holdingCount', { count: slice.contributorCount })}
        </Text>
      </div>

      <ul className="flex flex-col gap-1">
        {slice.contributors.map((c, i) => {
          // The folded tail has no ticker, and the API omits the null rather than sending it.
          const security = c.ticker == null ? null : byTicker.get(c.ticker)
          return (
            <li key={c.ticker ?? `folded-${i}`} className="flex flex-wrap items-baseline justify-between gap-x-3">
              <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
                {/* A null ticker is the folded tail, not a security nobody named. */}
                <Text type="supporting" className="[overflow-wrap:anywhere]">
                  {c.ticker == null
                    ? t('analysis.drilldown.others', { count: slice.contributorCount - slice.contributors.length + 1 })
                    : (security?.name ?? c.ticker)}
                </Text>
                {shownTicker(c.ticker) != null && security?.name && (
                  <Text type="supporting" color="secondary">{c.ticker}</Text>
                )}
              </span>
              <span className="flex items-baseline gap-2">
                <Text type="supporting" hasTabularNumbers>{money.amount(c.valueEur, undefined, WHOLE)}</Text>
                <Text type="supporting" color="secondary" hasTabularNumbers>{formatPercent(c.sharePercent)}</Text>
              </span>
            </li>
          )
        })}
      </ul>
    </div>
  )
}
