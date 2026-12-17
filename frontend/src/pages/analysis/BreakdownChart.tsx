import { useCallback, useRef, useState } from 'react'
import { Cell, Pie, PieChart, Tooltip } from 'recharts'
import { ChartContainer, type ChartConfig } from '@/components/ui/chart'
import { sliceInk } from '@/lib/chart-palette'
import { squarify } from '@/lib/treemap'
import { cn, formatPercent } from '@/lib/utils'

/** The three ways a breakdown can be drawn. */
export type BreakdownView = 'bar' | 'donut' | 'treemap'

export interface ChartItem {
  /** The backend's stable label; null on the folded remainder, which nothing sits behind. */
  key: string | null
  label: string
  percent: number
  color: string
  /** Rank in the breakdown, largest first: picks the label ink a tile needs on its green. */
  index: number
}

const CHART_CONFIG = { value: { label: 'Part' } } satisfies ChartConfig

export function BreakdownDonut({
  items,
  selected,
  onSelect,
}: {
  items: ChartItem[]
  selected: string | null
  onSelect: (key: string | null) => void
}) {
  const data = items.map((i) => ({ ...i, value: i.percent }))

  return (
    <ChartContainer config={CHART_CONFIG} className="mx-auto aspect-auto h-[220px] w-full">
      <PieChart>
        <Pie
          data={data}
          dataKey="value"
          nameKey="label"
          cx="50%"
          cy="50%"
          // Former 56px and 88px as a share of the 105px circle that fits the 220px box, so
          // a narrow container shrinks the ring instead of cutting it.
          innerRadius="53%"
          outerRadius="84%"
          paddingAngle={2}
          strokeWidth={0}
          isAnimationActive={false}
          onClick={(slice: unknown) => {
            const key = (slice as { key?: string | null })?.key ?? null
            onSelect(selected === key ? null : key)
          }}
        >
          {data.map((item) => (
            <Cell
              key={item.label}
              fill={item.color}
              opacity={selected === null || selected === item.key ? 1 : 0.35}
              className={item.key === null ? undefined : 'cursor-pointer'}
            />
          ))}
        </Pie>
        <Tooltip
          content={({ active, payload }) => {
            if (!active || !payload?.length) return null
            const entry = payload[0]?.payload as ChartItem | undefined
            if (!entry) return null
            return (
              // Framed as every chart's tooltip (`ValueChart`).
              <div className="flex items-center gap-2 rounded-xl bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10">
                <span className="size-2.5 shrink-0 rounded-[2px]" style={{ backgroundColor: entry.color }} />
                <span className="text-muted-foreground">{entry.label}</span>
                <span className="ml-auto font-medium tabular-nums">{formatPercent(entry.percent)}</span>
              </div>
            )
          }}
        />
      </PieChart>
    </ChartContainer>
  )
}

/** The treemap's height; its width is the card's, measured. */
const TREEMAP_HEIGHT = 220
/**
 * Upper bound of one glyph's advance in a tile's 12px label, its line height, and the tile's
 * padding around it: a name is printed whole, on two lines at most, or not at all, never cut to
 * « Consommati… ». The legend under the tiles names every one.
 */
const LABEL_CHAR_PX = 6.8
const LABEL_LINE_PX = 16
const LABEL_PADDING_PX = 16
const LABEL_MAX_LINES = 2

/** The lines a tile's name takes at `width`, its words never split; null when one cannot fit. */
function labelLines(label: string, width: number): number | null {
  const room = width - LABEL_PADDING_PX
  let lines = 1
  let used = 0
  for (const word of label.split(/\s+/)) {
    const wordPx = word.length * LABEL_CHAR_PX
    if (wordPx > room) return null
    const next = used === 0 ? wordPx : used + LABEL_CHAR_PX + wordPx
    if (next <= room) used = next
    else {
      lines += 1
      used = wordPx
    }
  }
  return lines
}

/**
 * The width of the element the returned ref is attached to, kept current as it resizes; zero
 * until measured (and in jsdom, which has no layout).
 */
function useBoxWidth<T extends HTMLElement>(): [(node: T | null) => void, number] {
  const [width, setWidth] = useState(0)
  const observer = useRef<ResizeObserver | null>(null)
  const ref = useCallback((node: T | null) => {
    observer.current?.disconnect()
    observer.current = null
    if (!node) return
    setWidth(node.getBoundingClientRect().width)
    if (typeof ResizeObserver === 'undefined') return
    observer.current = new ResizeObserver(([entry]) => {
      if (entry) setWidth(entry.contentRect.width)
    })
    observer.current.observe(node)
  }, [])
  return [ref, width]
}

export function BreakdownTreemap({
  items,
  selected,
  onSelect,
}: {
  items: ChartItem[]
  selected: string | null
  onSelect: (key: string | null) => void
}) {
  const [ref, width] = useBoxWidth<HTMLDivElement>()
  // Laid out for the box's real shape: squares in a square are slivers in a box 2.5 times wider.
  // Unmeasured, a square stands in.
  const aspect = width > 0 ? width / TREEMAP_HEIGHT : 1
  const rects = squarify(items, (i) => i.percent, aspect)

  return (
    <div ref={ref} className="relative w-full overflow-hidden rounded-xl" style={{ height: TREEMAP_HEIGHT }}>
      {rects.map(({ x, y, w, h, item }) => {
        const px = { w: (w / 100) * width, h: (h / 100) * TREEMAP_HEIGHT }
        const lines = labelLines(item.label, px.w)
        const nameFits = lines != null && lines <= LABEL_MAX_LINES && px.h >= LABEL_PADDING_PX + lines * LABEL_LINE_PX
        const shareFits = nameFits && px.h >= LABEL_PADDING_PX + (lines + 1) * LABEL_LINE_PX
        return (
          <button
            type="button"
            key={item.label}
            disabled={item.key === null}
            onClick={() => onSelect(selected === item.key ? null : item.key)}
            aria-pressed={selected === item.key}
            // Named for a screen reader whatever the tile has room to print.
            aria-label={`${item.label} ${formatPercent(item.percent)}`}
            className={cn(
              'absolute overflow-hidden text-left transition-opacity',
              item.key !== null && 'cursor-pointer',
            )}
            style={{
              left: `${x}%`,
              top: `${y}%`,
              width: `${w}%`,
              height: `${h}%`,
              backgroundColor: item.color,
              opacity: selected === null || selected === item.key ? 1 : 0.35,
              // The card's colour between tiles, so each reads apart in both themes.
              boxShadow: 'inset 0 0 0 1px var(--card)',
            }}
          >
            {nameFits && (
              // The ink follows the tile's step of the ramp: white on the deep greens, Forest on the
              // pale ones and on the grey remainder, each at 4.5:1 or more.
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-x-2 top-1.5 text-xs/4 font-medium"
                style={{ color: item.key === null || item.key === 'other' ? 'var(--color-foreground)' : sliceInk(item.index) }}
              >
                {item.label}
                {shareFits && (
                  <span className="block text-xs font-normal tabular-nums opacity-85">
                    {formatPercent(item.percent)}
                  </span>
                )}
              </span>
            )}
          </button>
        )
      })}
    </div>
  )
}
