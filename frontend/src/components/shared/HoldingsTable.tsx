import { useMemo, type HTMLAttributes } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Table, pixel, proportional, type TableColumn, type TablePlugin } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { PencilSimple, Tag, Trash } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import type { HoldingResponse } from '@/types/api'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { PriceFreshnessDot } from '@/components/shared/PriceFreshnessDot'
import { SortHeader } from '@/components/shared/SortHeader'
import { useAriaSort, useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent, formatQuantity } from '@/lib/utils'
import { hasUnknownFundQuantity, isGroupamaFund, shownTicker } from '@/lib/line-code'

const holdingName = (h: HoldingResponse) => h.name ?? shownTicker(h.ticker) ?? '—'

type HoldingSortKey =
  | 'name' | 'quantity' | 'avgBuyIn' | 'price' | 'value' | 'pnl' | 'pnlPercent'

/**
 * Declared at module scope so the map is one stable object: the sort memo depends on it, and a
 * literal rebuilt each render would invalidate the memo on every keystroke elsewhere on the page.
 */
const HOLDING_COLUMNS: SortColumns<HoldingResponse, HoldingSortKey> = {
  // Falls back to the ticker exactly as the cell does, so the column sorts on what is on screen.
  name: { kind: 'text', value: holdingName },
  quantity: { kind: 'number', value: h => hasUnknownFundQuantity(h.ticker, h.quantity) ? null : h.quantity },
  avgBuyIn: { kind: 'number', value: h => h.averageBuyIn },
  price: { kind: 'number', value: h => h.currentPrice },
  value: { kind: 'number', value: h => h.currentValueEur },
  pnl: { kind: 'number', value: h => h.pnlEur },
  pnlPercent: { kind: 'number', value: h => h.pnlPercent },
}

/**
 * Column floors, kept low on purpose: an Astryx Table's minimum width is the largest floor scaled
 * up to the whole row of shares, so one generous floor (say 120px on a 1-share column) widens every
 * column with it and the table scrolls sideways well above the width it was planned for. A figure
 * column takes the 60px floor a column without a width has; the value on a phone, alone beside the
 * name, takes a fixed 120px: a six-figure amount on one line, in the phone's larger type.
 */
const FIGURE_MIN = 60
const NAME_MIN = 120
const PHONE_VALUE = pixel(120)

const HOLDING_SORT_KEYS = Object.keys(HOLDING_COLUMNS) as HoldingSortKey[]

/** A table row: the Astryx Table wants a record and a key, the ticker being one per account. */
type Row = { key: string; h: HoldingResponse }

interface HoldingsTableProps {
  holdings: HoldingResponse[]
  /** Manual accounts can record the units and cost of a former Groupama fund. */
  isManual?: boolean
  /** The card's title; the holdings by default. */
  title?: string
  /** A crypto account counts in coins ("0.5 BTC"), anything else in shares. */
  countsInCoins?: boolean
  /**
   * The buy-in and price are the member's own figures, not public quotes, so privacy mode masks
   * them: a crowdfunding line's "price" is the amount the member lent.
   */
  privatePrices?: boolean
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
  isManual = false,
  title,
  countsInCoins = false,
  privatePrices = false,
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

  const data = useMemo(() => rows.map((h) => ({ key: h.ticker, h })), [rows])
  const ariaSort = useAriaSort<Row, HoldingSortKey>(sort, HOLDING_SORT_KEYS)
  const plugins = useMemo(() => ({
    ariaSort,
    row: {
      transformBodyRow: (props, { h }) => ({
        ...props,
        htmlProps: {
          ...props.htmlProps,
          ...({ 'data-ticker': h.ticker } as HTMLAttributes<HTMLTableRowElement>),
          ...(onSelect ? {
            className: 'cursor-pointer',
            // A press anywhere on the row opens the position, except on a button of its own (the
            // name, the actions menu). The menu and its phone sheet sit in a portal: their presses
            // reach the row through React without being inside it on the page.
            onClick: (event) => {
              const target = event.target as HTMLElement
              if (!event.currentTarget.contains(target) || target.closest('button')) return
              onSelect(h)
            },
          } satisfies HTMLAttributes<HTMLTableRowElement> : {}),
        },
      }),
    } satisfies TablePlugin<Row>,
  }), [ariaSort, onSelect])

  const supportsEdit = (h: HoldingResponse) => isManual || !isGroupamaFund(h.ticker)
  const hasActions = Boolean(onClassify || onDelete || (onEdit && holdings.some(supportsEdit)))
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'

  // `money.quantity` masks; the number itself is formatted first, or a French reader gets "0.5".
  const quantity = (value: number) => money.quantity(formatQuantity(value))
  const quantityOf = (h: HoldingResponse) => {
    if (hasUnknownFundQuantity(h.ticker, h.quantity)) return null
    const unit = countsInCoins ? shownTicker(h.ticker) : null
    return `${quantity(h.quantity)} ${unit ?? t('dashboard.shares')}`
  }

  const actionsFor = (h: HoldingResponse): DropdownMenuOption[] => [
    ...(onEdit && supportsEdit(h) ? [{ label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => onEdit(h) }] : []),
    ...(onClassify
      ? [{ label: t('analysis.classification.action'), icon: <Icon icon={Tag} />, onClick: () => onClassify(h) }]
      : []),
    ...(onDelete && ((onEdit && supportsEdit(h)) || onClassify) ? [{ type: 'divider' as const }] : []),
    ...(onDelete
      ? [{ label: t('common.delete'), icon: <Icon icon={Trash} />, variant: 'destructive' as const, onClick: () => onDelete(h) }]
      : []),
  ]

  const columns: TableColumn<Row>[] = [
    {
      key: 'name',
      header: <SortHeader sortKey="name" sort={sort} onSort={toggle}>{t('holdings.position')}</SortHeader>,
      // Twice a figure column: a name like "Amazon.com Inc." keeps one line beside its mark.
      width: proportional(2, { minWidth: NAME_MIN }),
      renderCell: ({ h }) => {
        const name = holdingName(h)
        // The ticker under the name, unless the name is the ticker; the quantity joins it once its
        // own column is gone. A coin's quantity carries the ticker already.
        const sub = [
          h.name != null && !(countsInCoins && !wide) ? shownTicker(h.ticker) : null,
          wide ? null : quantityOf(h),
        ].filter(Boolean)
        return (
          <div className="flex min-w-0 items-center gap-3">
            <HoldingLogo logoUrl={h.logoUrl} logoUrlDark={h.logoUrlDark} ticker={h.ticker} name={h.name} />
            <div className="min-w-0">
              {/* The name opens the position for a keyboard and a screen reader; the row around it
                  is the wider target for a pointer. */}
              {onSelect ? (
                <button
                  type="button"
                  onClick={() => onSelect(h)}
                  className="cursor-pointer break-words rounded-sm text-start font-medium hover:underline"
                >
                  {name}
                </button>
              ) : (
                <Text weight="medium" className="block break-words">{name}</Text>
              )}
              {sub.length > 0 && (
                <Text type="supporting" color="secondary" className="block break-words">{sub.join(' · ')}</Text>
              )}
            </div>
          </div>
        )
      },
    },
    ...(wide ? [{
      key: 'quantity',
      header: <SortHeader sortKey="quantity" sort={sort} onSort={toggle}>{t('holdings.quantity')}</SortHeader>,
      align: 'end' as const,
      renderCell: ({ h }: Row) => <Text hasTabularNumbers>{hasUnknownFundQuantity(h.ticker, h.quantity) ? '—' : quantity(h.quantity)}</Text>,
    }, {
      key: 'avgBuyIn',
      header: <SortHeader sortKey="avgBuyIn" sort={sort} onSort={toggle}>{t('holdings.avgBuyIn')}</SortHeader>,
      width: proportional(1.1, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: ({ h }: Row) => (
        <span className="whitespace-nowrap">{h.averageBuyIn != null ? <CurrencyDisplay value={h.averageBuyIn} publicQuote={!privatePrices && !isGroupamaFund(h.ticker)} /> : '—'}</span>
      ),
    }] : []),
    ...(!narrow ? [{
      key: 'price',
      header: <SortHeader sortKey="price" sort={sort} onSort={toggle}>{t('holdings.assetPrice')}</SortHeader>,
      // A little wider than its neighbours for the freshness dot before the price.
      width: proportional(1.2, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: ({ h }: Row) => (
        <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
          <PriceFreshnessDot priceUpdatedAt={h.priceUpdatedAt} staleAsOf={h.priceStale ? h.priceAsOf : null} />
          {h.currentPrice != null
            ? <CurrencyDisplay value={h.currentPrice} currency={h.quoteCurrency ?? undefined} publicQuote={!privatePrices && !isGroupamaFund(h.ticker)} />
            : '—'}
        </span>
      ),
    }] : []),
    {
      key: 'value',
      header: <SortHeader sortKey="value" sort={sort} onSort={toggle}>{t('portfolio.value')}</SortHeader>,
      width: narrow ? PHONE_VALUE : proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end',
      renderCell: ({ h }) => (
        <>
          <span className="block whitespace-nowrap font-medium">
            {h.currentValueEur != null ? <CurrencyDisplay value={h.currentValueEur} /> : '—'}
          </span>
          {/* On a phone the gain sits under the value, as on the Accounts page's positions: its
              own two columns would leave the name no room. */}
          {narrow && h.pnlPercent != null && (
            <span className={cn('block text-xs tabular-nums', signedAmountClass(h.pnlPercent))}>
              <span className="sr-only">{t('holdings.pnlPercent')} </span>
              {formatPercent(h.pnlPercent, { signed: true })}
            </span>
          )}
        </>
      ),
    },
    ...(!narrow ? [{
      key: 'pnl',
      header: <SortHeader sortKey="pnl" sort={sort} onSort={toggle}>{t('holdings.pnl')}</SortHeader>,
      align: 'end' as const,
      renderCell: ({ h }: Row) => (
        <span className={cn('whitespace-nowrap', signedAmountClass(h.pnlEur))}>
          {h.pnlEur != null ? <CurrencyDisplay value={h.pnlEur} showSign /> : '—'}
        </span>
      ),
    }, {
      key: 'pnlPercent',
      header: <SortHeader sortKey="pnlPercent" sort={sort} onSort={toggle}>{t('holdings.pnlPercent')}</SortHeader>,
      align: 'end' as const,
      renderCell: ({ h }: Row) => (
        <span className={cn('whitespace-nowrap tabular-nums', signedAmountClass(h.pnlPercent))}>
          {h.pnlPercent != null ? formatPercent(h.pnlPercent, { signed: true }) : '—'}
        </span>
      ),
    }] : []),
    ...(hasActions ? [{
      key: 'actions',
      header: <span className="sr-only">{t('common.actions')}</span>,
      width: pixel(56),
      align: 'end' as const,
      renderCell: ({ h }: Row) => {
        const items = actionsFor(h)
        return items.length > 0
          ? <MoreMenu label={t('common.actions')} size="sm" items={items} alignment="end" presentation="adaptive" />
          : null
      },
    }] : []),
  ]

  if (holdings.length === 0) return null

  return (
    <Card padding={5}>
      <Heading level={2}>{title ?? t('accounts.holdings')}</Heading>
      {/* The Table reaches the card's edges by itself and pads its first and last cells by the
          card's padding, so the names line up with the heading above. */}
      <div ref={measure} className="mt-3">
        <Table<Row>
          data={data}
          columns={columns}
          idKey="key"
          dividers="rows"
          hasHover={onSelect != null}
          verticalAlign="middle"
          textOverflow="wrap"
          plugins={plugins}
        />
      </div>
    </Card>
  )
}
