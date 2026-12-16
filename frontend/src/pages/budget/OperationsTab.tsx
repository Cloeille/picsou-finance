import { memo, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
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
import { CaretDown, MagnifyingGlass, Receipt } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DateInput } from '@/components/shared/DateInput'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { TransactionDetailSheet } from '@/components/shared/TransactionDetailSheet'
import { AssignRepaymentDialog } from '@/components/peer-loan/AssignRepaymentDialog'
import { CreatePeerLoanDialog } from '@/components/peer-loan/CreatePeerLoanDialog'
import { useAccounts } from '@/features/accounts/hooks'
import { useBudgetSettings, useCategories, useCategorizeMany, useMerchantLogoUrl, useTransactions } from '@/features/budget/hooks'
import {
  useAssignPeerLoanRepayment,
  useCreatePeerLoanFromTransaction,
  useOpenPeerLoans,
} from '@/features/peer-loans/hooks'
import { useWidthTier } from '@/hooks/use-width-tier'
import { CASH_ACCOUNT_TYPES } from '@/lib/constants'
import { extractErrorMessage } from '@/lib/errors'
import { cn, getCachedDateTimeFormat, localeFromLanguage } from '@/lib/utils'
import type { Category, Transaction } from '@/types/api'
import { useBudgetPeriod } from './BudgetPeriodContext'
import { PeriodNavigator } from './PeriodNavigator'
import { categoryIdOf, categoryOptions, currencyTotals, matchesSearch, operationLabel } from './operations'
import { cycleRange, pad2, yearRange } from './period-navigator-helpers'

/**
 * The Budget's Operations tab: every operation of a period, across accounts, as a dense table.
 *
 * The period is the one the This month tab shows (the shared anchor and the member's pay cycle),
 * so the two tabs agree; Year and chosen dates are the other ways to look. The search, the account
 * and the category sit on one line; what the rows shown add up to sits over them, and becomes the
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

/**
 * How long "Undo" stays on screen. The four seconds of a plain notice are gone before a member who
 * picked the wrong line has found the button; Sonner also holds it while the pointer is over it.
 */
const UNDO_TOAST_MS = 10_000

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
  const { mutateAsync: categorizeMany } = useCategorizeMany()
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

  /**
   * Files `items` under `target` and offers to put each back where it was. The previous category
   * of each row is read before the change, so the undo restores a mixed selection exactly.
   */
  const file = useCallback(async (items: readonly Transaction[], target: Category) => {
    const changed = items.filter((tx) => categoryIdOf(tx, categories) !== target.id)
    if (changed.length === 0) return
    const previous = changed.map((tx) => ({ id: tx.id, categoryId: categoryIdOf(tx, categories) }))
    try {
      await categorizeMany(changed.map((tx) => ({ id: tx.id, categoryId: target.id })))
    } catch (err) {
      toast.error(extractErrorMessage(err, t('common.error')))
      return
    }
    setSelectedKeys(new Set())
    const message = changed.length === 1
      ? t('budget.operations.filed', { label: operationLabel(changed[0], t), category: target.name })
      : t('budget.operations.filedMany', { count: changed.length, category: target.name })
    toast.success(message, {
      duration: UNDO_TOAST_MS,
      action: {
        label: t('common.undo'),
        onClick: () => {
          categorizeMany(previous).then(
            () => toast.success(t('budget.operations.undone')),
            (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
          )
        },
      },
    })
  }, [categories, categorizeMany, t])

  const fileById = useCallback((items: readonly Transaction[], id: string | null) => {
    const target = categories?.find((c) => String(c.id) === id)
    if (target) void file(items, target)
  }, [categories, file])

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
  // The bulk line sticks while ticking rows far down a long list; the phone list has no ticks.
  const ticking = selectionState.hasSelection && tier !== 'narrow'
  const [marker, stuck] = useStuck(ticking)
  const showYear = range.from.slice(0, 4) !== range.to.slice(0, 4)
  const dayOf = useCallback((iso: string) => getCachedDateTimeFormat(locale, showYear ? 'op-day-y' : 'op-day', {
    day: 'numeric',
    month: 'short',
    ...(showYear ? { year: 'numeric' } : {}),
  }).format(new Date(`${iso}T00:00:00`)), [locale, showYear])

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
  ], [tier, t, dayOf, logoUrlFor, options, fileOne])

  const ticked = useMemo(() => rows.filter((row) => selectedKeys.has(row.key)).map((row) => row.tx), [rows, selectedKeys])
  // A range not cut yet (the start day still loading) shows the skeleton, whatever the query says.
  const ready = range.from !== '' && !query.isPending && !query.isError

  function chooseKind(next: PeriodKind) {
    // Chosen dates start from the range on screen, so switching keeps the same rows.
    if (next === 'DATES' && kind !== 'DATES') setDates(range)
    setKind(next)
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        {leading}
        <div className="flex flex-wrap items-center gap-x-2 gap-y-2">
          <SegmentedControl label={t('budget.period.label')} value={kind} onChange={(v) => chooseKind(v as PeriodKind)} size="sm">
            <SegmentedControlItem value="CYCLE" label={t('budget.period.cycle')} />
            <SegmentedControlItem value="YTD" label={t('budget.period.ytd')} />
            <SegmentedControlItem value="DATES" label={t('budget.period.dates')} />
          </SegmentedControl>
          {kind === 'DATES' ? (
            // Each bound keeps its label: a wrap falls between "From" and "To", never inside one.
            // A cleared field keeps the last date and a bound moved past the other one drags it
            // along, so the range is never half empty nor upside down.
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
              <span className="flex items-center gap-2">
                <label htmlFor="operations-from"><Text type="supporting" color="secondary">{t('transactions.filterFrom')}</Text></label>
                <DateInput id="operations-from" value={dates.from} onChange={(from) => { if (from) setDates((d) => ({ from, to: from > d.to ? from : d.to })) }} className="w-36" />
              </span>
              <span className="flex items-center gap-2">
                <label htmlFor="operations-to"><Text type="supporting" color="secondary">{t('transactions.filterTo')}</Text></label>
                <DateInput id="operations-to" value={dates.to} min={dates.from} onChange={(to) => { if (to) setDates((d) => ({ from: to < d.from ? to : d.from, to })) }} className="w-36" />
              </span>
            </div>
          ) : (
            <PeriodNavigator period={kind} from={range.from || undefined} to={range.to || undefined} onAnchorChange={setAnchor} />
          )}
        </div>
      </div>

      {/* The filters: one line from a tablet, the search on a line of its own on a phone. */}
      <div className="flex flex-wrap items-end gap-2">
        <div className="min-w-[min(100%,14rem)] flex-1 basis-56">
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
        </div>
        <div className="flex min-w-0 grow basis-full gap-2 sm:basis-auto sm:grow-0">
          <div className="min-w-0 flex-1 sm:w-48 sm:flex-none">
            <Selector
              label={t('transactions.account')}
              isLabelHidden
              placeholder={t('transactions.allAccounts')}
              hasClear
              presentation="adaptive"
              width="100%"
              options={(accounts ?? []).map((a) => ({ value: String(a.id), label: a.name }))}
              value={accountId == null ? null : String(accountId)}
              onChange={(v) => setAccountId(v == null ? undefined : Number(v))}
            />
          </div>
          <div className="min-w-0 flex-1 sm:w-52 sm:flex-none">
            <Selector
              label={t('common.category')}
              isLabelHidden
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
          </div>
        </div>
      </div>

      {query.isError && <ErrorState message={t('transactions.error')} onRetry={() => query.refetch()} />}
      {!query.isError && (query.isPending || !range.from) && <Skeleton height={320} />}

      {ready && (
        <Card padding={tier === 'narrow' ? 4 : 5}>
          <div ref={measure} className="relative flex flex-col gap-4">
            {/* Where the line above the rows rests: once this leaves the scroll area, the line sticks. */}
            <div ref={marker} aria-hidden className="pointer-events-none absolute inset-x-0 top-0 h-px" />
            {/* The line above the rows: what the rows shown add up to, or, once rows are ticked,
                what those add up to and the action on them. One box of one height either way, so
                ticking a row never moves the table, and inside the card's padding like the rest. */}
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
                    <div className="flex flex-wrap items-center gap-x-6 gap-y-1">
                      {/* Spoken as the count changes: the ticks themselves say nothing of the total. */}
                      <span aria-live="polite"><Text weight="medium">{t('budget.operations.selected', { count: ticked.length })}</Text></span>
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
                  <div className="flex min-h-8 flex-wrap items-center gap-x-6 gap-y-1">
                    <Text weight="medium">{t('budget.operations.count', { count: shown.length })}</Text>
                    <Totals rows={shown} />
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
                      detail={[row.tx.category ?? t('budget.transactions.toReview'), dayOf(row.tx.date), row.tx.accountName]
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
          </div>
        </Card>
      )}

      <TransactionDetailSheet
        transaction={detail}
        open={detail != null}
        onClose={() => setDetail(null)}
        logoUrlFor={logoUrlFor}
        categories={categories}
        onCategorize={(txId, id) => {
          const tx = query.data?.find((row) => row.id === txId)
          if (tx) fileById([tx], String(id))
        }}
        onCreatePeerLoan={setPeerLoanTx}
        canCreatePeerLoan={(tx) => tx.amount < 0 && isCash(tx)}
        onAssignRepayment={setRepaymentTx}
        canAssignRepayment={(tx) => tx.amount > 0 && isCash(tx)}
      />

      <CreatePeerLoanDialog
        open={!!peerLoanTx}
        onOpenChange={(open) => { if (!open) setPeerLoanTx(null) }}
        transaction={peerLoanTx}
        loading={createPeerLoan.isPending}
        onSubmit={async (data) => {
          try {
            const created = await createPeerLoan.mutateAsync(data)
            toast.success(t('peerLoan.fromTransaction.created'))
            setPeerLoanTx(null)
            navigate(`/accounts/${created.accountId}`)
          } catch (err) {
            toast.error(extractErrorMessage(err, t('common.error')))
            throw err
          }
        }}
      />

      <AssignRepaymentDialog
        open={!!repaymentTx}
        onOpenChange={(open) => { if (!open) setRepaymentTx(null) }}
        transaction={repaymentTx}
        loans={openLoans.data ?? []}
        loading={assignRepayment.isPending}
        onSubmit={async (loanAccountId, data) => {
          try {
            await assignRepayment.mutateAsync({ accountId: loanAccountId, data })
            toast.success(t('peerLoan.assignRepayment.created'))
            setRepaymentTx(null)
            navigate(`/accounts/${loanAccountId}`)
          } catch (err) {
            toast.error(extractErrorMessage(err, t('common.error')))
            throw err
          }
        }}
      />
    </div>
  )
}

/**
 * Money in and money out of `rows`, or their difference with `net` (a selection is read as one
 * sum), one group per currency.
 */
function Totals({ rows, net = false }: { rows: readonly Transaction[]; net?: boolean }) {
  const { t } = useTranslation()
  return (
    <dl className="flex flex-wrap items-baseline gap-x-6 gap-y-1">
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

/**
 * A row's category, changed in place. The Astryx Selector keeps its whole list of options in the
 * page even closed, which for a year of operations is some 2,400 options and a second to draw; so
 * the cell is a light button drawn like the Selector's ghost trigger, and the Selector itself
 * mounts, open, on the first press. Both shift left by their own padding so the name lines up with
 * the column header.
 */
const CategoryCell = memo(function CategoryCell({ tx, label, options, onFile }: {
  tx: Transaction
  label: string
  options: SelectorOptionType[]
  onFile: (tx: Transaction, id: string) => void
}) {
  const { t } = useTranslation()
  const [live, setLive] = useState(false)
  const shown = tx.category ?? t('budget.transactions.toReview')
  return (
    <div className="-ms-3 w-[calc(100%+0.75rem)] min-w-0">
      {live ? (
        <Selector
          label={label}
          isLabelHidden
          variant="ghost"
          size="sm"
          width="100%"
          hasSearch
          searchPlaceholder={t('common.search')}
          emptySearchText={t('common.noResults')}
          presentation="adaptive"
          isDefaultOpen
          options={options}
          // An archived category is not offered, so the cell shows its name as the placeholder.
          value={options.length > 0 && tx.categoryId != null ? String(tx.categoryId) : undefined}
          placeholder={shown}
          onChange={(id) => onFile(tx, id)}
        />
      ) : (
        <button
          type="button"
          aria-haspopup="listbox"
          aria-expanded={false}
          onClick={() => setLive(true)}
          onKeyDown={(event) => {
            // The Selector opens on the arrows as well as on Enter and Space.
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
              event.preventDefault()
              setLive(true)
            }
          }}
          className="flex h-7 w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] px-3 text-start text-sm font-medium hover:bg-[var(--color-overlay-hover)]"
        >
          <span className="sr-only">{label}, </span>
          <span className={tx.category ? 'min-w-0 truncate' : 'min-w-0 truncate text-[var(--color-text-secondary)]'}>{shown}</span>
          <CaretDown aria-hidden className="size-4 shrink-0 text-[var(--color-text-secondary)]" />
        </button>
      )}
    </div>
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
        {detail && <Text type="supporting" color="secondary" className="block truncate">{detail}</Text>}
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
        <Text type="supporting" color="secondary" className="block truncate">{detail}</Text>
      </span>
      <Text weight="semibold" hasTabularNumbers className="shrink-0 whitespace-nowrap">
        <CurrencyDisplay value={tx.amount} currency={tx.nativeCurrency} showSign colorBySign="inflow" />
      </Text>
    </button>
  )
}

