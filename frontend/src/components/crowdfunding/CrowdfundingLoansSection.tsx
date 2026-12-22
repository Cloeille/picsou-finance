import { useMemo, useState, type HTMLAttributes } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Table, pixel, proportional, type TableColumn, type TablePlugin } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { Plus } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { SortHeader } from '@/components/shared/SortHeader'
import { useManualLoanMutations } from '@/features/accounts/hooks'
import { useAriaSort, useTableSort, type SortColumns } from '@/hooks/use-table-sort'
import { useWidthTier } from '@/hooks/use-width-tier'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent, localeFromLanguage, toDate } from '@/lib/utils'
import type { CrowdfundingLoan } from '@/types/api'
import { FinishedLoansCard } from './FinishedLoansCard'
import { LoanSheet } from './LoanSheet'
import { ManualLoanDialog } from './ManualLoanDialog'
import { UpcomingInstalmentsCard } from './UpcomingInstalmentsCard'
import { LOAN_STATE_KEY, isPosition, loanLogoUrl, loanRate, loanState, platformName, type LoanState } from './loan-display'
import { providerLogoUrl } from '@/lib/provider-logos'

/** A subscription line is the platform's own: La Première Brique, the only one writing them. */
const COLLECTING_PLATFORM = 'La Première Brique'
const COLLECTING_LOGO = providerLogoUrl(COLLECTING_PLATFORM)

type LoanSortKey =
  | 'name' | 'status' | 'rate' | 'invested' | 'repaid' | 'remaining' | 'interest' | 'gain' | 'gainPercent'

/** A subscription still in collection: no loan yet, only the amount put in (its line's value). */
export interface CollectingLine {
  ticker: string
  name: string
  valueEur: number
}

/** One row of the positions table: a running loan, or a subscription in collection with dashes. */
type PositionRow = {
  key: string
  loan?: CrowdfundingLoan
  name: string
  state: LoanState
  invested: number
  rate: number | null
  repaid: number | null
  remaining: number | null
  interest: number | null
  gain: number | null
  gainPercent: number | null
}

function loanRow(loan: CrowdfundingLoan): PositionRow {
  return {
    key: `loan-${loan.id}`, loan, name: loan.name, state: loanState(loan), invested: loan.investedEur,
    rate: loan.ratePercent ?? null, repaid: loan.capitalRepaidEur, remaining: loan.remainingEur,
    interest: loan.interestEur, gain: loan.gainEur, gainPercent: loan.gainPercent ?? null,
  }
}

function collectingRow(line: CollectingLine): PositionRow {
  return {
    key: `line-${line.ticker}`, name: line.name, state: 'COLLECTING', invested: line.valueEur,
    rate: null, repaid: null, remaining: null, interest: null, gain: null, gainPercent: null,
  }
}

/** The order the states read in, for the status column's sort. */
const STATE_ORDER: Record<LoanState, number> = { LATE: 0, ONGOING: 1, COLLECTING: 2, FINISHED: 3 }

/** Module scope keeps the map identity-stable for the sort memo. */
const POSITION_COLUMNS: SortColumns<PositionRow, LoanSortKey> = {
  name: { kind: 'text', value: r => r.name },
  status: { kind: 'number', value: r => STATE_ORDER[r.state] },
  rate: { kind: 'number', value: r => r.rate },
  invested: { kind: 'number', value: r => r.invested },
  repaid: { kind: 'number', value: r => r.repaid },
  remaining: { kind: 'number', value: r => r.remaining },
  interest: { kind: 'number', value: r => r.interest },
  gain: { kind: 'number', value: r => r.gain },
  gainPercent: { kind: 'number', value: r => r.gainPercent },
}

const POSITION_SORT_KEYS = Object.keys(POSITION_COLUMNS) as LoanSortKey[]

/** Floors as the holdings table's: low, or one wide floor widens every column with it. */
const FIGURE_MIN = 60
const NAME_MIN = 120

interface CrowdfundingLoansSectionProps {
  accountId: number
  /** Every loan of the account, running and finished. */
  loans: CrowdfundingLoan[]
  /** The account's subscriptions still in collection, shown among the positions. */
  collecting?: CollectingLine[]
  /** The tickers of the account's lines, upper-cased; undefined until they are read. */
  lineTickers?: ReadonlySet<string>
  /** The account takes loans entered by hand: no connector imports into it. */
  canRecord?: boolean
  /** The account's platform, named on the loans entered by hand. */
  platform?: string | null
}


/**
 * A crowdfunding account's loans, in place of the generic holdings table: a loan has no price
 * and no quantity, and its gain is the interest it paid, which a cost-against-value line reads
 * as zero. Running loans come first, the repaid ones in their own card with what they made.
 */
export function CrowdfundingLoansSection({ accountId, loans, collecting = [], lineTickers, canRecord = false, platform }: CrowdfundingLoansSectionProps) {
  const { t } = useTranslation()
  const [selected, setSelected] = useState<number | null>(null)
  const [sheetOpen, setSheetOpen] = useState(false)
  const [adding, setAdding] = useState(false)
  const { create } = useManualLoanMutations(accountId)
  if (loans.length === 0 && !canRecord) return null
  const select = (loanId: number) => {
    setSelected(loanId)
    setSheetOpen(true)
  }
  // A running loan is a position when the account holds its line: the lines make the value.
  const running = loans.filter(loan => isPosition(loan, lineTickers))
  const finished = loans.filter(loan => loan.repaid)
  const onAdd = canRecord ? () => setAdding(true) : undefined
  return (
    <>
      {running.length + collecting.length > 0 ? (
        <RunningLoansCard rows={[...running.map(loanRow), ...collecting.map(collectingRow)]} onSelect={select} onAdd={onAdd} platform={platform} />
      ) : canRecord && (
        // Nothing running yet: the place to record the first loan, or the next one.
        <Card padding={5}>
          <div className="flex flex-col items-start gap-3">
            <Heading level={2}>{t('crowdfunding.positions.title')}</Heading>
            <Text type="supporting" color="secondary">{t('crowdfunding.manual.emptyHint')}</Text>
            <Button label={t('crowdfunding.manual.add')} variant="primary" icon={<Icon icon={Plus} />} onClick={() => setAdding(true)} />
          </div>
        </Card>
      )}
      {running.length > 0 && <UpcomingInstalmentsCard accountId={accountId} loans={running} onSelectLoan={select} platform={platform} />}
      {/* Every figure is gross: the note is written once, on the first card shown. */}
      <FinishedLoansCard loans={finished} showGrossNote={running.length + collecting.length === 0} onSelect={select} />
      <LoanSheet accountId={accountId} loanId={selected} open={sheetOpen} onClose={() => setSheetOpen(false)} platform={platform} canRecord={canRecord} />
      {canRecord && (
        <ManualLoanDialog
          open={adding}
          onOpenChange={setAdding}
          onSubmit={(data) => create.mutateAsync(data)}
          loading={create.isPending}
        />
      )}
    </>
  )
}

function RunningLoansCard({ rows: positions, onSelect, onAdd, platform }: { rows: PositionRow[]; onSelect: (loanId: number) => void; onAdd?: () => void; platform?: string | null }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const dayMonth = (iso: string) => toDate(iso).toLocaleDateString(locale, { day: '2-digit', month: '2-digit' })
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const wide = tier === 'wide'
  const narrow = tier === 'narrow'
  // The capital still out is what the account is worth, so the biggest exposure comes first.
  const { rows, sort, toggle } = useTableSort(positions, POSITION_COLUMNS, { key: 'remaining', direction: 'desc' })
  const ariaSort = useAriaSort<PositionRow, LoanSortKey>(sort, POSITION_SORT_KEYS)
  const plugins = useMemo(() => ({
    ariaSort,
    row: {
      // A press anywhere on a loan's row opens its sheet, except on a button of its own (the name).
      transformBodyRow: (props, row) => {
        const loanId = row.loan?.id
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
    } satisfies TablePlugin<PositionRow>,
  }), [ariaSort, onSelect])
  const lateCount = positions.filter(row => row.state === 'LATE').length
  const amount = (value: number | null) =>
    value != null ? <span className="whitespace-nowrap"><CurrencyDisplay value={value} /></span> : '\u2014'
  const header = (key: LoanSortKey, label: string) => <SortHeader sortKey={key} sort={sort} onSort={toggle}>{label}</SortHeader>
  // Late is the state itself, flagged as the late badges are.
  const stateOf = (row: PositionRow) => row.state === 'LATE'
    ? <Badge variant="error" label={t(LOAN_STATE_KEY.LATE)} />
    : <Text>{t(LOAN_STATE_KEY[row.state])}</Text>
  const gainOf = (row: PositionRow) => row.gain != null
    ? <span className={cn('whitespace-nowrap', signedAmountClass(row.gain))}><CurrencyDisplay value={row.gain} showSign /></span>
    : '\u2014'
  const percentOf = (row: PositionRow) => row.gainPercent != null
    ? <span className={cn('whitespace-nowrap tabular-nums', signedAmountClass(row.gainPercent))}>{formatPercent(row.gainPercent, { signed: true })}</span>
    : '\u2014'

  // Wide, every column. Beside a sidebar or on a tablet, what was invested, repaid and received
  // goes (the gain says what it made); on a phone, the state and the rate move under the name and
  // the gain under what is still owed, as the holdings table does with its value.
  const columns: TableColumn<PositionRow>[] = [
    {
      key: 'name',
      header: header('name', t('crowdfunding.project')),
      width: proportional(2, { minWidth: NAME_MIN }),
      renderCell: row => {
        const loan = row.loan
        const sub = [
          loan?.stale ? t('crowdfunding.staleSince', { date: dayMonth(loan.lastSyncedAt) }) : null,
          narrow && loan ? loanRate(loan) : null,
        ].filter(Boolean)
        return (
          <div className="flex min-w-0 items-center gap-3">
            <HoldingLogo
              logoUrl={loan ? loanLogoUrl(loan) : COLLECTING_LOGO}
              ticker={loan ? platformName(loan, platform) : COLLECTING_PLATFORM}
              name={row.name}
            />
            <div className="min-w-0">
              {loan ? (
                <button
                  type="button"
                  onClick={() => onSelect(loan.id)}
                  className="cursor-pointer break-words rounded-sm text-start font-medium hover:underline"
                >
                  {row.name}
                </button>
              ) : (
                <Text weight="medium" className="block break-words">{row.name}</Text>
              )}
              {narrow && <span className="mt-0.5 block">{stateOf(row)}</span>}
              {/* Never left out: its details are older than the last import, its line is current. */}
              {sub.length > 0 && <Text type="supporting" color="secondary" className="block tabular-nums">{sub.join(' · ')}</Text>}
            </div>
          </div>
        )
      },
    },
    ...(!narrow ? [{
      key: 'status',
      header: header('status', t('crowdfunding.status')),
      renderCell: (row: PositionRow) => stateOf(row),
    }, {
      key: 'rate',
      header: header('rate', t('crowdfunding.rate')),
      align: 'end' as const,
      renderCell: (row: PositionRow) => <Text hasTabularNumbers>{row.loan ? loanRate(row.loan) : '\u2014'}</Text>,
    }] : []),
    ...(wide ? [{
      key: 'invested',
      header: header('invested', t('crowdfunding.invested')),
      width: proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: (row: PositionRow) => amount(row.invested),
    }, {
      key: 'repaid',
      header: header('repaid', t('crowdfunding.capitalRepaid')),
      width: proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: (row: PositionRow) => amount(row.repaid),
    }] : []),
    {
      key: 'remaining',
      header: header('remaining', t('crowdfunding.remaining')),
      width: narrow ? pixel(120) : proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end',
      renderCell: row => (
        <>
          <span className="block font-medium">{amount(row.remaining)}</span>
          {narrow && row.gain != null && (
            <span className="block text-xs">
              <span className="sr-only">{t('crowdfunding.gain')} </span>
              {gainOf(row)}
            </span>
          )}
        </>
      ),
    },
    ...(wide ? [{
      key: 'interest',
      header: header('interest', t('crowdfunding.interest')),
      width: proportional(1, { minWidth: FIGURE_MIN }),
      align: 'end' as const,
      renderCell: (row: PositionRow) => amount(row.interest),
    }] : []),
    ...(!narrow ? [{
      key: 'gain',
      header: header('gain', t('crowdfunding.gain')),
      align: 'end' as const,
      renderCell: (row: PositionRow) => gainOf(row),
    }, {
      key: 'gainPercent',
      header: header('gainPercent', t('crowdfunding.gainPercent')),
      align: 'end' as const,
      renderCell: (row: PositionRow) => percentOf(row),
    }] : []),
  ]

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
        <div>
          <Heading level={2}>{t('crowdfunding.positions.title')}</Heading>
          <Text type="supporting" color="secondary" className="mt-1 block">{t('crowdfunding.grossNote')}</Text>
        </div>
        <div className="flex items-center gap-2">
          {lateCount > 0 && <Badge variant="error" label={t('crowdfunding.lateCount', { count: lateCount })} />}
          {onAdd && (
            // "Add" beside the title says enough; the accessible name says what is added.
            <Button label={t('crowdfunding.manual.add')} variant="primary" size="sm" icon={<Icon icon={Plus} />} onClick={onAdd}>
              {t('common.add')}
            </Button>
          )}
        </div>
      </div>
      {/* The Table reaches the card's edges by itself and pads its first and last cells by the
          card's padding, so the names line up with the heading above. */}
      <div ref={measure} className="mt-3">
        <Table<PositionRow>
          data={rows}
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
