import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Text } from '@astryxdesign/core/Text'
import PartitionBar, { PartitionBarSegment } from '@/components/ui/partition-bar'
import { useSecurityInsight } from '@/features/accounts/hooks'
import type { PriceLine } from '@/features/accounts/api'
import type { WeightedSlice } from '@/types/api'
import { formatDate, formatPercent, translateInsightLabel } from '@/lib/utils'
import { OTHERS_SLICE_COLOR, sliceColor } from '@/lib/chart-palette'

// Two ways to render a composition, switchable via the view toggle:
//  - "block": a wrapping grid of cards, one per slice, each with its own proportional bar.
//  - "line":  a slim colour-only bar + a wrapping legend (compact overview at any width).
type CompositionView = 'block' | 'line'

// Shared palette with the portfolio breakdown so the same data reads the same way.
const OTHERS_COLOR = OTHERS_SLICE_COLOR

interface HoldingInsightSectionProps {
  ticker: string | null
  name: string | null
  open: boolean
  /** The line shown: the instrument its price follows stands in when its own insight is empty. */
  line?: PriceLine | null
}

/**
 * What a fund holds: its companies, countries and sectors, as bars. Shown for a fund only; a
 * share's kind ("Stock", "ETF") is one of the position's facts, read from the same query.
 */
export function HoldingInsightSection({ ticker, name, open, line = null }: HoldingInsightSectionProps) {
  const { t, i18n } = useTranslation()
  const [view, setView] = useState<CompositionView>('line')
  const { data, isLoading } = useSecurityInsight(ticker, name, open, line)
  const language = i18n?.resolvedLanguage ?? i18n?.language

  // Nothing while it loads: most lines are shares, which have no composition, and a placeholder
  // would only make the panel jump when it goes away. Demo mode and unknown tickers return an
  // empty object, which shows nothing either.
  if (!ticker || isLoading || !data || !data.assetType) return null
  const composition = data.composition
  if (!composition && data.assetType !== 'ETF') return null

  return (
    <section className="flex flex-col gap-4 border-t border-border pt-5" aria-labelledby={`insight-${ticker}`}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Text id={`insight-${ticker}`} weight="semibold">{t('holdings.insight.title')}</Text>
        {composition && (
          <SegmentedControl
            label={t('holdings.insight.view')}
            value={view}
            onChange={(v) => setView(v as CompositionView)}
            size="sm"
          >
            <SegmentedControlItem value="line" label={t('holdings.insight.viewLine')} />
            <SegmentedControlItem value="block" label={t('holdings.insight.viewBlock')} />
          </SegmentedControl>
        )}
      </div>
      {/* Borrowed from the instrument whose price the line follows: said before anything of it. */}
      {data.followed && (
        <Text type="supporting" color="secondary">{t('holdings.insight.followed', { target: data.followed })}</Text>
      )}
      {composition ? (
        <div className="flex flex-col gap-4">
          <CompositionBar view={view} title={t('holdings.insight.companies')} slices={composition.companies} t={t} language={language} />
          <CompositionBar view={view} title={t('holdings.insight.countries')} slices={composition.countries} t={t} labelNs="holdings.insight.countryNames" language={language} />
          <CompositionBar view={view} title={t('holdings.insight.sectors')} slices={composition.sectors} t={t} labelNs="holdings.insight.sectorNames" language={language} />
          {/* Where the breakdown comes from and how old it is, one a line: joined by « · », the
              two read as one run. */}
          {(composition.source || composition.asOf) && (
            <div className="flex flex-col">
              {composition.source && (
                <Text type="supporting" color="secondary">{t('holdings.insight.source', { source: composition.source })}</Text>
              )}
              {composition.asOf && (
                <Text type="supporting" color="secondary">{t('holdings.insight.asOf', { date: formatDate(composition.asOf) })}</Text>
              )}
            </div>
          )}
        </div>
      ) : (
        <Text type="supporting" color="secondary">{t('holdings.insight.unavailable')}</Text>
      )}
    </section>
  )
}

interface CompositionBarProps {
  view: CompositionView
  title: string
  slices: WeightedSlice[]
  t: TFunction
  labelNs?: string
  language?: string
}

function CompositionBar({ view, title, slices, t, labelNs, language }: CompositionBarProps) {
  if (!slices || slices.length === 0) return null

  const labelOf = (raw: string) =>
    labelNs ? translateInsightLabel(t, labelNs, raw, language) : raw
  const namedSlices = labelNs ? slices.filter((s) => s.label !== 'other') : slices
  const sum = namedSlices.reduce((acc, s) => acc + s.percent, 0)
  const others = Math.max(0, Math.round((100 - sum) * 10) / 10)

  const items: CompositionItem[] = namedSlices.map((slice, i) => ({
    label: labelOf(slice.label),
    percent: slice.percent,
    color: sliceColor(i),
  }))
  if (others > 0.5) {
    items.push({ label: t('holdings.insight.others'), percent: others, color: OTHERS_COLOR })
  }

  return (
    <div className="flex flex-col gap-2">
      <Text type="supporting" color="secondary">{title}</Text>
      {view === 'block' ? <BlockView items={items} /> : <LineView items={items} />}
    </div>
  )
}

interface CompositionItem {
  label: string
  percent: number
  color: string
}

// Responsive grid of proportional-fill cards — stays legible even with 10+ slices in a side drawer.
function BlockView({ items }: { items: CompositionItem[] }) {
  return (
    <ul
      data-slot="composition-blocks"
      className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-2"
    >
      {items.map((item, i) => {
        const clamped = Number.isFinite(item.percent)
          ? Math.min(100, Math.max(item.percent, 0))
          : 0
        return (
          <li
            key={`${item.label}-${i}`}
            title={`${item.label} (${formatPercent(item.percent)})`}
            className="flex min-w-0 flex-col justify-between gap-2 rounded-lg border border-border/60 bg-card px-3 py-2.5"
          >
            <div className="min-w-0 space-y-0.5">
              <p className="text-xs font-medium leading-snug break-words text-foreground">{item.label}</p>
              <p className="text-sm font-semibold tabular-nums text-foreground">
                {formatPercent(item.percent)}
              </p>
            </div>
            <div className="h-2 w-full overflow-hidden rounded-full bg-muted">
              {clamped > 0 && (
                <div
                  className="h-full rounded-full"
                  style={{
                    width: `${clamped}%`,
                    minWidth: '4px',
                    backgroundColor: item.color,
                  }}
                />
              )}
            </div>
          </li>
        )
      })}
    </ul>
  )
}

// Slim colour-only bar + wrapping legend — the compact "line" rendering.
function LineView({ items }: { items: CompositionItem[] }) {
  return (
    <div className="space-y-2">
      {/* Proportional bar — colour only, stays legible at any width. */}
      <PartitionBar size="sm" gap={0.5} className="min-h-0">
        {items.map((item, i) => (
          <PartitionBarSegment
            key={`${item.label}-${i}`}
            num={item.percent}
            className="h-2 min-h-2 rounded-full px-0 py-0"
            style={{ backgroundColor: item.color }}
          />
        ))}
      </PartitionBar>

      {/* Legend — wraps to as many columns as fit, so it reads on a phone. */}
      <ul className="flex flex-wrap gap-x-3 gap-y-1">
        {items.map((item, i) => (
          <li key={`${item.label}-${i}`} className="flex min-w-0 items-center gap-1.5 text-xs">
            <span
              className="size-2 shrink-0 rounded-[2px]"
              style={{ backgroundColor: item.color }}
              aria-hidden
            />
            <span className="truncate text-foreground">{item.label}</span>
            <span className="shrink-0 tabular-nums text-foreground">{formatPercent(item.percent)}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}
