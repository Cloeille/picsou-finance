import { useMemo, type HTMLAttributes } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Table, pixel, type TableColumn, type TablePlugin } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { SortHeader } from '@/components/shared/SortHeader'
import { useAriaSort, useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { useWidthTier } from '@/hooks/use-width-tier'
import { signedAmountClass } from '@/lib/money'
import { cn } from '@/lib/utils'
import type { CrowdfundingLoan } from '@/types/api'
import { loanRate } from './loan-display'

type FinishedSortKey = 'name' | 'rate' | 'invested' | 'repaid' | 'interest' | 'realized'

/** What a finished loan made: negative when it gave back less than was put in. */
const realized = (loan: CrowdfundingLoan) => loan.realizedEur ?? null

const FINISHED_COLUMNS: SortColumns<CrowdfundingLoan, FinishedSortKey> = {
  name: { kind: 'text', value: l => l.name },
  rate: { kind: 'number', value: l => l.ratePercent ?? null },
  invested: { kind: 'number', value: l => l.investedEur },
  repaid: { kind: 'number', value: l => l.capitalRepaidEur },
  interest: { kind: 'number', value: l => l.interestEur },
  realized: { kind: 'number', value: l => l.realizedEur ?? null },
}

const FINISHED_SORT_KEYS = Object.keys(FINISHED_COLUMNS) as FinishedSortKey[]

/** A table row: the Astryx Table wants a record and a key. */
type Row = { key: string; loan: CrowdfundingLoan }

interface FinishedLoansCardProps {
  /** The repaid loans only. */
  loans: CrowdfundingLoan[]
  /** Set when no card above already says the figures are gross. */
  showGrossNote?: boolean
  onSelect: (loanId: number) => void
}

/**
 * The repaid loans and what they made in total, the counterpart of realized gains on securities:
 * once a loan is repaid it leaves the positions, and its result would vanish with it. Renders
 * nothing until a loan is finished.
 */
export function FinishedLoansCard({ loans, showGrossNote = false, onSelect }: FinishedLoansCardProps) {
  const { t } = useTranslation()
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'
  const { rows, sort, toggle } = useTableSort(loans, FINISHED_COLUMNS, { key: 'realized', direction: 'desc' })
  const tableRows = useMemo(() => rows.map(loan => ({ key: `loan-${loan.id}`, loan })), [rows])
  const ariaSort = useAriaSort<Row, FinishedSortKey>(sort, FINISHED_SORT_KEYS)
  const plugins = useMemo(() => ({
    ariaSort,
    row: {
      // A press anywhere on a loan's row opens its sheet, except on a button of its own (the name).
      transformBodyRow: (props, row) => {
        const loanId = row.loan.id
        return loanId == null ? props : {
          ...props,
          htmlProps: {
            ...props.htmlProps,
            className: 'cursor-pointer',
            onClick: (event) => {
              const target = event.target as HTMLElement
              if (!event.currentTarget.contains(target) || target.closest('button')) return
              onSelect(loanId)
            },
          } satisfies HTMLAttributes<HTMLTableRowElement>,
        }
      },
    } satisfies TablePlugin<Row>,
  }), [ariaSort, onSelect])

  if (loans.length === 0) return null

  // A loan the platform gave no realized amount for is unknown, not 0: then so is the total, never
  // a partial sum shown as what the loans made.
  const results = loans.map(realized)
  // To the cent before its sign: a float residue of a sum that is 0 (0.3 − 0.1 − 0.2) is never a loss.
  const total = results.every(value => value != null)
    ? Math.round(results.reduce<number>((sum, value) => sum + value!, 0) * 100) / 100 || 0
    : null
  const header = (key: FinishedSortKey, label: string) => <SortHeader sortKey={key} sort={sort} onSort={toggle}>{label}</SortHeader>
  const amount = (value: number) => <span className="whitespace-nowrap"><CurrencyDisplay value={value} /></span>

  // As realized gains: what it made is the figure the reader ranks them by. Beside a sidebar the
  // capital repaid and the interest go; on a phone the rate moves under the name too.
  const columns: TableColumn<Row>[] = [
    {
      key: 'name',
      header: header('name', t('crowdfunding.project')),
      renderCell: ({ loan }) => (
        <>
{onSelect ? (
                <button
                  type="button"
                  onClick={() => onSelect(loan.id)}
                  className="cursor-pointer break-words rounded-sm text-start font-medium hover:underline"
                >
                  {loan.name}
                </button>
              ) : (
                <Text weight="medium" className="block break-words">{loan.name}</Text>
              )}
          {narrow && <Text type="supporting" color="secondary" className="block tabular-nums">{loanRate(loan)}</Text>}
        </>
      ),
    },
    ...(!narrow ? [{
      key: 'rate',
      header: header('rate', t('crowdfunding.rate')),
      align: 'end' as const,
      renderCell: ({ loan }: Row) => <Text hasTabularNumbers>{loanRate(loan)}</Text>,
    }, {
      key: 'invested',
      header: header('invested', t('crowdfunding.invested')),
      align: 'end' as const,
      renderCell: ({ loan }: Row) => amount(loan.investedEur),
    }] : []),
    ...(wide ? [{
      key: 'repaid',
      header: header('repaid', t('crowdfunding.capitalRepaid')),
      align: 'end' as const,
      renderCell: ({ loan }: Row) => amount(loan.capitalRepaidEur),
    }, {
      key: 'interest',
      header: header('interest', t('crowdfunding.interest')),
      align: 'end' as const,
      renderCell: ({ loan }: Row) => amount(loan.interestEur),
    }] : []),
    {
      key: 'realized',
      header: header('realized', t('crowdfunding.finished.realized')),
      width: narrow ? pixel(120) : undefined,
      align: 'end',
      renderCell: ({ loan }) => loan.realizedEur != null
        ? <span className={cn('whitespace-nowrap', signedAmountClass(loan.realizedEur))}><CurrencyDisplay value={loan.realizedEur} showSign /></span>
        : '\u2014',
    },
  ]

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
        <div>
          <Heading level={2}>{t('crowdfunding.finished.title')}</Heading>
          {showGrossNote && (
            <Text type="supporting" color="secondary" className="mt-1 block">{t('crowdfunding.grossNote')}</Text>
          )}
        </div>
        <div
          className={cn('flex items-center gap-1.5 font-medium tabular-nums', total != null && signedAmountClass(total))}
          data-testid="finished-total"
        >
          <span className="sr-only">{t('crowdfunding.finished.total')}</span>
          {total == null ? '\u2014' : (
            <>
              {total > 0 && <TrendUp className="size-4" aria-hidden />}
              {total < 0 && <TrendDown className="size-4" aria-hidden />}
              <CurrencyDisplay value={total} showSign />
            </>
          )}
        </div>
      </div>
      <div ref={measure} className="mt-3">
        <Table<Row>
          data={tableRows}
          columns={columns}
          idKey="key"
          dividers="rows"
          hasHover
          verticalAlign="middle"
          textOverflow="wrap"
          plugins={plugins}
        />
      </div>
    </Card>
  )
}
