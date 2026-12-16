import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { CaretDown, CaretUp } from '@phosphor-icons/react'
import { CardTitleRow } from '@/components/shared/CardTitleRow'
import { CashflowSankey } from '@/components/shared/CashflowSankey'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { flowWithoutTransfers, hasTransferMovements } from '@/components/shared/flow-utils'
import { useCashflowFlow, useSpendingByCategory } from '@/features/budget/hooks'
import type { CashflowPeriod, CashflowFlowResponse, CategorySpend } from '@/types/api'
import { PeriodToggle } from './budget-utils'
import { useBudgetPeriod } from './BudgetPeriodContext'

/**
 * Where the money goes, under the month's amount left: a ranked, tappable breakdown, then the flow
 * diagram, folded until the member opens it (Sankey where the card is wide enough, proportion bars
 * otherwise). Each real category drills into `/budget/spending/:categoryId`; the uncategorized
 * bucket has no drill target.
 *
 * The period navigator above the amount left moves the shared anchor; this section only chooses
 * between that cycle and the year to date up to it, so it never resets the anchor.
 */

/** Remembers, on this device, that the member keeps the flow diagram open. */
const FLOW_OPEN_KEY = 'picsou.budget.flowOpen'

function storedFlowOpen(): boolean {
  return typeof window !== 'undefined' && window.localStorage.getItem(FLOW_OPEN_KEY) === '1'
}

/**
 * Money in, money out and their difference over the year to date. The cycle needs no such line:
 * the amount left above already breaks the cycle down.
 */
function YearSummary({ flow }: { flow: CashflowFlowResponse }) {
  const { t } = useTranslation()
  const parts = [
    { key: 'income', label: t('budget.cashflow.income'), value: flow.income, signed: false },
    { key: 'expense', label: t('budget.cashflow.expense'), value: flow.expense, signed: false },
    { key: 'net', label: t('budget.cashflow.net'), value: flow.net, signed: true },
  ]
  return (
    <dl className="flex flex-wrap gap-x-6 gap-y-1">
      {parts.map((part) => (
        <div key={part.key} className="flex items-baseline gap-1.5">
          <dt><Text type="supporting" color="secondary">{part.label}</Text></dt>
          <dd>
            <Text weight="medium" hasTabularNumbers>
              <CurrencyDisplay value={part.value} showSign={part.signed} colorBySign={part.signed ? 'inflow' : undefined} className="whitespace-nowrap" />
            </Text>
          </dd>
        </div>
      ))}
    </dl>
  )
}

/**
 * One category: its name, how many operations, the amount and a bar of its share of the period's
 * spending. One green for every category: the bars compare amounts, and the name already says
 * which category it is. The uncategorized bucket is grey, as a remainder rather than a category.
 */
function BreakdownRow({ row, total }: { row: CategorySpend; total: number }) {
  const { t } = useTranslation()
  const name = row.name ?? t('budget.flow.node.uncategorized')
  const share = total > 0 ? row.amount / total : 0

  const content = (
    <div className="min-w-0 flex-1">
      <div className="flex items-start justify-between gap-3">
        {/* The count drops under the name when both do not fit (phones), so the name is never
            the part that gets cut. */}
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          <Text weight="medium" className="line-clamp-2 min-w-0 break-words">{name}</Text>
          <Text type="supporting" color="secondary">
            {t('budget.flow.transactionsCount', { count: row.count })}
          </Text>
        </span>
        <Text weight="semibold" hasTabularNumbers>
          <CurrencyDisplay value={row.amount} className="whitespace-nowrap" />
        </Text>
      </div>
      <div aria-hidden="true" className="mt-1.5 h-2 w-full overflow-hidden rounded-full bg-[var(--color-border-emphasized)]">
        <div
          className="h-full rounded-full"
          style={{
            width: `${Math.max(share * 100, 2)}%`,
            backgroundColor: row.categoryId == null ? 'var(--color-border-control)' : 'var(--color-accent)',
          }}
        />
      </div>
    </div>
  )

  // The uncategorized bucket has no id, so it isn't drillable — render it static, keeping the
  // chevron's slot so its amount and bar line up with the rows above.
  if (row.categoryId == null) {
    return (
      <div className="flex items-center gap-3 rounded-xl px-3 py-2.5">
        {content}
        {/* The width of the chevron Icon (20px) beside the other rows. */}
        <span aria-hidden="true" className="size-5 shrink-0" />
      </div>
    )
  }

  return (
    <Link
      to={`/budget/spending/${row.categoryId}`}
      className="flex items-center gap-3 rounded-xl px-3 py-2.5 transition-colors hover:bg-[var(--color-overlay-hover)]"
    >
      {content}
      <Icon icon="chevronRight" color="secondary" />
    </Link>
  )
}

const round2 = (n: number): number => Math.round(n * 100) / 100

/** A parent and the leaf rows that roll up into it, with the subtree's summed amount/count. */
interface ParentGroup {
  parentId: number
  parentName: string | null
  parentColor: string | null
  children: CategorySpend[]
  amount: number
  count: number
}

type DisplayItem =
  | { kind: 'leaf'; amount: number; row: CategorySpend }
  | { kind: 'group'; amount: number; group: ParentGroup }

/**
 * Fold the flat, leaf-scoped breakdown into a ranked list of display items: standalone leaves and
 * parent groups (each gathering its children). Groups rank at their rolled-up total, so the list
 * still reads biggest-spend-first while keeping a subtree visually together.
 */
function buildDisplay(categories: CategorySpend[]): DisplayItem[] {
  const standalone: CategorySpend[] = []
  const groups = new Map<number, ParentGroup>()
  for (const row of categories) {
    if (row.parentId == null) {
      standalone.push(row)
      continue
    }
    let g = groups.get(row.parentId)
    if (!g) {
      g = { parentId: row.parentId, parentName: row.parentName, parentColor: row.parentColor, children: [], amount: 0, count: 0 }
      groups.set(row.parentId, g)
    }
    g.children.push(row)
    g.amount = round2(g.amount + row.amount)
    g.count += row.count
  }
  return [
    ...standalone.map((row): DisplayItem => ({ kind: 'leaf', amount: row.amount, row })),
    ...[...groups.values()].map((group): DisplayItem => ({ kind: 'group', amount: group.amount, group })),
  ].sort((a, b) => b.amount - a.amount)
}

/** Render the parent as a (drillable) header row, then its children indented beneath a guide line. */
function ParentGroupRows({ group, total }: { group: ParentGroup; total: number }) {
  const header: CategorySpend = {
    categoryId: group.parentId,
    slug: null,
    name: group.parentName,
    color: group.parentColor,
    icon: null,
    amount: group.amount,
    count: group.count,
    share: total > 0 ? group.amount / total : 0,
    parentId: null,
    parentName: null,
    parentColor: null,
  }
  return (
    <div>
      <BreakdownRow row={header} total={total} />
      <div className="ml-4 border-l border-border/60 pl-1 sm:ml-6">
        {group.children.map((c) => (
          <BreakdownRow key={c.categoryId} row={c} total={total} />
        ))}
      </div>
    </div>
  )
}

export function SpendingSection() {
  const { t } = useTranslation()
  const [period, setPeriod] = useState<CashflowPeriod>('CYCLE')
  const [includeTransfers, setIncludeTransfers] = useState(true)
  const [flowOpen, setFlowOpen] = useState(storedFlowOpen)
  const { anchor } = useBudgetPeriod()
  const flow = useCashflowFlow(period, anchor)
  const breakdown = useSpendingByCategory(period, anchor)

  const showTransferToggle = flow.data ? hasTransferMovements(flow.data) : false
  const displayedFlow = flow.data
    ? includeTransfers
      ? flow.data
      : flowWithoutTransfers(flow.data)
    : undefined
  const hasFlow = (displayedFlow?.nodes.length ?? 0) > 0
  const isError = flow.isError || breakdown.isError
  const isLoading = flow.isLoading || breakdown.isLoading

  const toggleFlow = () => {
    const next = !flowOpen
    setFlowOpen(next)
    window.localStorage.setItem(FLOW_OPEN_KEY, next ? '1' : '0')
  }

  return (
    <div className="flex flex-col gap-4">
      {isError && (
        <ErrorState
          message={t('budget.flow.error')}
          onRetry={() => {
            flow.refetch()
            breakdown.refetch()
          }}
        />
      )}

      {isLoading && !isError && (
        <>
          <Skeleton height={192} />
          <Skeleton height={64} />
        </>
      )}

      {!isLoading && !isError && breakdown.data && (
        <Card padding={5}>
          <CardTitleRow
            title={t('budget.flow.breakdown')}
            // The period choice keeps its own edge: the title row's link offset is for a ghost link.
            action={<span className="ms-3 flex"><PeriodToggle value={period} onChange={setPeriod} /></span>}
          />
          <div className="-mx-3 flex flex-col gap-0.5">
            {breakdown.data.categories.length === 0 ? (
              <Text color="secondary" className="px-3 py-6 text-center">{t('budget.flow.breakdownEmpty')}</Text>
            ) : (
              buildDisplay(breakdown.data.categories).map((item) =>
                item.kind === 'leaf' ? (
                  <BreakdownRow
                    key={item.row.categoryId ?? 'uncategorized'}
                    row={item.row}
                    total={breakdown.data.totalExpense}
                  />
                ) : (
                  <ParentGroupRows
                    key={`group-${item.group.parentId}`}
                    group={item.group}
                    total={breakdown.data.totalExpense}
                  />
                ),
              )
            )}
          </div>
        </Card>
      )}

      {!isLoading && !isError && flow.data && (
        <Card padding={5}>
          <CardTitleRow
            title={t(period === 'YTD' ? 'budget.flow.diagramYtd' : 'budget.flow.diagram')}
            action={
              <Button
                label={t(flowOpen ? 'budget.flow.hideDiagram' : 'budget.flow.showDiagram')}
                variant="ghost"
                size="sm"
                endContent={<Icon icon={flowOpen ? CaretUp : CaretDown} />}
                onClick={toggleFlow}
                aria-expanded={flowOpen}
                aria-controls="budget-flow-diagram"
                className="picsou-touch-hit"
              />
            }
          />
          {/* Folded by default: the list above answers "where did it go"; the diagram is for
              those who want to follow every euro from income to spending. */}
          {flowOpen && (
            <div id="budget-flow-diagram" className="flex flex-col gap-4">
              {(showTransferToggle || period === 'YTD') && (
                <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
                  {period === 'YTD' && <YearSummary flow={flow.data} />}
                  {showTransferToggle && (
                    <Switch
                      label={t('budget.flow.includeTransfers')}
                      value={includeTransfers}
                      onChange={setIncludeTransfers}
                      size="sm"
                    />
                  )}
                </div>
              )}
              {!hasFlow || !displayedFlow ? (
                <Text color="secondary" className="py-6 text-center">{t('budget.flow.empty')}</Text>
              ) : (
                <CashflowSankey flow={displayedFlow} />
              )}
            </div>
          )}
        </Card>
      )}
    </div>
  )
}
