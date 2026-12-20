import { CaretDown, CaretUp, CaretUpDown } from '@phosphor-icons/react'
import type { SortState } from '@/hooks/use-table-sort'
import { cn } from '@/lib/utils'

interface SortHeaderProps<K extends string> {
  sortKey: K
  sort: SortState<K>
  onSort: (key: K) => void
  /** The column's label, text: its last word carries the arrow. */
  children: string
}

/**
 * The label of a sortable Astryx Table column, as a button over the whole label.
 *
 * Not the Astryx sortable plugin: its first press on a column always sorts ascending, and its
 * hidden description says so, where Picsou starts a figure column with its largest line
 * (`useTableSort`'s natural direction). The plugin's description would then announce the opposite
 * of what the press does. Its control is also the small arrow alone; here the whole label is.
 *
 * The header cell itself carries `aria-sort`, through `useAriaSort`.
 */
export function SortHeader<K extends string>({ sortKey, sort, onSort, children }: SortHeaderProps<K>) {
  const active = sort.key === sortKey
  const Icon = !active ? CaretUpDown : sort.direction === 'asc' ? CaretUp : CaretDown
  // The arrow is bound to the last word, so a label that wraps ("Prix moyen / d'achat") takes it
  // along to its last line, and a single word is never cut to make room for it ("Intérêt-s").
  const cut = children.lastIndexOf(' ')
  const head = cut > 0 ? children.slice(0, cut + 1) : ''
  const last = cut > 0 ? children.slice(cut + 1) : children
  return (
    <button
      type="button"
      onClick={() => onSort(sortKey)}
      // The header's own weight and grey; the column in use reads in the text colour. Aligned as
      // its column, which a button does not inherit by itself.
      className={cn(
        'cursor-pointer rounded-sm transition-colors [text-align:inherit] hover:text-[var(--color-text-primary)]',
        active && 'text-[var(--color-text-primary)]',
      )}
    >
      {head}
      <span className="whitespace-nowrap">
        {last}
        <Icon className={cn('ms-1 inline-block size-3.5 align-[-0.125em]', !active && 'opacity-50')} aria-hidden="true" />
      </span>
    </button>
  )
}
