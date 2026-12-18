import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'

interface ShareRowProps {
  label: string
  /** A word after the name, such as how many operations it counts. */
  detail?: ReactNode
  amount: number
  /** Of the whole the list shares out, 0 to 1. */
  share: number
  /** Where the row leads; without it the row is static. */
  to?: string
  /** A remainder rather than an item, such as the uncategorized operations: a grey bar. */
  isRemainder?: boolean
}

/**
 * One line of a breakdown: its name, the amount and a bar of its share. One green for every row:
 * the bars compare amounts, and the name already says which one it is.
 */
export function ShareRow({ label, detail, amount, share, to, isRemainder = false }: ShareRowProps) {
  const content = (
    <div className="min-w-0 flex-1">
      <div className="flex items-start justify-between gap-3">
        {/* The detail drops under the name when both do not fit (phones), so the name is never
            the part that gets cut. */}
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          <Text weight="medium" className="line-clamp-2 min-w-0 break-words">{label}</Text>
          {detail != null && <Text type="supporting" color="secondary">{detail}</Text>}
        </span>
        <Text weight="semibold" hasTabularNumbers>
          <CurrencyDisplay value={amount} className="whitespace-nowrap" />
        </Text>
      </div>
      <div aria-hidden="true" className="mt-1.5 h-2 w-full overflow-hidden rounded-full bg-[var(--color-border-emphasized)]">
        <div
          className="h-full rounded-full"
          style={{
            width: `${Math.max(share * 100, 2)}%`,
            backgroundColor: isRemainder ? 'var(--color-border-control)' : 'var(--color-accent)',
          }}
        />
      </div>
    </div>
  )

  if (!to) {
    return (
      <div className="flex items-center gap-3 rounded-xl px-3 py-2.5">
        {content}
        {/* The width of the chevron Icon (20px) beside the other rows, so the amounts line up. */}
        <span aria-hidden="true" className="size-5 shrink-0" />
      </div>
    )
  }

  return (
    <Link
      to={to}
      className="flex items-center gap-3 rounded-xl px-3 py-2.5 transition-colors hover:bg-[var(--color-overlay-hover)]"
    >
      {content}
      <Icon icon="chevronRight" color="secondary" />
    </Link>
  )
}
