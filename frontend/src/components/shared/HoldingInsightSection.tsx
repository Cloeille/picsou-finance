import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { CircleNotch } from '@phosphor-icons/react'
import { Badge } from '@/components/ui/badge'
import PartitionBar, { PartitionBarSegment } from '@/components/ui/partition-bar'
import { useSecurityInsight } from '@/features/accounts/hooks'
import type { WeightedSlice } from '@/types/api'
import { cn, formatDate, formatPercent, translateInsightLabel } from '@/lib/utils'
import { OTHERS_SLICE_COLOR, SLICE_PALETTE } from '@/lib/chart-palette'

// Two ways to render a composition, switchable via the view toggle:
//  - "block": a wrapping grid of cards, one per slice, each with its own proportional bar.
//  - "line":  a slim colour-only bar + a wrapping legend (compact overview at any width).
type CompositionView = 'block' | 'line'

// Shared palette with the portfolio breakdown so the same data reads the same way.
const PALETTE = SLICE_PALETTE
const OTHERS_COLOR = OTHERS_SLICE_COLOR

interface HoldingInsightSectionProps {
  ticker: string | null
  name: string | null
  open: boolean
}

export function HoldingInsightSection({ ticker, name, open }: HoldingInsightSectionProps) {
  const { t, i18n } = useTranslation()
  const [view, setView] = useState<CompositionView>('line')
  const { data, isLoading } = useSecurityInsight(ticker, name, open)
  const language = i18n?.resolvedLanguage ?? i18n?.language

  if (!ticker) return null

  if (isLoading) {
    return (
      <div className="flex items-center justify-center py-6 border-t">
        <CircleNotch className="size-4 animate-spin text-muted-foreground" />
      </div>
    )
  }

  // Demo mode / unknown tickers return an empty object → nothing to show.
  if (!data || !data.assetType) return null

  const composition = data.composition

  return (
    <div className="space-y-4 pt-4 border-t">
      <div className="flex items-center justify-between">
        <h3 className="text-sm font-semibold">{t('holdings.insight.title')}</h3>
        <Badge variant="outline">{t(`holdings.insight.assetTypes.${data.assetType}`)}</Badge>
      </div>

      {composition ? (
        <div className="space-y-4">
          <div className="flex justify-end">
            <CompositionViewToggle view={view} onChange={setView} t={t} />
          </div>
          <CompositionBar view={view} title={t('holdings.insight.companies')} slices={composition.companies} t={t} language={language} />
          <CompositionBar view={view} title={t('holdings.insight.countries')} slices={composition.countries} t={t} labelNs="holdings.insight.countryNames" language={language} />
          <CompositionBar view={view} title={t('holdings.insight.sectors')} slices={composition.sectors} t={t} labelNs="holdings.insight.sectorNames" language={language} />
          {(composition.source || composition.asOf) && (
            <p className="text-xs text-muted-foreground">
              {composition.source && t('holdings.insight.source', { source: composition.source })}
              {composition.source && composition.asOf && ' · '}
              {composition.asOf && t('holdings.insight.asOf', { date: formatDate(composition.asOf) })}
            </p>
          )}
        </div>
      ) : data.assetType === 'ETF' ? (
        <p className="text-xs text-muted-foreground">{t('holdings.insight.unavailable')}</p>
      ) : null}
    </div>
  )
}

interface CompositionViewToggleProps {
  view: CompositionView
  onChange: (view: CompositionView) => void
  t: TFunction
}

// Segmented control aligned with DESIGN.md §5 (bordered bar + Emerald active pill, text-only).
function CompositionViewToggle({ view, onChange, t }: CompositionViewToggleProps) {
  const options = [
    { value: 'block' as const, label: t('holdings.insight.viewBlock') },
    { value: 'line' as const, label: t('holdings.insight.viewLine') },
  ]
  return (
    <div
      role="group"
      aria-label={t('holdings.insight.title')}
      className="inline-flex items-center gap-1 rounded-lg border border-border/60 bg-background/80 p-1"
    >
      {options.map(({ value, label }) => (
        <button
          key={value}
          type="button"
          onClick={() => onChange(value)}
          aria-pressed={view === value}
          className={cn(
            'inline-flex h-8 items-center justify-center whitespace-nowrap rounded-md px-3.5 text-sm font-medium transition-[background-color,color]',
            view === value
              ? 'bg-primary text-primary-foreground'
              : 'text-muted-foreground hover:text-foreground',
          )}
        >
          <span>{label}</span>
        </button>
      ))}
    </div>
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
    color: PALETTE[i % PALETTE.length],
  }))
  if (others > 0.5) {
    items.push({ label: t('holdings.insight.others'), percent: others, color: OTHERS_COLOR })
  }

  return (
    <div className="space-y-2">
      <p className="text-xs font-medium text-muted-foreground">{title}</p>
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
