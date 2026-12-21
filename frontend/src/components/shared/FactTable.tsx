import type { ReactNode } from 'react'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Text } from '@astryxdesign/core/Text'
import { cn } from '@/lib/utils'

/**
 * Figures as a table: one fact a line, its name at the start and its value at the end, a hairline
 * between lines.
 *
 * It replaces the strips that set different figures side by side in columns (a gain beside a debt
 * beside an equity, a price per m² beside a vintage): the eye had to pair each label with its
 * figure across the row, and the row read as one run of unrelated numbers. Here a name and its
 * value share one reading line, and the values stand in one column, where they compare.
 */
export function FactTable({ children, className, label }: { children: ReactNode; className?: string; label?: string }) {
  return (
    <dl aria-label={label} className={cn('flex flex-col divide-y divide-border', className)}>
      {children}
    </dl>
  )
}

interface FactRowProps {
  label: ReactNode
  help?: { label: string; content: string }
  /** Already formatted. An amount reads in ink, semibold, in tabular figures. */
  value: ReactNode
  /** A short note on the value, under it at the end of the line: what share of the value a debt is. */
  detail?: ReactNode
  /** Stable id for tests and styles, as `data-fact`. */
  id?: string
}

export function FactRow({ label, help, value, detail, id }: FactRowProps) {
  return (
    // The first and last lines sit flush with the table's edges, so the table lines up with the
    // card's padding like any other block in it.
    <div className="flex items-baseline justify-between gap-4 py-2.5 first:pt-0 last:pb-0" data-fact={id}>
      <dt className="flex min-w-0 flex-1 items-center gap-1.5">
        <Text color="secondary">{label}</Text>
        {help && <InfoTip label={help.label} content={help.content} />}
      </dt>
      {/* A long value (an address) wraps within two thirds of the line; a figure never needs to. */}
      <dd className="flex min-w-0 max-w-[65%] flex-col items-end gap-0.5 text-end">
        <Text weight="semibold" hasTabularNumbers>{value}</Text>
        {detail && <Text type="supporting" color="secondary">{detail}</Text>}
      </dd>
    </div>
  )
}
