import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { ArrowCounterClockwise, EyeSlash, PencilSimple, Trash, TrendDown, TrendUp, X } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { useConfirmRecurring, useIgnoreRecurring, useUndoRecurring } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatBankLabel } from '@/lib/bank-label'
import { extractErrorMessage } from '@/lib/errors'
import { getLocale, localeFromLanguage } from '@/lib/utils'
import type { RecurringSeries } from '@/types/api'
import { CADENCE_LABEL_KEY } from './budget-meta'
import { UNDO_TOAST_MS, shortDay } from './operations'
import { dueState, priceStep } from './recurring-view'

/** The words a series is shown with, shared by its row in the list and in "To confirm". */
function useSeriesText(series: RecurringSeries, today: string) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const language = i18n?.resolvedLanguage ?? i18n?.language ?? getLocale()
  const dateLocale = localeFromLanguage(language)
  // Non-breaking: a date split over two lines ("le 13 / déc.") reads as two things.
  const day = (iso: string) => shortDay(iso, dateLocale, iso.slice(0, 4) !== today.slice(0, 4)).replace(/ /g, '\u00a0')
  // The bank's wording, cleaned for display; what it left out stays readable in the details.
  const { title, detail } = formatBankLabel(series.label, language, (key, opts) => t(key, opts))

  const meta: string[] = [t(CADENCE_LABEL_KEY[series.cadence])]
  if (series.categoryName) meta.push(series.categoryName)
  if (series.variable) {
    // The range the detector saw says more than "variable": what to expect, low to high.
    const bounds = [series.amountMin, series.amountMax].filter((v): v is number => v != null).map(Math.abs)
    const [low, high] = [Math.min(...bounds), Math.max(...bounds)]
    meta.push(bounds.length === 2 && low !== high
      ? t('budget.recurring.amountRange', { min: money.amount(low), max: money.amount(high) })
      : t('budget.recurring.variable'))
  }
  if (series.status === 'CONFIRMED' && series.autoConfirmed) meta.push(t('budget.recurring.autoAdded'))
  const due = dueState(series, today)
  // The row's end says "late" or "inactive"; the date behind it goes here.
  if (due.kind === 'late' && series.nextDueDate) meta.push(t('budget.recurring.expectedOn', { date: day(series.nextDueDate) }))
  if (due.kind === 'stale' && series.lastSeenDate) meta.push(t('budget.recurring.lastSeenOn', { date: day(series.lastSeenDate) }))
  if (detail) meta.push(detail)

  // The same words as the due line, for a row too narrow to give it a column.
  const dueText = (() => {
    switch (due.kind) {
      case 'late': return t('budget.recurring.runtime.late')
      case 'stale': return t('budget.recurring.runtime.stale')
      case 'soon': return new Intl.RelativeTimeFormat(dateLocale, { numeric: 'auto' }).format(due.days, 'day')
      case 'on': return day(due.date)
      case 'none': return null
    }
  })()

  return { title, meta: meta.join(' · '), due, dueText, day, dateLocale }
}

/** The red dot of a late payment. The word names the state; the dot repeats it, a delay being one of red's uses. */
function LateDot() {
  const { t } = useTranslation()
  return (
    <span aria-hidden className="inline-flex">
      <StatusDot variant="error" label={t('budget.recurring.runtime.late')} />
    </span>
  )
}

/**
 * Under the amount: when the next one comes ("demain", "dans 3 jours" within the week, where the
 * count reads faster than a date), or why none is expected.
 */
function DueLine({ series, today }: { series: RecurringSeries; today: string }) {
  const { due, dueText } = useSeriesText(series, today)
  if (!dueText) return null
  if (due.kind === 'late') {
    return (
      <span className="flex items-center justify-end gap-1.5">
        <LateDot />
        <Text type="supporting">{dueText}</Text>
      </span>
    )
  }
  return <Text type="supporting" color="secondary" hasTabularNumbers>{dueText}</Text>
}

function PriceStepLine({ series, today }: { series: RecurringSeries; today: string }) {
  const { t } = useTranslation()
  const money = useMoney()
  const { day } = useSeriesText(series, today)
  const step = priceStep(series)
  if (!step) return null
  // Neutral ink: a price that moved is worth knowing, not an alarm.
  return (
    <span className="flex items-center gap-1.5 text-[var(--color-text-secondary)]">
      <Icon icon={step.rose ? TrendUp : TrendDown} size="sm" color="secondary" />
      <Text type="supporting" color="secondary">
        {t('budget.recurring.priceStep', {
          from: money.amount(step.from),
          to: money.amount(step.to),
          date: day(step.date),
        })}
      </Text>
    </span>
  )
}

/**
 * A line with its words at the start and a figure at the end. The row's two lines are built this
 * way rather than with the figures in a column of their own beside the text, which on a phone left
 * the words a third of the width.
 */
function SplitLine({ start, end }: { start: ReactNode; end?: ReactNode }) {
  return (
    <span className="flex items-baseline justify-between gap-3">
      <span className="min-w-0">{start}</span>
      {end && <span className="shrink-0 text-right">{end}</span>}
    </span>
  )
}

interface RecurringRowProps {
  series: RecurringSeries
  today: string
  /** The list owns the edit and delete dialogs: an Astryx dialog draws where it is mounted. */
  onEdit: (series: RecurringSeries) => void
  onDelete: (series: RecurringSeries) => void
}

/**
 * One followed or ignored series: its name and what defines it, then the amount and when it
 * comes, and its actions in a menu. A price step and the detector's doing are said in words on
 * the row itself, where they used to sit in a feed of their own under the page.
 */
export function RecurringRow({ series, today, onEdit, onDelete }: RecurringRowProps) {
  const { t } = useTranslation()
  const confirm = useConfirmRecurring()
  const ignore = useIgnoreRecurring()
  const undo = useUndoRecurring()
  const { title, meta, due, dueText } = useSeriesText(series, today)
  const busy = confirm.isPending || ignore.isPending || undo.isPending
  const ignored = series.status === 'IGNORED'
  const failed = (err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))

  // Both moves are one click back, so they happen at once and the notice offers the way back.
  function moveTo(target: 'IGNORED' | 'CONFIRMED') {
    const [forth, back] = target === 'IGNORED' ? [ignore, confirm] : [confirm, ignore]
    forth.mutateAsync(series.id).then(() => {
      toast.success(t(target === 'IGNORED' ? 'budget.recurring.ignored' : 'budget.recurring.followed', { name: title }), {
        duration: UNDO_TOAST_MS,
        action: { label: t('common.undo'), onClick: () => back.mutateAsync(series.id).catch(failed) },
      })
    }, failed)
  }

  const edit = { label: t('common.edit'), icon: <Icon icon={PencilSimple} />, onClick: () => onEdit(series) }
  const items: DropdownMenuOption[] = [
    ...(ignored
      ? [{ label: t('budget.recurring.follow'), icon: <Icon icon={ArrowCounterClockwise} />, onClick: () => moveTo('CONFIRMED') }, edit]
      : [
          edit,
          // Clears the step and keeps the new amount: there is nothing to undo after it.
          ...(priceStep(series)
            ? [{ label: t('budget.recurring.dismissPriceStep'), icon: <Icon icon={EyeSlash} />, onClick: () => undo.mutateAsync(series.id).catch(failed) }]
            : []),
          { label: t('budget.recurring.ignoreAction'), icon: <Icon icon={X} />, onClick: () => moveTo('IGNORED') },
        ]),
    { type: 'divider' as const },
    {
      label: t('common.delete'),
      icon: <Icon icon={Trash} />,
      variant: 'destructive' as const,
      onClick: () => onDelete(series),
    },
  ]

  // A series that stopped coming is out of the totals; its amount says so in grey.
  const quiet = due.kind === 'stale' || ignored
  // An ignored series is not expected: no date.
  const showDue = !ignored && dueText != null
  return (
    <ListItem
      align="first-line"
      // The row measures itself: in a narrow one the date leads the details instead of taking a
      // column of its own, where the details broke after every word.
      className="@container"
      startContent={<MerchantAvatar label={title} />}
      label={
        <SplitLine
          start={<Text weight="medium" maxLines={1} hasTruncateTooltip>{title}</Text>}
          end={
            <Text weight="semibold" hasTabularNumbers color={quiet ? 'secondary' : undefined}>
              <CurrencyDisplay
                value={series.expectedAmount}
                showSign
                colorBySign={quiet ? undefined : 'inflow'}
                className="whitespace-nowrap"
              />
            </Text>
          }
        />
      }
      description={
        <span className="flex flex-col gap-0.5">
          <SplitLine
            start={
              <Text type="supporting" color="secondary">
                {showDue && (
                  <span className="@md:hidden">
                    {due.kind === 'late' && <span className="mr-1.5 inline-flex align-middle"><LateDot /></span>}
                    {/* One text with its separator, so the words exist once as such in the row. */}
                    <span className={due.kind === 'late' ? 'text-[var(--color-text-primary)]' : undefined}>{`${dueText} · `}</span>
                  </span>
                )}
                {meta}
              </Text>
            }
            end={showDue && <span className="hidden @md:block"><DueLine series={series} today={today} /></span>}
          />
          <PriceStepLine series={series} today={today} />
        </span>
      }
      endContent={
        <MoreMenu
          label={t('common.actionsFor', { name: title })}
          size="sm"
          items={items}
          alignment="end"
          presentation="adaptive"
          isDisabled={busy}
        />
      }
    />
  )
}

/**
 * A series the detector found, waiting for the member's word. Confirm and Ignore are on the row;
 * nothing else is, since ignoring is the way to be rid of one (deleted, the next detection would
 * offer it again) and editing can wait until it is followed.
 */
export function SuggestionRow({ series, today }: { series: RecurringSeries; today: string }) {
  const { t } = useTranslation()
  const confirm = useConfirmRecurring()
  const ignore = useIgnoreRecurring()
  const { title, meta, due, day } = useSeriesText(series, today)
  const busy = confirm.isPending || ignore.isPending
  const failed = (err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))

  // Neither move can be taken back to "suggested", so no Undo: the notice says where it went.
  const answer = (target: 'CONFIRMED' | 'IGNORED') =>
    (target === 'CONFIRMED' ? confirm : ignore).mutateAsync(series.id).then(
      () => toast.success(t(target === 'CONFIRMED' ? 'budget.recurring.confirmed' : 'budget.recurring.ignoredSuggestion', { name: title })),
      failed,
    )

  return (
    <ListItem
      align="first-line"
      startContent={<MerchantAvatar label={title} />}
      label={
        <SplitLine
          start={<Text weight="medium" maxLines={1} hasTruncateTooltip>{title}</Text>}
          end={
            <Text weight="semibold" hasTabularNumbers>
              <CurrencyDisplay value={series.expectedAmount} showSign colorBySign="inflow" className="whitespace-nowrap" />
            </Text>
          }
        />
      }
      description={
        <span className="flex flex-col gap-2">
          <Text type="supporting" color="secondary">
            {due.kind === 'on' ? `${meta} · ${t('budget.recurring.nextOn', { date: day(due.date) })}` : meta}
          </Text>
          <span className="flex flex-wrap gap-2">
            <Button
              label={t('common.confirm')}
              aria-label={t('budget.a11y.confirm', { name: title })}
              variant="secondary"
              size="sm"
              isDisabled={busy}
              isLoading={confirm.isPending}
              onClick={() => void answer('CONFIRMED')}
              className="picsou-touch-hit"
            />
            <Button
              label={t('budget.recurring.ignoreAction')}
              aria-label={t('budget.a11y.ignore', { name: title })}
              variant="ghost"
              size="sm"
              isDisabled={busy}
              isLoading={ignore.isPending}
              onClick={() => void answer('IGNORED')}
              className="picsou-touch-hit"
            />
          </span>
        </span>
      }
    />
  )
}
