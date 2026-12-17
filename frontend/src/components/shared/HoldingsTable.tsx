import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { PencilSimple, Tag, Trash } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import type { HoldingResponse } from '@/types/api'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { PriceFreshnessDot } from '@/components/shared/PriceFreshnessDot'
import { SortableTableHead } from '@/components/shared/SortableTableHead'
import { useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent, formatQuantity } from '@/lib/utils'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'

type HoldingSortKey =
  | 'name' | 'quantity' | 'avgBuyIn' | 'price' | 'value' | 'pnl' | 'pnlPercent'

/**
 * Declared at module scope so the map is one stable object: the sort memo depends on it, and a
 * literal rebuilt each render would invalidate the memo on every keystroke elsewhere on the page.
 */
const HOLDING_COLUMNS: SortColumns<HoldingResponse, HoldingSortKey> = {
  // Falls back to the ticker exactly as the cell does, so the column sorts on what is on screen.
  name: { kind: 'text', value: h => h.name ?? h.ticker },
  quantity: { kind: 'number', value: h => h.quantity },
  avgBuyIn: { kind: 'number', value: h => h.averageBuyIn },
  price: { kind: 'number', value: h => h.currentPrice },
  value: { kind: 'number', value: h => h.currentValueEur },
  pnl: { kind: 'number', value: h => h.pnlEur },
  pnlPercent: { kind: 'number', value: h => h.pnlPercent },
}

interface HoldingsTableProps {
  holdings: HoldingResponse[]
  /** A crypto account counts in coins ("0.5 BTC"), anything else in shares. */
  countsInCoins?: boolean
  onSelect?: (holding: HoldingResponse) => void
  onEdit?: (holding: HoldingResponse) => void
  onClassify?: (holding: HoldingResponse) => void
  onDelete?: (holding: HoldingResponse) => void
}

/**
 * An investment account's positions, largest first, as a table whose columns follow its width.
 *
 * Wide, every column. Beside a sidebar or on a tablet, the quantity and the average price go,
 * the quantity moving under the name. On a phone, the value and its gain share one column: the
 * eight columns used to scroll sideways, three of them visible at a time.
 */
export function HoldingsTable({
  holdings,
  countsInCoins = false,
  onSelect,
  onEdit,
  onClassify,
  onDelete,
}: HoldingsTableProps) {
  const money = useMoney()
  const { t } = useTranslation()
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  // The biggest line first is what the reader is nearly always after; the account detail page
  // remounts this table per account, which is what puts the sort back here.
  const { rows, sort, toggle } = useTableSort(holdings, HOLDING_COLUMNS, {
    key: 'value',
    direction: 'desc',
  })

  if (holdings.length === 0) return null

  const hasActions = Boolean(onEdit || onClassify || onDelete)
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'

  // `money.quantity` masks; the number itself is formatted first, or a French reader gets "0.5".
  const quantity = (value: number) => money.quantity(formatQuantity(value))
  const quantityOf = (h: HoldingResponse) =>
    countsInCoins ? `${quantity(h.quantity)} ${h.ticker}` : `${quantity(h.quantity)} ${t('dashboard.shares')}`

  const actionsFor = (h: HoldingResponse): DropdownMenuOption[] => [
    ...(onEdit ? [{ label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => onEdit(h) }] : []),
    ...(onClassify
      ? [{ label: t('analysis.classification.action'), icon: <Icon icon={Tag} />, onClick: () => onClassify(h) }]
      : []),
    ...(onDelete && (onEdit || onClassify) ? [{ type: 'divider' as const }] : []),
    ...(onDelete
      ? [{ label: t('common.delete'), icon: <Icon icon={Trash} />, variant: 'destructive' as const, onClick: () => onDelete(h) }]
      : []),
  ]

  return (
    <Card padding={5}>
      <Heading level={2}>{t('accounts.holdings')}</Heading>
      <div ref={measure} className="mt-3">
        <Table>
          <TableHeader>
            <TableRow className="hover:bg-transparent">
              <SortableTableHead sortKey="name" sort={sort} onSort={toggle}>{t('holdings.position')}</SortableTableHead>
              {wide && <SortableTableHead sortKey="quantity" sort={sort} onSort={toggle} align="right">{t('holdings.quantity')}</SortableTableHead>}
              {wide && <SortableTableHead sortKey="avgBuyIn" sort={sort} onSort={toggle} align="right">{t('holdings.avgBuyIn')}</SortableTableHead>}
              {!narrow && <SortableTableHead sortKey="price" sort={sort} onSort={toggle} align="right">{t('holdings.assetPrice')}</SortableTableHead>}
              <SortableTableHead sortKey="value" sort={sort} onSort={toggle} align="right">{t('portfolio.value')}</SortableTableHead>
              {!narrow && <SortableTableHead sortKey="pnl" sort={sort} onSort={toggle} align="right">{t('holdings.pnl')}</SortableTableHead>}
              {!narrow && <SortableTableHead sortKey="pnlPercent" sort={sort} onSort={toggle} align="right">{t('holdings.pnlPercent')}</SortableTableHead>}
              {hasActions && <TableHead className="w-10"><span className="sr-only">{t('common.actions')}</span></TableHead>}
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((h) => {
              const name = h.name ?? h.ticker
              // The ticker under the name, unless the name is the ticker; the quantity joins it
              // once its own column is gone. A coin's quantity carries the ticker already.
              const sub = [
                h.name != null && !(countsInCoins && !wide) ? h.ticker : null,
                wide ? null : quantityOf(h),
              ].filter(Boolean)
              return (
                <TableRow
                  key={h.ticker}
                  tabIndex={onSelect ? 0 : undefined}
                  onClick={onSelect ? () => onSelect(h) : undefined}
                  onKeyDown={onSelect ? (e) => {
                    if (e.target !== e.currentTarget) return
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault()
                      onSelect(h)
                    }
                  } : undefined}
                  className={cn(onSelect && 'cursor-pointer')}
                  data-ticker={h.ticker}
                >
                  <TableCell className="whitespace-normal py-3">
                    <div className="flex items-center gap-3">
                      <HoldingLogo logoUrl={h.logoUrl} logoUrlDark={h.logoUrlDark} ticker={h.ticker} name={h.name} />
                      <div className="min-w-0">
                        <p className={cn('break-words font-medium', h.name == null && 'font-mono')}>{name}</p>
                        {sub.length > 0 && (
                          <p className="break-words text-xs text-muted-foreground">{sub.join(' · ')}</p>
                        )}
                      </div>
                    </div>
                  </TableCell>
                  {wide && <TableCell className="text-right tabular-nums">{quantity(h.quantity)}</TableCell>}
                  {wide && (
                    <TableCell className="text-right">
                      {h.averageBuyIn != null ? <CurrencyDisplay value={h.averageBuyIn} publicQuote className="text-sm" /> : '—'}
                    </TableCell>
                  )}
                  {!narrow && (
                    <TableCell className="text-right">
                      <div className="inline-flex items-center gap-1.5">
                        <PriceFreshnessDot
                          priceUpdatedAt={h.priceUpdatedAt}
                          staleAsOf={h.priceStale ? h.priceAsOf : null}
                        />
                        {h.currentPrice != null ? <CurrencyDisplay value={h.currentPrice} currency={h.quoteCurrency ?? undefined} publicQuote className="text-sm" /> : '—'}
                      </div>
                    </TableCell>
                  )}
                  <TableCell className="text-right align-middle">
                    <span className="block font-medium">
                      {h.currentValueEur != null ? <CurrencyDisplay value={h.currentValueEur} className="text-sm" /> : '—'}
                    </span>
                    {/* On a phone the gain sits under the value, as on the Accounts page's
                        positions: its own two columns would leave the name no room. */}
                    {narrow && h.pnlPercent != null && (
                      <span className={cn('block text-xs tabular-nums', signedAmountClass(h.pnlPercent))}>
                        <span className="sr-only">{t('holdings.pnlPercent')} </span>
                        {formatPercent(h.pnlPercent, { signed: true })}
                      </span>
                    )}
                  </TableCell>
                  {!narrow && (
                    <TableCell className={cn('text-right', signedAmountClass(h.pnlEur))}>
                      {h.pnlEur != null ? <CurrencyDisplay value={h.pnlEur} showSign className="text-sm" /> : '—'}
                    </TableCell>
                  )}
                  {!narrow && (
                    <TableCell className={cn('text-right tabular-nums', signedAmountClass(h.pnlPercent))}>
                      {h.pnlPercent != null ? formatPercent(h.pnlPercent, { signed: true }) : '—'}
                    </TableCell>
                  )}
                  {hasActions && (
                    <TableCell className="text-right" onClick={(e) => e.stopPropagation()}>
                      <MoreMenu
                        label={t('common.actions')}
                        size="sm"
                        items={actionsFor(h)}
                        alignment="end"
                        presentation="adaptive"
                      />
                    </TableCell>
                  )}
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      </div>
    </Card>
  )
}
