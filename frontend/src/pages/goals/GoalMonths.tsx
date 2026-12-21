import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Tooltip } from '@astryxdesign/core/Tooltip'
import { DialogForm } from '@/components/shared/DialogForm'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import {
  useDeleteManualContribution,
  useDeleteMonthOverride,
  useExtendGoalHistory,
  useExtendGoalHistoryByMonth,
  useGoalMonths,
  useSetManualContribution,
  useSetMonthOverride,
} from '@/features/goals/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { cn, localeFromLanguage, parseAmount } from '@/lib/utils'
import { closedMonths, monthMet, monthTicks } from './goal-months'
import { useMonthFormat } from './use-month-format'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

/** Height of the bars' scale: room for a month's bar to tell 10 € from 20 € beside a 500 € one. */
const PLOT_HEIGHT = 160
/** Room above the scale's top, for the mark of a corrected month whose bar reaches it. */
const HEADROOM = 12
/** The plot's whole height, the headroom included. */
const PLOT_BOX = PLOT_HEIGHT + HEADROOM
/** A month short of its objective, in the grey that data takes beside the green ramp. */
const SHORT_FILL = 'color-mix(in oklab, var(--color-muted-foreground) 60%, transparent)'

/** "Mars 2026", for a title or a button's name: the month format's own is lower case in French. */
function capitalized(value: string, locale: string): string {
  return value.charAt(0).toLocaleUpperCase(locale) + value.slice(1)
}

/**
 * A goal's months, from its start to its deadline, as one bar each: what was put aside that
 * month against a line at what the month asked for. A month over is drawn green when it met its
 * objective and grey when it fell short; a month to come is the outline of what it will ask.
 * Hovering or focusing a month says it in words; choosing one opens its corrections. This
 * replaces twelve rings a year, in black, grey and green, that a member had to decode.
 */
function MonthBars({
  months,
  currentMonth,
  onSelect,
}: {
  months: readonly GoalMonthEntry[]
  currentMonth: string
  onSelect: (yearMonth: string) => void
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const monthName = useMonthFormat()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const whole = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })
  const initial = useMemo(() => new Intl.DateTimeFormat(locale, { month: 'narrow' }), [locale])

  const ticks = useMemo(() => monthTicks(months), [months])
  const low = ticks[0]
  const high = ticks[ticks.length - 1]
  // Distance from the plot's top, in pixels, of an amount on the scale.
  const y = (value: number) => HEADROOM + ((high - value) / (high - low)) * PLOT_HEIGHT

  // One stop in the tab order for the whole row, on the month in progress; the arrows move
  // between months, as in any row of choices. Forty-odd tab stops would bury what follows.
  const currentIndex = Math.max(0, months.findIndex((entry) => entry.yearMonth >= currentMonth))
  const [focusIndex, setFocusIndex] = useState(currentIndex)
  const buttons = useRef<(HTMLButtonElement | null)[]>([])
  const scroller = useRef<HTMLDivElement>(null)

  // Opens on today: a goal that runs three years would otherwise open on its first months.
  // Scrolled by hand, since scrollIntoView would also move the page to the chart.
  useLayoutEffect(() => {
    const box = scroller.current
    const button = buttons.current[currentIndex]
    if (!box || !button) return
    const boxRect = box.getBoundingClientRect()
    const buttonRect = button.getBoundingClientRect()
    box.scrollLeft += buttonRect.left + buttonRect.width / 2 - (boxRect.left + box.clientWidth / 2)
  }, [currentIndex])

  function onKeyDown(event: KeyboardEvent) {
    const last = months.length - 1
    const next =
      event.key === 'ArrowRight' ? Math.min(last, focusIndex + 1)
        : event.key === 'ArrowLeft' ? Math.max(0, focusIndex - 1)
          : event.key === 'Home' ? 0
            : event.key === 'End' ? last
              : null
    if (next == null) return
    event.preventDefault()
    setFocusIndex(next)
    buttons.current[next]?.focus()
  }

  return (
    <div className="flex items-start gap-2">
      {/* Room on every side for a month's focus ring, which the scrolling box would otherwise cut. */}
      <div ref={scroller} className="min-w-0 flex-1 overflow-x-auto p-1.5">
        <div
          role="group"
          aria-label={t('goals.months.chartLabel')}
          className="relative flex w-max min-w-full"
          onKeyDown={onKeyDown}
        >
          {/* The scale's lines, under the bars; zero a shade darker, since bars stand on it. */}
          <div aria-hidden className="pointer-events-none absolute inset-x-0 top-0" style={{ height: PLOT_BOX }}>
            {ticks.map((value) => (
              <div
                key={value}
                className={cn('absolute inset-x-0 border-t', value === 0 ? 'border-[var(--color-muted-foreground)]/40' : 'border-[var(--color-border)]')}
                style={{ top: y(value) }}
              />
            ))}
          </div>
          {months.map((entry, index) => {
            const isFuture = entry.yearMonth > currentMonth
            const isCurrent = entry.yearMonth === currentMonth
            const corrected = entry.manualActual != null || entry.override != null
            const title = capitalized(monthName(entry.yearMonth), locale)
            const saved = isFuture ? null : entry.effective
            // Still to come: the months ahead, and the month in progress while nothing is known of
            // it. A past month with nothing known (one added before the goal) is not: it keeps
            // its objective's line and no bar, rather than the outline of a month to come.
            const pending = isFuture || (isCurrent && saved == null)
            const tip = [
              isCurrent ? t('goals.months.tipCurrent') : null,
              saved != null
                ? t('goals.months.tipSaved', { amount: whole(saved), objective: whole(entry.objective) })
                : pending
                  ? t('goals.months.tipFuture', { objective: whole(entry.objective) })
                  : t('goals.months.tipNoData', { objective: whole(entry.objective) }),
              entry.manualActual != null ? t('goals.months.tipManual') : null,
              entry.override != null ? t('goals.months.tipOverride') : null,
            ].filter(Boolean).join(' ')
            const top = Math.min(y(saved ?? entry.objective), y(entry.objective))
            return (
              <Tooltip
                key={entry.yearMonth}
                content={<><strong className="font-semibold">{title}</strong><br />{tip}</>}
              >
                <button
                  ref={(element) => { buttons.current[index] = element }}
                  type="button"
                  tabIndex={index === focusIndex ? 0 : -1}
                  aria-label={title}
                  aria-current={isCurrent ? 'date' : undefined}
                  onFocus={() => setFocusIndex(index)}
                  onClick={() => onSelect(entry.yearMonth)}
                  // 24 px a month at least, the smallest target WCAG 2.5.8 allows between
                  // touching neighbours, so a long goal scrolls rather than crushing its bars;
                  // the months share the rest, and the bars stop at 28 px so a short goal does
                  // not draw slabs.
                  className="group relative flex min-w-6 flex-[1_0_1.5rem] cursor-pointer flex-col items-center rounded-md"
                >
                  <span className="relative block w-full" style={{ height: PLOT_BOX }}>
                    <span aria-hidden className="absolute inset-0 rounded-md group-hover:bg-[var(--color-overlay-hover)]" />
                    {pending ? (
                      // What the month will ask: its outline, nothing filled in yet.
                      <span
                        aria-hidden
                        className="absolute left-1/2 w-3/5 max-w-7 -translate-x-1/2 rounded-t-[4px] border-2 border-b-0 border-dashed border-[var(--color-muted-foreground)]/50"
                        style={{ top: y(entry.objective), height: Math.max(0, y(0) - y(entry.objective)) }}
                      />
                    ) : (
                      <>
                        {/* Rounded at its free end only, standing on zero; a withdrawal hangs below it. */}
                        {saved != null && (
                          <span
                            aria-hidden
                            className={cn('absolute left-1/2 w-3/5 max-w-7 -translate-x-1/2', saved >= 0 ? 'rounded-t-[4px]' : 'rounded-b-[4px]')}
                            style={{
                              top: Math.min(y(saved), y(0)),
                              height: Math.max(2, Math.abs(y(saved) - y(0))),
                              background: monthMet(entry) ? 'var(--chart-1)' : SHORT_FILL,
                            }}
                          />
                        )}
                        {/* The month's objective, across the bar and a little past it. */}
                        <span
                          aria-hidden
                          className="absolute left-1/2 h-0.5 w-4/5 max-w-9 -translate-x-1/2 rounded-full bg-[var(--color-text-primary)]"
                          style={{ top: y(entry.objective) - 1 }}
                        />
                      </>
                    )}
                    {corrected && (
                      <span
                        aria-hidden
                        className="absolute left-1/2 size-1.5 -translate-x-1/2 rounded-full bg-[var(--color-text-primary)]"
                        style={{ top: Math.max(0, top - 10) }}
                      />
                    )}
                  </span>
                  <span
                    aria-hidden
                    className={cn('mt-1 text-xs leading-4', isCurrent ? 'font-semibold text-[var(--color-text-accent)]' : 'text-[var(--color-text-secondary)]')}
                  >
                    {initial.format(new Date(Number(entry.yearMonth.slice(0, 4)), Number(entry.yearMonth.slice(5, 7)) - 1, 1))}
                  </span>
                  {/* The year under its January, and under the first month so the row starts dated. */}
                  <span aria-hidden className="h-4 whitespace-nowrap text-xs leading-4 text-[var(--color-text-secondary)]">
                    {index === 0 || entry.yearMonth.endsWith('-01') ? entry.yearMonth.slice(0, 4) : ''}
                  </span>
                </button>
              </Tooltip>
            )
          })}
        </div>
      </div>
      {/* The scale's amounts, outside the scrolling row so they stay in view. */}
      <div aria-hidden className="relative mt-1.5 shrink-0" style={{ height: PLOT_BOX }}>
        {ticks.map((value) => (
          <span
            key={value}
            className="block whitespace-nowrap text-xs leading-4 text-[var(--color-text-secondary)] tabular-nums"
            style={{ position: 'absolute', right: 0, top: y(value), transform: 'translateY(-50%)' }}
          >
            {money.tick(value)}
          </span>
        ))}
        {/* Sizes the column for its widest amount; the absolute labels above do not. */}
        <span className="invisible block h-0 overflow-hidden whitespace-nowrap text-xs tabular-nums">
          {ticks.map((value) => money.tick(value)).reduce((a, b) => (b.length > a.length ? b : a), '')}
        </span>
      </div>
    </div>
  )
}

/** The legend's marks, drawn as the bars draw them. */
function LegendMark({ kind }: { kind: 'met' | 'short' | 'objective' | 'future' | 'corrected' }) {
  return (
    <span aria-hidden className="relative inline-flex h-3 w-3 shrink-0 items-end justify-center">
      {kind === 'met' && <span className="h-3 w-2 rounded-t-[2px] bg-[var(--chart-1)]" />}
      {kind === 'short' && <span className="h-2 w-2 rounded-t-[2px]" style={{ background: SHORT_FILL }} />}
      {kind === 'objective' && <span className="mb-1.5 h-0.5 w-3 rounded-full bg-[var(--color-text-primary)]" />}
      {kind === 'future' && <span className="h-3 w-2 rounded-t-[2px] border-2 border-b-0 border-dashed border-[var(--color-muted-foreground)]/50" />}
      {kind === 'corrected' && <span className="mb-1 size-1.5 rounded-full bg-[var(--color-text-primary)]" />}
    </span>
  )
}

/** An amount as typed in a field, in the member's language: "78,25", "120". */
function fieldValue(value: number | null, locale: string): string {
  return value == null ? '' : new Intl.NumberFormat(locale, { useGrouping: false, maximumFractionDigits: 2 }).format(value)
}

/**
 * One month's corrections: what was put aside, when the accounts do not show it (cash, an account
 * outside the goal), and what the month asked for, when it was an exceptional one. Each field left
 * empty keeps the computed amount, and emptying one goes back to it: the old panel's two forms,
 * four buttons and two "Reset" buttons said the same with one Save.
 */
function MonthDialog({
  goal,
  entry,
  isFuture,
  onClose,
}: {
  goal: GoalProgress
  entry: GoalMonthEntry
  isFuture: boolean
  onClose: () => void
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const monthName = useMonthFormat()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Cents only where there are some: "78,25 €", "120 €".
  const exact = (value: number) => money.amount(value, undefined, { maximumFractionDigits: Number.isInteger(value) ? 0 : 2 })

  const setOverride = useSetMonthOverride()
  const deleteOverride = useDeleteMonthOverride()
  const setManual = useSetManualContribution()
  const deleteManual = useDeleteManualContribution()
  const submitting = setOverride.isPending || deleteOverride.isPending || setManual.isPending || deleteManual.isPending

  const [saved, setSaved] = useState(() => fieldValue(entry.manualActual, locale))
  const [objective, setObjective] = useState(() => fieldValue(entry.override, locale))
  const [attempted, setAttempted] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // Empty keeps the computed amount; anything else must read as an amount of zero or more.
  const parse = (text: string) => (text.trim() === '' ? null : parseAmount(text))
  const invalid = (value: number | null) => value != null && !(Number.isFinite(value) && value >= 0)
  const savedValue = parse(saved)
  const objectiveValue = parse(objective)
  const errors = { saved: invalid(savedValue), objective: invalid(objectiveValue) }
  const status = (field: keyof typeof errors) =>
    attempted && errors[field] ? { type: 'error' as const, message: t('goals.months.amountInvalid') } : undefined

  // The objective the backend computes for every month; `entry.objective` already carries the
  // override when there is one, so it cannot say what emptying the field goes back to.
  const computedObjective = goal.monthlyNeeded ?? entry.objective

  async function submit() {
    if (errors.saved || errors.objective) {
      setAttempted(true)
      return
    }
    setError(null)
    const ids = { id: goal.id, ym: entry.yearMonth }
    try {
      if (!isFuture) {
        if (savedValue == null) {
          if (entry.manualActual != null) await deleteManual.mutateAsync(ids)
        } else if (savedValue !== entry.manualActual) {
          await setManual.mutateAsync({ ...ids, amount: savedValue })
        }
      }
      if (objectiveValue == null) {
        if (entry.override != null) await deleteOverride.mutateAsync(ids)
      } else if (objectiveValue !== entry.override) {
        await setOverride.mutateAsync({ ...ids, amount: objectiveValue })
      }
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={capitalized(monthName(entry.yearMonth), locale)}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={submitting}
      error={error}
    >
      {/* A month to come has nothing put aside yet: only what it will ask can change. */}
      {!isFuture && (
        <PrivateAmountField
          label={t('goals.months.savedField')}
          description={
            entry.actual != null
              ? t('goals.months.savedHint', { amount: exact(entry.actual) })
              : t('goals.months.savedHintNoData')
          }
          value={saved}
          onChange={setSaved}
          status={status('saved')}
          width="100%"
        />
      )}
      <PrivateAmountField
        label={t('goals.months.objectiveField')}
        description={t('goals.months.objectiveHint', { amount: exact(computedObjective) })}
        value={objective}
        onChange={setObjective}
        status={status('objective')}
        width="100%"
      />
    </DialogForm>
  )
}

/**
 * A savings goal's months, the third part of its page: how many met their objective, the bars,
 * the corrections behind each month, and the months before the goal was created, for someone who
 * was saving already. It was a "Calendar" tab holding a second "Calendar" and three views.
 */
export function GoalMonthsSection({ goal, today }: { goal: GoalProgress; today: string }) {
  const { t } = useTranslation()
  const { data: months, isLoading } = useGoalMonths(goal.id)
  const extendYear = useExtendGoalHistory()
  const extendMonth = useExtendGoalHistoryByMonth()
  const [selected, setSelected] = useState<string | null>(null)
  const currentMonth = today.slice(0, 7)
  const entry = selected ? months?.find((month) => month.yearMonth === selected) ?? null : null

  const closed = closedMonths(months ?? [], currentMonth)
  const summary =
    closed.count === 0
      ? null
      : closed.met === closed.count
        ? t('goals.months.summaryAll', { count: closed.count })
        : closed.met === 0
          ? t('goals.months.summaryNone', { count: closed.count })
          : t('goals.months.summary', { count: closed.met, total: closed.count })
  // The legend names only what the bars show: "below the objective" under a goal that never
  // missed one would send the reader looking for a grey bar.
  const shown = new Set<'met' | 'short' | 'objective' | 'future' | 'corrected'>()
  for (const month of months ?? []) {
    const future = month.yearMonth > currentMonth
    if (future || (month.yearMonth === currentMonth && month.effective == null)) shown.add('future')
    else {
      if (month.effective != null) shown.add(monthMet(month) ? 'met' : 'short')
      shown.add('objective')
    }
    if (month.manualActual != null || month.override != null) shown.add('corrected')
  }
  const backfillError = extendYear.error ?? extendMonth.error

  return (
    <section aria-labelledby="goal-months" className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        {/* Focusable, so the page can take the reader here from the goals list's menu. */}
        <Heading level={2} id="goal-months" tabIndex={-1}>{t('goals.months.title')}</Heading>
        <Text color="secondary">
          {summary ? `${summary} ` : ''}{t('goals.months.hint')}
        </Text>
      </div>

      {isLoading ? (
        <Skeleton height={PLOT_BOX + 32} />
      ) : months && months.length > 0 ? (
        <>
          <MonthBars months={months} currentMonth={currentMonth} onSelect={setSelected} />
          <ul className="flex flex-wrap gap-x-4 gap-y-1">
            {(['met', 'short', 'objective', 'future', 'corrected'] as const).filter((kind) => shown.has(kind)).map((kind) => (
              <li key={kind} className="flex items-center gap-1.5">
                <LegendMark kind={kind} />
                <Text type="supporting" color="secondary">{t(`goals.months.legend.${kind}`)}</Text>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <Text color="secondary">{t('goals.months.empty')}</Text>
      )}

      {/* Rare, so last: someone who was saving before creating the goal adds those months back. */}
      <div className="flex flex-col items-start gap-3 border-t border-[var(--color-border)] pt-4 @3xl:flex-row @3xl:items-center @3xl:justify-between">
        <Text color="secondary">{t('goals.months.backfillHint')}</Text>
        <div className="flex shrink-0 flex-wrap gap-2">
          <Button
            label={t('goals.months.addMonth')}
            variant="secondary"
            size="sm"
            isLoading={extendMonth.isPending}
            onClick={() => extendMonth.mutate(goal.id)}
          />
          <Button
            label={t('goals.months.addYear')}
            variant="secondary"
            size="sm"
            isLoading={extendYear.isPending}
            onClick={() => extendYear.mutate(goal.id)}
          />
        </div>
      </div>
      {backfillError && (
        <Text role="alert" color="inherit" className="text-destructive">{formatApiError(backfillError, t)}</Text>
      )}

      <Dialog
        isOpen={entry != null}
        onOpenChange={(open) => { if (!open) setSelected(null) }}
        width={440}
        padding={6}
        purpose="form"
      >
        {entry && (
          <MonthDialog
            key={entry.yearMonth}
            goal={goal}
            entry={entry}
            isFuture={entry.yearMonth > currentMonth}
            onClose={() => setSelected(null)}
          />
        )}
      </Dialog>
    </section>
  )
}
