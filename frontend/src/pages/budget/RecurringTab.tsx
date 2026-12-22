import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { List, ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CalendarCheck, MagnifyingGlass, Plus, Repeat } from '@phosphor-icons/react'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { useDeleteRecurring, useDetectRecurring, useRecurring, useRecurringCalendar } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatBankLabel } from '@/lib/bank-label'
import { extractErrorMessage, formatApiError } from '@/lib/errors'
import { formatLocalDate, formatNumber, getLocale, toLocalIsoDate } from '@/lib/utils'
import type { RecurringOccurrence, RecurringSeries } from '@/types/api'
import { CardHeader } from '@/components/shared/CardHeader'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { RecurringForm } from './RecurringForm'
import { RecurringRow, SuggestionRow } from './RecurringRow'
import { recurringSummary } from './recurring-summary'
import { groupSeries } from './recurring-view'

/** The upcoming list looks a month ahead: further out, it repeated every series three times. */
const UPCOMING_DAYS = 30

/**
 * A monthly total, its figure in the rows' amount column: each row below ends on its menu, a
 * 28 px button after a 4 px gap, and a total flush with the card's edge stood off that column.
 */
function RowAlignedAmount({ value }: { value: number }) {
  return (
    <span className="inline-flex items-center gap-1">
      <CurrencyDisplay value={value} showSign colorBySign="inflow" />
      <span aria-hidden className="w-7 shrink-0" />
    </span>
  )
}

/** A group's name over its rows. Its monthly total is a line of the table above the lists. */
function GroupHeader({ label }: { label: string }) {
  return <Text type="label" color="secondary">{label}</Text>
}

/**
 * `/budget/subscriptions`: what comes back every week, month or year. Suggestions wait at the top
 * for a yes or a no; the followed series come next, their monthly totals first, one a line, then
 * expenses and income; the ignored ones fold away under them; the coming month's dues close the page.
 */
export function RecurringTab() {
  const { t } = useTranslation()
  const { data: series, isLoading, isError, refetch } = useRecurring()
  const detect = useDetectRecurring()
  const calendar = useRecurringCalendar(UPCOMING_DAYS)
  const [adding, setAdding] = useState(false)
  const [editing, setEditing] = useState<RecurringSeries | null>(null)
  const [deleting, setDeleting] = useState<RecurringSeries | null>(null)
  const today = toLocalIsoDate()

  const groups = useMemo(() => groupSeries(series ?? []), [series])
  const summary = useMemo(
    () => recurringSummary(series ?? [], calendar.data ?? [], new Date()),
    [series, calendar.data],
  )
  const followed = groups.expenses.length + groups.income.length
  const ready = !isLoading && !isError

  // Detection also runs after every sync; by hand, it is worth a word when it ends, since what it
  // finds may change nothing on screen.
  const runDetect = () =>
    detect.mutateAsync().then(
      () => toast.success(t('budget.recurring.detectDone')),
      (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
    )

  const rowProps = { today, onEdit: setEditing, onDelete: setDeleting }

  return (
    <div className="flex flex-col gap-4">
      {ready && groups.toConfirm.length > 0 && (
        <Card padding={5}>
          <CardHeader title={t('budget.recurring.toConfirm')} />
          <List edge="outset" hasDividers>
            {groups.toConfirm.map((s) => <SuggestionRow key={s.id} series={s} today={today} />)}
          </List>
        </Card>
      )}

      <Card padding={5}>
        <CardHeader
          title={t('budget.recurring.series')}
          actions={
            <>
              <MoreMenu
                label={t('common.moreActions')}
                items={[{
                  label: t('budget.recurring.detect'),
                  icon: <Icon icon={MagnifyingGlass} />,
                  isDisabled: detect.isPending,
                  onClick: () => void runDetect(),
                }]}
                alignment="end"
                presentation="adaptive"
              />
              <Button label={t('budget.recurring.add')} icon={<Icon icon={Plus} />} variant="primary" onClick={() => setAdding(true)} />
            </>
          }
        />
        {isLoading && <Skeleton height={160} />}
        {!isLoading && isError && <ErrorState message={t('budget.recurring.error')} onRetry={() => void refetch()} />}
        {ready && followed === 0 && (
          <EmptyState
            className="py-8"
            icon={<Repeat className="size-8" />}
            title={t('budget.recurring.noSeries')}
            description={t('budget.recurring.noSeriesHint')}
          />
        )}
        {ready && followed > 0 && (
          <div className="flex flex-col gap-5">
            {/* The totals first, one a line: at the end of each group's heading, they stood in a
                column of their own, off the rows' amounts by the width of the row menus. */}
            <FactTable>
              {groups.expenses.length > 0 && (
                <FactRow
                  id="expenses"
                  label={t('budget.recurring.expensesPerMonth')}
                  value={<RowAlignedAmount value={-summary.monthlyExpenses} />}
                />
              )}
              {groups.income.length > 0 && (
                <FactRow
                  id="income"
                  label={t('budget.recurring.incomePerMonth')}
                  value={<RowAlignedAmount value={summary.monthlyIncome} />}
                />
              )}
            </FactTable>
            {groups.expenses.length > 0 && (
              <List
                edge="outset"
                hasDividers
                header={<GroupHeader label={t('budget.recurring.expenses')} />}
              >
                {groups.expenses.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
              </List>
            )}
            {groups.income.length > 0 && (
              <List
                edge="outset"
                hasDividers
                header={<GroupHeader label={t('budget.recurring.income')} />}
              >
                {groups.income.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
              </List>
            )}
          </div>
        )}
        {ready && groups.ignored.length > 0 && (
          <div className="mt-4 border-t border-border pt-3">
            {/* What ignoring means is behind the icon by the count, not a line over the rows. */}
            <div className="flex items-start gap-1.5">
              <div className="min-w-0 flex-1">
                <Collapsible
                  defaultIsOpen={false}
                  trigger={<Text color="secondary">{t('budget.recurring.ignoredCount', { count: groups.ignored.length })}</Text>}
                >
                  <List edge="outset" hasDividers className="pt-1">
                    {groups.ignored.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
                  </List>
                </Collapsible>
              </div>
              <InfoTip
                // Its own name: the count is already the fold's button, and two buttons of one
                // name leave a screen reader unable to tell them apart.
                label={t('budget.recurring.aboutIgnored')}
                content={t('budget.recurring.ignoredHint')}
              />
            </div>
          </div>
        )}
      </Card>

      <UpcomingCard
        occurrences={calendar.data ?? []}
        isLoading={calendar.isLoading}
        isError={calendar.isError}
        onRetry={() => void calendar.refetch()}
        net={summary.next30Net}
      />

      <RecurringForm open={adding} onOpenChange={setAdding} />
      <RecurringForm open={editing != null} editing={editing} onOpenChange={(open) => { if (!open) setEditing(null) }} />
      <DeleteSeriesDialog series={deleting} onClose={() => setDeleting(null)} />
    </div>
  )
}

/** The payments and income due in the coming month, by date. */
function UpcomingCard({ occurrences, isLoading, isError, onRetry, net }: {
  occurrences: readonly RecurringOccurrence[]
  isLoading: boolean
  isError: boolean
  onRetry: () => void
  net: number
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const language = i18n?.resolvedLanguage ?? i18n?.language ?? getLocale()
  const end = new Date()
  end.setDate(end.getDate() + UPCOMING_DAYS)
  const until = formatLocalDate(toLocalIsoDate(end))
  // Money in leads with "+", as on the rows; hidden amounts keep their sign hidden too.
  const total = money.hidden || net <= 0 ? money.amount(net) : `+${money.amount(net)}`

  return (
    <Card padding={5}>
      <CardHeader title={t('budget.recurring.upcoming')} />
      {isLoading && <Skeleton height={120} />}
      {!isLoading && isError && <ErrorState message={t('budget.recurring.error')} onRetry={onRetry} />}
      {!isLoading && !isError && occurrences.length === 0 && (
        <EmptyState
          className="py-8"
          icon={<CalendarCheck className="size-8" />}
          title={t('budget.recurring.noUpcoming', { date: until })}
        />
      )}
      {!isLoading && !isError && occurrences.length > 0 && (
        <List density="compact" edge="outset" hasDividers>
          {occurrences.map((occ) => {
            const { title } = formatBankLabel(occ.label, language, (key, opts) => t(key, opts))
            // A card statement carries the points it earned, masked with the amounts in privacy mode.
            const reward = occ.creditCardPayment && occ.rewardPoints != null
              ? ` · ${money.quantity(formatNumber(occ.rewardPoints))} ${t('accounts.amex.miles')}`
              : ''
            const full = `${occ.label}${reward}`
            return (
              <ListItem
                key={`${occ.seriesId}-${occ.dueDate}`}
                label={
                  <Text weight="medium" maxLines={1}>
                    <span title={full} aria-label={full}>{`${title}${reward}`}</span>
                  </Text>
                }
                // The date alone: what the bank's label adds is in the name's tooltip, with the rest.
                description={formatLocalDate(occ.dueDate)}
                endContent={
                  <Text weight="medium" hasTabularNumbers>
                    <CurrencyDisplay value={occ.expectedAmount} showSign colorBySign="inflow" className="whitespace-nowrap" />
                  </Text>
                }
              />
            )
          })}
        </List>
      )}
      {/* What the month ahead adds up to closes the list, as the total of a statement: it used
          to open it, in a sentence that also counted the rows and named the end date. */}
      {!isLoading && !isError && occurrences.length > 0 && (
        <FactTable className="mt-3 border-t border-border pt-3">
          <FactRow id="upcomingTotal" label={t('budget.recurring.upcomingTotal', { date: until })} value={total} />
        </FactTable>
      )}
    </Card>
  )
}

/** Deleting cannot be taken back, so it asks first; the dialog stays open on a failure. */
function DeleteSeriesDialog({ series, onClose }: { series: RecurringSeries | null; onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const remove = useDeleteRecurring()
  const [error, setError] = useState<string | null>(null)
  const language = i18n?.resolvedLanguage ?? i18n?.language ?? getLocale()
  const name = series ? formatBankLabel(series.label, language, (key, opts) => t(key, opts)).title : ''

  async function handleConfirm() {
    if (!series) return
    setError(null)
    try {
      await remove.mutateAsync(series.id)
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <ConfirmDialog
      open={series != null}
      onOpenChange={(open) => {
        if (open || remove.isPending) return
        setError(null)
        onClose()
      }}
      title={t('budget.recurring.deleteTitle')}
      description={t('budget.recurring.deleteDescription', { name })}
      // A detected series comes back as a suggestion at the next sync while its payments go on;
      // ignoring it is what keeps it away.
      details={series?.confidence != null
        ? <Text type="supporting" color="secondary">{t('budget.recurring.deleteDetectedHint')}</Text>
        : undefined}
      confirmLabel={t('common.delete')}
      variant="destructive"
      loading={remove.isPending}
      error={error ?? undefined}
      onConfirm={() => void handleConfirm()}
    />
  )
}
