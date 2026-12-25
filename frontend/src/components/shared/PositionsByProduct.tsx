import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Table, pixel, proportional, type TableColumn } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import type { ExchangePositionResponse } from '@/types/api'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { PriceFreshnessDot } from '@/components/shared/PriceFreshnessDot'
import { SortHeader } from '@/components/shared/SortHeader'
import { useAriaSort, useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent, formatQuantity } from '@/lib/utils'

interface PositionsByProductProps {
  positions: ExchangePositionResponse[]
}

/** Fixed order rather than the API's: spot first, then what is put to work. */
const PRODUCT_ORDER = ['SPOT', 'STAKING', 'LENDING'] as const

type PositionSortKey =
  | 'ticker' | 'principal' | 'interest' | 'quantity'
  | 'avgBuyIn' | 'price' | 'value' | 'pnl' | 'pnlPercent'

/** Module scope keeps the map identity-stable for the sort memo. */
const POSITION_COLUMNS: SortColumns<ExchangePositionResponse, PositionSortKey> = {
  ticker: { kind: 'text', value: p => p.ticker },
  principal: { kind: 'number', value: p => p.principal },
  interest: { kind: 'number', value: p => p.interest },
  quantity: { kind: 'number', value: p => p.quantity },
  avgBuyIn: { kind: 'number', value: p => p.averageBuyIn },
  price: { kind: 'number', value: p => p.currentPriceEur },
  value: { kind: 'number', value: p => p.currentValueEur },
  pnl: { kind: 'number', value: p => p.pnlEur },
  pnlPercent: { kind: 'number', value: p => p.pnlPercent },
}

/**
 * Column floors, kept low on purpose: an Astryx Table's minimum width is the largest floor scaled
 * up to the whole row of shares, so one generous floor (say 120px on a 1-share column) widens every
 * column with it and the table scrolls sideways well above the width it was planned for. A figure
 * column takes the 60px floor a column without a width has; the value on a phone, alone beside the
 * ticker, takes a fixed 120px: a six-figure amount on one line, in the phone's larger type.
 */
const FIGURE_MIN = 60
const TICKER_MIN = 72
const PHONE_VALUE = pixel(120)

const POSITION_SORT_KEYS = Object.keys(POSITION_COLUMNS) as PositionSortKey[]

/** A table row: the Astryx Table wants a record and a key, one asset per product. */
type Row = { key: string; p: ExchangePositionResponse }

/**
 * A crypto exchange account's positions, grouped by product.
 *
 * Replaces the flat holdings table for these accounts: the same asset can sit in spot *and* be
 * staked, and merging the two lines hides exactly the split the page exists to show. Yield-bearing
 * products get two extra columns — `interest` is a decomposition of the quantity held, never
 * something added to it.
 *
 * Its columns follow its width, as the flat table's do: below a wide card the quantity, and the
 * interest within it, move under the ticker, and on a phone the gain moves under the value.
 */
export function PositionsByProduct({ positions }: PositionsByProductProps) {
  const money = useMoney()
  const { t } = useTranslation()
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  // `money.quantity` masks; the number itself is formatted first, or a French reader gets "0.5".
  const quantity = (value: number) => money.quantity(formatQuantity(value))
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'
  // One sort across the three groups: they are the same table split by product, so letting each
  // carry its own criterion would make one screen answer a different question per section.
  // Sorting the flat list before grouping orders every group at once and leaves the fixed
  // SPOT/STAKING/LENDING sequence below alone -- that order is editorial, not data.
  const { rows: sortedPositions, sort, toggle } = useTableSort(positions, POSITION_COLUMNS, {
    key: 'value',
    direction: 'desc',
  })
  const ariaSort = useAriaSort<Row, PositionSortKey>(sort, POSITION_SORT_KEYS)
  const plugins = useMemo(() => ({ ariaSort }), [ariaSort])

  if (positions.length === 0) return null

  const header = (key: PositionSortKey, label: string) => (
    <SortHeader sortKey={key} sort={sort} onSort={toggle}>{label}</SortHeader>
  )
  const dash = '—'

  /** The columns of one product's table: the yield pair only where a line earns one. */
  const columnsFor = (showYield: boolean): TableColumn<Row>[] => [
    {
      key: 'ticker',
      header: header('ticker', t('holdings.ticker')),
      // A ticker is short: the figures beside it get the room.
      width: proportional(1.2, { minWidth: TICKER_MIN }),
      renderCell: ({ p }) => (
        <div className="flex min-w-0 items-center gap-3">
          <HoldingLogo logoUrl={p.logoUrl} ticker={p.ticker} />
          <div className="min-w-0">
            <Text weight="medium" className="block">{p.ticker}</Text>
            {/* The quantity, and the interest within it on a line of its own, once their columns
                are gone. */}
            {!wide && (
              <>
                <Text type="supporting" color="secondary" hasTabularNumbers className="block">{quantity(p.quantity)}</Text>
                {p.interest != null && (
                  <Text type="supporting" color="secondary" hasTabularNumbers className="block">
                    {`${t('positions.interest')} ${quantity(p.interest)}`}
                  </Text>
                )}
              </>
            )}
          </div>
        </div>
      ),
    },
    ...(showYield ? [{
      key: 'principal',
      header: header('principal', t('positions.principal')),
      align: 'end' as const,
      renderCell: ({ p }: Row) => <Text hasTabularNumbers>{p.principal != null ? quantity(p.principal) : dash}</Text>,
    }, {
      key: 'interest',
      header: header('interest', t('positions.interest')),
      align: 'end' as const,
      renderCell: ({ p }: Row) => (
        <span className={cn('tabular-nums', signedAmountClass(p.interest))}>
          {p.interest != null ? quantity(p.interest) : dash}
        </span>
      ),
    }] : []),
    ...(wide ? [{
      key: 'quantity',
      header: header('quantity', showYield ? t('positions.total') : t('holdings.quantity')),
      align: 'end' as const,
      renderCell: ({ p }: Row) => <Text hasTabularNumbers>{quantity(p.quantity)}</Text>,
    }, {
      key: 'avgBuyIn',
      header: header('avgBuyIn', t('holdings.avgBuyIn')),
      width: proportional(1.1, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: ({ p }: Row) => (
        <span className="whitespace-nowrap">{p.averageBuyIn != null ? <CurrencyDisplay value={p.averageBuyIn} publicQuote /> : dash}</span>
      ),
    }] : []),
    ...(!narrow ? [{
      key: 'price',
      header: header('price', t('holdings.assetPrice')),
      // A little wider than its neighbours for the freshness dot before the price.
      width: proportional(1.2, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: ({ p }: Row) => (p.currentPriceEur != null
        ? (
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <PriceFreshnessDot
              priceUpdatedAt={null}
              stale={p.priceStale}
              staleAsOf={p.priceStale ? p.priceAsOf : null}
            />
            <CurrencyDisplay value={p.currentPriceEur} />
          </span>
        )
        : dash),
    }] : []),
    {
      key: 'value',
      header: header('value', t('portfolio.value')),
      width: narrow ? PHONE_VALUE : proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end',
      renderCell: ({ p }) => (
        <>
          <span className="block whitespace-nowrap font-medium">
            {p.currentValueEur != null ? <CurrencyDisplay value={p.currentValueEur} /> : dash}
          </span>
          {narrow && p.pnlPercent != null && (
            <span className={cn('block text-xs tabular-nums', signedAmountClass(p.pnlPercent))}>
              <span className="sr-only">{t('holdings.pnlPercent')} </span>
              {formatPercent(p.pnlPercent, { signed: true })}
            </span>
          )}
        </>
      ),
    },
    ...(!narrow ? [{
      key: 'pnl',
      header: header('pnl', t('holdings.pnl')),
      align: 'end' as const,
      renderCell: ({ p }: Row) => (
        <span className={cn('whitespace-nowrap', signedAmountClass(p.pnlEur))}>
          {p.pnlEur != null ? <CurrencyDisplay value={p.pnlEur} showSign /> : dash}
        </span>
      ),
    }, {
      key: 'pnlPercent',
      header: header('pnlPercent', t('holdings.pnlPercent')),
      align: 'end' as const,
      renderCell: ({ p }: Row) => (
        <span className={cn('whitespace-nowrap tabular-nums', signedAmountClass(p.pnlPercent))}>
          {p.pnlPercent != null ? formatPercent(p.pnlPercent, { signed: true }) : dash}
        </span>
      ),
    }] : []),
  ]

  const groups = PRODUCT_ORDER
    .map(product => ({ product, rows: sortedPositions.filter(p => p.product === product) }))
    .filter(group => group.rows.length > 0)

  return (
    <Card padding={5}>
      <Heading level={2}>{t('accounts.holdings')}</Heading>
      <div ref={measure} className="mt-4 space-y-8">
        {groups.map(({ product, rows }) => {
          // A subtotal is only honest when every line under it is valued. Coercing an unpriced
          // line to 0 published a partial total in the same typography as a complete one: the
          // reader has no way to tell EUR 0 for "worth nothing" from EUR 0 for "we don't know",
          // and a product whose largest asset failed to price reads as a loss it never took.
          // Same rule as the value column below, which shows a dash rather than a zero.
          const subtotal = rows.some(row => row.currentValueEur == null)
            ? null
            : rows.reduce((sum, row) => sum + row.currentValueEur!, 0)
          const showYield = wide && rows.some(row => row.interest != null)

          return (
            <div key={product} className="space-y-2">
              <div className="flex items-baseline justify-between gap-4">
                <Heading level={3}>{t(`positions.products.${product}`)}</Heading>
                <Text weight="medium" hasTabularNumbers>
                  {subtotal != null ? <CurrencyDisplay value={subtotal} /> : dash}
                </Text>
              </div>

              {/* The Table reaches the card's edges by itself and pads its first and last cells
                  by the card's padding, so the tickers line up with the product's name above. */}
              <Table<Row>
                data={rows.map((p) => ({ key: `${p.product}-${p.ticker}`, p }))}
                columns={columnsFor(showYield)}
                idKey="key"
                dividers="rows"
                verticalAlign="middle"
                textOverflow="wrap"
                plugins={plugins}
              />
            </div>
          )
        })}
      </div>
    </Card>
  )
}
