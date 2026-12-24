import { memo, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { DateRangeInput } from '@astryxdesign/core/DateRangeInput'
import { Icon } from '@astryxdesign/core/Icon'
import type { ISODateString } from '@astryxdesign/core/utils'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import {
  Table,
  pixel,
  proportional,
  useTableSelection,
  useTableSelectionState,
  type TableColumn,
} from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Funnel, MagnifyingGlass, Receipt } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { TransactionDetailSheet } from '@/components/shared/TransactionDetailSheet'
import { AssignRepaymentDialog } from '@/components/peer-loan/AssignRepaymentDialog'
import { CreatePeerLoanDialog } from '@/components/peer-loan/CreatePeerLoanDialog'
import { useAccounts } from '@/features/accounts/hooks'
import { useBudgetSettings, useCategories, useMerchantLogoUrl, useTransactions } from '@/features/budget/hooks'
import {
  useAssignPeerLoanRepayment,
  useCreatePeerLoanFromTransaction,
  useOpenPeerLoans,
} from '@/features/peer-loans/hooks'
import { useWidthTier } from '@/hooks/use-width-tier'
import { CASH_ACCOUNT_TYPES, isEuroTransaction } from '@/lib/constants'
import { cn, localeFromLanguage } from '@/lib/utils'
import { resolveLocale } from '@/i18n/locales'
import type { Transaction } from '@/types/api'
import { useBudgetPeriod } from './BudgetPeriodContext'
import { CategoryPicker } from './CategoryPicker'
import { PeriodNavigator } from './PeriodNavigator'
import { categoryNameOf, categoryOptions, currencyTotals, matchesSearch, operationLabel, shortDay } from './operations'
import { useFileOperations } from './useFileOperations'
import { cycleRange, pad2, yearRange } from './period-navigator-helpers'

/**
 * The Budget's Operations tab: every operation of a period, across accounts, as a dense table.
 *
 * The period is the one the This month tab shows (the shared anchor and the member's pay cycle),
 * so the two tabs agree; Year and chosen dates are the other ways to look. The search, the account
 * and the category sit on one line (on a phone the account and the category wait in a sheet behind
 * a Filters button); what the rows shown add up to sits over them, and becomes the
 * total of the rows ticked. A row's category is changed in its own cell, with "Undo" in the
 * notification. Below 36rem the table is a list whose rows open the detail sheet.
 */

type PeriodKind = 'CYCLE' | 'YTD' | 'DATES'

/** One table row. A type alias, not the `Transaction` interface: the Table wants an index signature. */
type Row = { key: string; tx: Transaction }

/**
 * Rows drawn at once. A year can hold a thousand operations, each with its category control, and
 * the Table cannot window rows whose cells are rendered by the caller; the totals still cover all.
 */
const PAGE = 200

/** The nearest ancestor that scrolls: the app's content area, which a sticky line sticks to. */
function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let node = el.parentElement; node; node = node.parentElement) {
    if (/(auto|scroll)/.test(getComputedStyle(node).overflowY)) return node
  }
  return null
}

/**
 * Whether a sticky line has left its place, read from a marker where it rests: the line draws a
 * rule under itself only then, over the rows that pass beneath it.
 */
function useStuck(active: boolean) {
  const marker = useRef<HTMLDivElement>(null)
  const [stuck, setStuck] = useState(false)
  useEffect(() => {
    const el = marker.current
    if (!active || !el || typeof IntersectionObserver === 'undefined') return
    const observer = new IntersectionObserver(
      ([entry]) => setStuck(!entry.isIntersecting && entry.boundingClientRect.top < (entry.rootBounds?.top ?? 0)),
      { root: scrollParent(el) },
    )
    observer.observe(el)
    return () => observer.disconnect()
  }, [active])
  return [marker, active && stuck] as const
}

function todayIso(): string {
  const d = new Date()
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`
}

export function OperationsTab({ leading }: { leading?: ReactNode }) {
  const { t, i18n } = useTranslation()
  const navigate = useNavigate()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const { anchor, setAnchor } = useBudgetPeriod()
  const settings = useBudgetSettings()

  const [kind, setKind] = useState<PeriodKind>('CYCLE')
  const [dates, setDates] = useState<{ from: string; to: string }>({ from: '', to: '' })
  const [search, setSearch] = useState('')
  const needle = useDeferredValue(search).trim().toLocaleLowerCase(locale)
  const [accountId, setAccountId] = useState<number | undefined>()
  const [categoryId, setCategoryId] = useState<number | undefined>()

  // The cycle needs the member's start day; a failed settings read falls back to the calendar
  // month rather than leaving the tab empty.
  const startDay = settings.data?.cycleStartDay ?? (settings.isError ? 1 : undefined)
  const at = anchor ?? todayIso()
  const range = kind === 'DATES'
    ? dates
    : kind === 'YTD'
      ? yearRange(at)
      : startDay != null ? cycleRange(at, startDay) : { from: '', to: '' }

  const { data: accounts } = useAccounts()
  const { data: categories } = useCategories()
  const query = useTransactions({ from: range.from, to: range.to, accountId, categoryId })
  // `mutateAsync` alone: it keeps its identity while the mutation object changes with every state,
  // which would redraw every memoized cell on each request.
  const logoUrlFor = useMerchantLogoUrl()

  const shown = useMemo(
    () => (query.data ?? []).filter((tx) => matchesSearch(tx, needle, t, locale)),
    [query.data, needle, t, locale],
  )

  // The page of rows drawn and the ticked rows belong to one view: any change of period, filter or
  // search starts both again ("adjust state during render", no effect).
  const view = `${range.from}|${range.to}|${accountId ?? ''}|${categoryId ?? ''}|${needle}`
  const [lastView, setLastView] = useState(view)
  const [limit, setLimit] = useState(PAGE)
  const [selectedKeys, setSelectedKeys] = useState<Set<string>>(() => new Set())
  if (view !== lastView) {
    setLastView(view)
    setLimit(PAGE)
    setSelectedKeys(new Set())
  }

  const rows = useMemo<Row[]>(
    () => shown.slice(0, limit).map((tx) => ({ key: String(tx.id), tx })),
    [shown, limit],
  )

  const [detail, setDetail] = useState<Transaction | null>(null)
  const [peerLoanTx, setPeerLoanTx] = useState<Transaction | null>(null)
  const [repaymentTx, setRepaymentTx] = useState<Transaction | null>(null)
  const createPeerLoan = useCreatePeerLoanFromTransaction()
  const assignRepayment = useAssignPeerLoanRepayment()
  const openLoans = useOpenPeerLoans()
  const isCash = useCallback(
    (tx: Transaction) => !!accounts?.find((a) => a.id === tx.accountId && CASH_ACCOUNT_TYPES.includes(a.type)),
    [accounts],
  )

  const options = useMemo(() => categoryOptions(categories, t), [categories, t])

  const clearTicks = useCallback(() => setSelectedKeys(new Set()), [])
  const { fileById } = useFileOperations(categories, clearTicks)

  // Stable, so the memoized cells skip a redraw when only the ticked rows change.
  const fileOne = useCallback((tx: Transaction, id: string) => fileById([tx], id), [fileById])

  const { selectionConfig, selectionState } = useTableSelectionState<Row>({
    data: rows,
    idKey: 'key',
    selectedKeys,
    setSelectedKeys,
  })
  const selection = useTableSelection<Row>({
    ...selectionConfig,
    getRowLabel: (row) => operationLabel(row.tx, t),
  })
  const plugins = useMemo(() => ({
    selection: {
      ...selection,
      // Astryx sizes its tick column (36px) for no padding of its own, but as the first column in
      // a card it takes the card's 20px: the tick then spilled 6px past the line the card's text
      // starts on. 48px holds that padding, the 20px tick and the 8px every cell keeps at its end.
      transformColumns: (columns: TableColumn<Row>[]) => {
        const [ticks, ...rest] = selection.transformColumns?.(columns) ?? columns
        return [{ ...ticks, width: pixel(48) }, ...rest]
      },
    },
  }), [selection])

  const [measure, tier] = useWidthTier<HTMLDivElement>()
  // The filters measure the tab itself: the card above is not drawn until the rows have loaded.
  const [measureTab, tabTier] = useWidthTier<HTMLDivElement>()
  const [filtersOpen, setFiltersOpen] = useState(false)
  const activeFilters = (accountId != null ? 1 : 0) + (categoryId != null ? 1 : 0)
  // The bulk line sticks while ticking rows far down a long list; the phone list has no ticks.
  const ticking = selectionState.hasSelection && tier !== 'narrow'
  const [marker, stuck] = useStuck(ticking)
  const showYear = range.from.slice(0, 4) !== range.to.slice(0, 4)
  const dayOf = useCallback((iso: string) => shortDay(iso, locale, showYear), [locale, showYear])

  const columns = useMemo<TableColumn<Row>[]>(() => [
    ...(tier === 'wide'
      ? [{
          key: 'date',
          header: t('budget.operations.date'),
          width: pixel(88),
          renderCell: (row: Row) => (
            <Text type="supporting" color="secondary" hasTabularNumbers className="whitespace-nowrap">
              {dayOf(row.tx.date)}
            </Text>
          ),
        }]
      : []),
    {
      key: 'operation',
      header: t('budget.operations.operation'),
      width: proportional(1, { minWidth: 180 }),
      renderCell: (row: Row) => (
        <OperationCell
          tx={row.tx}
          label={operationLabel(row.tx, t)}
          logoUrl={logoUrlFor(row.tx.merchantBrandId)}
          // The date column goes first when the table narrows; the date then joins the account.
          detail={[tier === 'wide' ? null : dayOf(row.tx.date), row.tx.accountName].filter(Boolean).join(', ')}
          onOpen={setDetail}
        />
      ),
    },
    {
      key: 'category',
      header: t('common.category'),
      width: pixel(tier === 'wide' ? 208 : 176),
      renderCell: (row: Row) => (
        <CategoryCell
          tx={row.tx}
          name={categoryNameOf(row.tx, categories)}
          label={t('budget.operations.categoryOf', { label: operationLabel(row.tx, t) })}
          options={options}
          onFile={fileOne}
        />
      ),
    },
    {
      key: 'amount',
      header: t('budget.operations.amount'),
      width: pixel(124),
      align: 'end',
      renderCell: (row: Row) => (
        <Text weight="semibold" hasTabularNumbers className="whitespace-nowrap">
          <CurrencyDisplay value={row.tx.amount} currency={row.tx.nativeCurrency} showSign colorBySign="inflow" />
        </Text>
      ),
    },
  ], [tier, t, dayOf, logoUrlFor, options, fileOne, categories])

  const ticked = useMemo(() => rows.filter((row) => selectedKeys.has(row.key)).map((row) => row.tx), [rows, selectedKeys])
  // A range not cut yet (the start day still loading) shows the skeleton, whatever the query says.
  const ready = range.from !== '' && !query.isPending && !query.isError

  function chooseKind(next: PeriodKind) {
    // Chosen dates start from the range on screen, so switching keeps the same rows.
    if (next === 'DATES' && kind !== 'DATES') setDates(range)
    setKind(next)
  }

  // Rendered inline from a tablet and in the phone's sheet, where each field shows its label.
  const accountField = (isLabelHidden: boolean) => (
    <Selector
      label={t('transactions.account')}
      isLabelHidden={isLabelHidden}
      placeholder={t('transactions.allAccounts')}
      hasClear
      presentation="adaptive"
      width="100%"
      options={(accounts ?? []).map((a) => ({ value: String(a.id), label: a.name }))}
      value={accountId == null ? null : String(accountId)}
      onChange={(v) => setAccountId(v == null ? undefined : Number(v))}
    />
  )
  const categoryField = (isLabelHidden: boolean) => (
    <Selector
      label={t('common.category')}
      isLabelHidden={isLabelHidden}
      placeholder={t('transactions.allCategories')}
      hasClear
      hasSearch
      searchPlaceholder={t('common.search')}
      emptySearchText={t('common.noResults')}
      presentation="adaptive"
      width="100%"
      options={options}
      value={categoryId == null ? null : String(categoryId)}
      onChange={(v) => setCategoryId(v == null ? undefined : Number(v))}
    />
  )
  const searchField = (
    <TextInput
      type="search"
      label={t('common.search')}
      isLabelHidden
      placeholder={t('common.search')}
      startIcon={MagnifyingGlass}
      value={search}
      onChange={setSearch}
      hasClear
    />
  )

  return (
    <div ref={measureTab} className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        {leading}
        <div className="flex flex-wrap items-center gap-x-2 gap-y-2">
          <SegmentedControl label={t('budget.period.label')} value={kind} onChange={(v) => chooseKind(v as PeriodKind)} size="sm">
            <SegmentedControlItem value="CYCLE" label={t('budget.period.cycle')} />
            <SegmentedControlItem value="YTD" label={t('budget.period.ytd')} />
            <SegmentedControlItem value="DATES" label={t('budget.period.dates')} />
          </SegmentedControl>
          {kind === 'DATES' ? (
            // One field for both bounds, with Astryx's calendar (a bottom sheet on a phone). It
            // hands back a range in order and has nothing to clear, so the range is never half
            // empty nor upside down.
            <DateRangeInput
              label={t('budget.operations.dates')}
              isLabelHidden
              value={{ start: dates.from as ISODateString, end: dates.to as ISODateString }}
              onChange={(range) => { if (range?.start && range.end) setDates({ from: range.start, to: range.end }) }}
              weekStartsOn={resolveLocale(i18n.language).weekStartsOn}
              hasClear={false}
              size="sm"
            />
          ) : (
            <PeriodNavigator period={kind} from={range.from || undefined} to={range.to || undefined} onAnchorChange={setAnchor} />
          )}
        </div>
      </div>

      {tabTier === 'narrow' ? (
        // On a phone the search keeps its line and the account and the category wait in a sheet:
        // side by side they left 167px each at 375px, where « Toutes les catégories » needs about
        // 200, and on lines of their own they pushed the first operation below the fold.
        <div className="flex items-center gap-2">
          <div className="min-w-0 flex-1">{searchField}</div>
          <Button
            label={activeFilters > 0 ? t('budget.operations.filtersCount', { count: activeFilters }) : t('budget.operations.filters')}
            variant="secondary"
            icon={<Icon icon={Funnel} />}
            onClick={() => setFiltersOpen(true)}
          />
        </div>
      ) : (
        <div className="flex flex-wrap items-end gap-2">
          <div className="min-w-[min(100%,14rem)] flex-1 basis-56">{searchField}</div>
          <div className="w-48">{accountField(true)}</div>
          <div className="w-52">{categoryField(true)}</div>
        </div>
      )}
      <DetailPanel
        isOpen={filtersOpen && tabTier === 'narrow'}
        onClose={() => setFiltersOpen(false)}
        title={t('budget.operations.filters')}
        footer={
          <div className="flex w-full flex-col gap-2">
            <Button label={t('budget.operations.seeOperations')} variant="primary" width="100%" onClick={() => setFiltersOpen(false)} />
            {activeFilters > 0 && (
              <Button
                label={t('budget.operations.clearFilters')}
                variant="ghost"
                width="100%"
                onClick={() => { setAccountId(undefined); setCategoryId(undefined) }}
              />
            )}
          </div>
        }
      >
        <div className="flex flex-col gap-4">
          {accountField(false)}
          {categoryField(false)}
        </div>
      </DetailPanel>

      {query.isError && <ErrorState message={t('transactions.error')} onRetry={() => query.refetch()} />}
      {!query.isError && (query.isPending || !range.from) && <Skeleton height={320} />}

      {ready && (
        <Card padding={tier === 'narrow' ? 4 : 5}>
          <div ref={measure} className="relative flex flex-col gap-4">
            {/* Where the line above the rows rests: once this leaves the scroll area, the line sticks. */}
            <div ref={marker} aria-hidden className="pointer-events-none absolute inset-x-0 top-0 h-px" />
            {/* The line above the rows: how many there are, or, once rows are ticked, what those
                add up to and the action on them. One box of one height either way, so ticking a
                row never moves the table, and inside the card's padding like the rest. */}
            {shown.length > 0 && (
              <div
                className={cn(
                  // The box bleeds to the card's edges and pads back, so it covers the rows (which
                  // run edge to edge) once it sticks; -my-2 gives back its own block padding.
                  '-my-2 py-2',
                  tier === 'narrow' ? '-mx-4 px-4' : '-mx-5 px-5',
                  // The card's own colour, which is not the surface colour in the dark theme.
                  ticking && 'sticky top-0 z-10 bg-[var(--color-background-card)]',
                  // A drawn rule, not a border: a border would push the rows down by its pixel.
                  ticking && stuck && 'shadow-[0_1px_0_var(--color-border)]',
                )}
              >
                {ticking ? (
                  <div role="group" aria-label={t('budget.operations.bulkActions')} className="flex min-h-8 flex-wrap items-center justify-between gap-x-6 gap-y-2">
                    <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
                      {/* Spoken as the count changes: the ticks themselves say nothing of the total. */}
                      <span aria-live="polite"><Text weight="medium">{t('budget.operations.selected', { count: ticked.length })}</Text></span>
                      {/* A rule between the count and the sum: side by side, unparted, they ran on
                          as one line of figures. */}
                      <span aria-hidden className="h-4 w-px bg-[var(--color-border)]" />
                      <Totals rows={ticked} net />
                    </div>
                    <div className="flex items-center gap-2">
                      <Selector
                        label={t('budget.operations.fileAs')}
                        isLabelHidden
                        placeholder={t('budget.operations.fileAs')}
                        variant="secondary"
                        size="sm"
                        hasSearch
                        searchPlaceholder={t('common.search')}
                        emptySearchText={t('common.noResults')}
                        presentation="adaptive"
                        options={options}
                        value={undefined}
                        onChange={(id) => fileById(ticked, id)}
                      />
                      <Button
                        label={t('budget.operations.clearSelection')}
                        variant="ghost"
                        size="sm"
                        onClick={() => setSelectedKeys(new Set())}
                      />
                    </div>
                  </div>
                ) : (
                  // The count alone: money in and out close the list, under the amounts.
                  <div className="flex min-h-8 items-center">
                    <Text weight="medium">{t('budget.operations.count', { count: shown.length })}</Text>
                  </div>
                )}
              </div>
            )}

            {shown.length === 0 ? (
              <EmptyState
                className="py-8"
                icon={(query.data ?? []).length === 0 ? <Receipt className="size-10" /> : <MagnifyingGlass className="size-10" />}
                title={(query.data ?? []).length === 0 ? t('transactions.empty') : t('common.noResults')}
              />
            ) : tier === 'narrow' ? (
              <ul className="-mx-2 flex flex-col">
                {rows.map((row) => (
                  <li key={row.key} className="border-b border-[var(--color-border)] last:border-b-0">
                    <OperationListRow
                      tx={row.tx}
                      label={operationLabel(row.tx, t)}
                      logoUrl={logoUrlFor(row.tx.merchantBrandId)}
                      // The category leads: it is what the Budget files the row by, and the account
                      // is the part a narrow line can lose (the detail sheet still names it).
                      detail={[categoryNameOf(row.tx, categories) ?? t('budget.transactions.toReview'), dayOf(row.tx.date), row.tx.accountName]
                        .filter(Boolean).join(', ')}
                      onOpen={setDetail}
                    />
                  </li>
                ))}
              </ul>
            ) : (
              // The Table reaches the card's edges by itself and pads its first and last cells by
              // the card's padding, so the ticks and the amounts line up with the line above.
              <Table<Row>
                data={rows}
                columns={columns}
                idKey="key"
                density="compact"
                dividers="rows"
                hasHover
                verticalAlign="middle"
                textOverflow="wrap"
                plugins={plugins}
              />
            )}

            {shown.length > rows.length && (
              <div>
                <Button
                  label={t('budget.operations.showMore', { count: Math.min(PAGE, shown.length - rows.length) })}
                  variant="secondary"
                  onClick={() => setLimit((n) => n + PAGE)}
                />
              </div>
            )}

            {/* What the rows add up to, closing the list the way a statement does, each figure
                under the amounts it sums. Every row counts, those not drawn yet included. */}
            {shown.length > 0 && (
              <div
                role="group"
                aria-label={t('budget.operations.totals')}
                className={cn(
                  'flex justify-end border-t border-[var(--color-border)] pt-3',
                  tier === 'narrow' ? '-mx-4 px-4' : '-mx-5 px-5',
                )}
              >
                <Totals rows={shown} />
              </div>
            )}
          </div>
        </Card>
      )}

      <TransactionDetailSheet
        transaction={detail}
        open={detail != null}
        onClose={() => setDetail(null)}
        logoUrlFor={logoUrlFor}
        categories={categories}
        onCategorize={(tx, id) => fileById([tx], String(id))}
        onCreatePeerLoan={setPeerLoanTx}
        canCreatePeerLoan={(tx) => tx.amount < 0 && isCash(tx) && isEuroTransaction(tx)}
        onAssignRepayment={setRepaymentTx}
        canAssignRepayment={(tx) => tx.amount > 0 && isCash(tx) && isEuroTransaction(tx)}
      />

      <CreatePeerLoanDialog
        open={!!peerLoanTx}
        onOpenChange={(open) => { if (!open) setPeerLoanTx(null) }}
        transaction={peerLoanTx}
        loading={createPeerLoan.isPending}
        // A refusal rejects into the dialog, which says it and stays open.
        onSubmit={async (data) => {
          const created = await createPeerLoan.mutateAsync(data)
          toast.success(t('peerLoan.fromTransaction.created'))
          setPeerLoanTx(null)
          navigate(`/accounts/${created.accountId}`)
        }}
      />

      <AssignRepaymentDialog
        open={!!repaymentTx}
        onOpenChange={(open) => { if (!open) setRepaymentTx(null) }}
        transaction={repaymentTx}
        loans={openLoans.data ?? []}
        loading={assignRepayment.isPending}
        onSubmit={async (loanAccountId, data) => {
          await assignRepayment.mutateAsync({ accountId: loanAccountId, data })
          toast.success(t('peerLoan.assignRepayment.created'))
          setRepaymentTx(null)
          navigate(`/accounts/${loanAccountId}`)
        }}
      />
    </div>
  )
}

/**
 * Money in and money out of `rows`, one under the other with the amounts lined up at the end, or
 * their difference with `net` (a selection is read as one sum), one group per currency.
 */
function Totals({ rows, net = false }: { rows: readonly Transaction[]; net?: boolean }) {
  const { t } = useTranslation()
  return (
    <dl
      className={net
        ? 'flex flex-wrap items-baseline gap-x-6 gap-y-1'
        : 'grid grid-cols-[auto_auto] items-baseline gap-x-6 gap-y-1 [&>div]:contents [&_dd]:text-end'}
    >
      {currencyTotals(rows).flatMap(({ currency, income, expense, net: sum }) => (net
        ? [{ key: `${currency}-net`, label: t('budget.operations.total'), value: sum }]
        : [
            { key: `${currency}-in`, label: t('budget.cashflow.income'), value: income },
            { key: `${currency}-out`, label: t('budget.cashflow.expense'), value: expense },
          ]
      ).map((part) => (
        <div key={part.key} className="flex items-baseline gap-1.5">
          <dt><Text type="supporting" color="secondary">{part.label}</Text></dt>
          <dd>
            <Text weight="medium" hasTabularNumbers className="whitespace-nowrap">
              <CurrencyDisplay value={part.value} currency={currency} showSign colorBySign="inflow" />
            </Text>
          </dd>
        </div>
      )))}
    </dl>
  )
}

/** The category cell; memoized on stable props, so ticking a row redraws none of them. */
const CategoryCell = memo(function CategoryCell({ tx, name, label, options, onFile }: {
  tx: Transaction
  /** The Budget category's name, null for a row still to categorize. */
  name: string | null
  label: string
  options: SelectorOptionType[]
  onFile: (tx: Transaction, id: string) => void
}) {
  const { t } = useTranslation()
  return (
    <CategoryPicker
      appearance="cell"
      label={label}
      value={tx.categoryId != null ? String(tx.categoryId) : undefined}
      shown={name ?? t('budget.transactions.toReview')}
      isEmpty={name == null}
      options={options}
      onChange={(id) => onFile(tx, id)}
    />
  )
})

interface RowProps {
  tx: Transaction
  label: string
  logoUrl: string | null
  /** Date, account and the like, joined: the line under the name. */
  detail: string
  onOpen: (tx: Transaction) => void
}

/**
 * The table's main cell. Its name is a button that opens the detail sheet: a click handler on the
 * whole row would be out of reach of a keyboard and a screen reader (Astryx Table guidance).
 */
const OperationCell = memo(function OperationCell({ tx, label, logoUrl, detail, onOpen }: RowProps) {
  const { t } = useTranslation()
  return (
    <div className="flex min-w-0 items-center gap-3">
      <MerchantAvatar label={label} logoUrl={logoUrl} size="sm" />
      <div className="min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={() => onOpen(tx)}
            className="line-clamp-2 min-w-0 cursor-pointer break-words rounded-sm text-start font-medium hover:underline"
          >
            {label}
          </button>
          {tx.isManual && <span className="shrink-0"><Badge label={t('accounts.manual')} /></span>}
        </div>
        {detail && <Text type="supporting" color="secondary" className="block break-words">{detail}</Text>}
      </div>
    </div>
  )
})

/** A row of the phone list: the whole row opens the detail sheet, where the category changes. */
function OperationListRow({ tx, label, logoUrl, detail, onOpen }: RowProps) {
  const { t } = useTranslation()
  return (
    <button
      type="button"
      onClick={() => onOpen(tx)}
      className="flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-3 text-start hover:bg-[var(--color-overlay-hover)]"
    >
      <MerchantAvatar label={label} logoUrl={logoUrl} size="sm" />
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <Text weight="medium" className="line-clamp-2 min-w-0 break-words">{label}</Text>
          {tx.isManual && <span className="shrink-0"><Badge label={t('accounts.manual')} /></span>}
        </span>
        {/* Wraps rather than cut: the account name ends the line and is what a cut would lose. */}
        <Text type="supporting" color="secondary" className="block break-words">{detail}</Text>
      </span>
      <Text weight="semibold" hasTabularNumbers className="shrink-0 whitespace-nowrap">
        <CurrencyDisplay value={tx.amount} currency={tx.nativeCurrency} showSign colorBySign="inflow" />
      </Text>
    </button>
  )
}

