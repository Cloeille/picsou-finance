import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { ListItem } from '@astryxdesign/core/List'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { Tooltip } from '@astryxdesign/core/Tooltip'
import { ArrowCounterClockwise, EyeSlash, PencilSimple, Trash, TrendDown, TrendUp, X } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { useConfirmRecurring, useIgnoreRecurring, useUndoRecurring } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatBankLabel } from '@/lib/bank-label'
import { extractErrorMessage } from '@/lib/errors'
import { capitalizeFirst, getLocale, localeFromLanguage } from '@/lib/utils'
import type { RecurringSeries } from '@/types/api'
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
  // The bank's wording, cleaned for display; what it left out stays readable behind the info icon.
  const { title, detail } = formatBankLabel(series.label, language, (key, opts) => t(key, opts))

  // What the row keeps behind its info icon: the range of a variable amount, what the bank's
  // label left out. Each is a fact of its own, but none is what the row is read for.
  const notes: string[] = []
  if (series.variable) {
    // The range the detector saw says more than "variable": what to expect, low to high.
    const bounds = [series.amountMin, series.amountMax].filter((v): v is number => v != null).map(Math.abs)
    const [low, high] = [Math.min(...bounds), Math.max(...bounds)]
    notes.push(bounds.length === 2 && low !== high
      ? t('budget.recurring.amountRange', { min: money.amount(low), max: money.amount(high) })
      : t('budget.recurring.variable'))
  }
  if (detail) notes.push(detail)

  const due = dueState(series, today)
  // The one line under the name: when the next one comes, or since when it has not. The
  // cadence and the category used to sit there too, joined by dots; the cadence now says
  // itself under the amount when it is not monthly, and the category is the form's.
  const dueText = (() => {
    switch (due.kind) {
      case 'late': return series.nextDueDate
        ? t('budget.recurring.lateSince', { date: day(series.nextDueDate) })
        : t('budget.recurring.runtime.late')
      case 'stale': return series.lastSeenDate
        ? t('budget.recurring.staleSince', { date: day(series.lastSeenDate) })
        : t('budget.recurring.runtime.stale')
      case 'soon': return capitalizeFirst(new Intl.RelativeTimeFormat(dateLocale, { numeric: 'auto' }).format(due.days, 'day'), dateLocale)
      case 'on': return day(due.date)
      case 'none': return null
    }
  })()
  // Most series come monthly, as the totals above count them: only another cadence is said.
  const per = series.cadence === 'MONTHLY' ? null : t(`budget.recurring.per.${series.cadence}`)

  return { title, notes, due, dueText, per, day, dateLocale }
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

/** The line under the name: when the next one comes, or since when it is late or quiet. */
function DueLine({ series, today }: { series: RecurringSeries; today: string }) {
  const { due, dueText } = useSeriesText(series, today)
  if (!dueText) return null
  if (due.kind === 'late') {
    return (
      <span className="flex items-center gap-1.5">
        <LateDot />
        <Text type="supporting">{dueText}</Text>
      </span>
    )
  }
  return <Text type="supporting" color="secondary" hasTabularNumbers>{dueText}</Text>
}

/**
 * A price that moved, as an arrow by the amount: the sentence behind it ("from 10,99 € to
 * 13,49 € on 14 Dec") made the row a line taller for a fact read once. Neutral ink: worth
 * knowing, not an alarm.
 */
function PriceStepMark({ series, today }: { series: RecurringSeries; today: string }) {
  const { t } = useTranslation()
  const money = useMoney()
  const { day } = useSeriesText(series, today)
  const step = priceStep(series)
  if (!step) return null
  const text = t('budget.recurring.priceStep', { from: money.amount(step.from), to: money.amount(step.to), date: day(step.date) })
  return (
    <Tooltip content={text}>
      <span role="img" aria-label={text} className="inline-flex">
        <Icon icon={step.rose ? TrendUp : TrendDown} size="sm" color="secondary" />
      </span>
    </Tooltip>
  )
}

/**
 * The row's end: the amount alone, with its cadence under it when it is not monthly; what else
 * there is to know about it waits behind the icons before it.
 */
function AmountEnd({ series, today, quiet }: { series: RecurringSeries; today: string; quiet: boolean }) {
  const { t } = useTranslation()
  const { title, notes, per } = useSeriesText(series, today)
  return (
    <span className="flex items-center gap-2">
      <PriceStepMark series={series} today={today} />
      {notes.length > 0 && (
        <InfoTip
          label={t('budget.recurring.aboutSeries', { name: title })}
          content={<span className="flex flex-col gap-1">{notes.map((note) => <span key={note}>{note}</span>)}</span>}
        />
      )}
      <span className="flex flex-col items-end">
        <Text weight="semibold" hasTabularNumbers color={quiet ? 'secondary' : undefined}>
          <CurrencyDisplay
            value={series.expectedAmount}
            showSign
            colorBySign={quiet ? undefined : 'inflow'}
            className="whitespace-nowrap"
          />
        </Text>
        {per && <Text type="supporting" color="secondary">{per}</Text>}
      </span>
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
  const { title, due } = useSeriesText(series, today)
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
  return (
    <ListItem
      startContent={<MerchantAvatar label={title} />}
      label={<Text weight="medium" maxLines={1} hasTruncateTooltip>{title}</Text>}
      // An ignored series is not expected: no date.
      description={ignored ? undefined : <DueLine series={series} today={today} />}
      endContent={
        <span className="flex items-center gap-1">
          <AmountEnd series={series} today={today} quiet={quiet} />
          <MoreMenu
            label={t('common.actionsFor', { name: title })}
            size="sm"
            items={items}
            alignment="end"
            presentation="adaptive"
            isDisabled={busy}
          />
        </span>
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
  const { title } = useSeriesText(series, today)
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
      label={<Text weight="medium" maxLines={1} hasTruncateTooltip>{title}</Text>}
      endContent={<AmountEnd series={series} today={today} quiet={false} />}
      description={
        <span className="flex flex-col gap-2">
          <DueLine series={series} today={today} />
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
