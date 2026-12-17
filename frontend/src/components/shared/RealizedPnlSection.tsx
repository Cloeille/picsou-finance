import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { SortableTableHead } from '@/components/shared/SortableTableHead'
import { useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { signedAmountClass } from '@/lib/money'
import { cn, formatQuantity, localeFromLanguage, toDate } from '@/lib/utils'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import {
  Table,
  TableBody,
  TableCell,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { useRealizedPnl } from '@/features/accounts/hooks'
import type { RealizedLot } from '@/types/api'

type RealizedSortKey =
  | 'name' | 'date' | 'quantity' | 'avgCost' | 'proceeds' | 'realized'

/** Module scope keeps the map identity-stable for the sort memo. */
const REALIZED_COLUMNS: SortColumns<RealizedLot, RealizedSortKey> = {
  name: { kind: 'text', value: l => l.name ?? l.ticker },
  // ISO-8601 dates sort correctly as text; parsing them to compare would buy nothing.
  date: { kind: 'text', value: l => l.date },
  quantity: { kind: 'number', value: l => l.quantity },
  avgCost: { kind: 'number', value: l => l.avgCost },
  proceeds: { kind: 'number', value: l => l.proceeds },
  realized: { kind: 'number', value: l => l.realized },
}

/** A stable reference for the loading pass, so the sort memo does not see a new array each render. */
const EMPTY_LOTS: RealizedLot[] = []

interface RealizedPnlSectionProps {
  accountId: number
  /** Only investment accounts have realized P&L; skip the query otherwise. */
  enabled?: boolean
}

/**
 * Realized gains/losses on closed (fully or partially sold) positions. Surfaces the P&L that
 * vanishes from the holdings view once a position is sold. Renders nothing until there is at
 * least one sell.
 *
 * Its columns follow its width, as the positions table's do: beside a sidebar the quantity sold
 * and its average cost go, and on a phone the date moves under the name, leaving the gain.
 */
export function RealizedPnlSection({ accountId, enabled = true }: RealizedPnlSectionProps) {
  const money = useMoney()
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const { data } = useRealizedPnl(accountId, enabled)
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'
  // These are closed lots, so there is no "value" column: the realized gain is the figure the
  // reader ranks them by. Most recent first would be the other defensible default, and the date
  // column is one click away.
  const { rows, sort, toggle } = useTableSort(data?.lots ?? EMPTY_LOTS, REALIZED_COLUMNS, {
    key: 'realized',
    direction: 'desc',
  })

  // Defensive: demo mode returns {} for unhandled endpoints, so guard `lots` too.
  if (!data || !data.lots || data.lots.length === 0) return null

  const { currency, realizedTotal } = data

  const formatDate = (iso: string) => {
    const d = toDate(iso)
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(locale)
  }

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <Heading level={2}>{t('realized.title')}</Heading>
        <div className={cn('flex items-center gap-1.5 font-medium tabular-nums', signedAmountClass(realizedTotal))}>
          {realizedTotal >= 0 ? <TrendUp className="size-4" aria-hidden /> : <TrendDown className="size-4" aria-hidden />}
          <CurrencyDisplay value={realizedTotal} currency={currency} showSign />
        </div>
      </div>
      <div ref={measure} className="mt-3">
        <Table>
          <TableHeader>
            <TableRow className="hover:bg-transparent">
              <SortableTableHead sortKey="name" sort={sort} onSort={toggle}>{t('holdings.position')}</SortableTableHead>
              {!narrow && <SortableTableHead sortKey="date" sort={sort} onSort={toggle}>{t('accounts.transactionDate')}</SortableTableHead>}
              {wide && <SortableTableHead sortKey="quantity" sort={sort} onSort={toggle} align="right">{t('realized.qtySold')}</SortableTableHead>}
              {wide && <SortableTableHead sortKey="avgCost" sort={sort} onSort={toggle} align="right">{t('realized.avgCost')}</SortableTableHead>}
              {!narrow && <SortableTableHead sortKey="proceeds" sort={sort} onSort={toggle} align="right">{t('realized.proceeds')}</SortableTableHead>}
              <SortableTableHead sortKey="realized" sort={sort} onSort={toggle} align="right">{t('realized.realizedGains')}</SortableTableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((lot, i) => (
              <TableRow key={`${lot.ticker}-${lot.date}-${i}`}>
                <TableCell className="whitespace-normal py-3">
                  <p className={cn('break-words font-medium', lot.name == null && 'font-mono')}>{lot.name ?? lot.ticker}</p>
                  {(lot.name != null || narrow) && (
                    <p className="text-xs text-muted-foreground">
                      {[lot.name != null ? lot.ticker : null, narrow ? formatDate(lot.date) : null].filter(Boolean).join(' · ')}
                    </p>
                  )}
                </TableCell>
                {!narrow && <TableCell className="tabular-nums">{formatDate(lot.date)}</TableCell>}
                {wide && <TableCell className="text-right tabular-nums">{money.quantity(formatQuantity(lot.quantity, locale))}</TableCell>}
                {wide && (
                  <TableCell className="text-right">
                    <CurrencyDisplay value={lot.avgCost} currency={currency} publicQuote className="text-sm" />
                  </TableCell>
                )}
                {!narrow && (
                  <TableCell className="text-right">
                    <CurrencyDisplay value={lot.proceeds} currency={currency} className="text-sm" />
                  </TableCell>
                )}
                <TableCell className={cn('text-right', signedAmountClass(lot.realized))}>
                  <CurrencyDisplay value={lot.realized} currency={currency} showSign className="text-sm" />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
    </Card>
  )
}
