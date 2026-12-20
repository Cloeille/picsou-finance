import type { ReactNode } from 'react'

/**
 * The frame of both projection tooltips, drawn as the value charts' (`ValueChart`): the date,
 * then the member's age on a line of its own when a birth date is known, then one line a series.
 */
export function ProjectionTooltipFrame({ label, children }: { label: { date: string; age: string | null }; children: ReactNode }) {
  return (
    <div className="grid min-w-52 gap-1.5 rounded-xl bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10">
      <div className="flex flex-col">
        <span className="font-medium">{label.date}</span>
        {label.age && <span className="text-muted-foreground">{label.age}</span>}
      </div>
      {children}
    </div>
  )
}

/** One series of a projection tooltip: its mark, its name, its value at the end of the line. */
export function ProjectionTooltipLine({ swatch, name, value }: { swatch: ReactNode; name: string; value: string }) {
  return (
    <div className="flex items-center gap-2">
      {swatch}
      <span className="flex-1 text-muted-foreground">{name}</span>
      <span className="font-medium tabular-nums">{value}</span>
    </div>
  )
}
