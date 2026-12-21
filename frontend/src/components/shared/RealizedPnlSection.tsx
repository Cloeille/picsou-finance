import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Table, pixel, proportional, type TableColumn } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { SortHeader } from '@/components/shared/SortHeader'
import { useAriaSort, useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { signedAmountClass } from '@/lib/money'
import { cn, formatQuantity, localeFromLanguage, toDate } from '@/lib/utils'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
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

const REALIZED_SORT_KEYS = Object.keys(REALIZED_COLUMNS) as RealizedSortKey[]

/** A table row: the Astryx Table wants a record and a key, and a ticker can sell twice a day. */
type Row = { key: string; lot: RealizedLot }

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
  const tableRows = useMemo(() => rows.map((lot, i) => ({ key: `${lot.ticker}-${lot.date}-${i}`, lot })), [rows])
  const ariaSort = useAriaSort<Row, RealizedSortKey>(sort, REALIZED_SORT_KEYS)
  const plugins = useMemo(() => ({ ariaSort }), [ariaSort])

  // Defensive: demo mode returns {} for unhandled endpoints, so guard `lots` too.
  if (!data || !data.lots || data.lots.length === 0) return null

  const { currency, realizedTotal } = data

  const formatDate = (iso: string) => {
    const d = toDate(iso)
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(locale)
  }

  const header = (key: RealizedSortKey, label: string) => (
    <SortHeader sortKey={key} sort={sort} onSort={toggle}>{label}</SortHeader>
  )
  const columns: TableColumn<Row>[] = [
    {
      key: 'name',
      header: header('name', t('holdings.position')),
      width: proportional(2, { minWidth: 140 }),
      renderCell: ({ lot }) => {
        // The ticker under the name, unless the name is the ticker; the date joins it on a phone.
        const sub = [lot.name != null ? lot.ticker : null, narrow ? formatDate(lot.date) : null].filter(Boolean)
        return (
          <>
            <Text weight="medium" className="block break-words">{lot.name ?? lot.ticker}</Text>
            {sub.length > 0 && <Text type="supporting" color="secondary" className="block">{sub.join(' · ')}</Text>}
          </>
        )
      },
    },
    ...(!narrow ? [{
      key: 'date',
      header: header('date', t('accounts.transactionDate')),
      renderCell: ({ lot }: Row) => <Text hasTabularNumbers className="whitespace-nowrap">{formatDate(lot.date)}</Text>,
    }] : []),
    ...(wide ? [{
      key: 'quantity',
      header: header('quantity', t('realized.qtySold')),
      align: 'end' as const,
      renderCell: ({ lot }: Row) => <Text hasTabularNumbers>{money.quantity(formatQuantity(lot.quantity, locale))}</Text>,
    }, {
      key: 'avgCost',
      header: header('avgCost', t('realized.avgCost')),
      align: 'end' as const,
      renderCell: ({ lot }: Row) => (
        <span className="whitespace-nowrap"><CurrencyDisplay value={lot.avgCost} currency={currency} publicQuote /></span>
      ),
    }] : []),
    ...(!narrow ? [{
      key: 'proceeds',
      header: header('proceeds', t('realized.proceeds')),
      align: 'end' as const,
      renderCell: ({ lot }: Row) => (
        <span className="whitespace-nowrap"><CurrencyDisplay value={lot.proceeds} currency={currency} /></span>
      ),
    }] : []),
    {
      key: 'realized',
      header: header('realized', t('realized.realizedGains')),
      // Alone beside the name on a phone: a fixed width holds a four-figure gain on one line in the
      // phone's larger type. Elsewhere it shares the row like the other figures.
      width: narrow ? pixel(120) : undefined,
      align: 'end',
      renderCell: ({ lot }) => (
        <span className={cn('whitespace-nowrap', signedAmountClass(lot.realized))}>
          <CurrencyDisplay value={lot.realized} currency={currency} showSign />
        </span>
      ),
    },
  ]

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <Heading level={2}>{t('realized.title')}</Heading>
        <div className={cn('flex items-center gap-1.5 font-medium tabular-nums', signedAmountClass(realizedTotal))}>
          {realizedTotal >= 0 ? <TrendUp className="size-4" aria-hidden /> : <TrendDown className="size-4" aria-hidden />}
          <CurrencyDisplay value={realizedTotal} currency={currency} showSign />
        </div>
      </div>
      {/* The Table reaches the card's edges by itself and pads its first and last cells by the
          card's padding, so the names line up with the heading above. */}
      <div ref={measure} className="mt-3">
        <Table<Row>
          data={tableRows}
          columns={columns}
          idKey="key"
          dividers="rows"
          verticalAlign="middle"
          textOverflow="wrap"
          plugins={plugins}
        />
      </div>
    </Card>
  )
}
