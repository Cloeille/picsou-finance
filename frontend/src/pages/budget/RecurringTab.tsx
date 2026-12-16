import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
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
import { RecurringForm } from './RecurringForm'
import { RecurringRow, SuggestionRow } from './RecurringRow'
import { recurringSummary } from './recurring-summary'
import { groupSeries } from './recurring-view'

/** The upcoming list looks a month ahead: further out, it repeated every series three times. */
const UPCOMING_DAYS = 30

/**
 * A card's title row: the heading, and the card's own actions at its end. On a phone the actions
 * drop under the heading, still at the end, rather than break it over two lines.
 */
function CardHeader({ title, hint, actions }: { title: string; hint?: string; actions?: ReactNode }) {
  return (
    <div className="mb-3 flex flex-col gap-1">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-3 gap-y-2">
        <Heading level={2}>{title}</Heading>
        {actions && <div className="ml-auto flex shrink-0 items-center gap-2">{actions}</div>}
      </div>
      {hint && <Text type="supporting" color="secondary">{hint}</Text>}
    </div>
  )
}

/** A group's name, and what its followed series add up to over an average month. */
function GroupHeader({ label, monthly }: { label: string; monthly: number }) {
  const { t } = useTranslation()
  return (
    <span className="flex flex-wrap items-baseline justify-between gap-x-3">
      <Text type="label" color="secondary">{label}</Text>
      <span className="flex items-baseline gap-1 whitespace-nowrap">
        <Text weight="semibold" hasTabularNumbers>
          <CurrencyDisplay value={monthly} showSign colorBySign="inflow" />
        </Text>
        <Text type="supporting" color="secondary">{t('budget.recurring.perMonth')}</Text>
      </span>
    </span>
  )
}

/**
 * `/budget/subscriptions`: what comes back every week, month or year. Suggestions wait at the top
 * for a yes or a no; the followed series come next, expenses then income, each group headed by its
 * monthly total; the ignored ones fold away under them; the coming month's dues close the page.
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
          <CardHeader title={t('budget.recurring.toConfirm')} hint={t('budget.recurring.toConfirmHint')} />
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
            {groups.expenses.length > 0 && (
              <List
                edge="outset"
                hasDividers
                header={<GroupHeader label={t('budget.recurring.expenses')} monthly={-summary.monthlyExpenses} />}
              >
                {groups.expenses.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
              </List>
            )}
            {groups.income.length > 0 && (
              <List
                edge="outset"
                hasDividers
                header={<GroupHeader label={t('budget.recurring.income')} monthly={summary.monthlyIncome} />}
              >
                {groups.income.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
              </List>
            )}
          </div>
        )}
        {ready && groups.ignored.length > 0 && (
          <div className="mt-4 border-t border-border pt-3">
            <Collapsible
              defaultIsOpen={false}
              trigger={<Text color="secondary">{t('budget.recurring.ignoredCount', { count: groups.ignored.length })}</Text>}
            >
              <div className="flex flex-col gap-2 pt-1">
                <Text type="supporting" color="secondary">{t('budget.recurring.ignoredHint')}</Text>
                <List edge="outset" hasDividers>
                  {groups.ignored.map((s) => <RecurringRow key={s.id} series={s} {...rowProps} />)}
                </List>
              </div>
            </Collapsible>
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
      <CardHeader
        title={t('budget.recurring.upcoming')}
        hint={occurrences.length > 0
          ? t('budget.recurring.upcomingHint', { count: occurrences.length, date: until, amount: total })
          : undefined}
      />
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
            const { title, detail } = formatBankLabel(occ.label, language, (key, opts) => t(key, opts))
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
                description={detail ? `${formatLocalDate(occ.dueDate)} · ${detail}` : formatLocalDate(occ.dueDate)}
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
