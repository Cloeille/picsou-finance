import { useTranslation } from 'react-i18next'
import { isGroupamaFund } from '@/features/accounts/employee-savings'
import { useMoney } from '@/hooks/use-money'
import type { HoldingResponse } from '@/types/api'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { PriceFreshnessDot } from '@/components/shared/PriceFreshnessDot'
import { SortableTableHead } from '@/components/shared/SortableTableHead'
import { useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent } from '@/lib/utils'
import { DotsThree, PencilSimple, Tag, Trash } from '@phosphor-icons/react'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'

type HoldingSortKey =
  | 'ticker' | 'name' | 'quantity' | 'avgBuyIn' | 'price' | 'value' | 'pnl' | 'pnlPercent'

/**
 * Declared at module scope so the map is one stable object: the sort memo depends on it, and a
 * literal rebuilt each render would invalidate the memo on every keystroke elsewhere on the page.
 */
const HOLDING_COLUMNS: SortColumns<HoldingResponse, HoldingSortKey> = {
  ticker: { kind: 'text', value: h => isGroupamaFund(h.ticker) ? null : h.ticker },
  // Falls back to the ticker exactly as the cell does, so the column sorts on what is on screen.
  name: { kind: 'text', value: h => h.name ?? h.ticker },
  quantity: { kind: 'number', value: h => isGroupamaFund(h.ticker) ? null : h.quantity },
  avgBuyIn: { kind: 'number', value: h => h.averageBuyIn },
  price: { kind: 'number', value: h => h.currentPrice },
  value: { kind: 'number', value: h => h.currentValueEur },
  pnl: { kind: 'number', value: h => h.pnlEur },
  pnlPercent: { kind: 'number', value: h => h.pnlPercent },
}

interface HoldingsTableProps {
  holdings: HoldingResponse[]
  onSelect?: (holding: HoldingResponse) => void
  onEdit?: (holding: HoldingResponse) => void
  onClassify?: (holding: HoldingResponse) => void
  onDelete?: (holding: HoldingResponse) => void
}

export function HoldingsTable({ holdings, onSelect, onEdit, onClassify, onDelete }: HoldingsTableProps) {
  const money = useMoney()
  const { t } = useTranslation()
  // The biggest line first is what the reader is nearly always after; the account detail page
  // remounts this table per account, which is what puts the sort back here.
  const { rows, sort, toggle } = useTableSort(holdings, HOLDING_COLUMNS, {
    key: 'value',
    direction: 'desc',
  })

  if (holdings.length === 0) return null

  const hasActions = Boolean(onEdit || onClassify || onDelete)

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-base">{t('accounts.holdings')}</CardTitle>
      </CardHeader>
      <CardContent>
        <Table>
          <TableHeader>
            <TableRow>
              <SortableTableHead sortKey="ticker" sort={sort} onSort={toggle}>{t('holdings.ticker')}</SortableTableHead>
              <SortableTableHead sortKey="name" sort={sort} onSort={toggle}>{t('holdings.name')}</SortableTableHead>
              <SortableTableHead sortKey="quantity" sort={sort} onSort={toggle} align="right">{t('holdings.quantity')}</SortableTableHead>
              <SortableTableHead sortKey="avgBuyIn" sort={sort} onSort={toggle} align="right">{t('holdings.avgBuyIn')}</SortableTableHead>
              <SortableTableHead sortKey="price" sort={sort} onSort={toggle} align="right">{t('holdings.assetPrice')}</SortableTableHead>
              <SortableTableHead sortKey="value" sort={sort} onSort={toggle} align="right">{t('portfolio.value')}</SortableTableHead>
              <SortableTableHead sortKey="pnl" sort={sort} onSort={toggle} align="right">{t('holdings.pnl')}</SortableTableHead>
              <SortableTableHead sortKey="pnlPercent" sort={sort} onSort={toggle} align="right">{t('holdings.pnlPercent')}</SortableTableHead>
              {hasActions && <TableHead className="w-10" />}
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((h) => (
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
              >
                <TableCell>
                  <div className="flex items-center gap-2">
                    <HoldingLogo logoUrl={h.logoUrl} logoUrlDark={h.logoUrlDark} ticker={h.ticker} name={h.name} />
                    <span className="font-mono font-medium">{isGroupamaFund(h.ticker) ? '\u2014' : h.ticker}</span>
                  </div>
                </TableCell>
                <TableCell>{h.name ?? h.ticker}</TableCell>
                <TableCell className="text-right">{isGroupamaFund(h.ticker) ? '\u2014' : money.quantity(h.quantity)}</TableCell>
                <TableCell className="text-right">
                  {h.averageBuyIn != null ? <CurrencyDisplay value={h.averageBuyIn} publicQuote className="text-sm" /> : '\u2014'}
                </TableCell>
                <TableCell className="text-right">
                  <div className="inline-flex items-center gap-1.5">
                    <PriceFreshnessDot
                      priceUpdatedAt={h.priceUpdatedAt}
                      staleAsOf={h.priceStale ? h.priceAsOf : null}
                    />
                    {h.currentPrice != null ? <CurrencyDisplay value={h.currentPrice} currency={h.quoteCurrency ?? undefined} publicQuote className="text-sm" /> : '\u2014'}
                  </div>
                </TableCell>
                <TableCell className="text-right font-medium">
                  {h.currentValueEur != null ? <CurrencyDisplay value={h.currentValueEur} className="text-sm" /> : '\u2014'}
                </TableCell>
                <TableCell className={cn('text-right', signedAmountClass(h.pnlEur))}>
                  {h.pnlEur != null ? <CurrencyDisplay value={h.pnlEur} showSign className="text-sm" /> : '\u2014'}
                </TableCell>
                <TableCell className={cn('text-right', signedAmountClass(h.pnlPercent))}>
                  {h.pnlPercent != null ? formatPercent(h.pnlPercent, { signed: true }) : '\u2014'}
                </TableCell>
                {hasActions && (
                  <TableCell className="text-right" onClick={(e) => e.stopPropagation()}>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon"
                          className="size-8 text-muted-foreground hover:text-foreground"
                          aria-label={t('common.actions')}
                        >
                          <DotsThree className="size-4" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {onEdit && !isGroupamaFund(h.ticker) && (
                          <DropdownMenuItem onSelect={() => onEdit(h)}>
                            <PencilSimple className="size-4" aria-hidden="true" />
                            {t('common.edit')}
                          </DropdownMenuItem>
                        )}
                        {onClassify && (
                          <DropdownMenuItem onSelect={() => onClassify(h)}>
                            <Tag className="size-4" aria-hidden="true" />
                            {t('analysis.classification.action')}
                          </DropdownMenuItem>
                        )}
                        {onDelete && (onEdit || onClassify) && <DropdownMenuSeparator />}
                        {onDelete && (
                          <DropdownMenuItem variant="destructive" onSelect={() => onDelete(h)}>
                            <Trash className="size-4" aria-hidden="true" />
                            {t('common.delete')}
                          </DropdownMenuItem>
                        )}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </TableCell>
                )}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  )
}
