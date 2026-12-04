import { useState, useMemo, useEffect, useRef } from 'react'
import { useParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useGoal, useGoalMonths, useSetMonthOverride, useDeleteMonthOverride, useSetManualContribution, useDeleteManualContribution, useExtendGoalHistory, useExtendGoalHistoryByMonth } from '@/features/goals/hooks'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { NumericInput } from '@/components/shared/NumericInput'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Badge } from '@/components/ui/badge'
import { Skeleton } from '@/components/ui/skeleton'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Sheet, SheetContent, SheetHeader, SheetTitle, SheetDescription } from '@/components/ui/sheet'
import { Separator } from '@/components/ui/separator'
import { ArrowCounterClockwise, CircleNotch, Plus, X } from '@phosphor-icons/react'
import { cn, formatPercent, localeFromLanguage, parseAmount } from '@/lib/utils'
import { extractErrorMessage } from '@/lib/errors'
import { useMoney } from '@/hooks/use-money'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

function isPastOrCurrent(ym: string): boolean {
  const now = new Date()
  const [y, m] = ym.split('-').map(Number)
  return y < now.getFullYear() || (y === now.getFullYear() && m <= now.getMonth() + 1)
}

function currentYearMonth(): string {
  const now = new Date()
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`
}

function monthDate(ym: string): Date {
  const [year, month] = ym.split('-').map(Number)
  return new Date(year, month - 1, 1)
}

function capitalizeLocalized(value: string, locale: string): string {
  const [first = '', ...rest] = Array.from(value)
  return first.toLocaleUpperCase(locale) + rest.join('')
}

function monthLongName(ym: string, locale: string): string {
  return capitalizeLocalized(new Intl.DateTimeFormat(locale, { month: 'long' }).format(monthDate(ym)), locale)
}

function fullMonthName(ym: string, locale: string): string {
  const label = new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' }).format(monthDate(ym))
  return capitalizeLocalized(label, locale)
}

function groupByYear(months: GoalMonthEntry[]): { year: number; entries: GoalMonthEntry[] }[] {
  const map = new Map<number, GoalMonthEntry[]>()
  for (const e of months) {
    const year = parseInt(e.yearMonth.split('-')[0])
    if (!map.has(year)) map.set(year, [])
    map.get(year)!.push(e)
  }
  return Array.from(map.entries())
    .sort(([a], [b]) => a - b)
    .map(([year, entries]) => ({ year, entries }))
}

// ---------------------------------------------------------------------------
// Progress Ring
// ---------------------------------------------------------------------------

const COLORS = {
  success: 'var(--chart-4)',
  successText: 'var(--primary)',
  warning: 'var(--muted-foreground)',
  destructive: 'oklch(from var(--destructive) calc(l + 0.15) c h)',
  destructiveText: 'var(--destructive)',
  muted: 'var(--muted)',
  mutedFg: 'var(--muted-foreground)',
  overshoot: 'var(--foreground)',
} as const

function ProgressRing({ pct, color, size = 80, stroke = 8 }: {
  pct: number; color: string; size?: number; stroke?: number
}) {
  const r = (size - stroke) / 2
  const circ = 2 * Math.PI * r
  const isOverflow = pct > 1
  const baseFilled = Math.min(1, Math.max(0, pct)) * circ
  const bonusFilled = isOverflow ? Math.min(pct - 1, 1) * circ : 0
  const bonusIsFullCircle = bonusFilled >= circ - 0.1

  return (
    <svg width={size} height={size} overflow="visible" style={{ transform: 'rotate(-90deg)' }}>
      <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--muted)" strokeWidth={stroke} />
      <circle
        cx={size / 2} cy={size / 2} r={r} fill="none"
        stroke={color} strokeWidth={stroke}
        strokeDasharray={`${baseFilled} ${circ}`}
        strokeLinecap={isOverflow || baseFilled === 0 ? 'butt' : 'round'}
      />
      {isOverflow && (
        <circle
          cx={size / 2} cy={size / 2} r={r} fill="none"
          stroke={COLORS.overshoot} strokeWidth={stroke}
          strokeDasharray={`${bonusFilled} ${circ}`}
          strokeLinecap={bonusIsFullCircle ? 'butt' : 'round'}
        />
      )}
    </svg>
  )
}

function getProgressColor(
  entry: GoalMonthEntry,
  isPast: boolean,
  locale?: string,
): { color: string; pct: number; label: string | null; textColor: string } {
  if (!isPast || entry.effective == null) {
    return { color: COLORS.muted, pct: 0, label: null, textColor: COLORS.mutedFg }
  }
  const obj = entry.objective ?? 0
  const ratio = obj > 0 ? entry.effective / obj : (entry.effective >= 0 ? 1 : 0)
  const label = formatPercent(ratio * 100, { fractionDigits: 0 }, locale)
  if (ratio >= 1) return { color: COLORS.success, pct: ratio, label, textColor: COLORS.successText }
  if (ratio >= 0.6) return { color: COLORS.warning, pct: ratio, label, textColor: COLORS.warning }
  return { color: COLORS.destructive, pct: ratio, label, textColor: COLORS.destructiveText }
}


// ---------------------------------------------------------------------------
// View: Year Grid (default)
// ---------------------------------------------------------------------------

function YearGridView({ months, selectedYm, onSelect, onAddPreviousMonth, isAddingMonth }: {
  months: GoalMonthEntry[]; selectedYm: string | null; onSelect: (ym: string) => void
  onAddPreviousMonth: () => void; isAddingMonth: boolean
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Whole euros everywhere in the grid: one unit for every ring and objective, and the
  // widest realistic monthly amount ("12 345 €") still fits inside the 80px ring.
  const wholeEuros = (value: number) => money.amount(value, undefined, { maximumFractionDigits: 0 })
  const years = useMemo(() => groupByYear((months ?? []).filter(e => isPastOrCurrent(e.yearMonth))), [months])
  const earliestYear = years[0]?.year
  const currentYm = currentYearMonth()
  const currentMonthRef = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    currentMonthRef.current?.scrollIntoView({ block: 'nearest' })
  }, [])

  return (
    <div className="space-y-4">
      {years.map(({ year, entries }) => (
        <Card key={year}>
          <CardHeader className="pb-2">
            <CardTitle>{year}</CardTitle>
          </CardHeader>
          <CardContent className="px-4">
            <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
              {year === earliestYear && (
                <button
                  type="button"
                  onClick={onAddPreviousMonth}
                  disabled={isAddingMonth}
                  title={t('goals.addPreviousMonth')}
                  aria-label={t('goals.addPreviousMonth')}
                  className="flex flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-border px-3 py-3.5 transition-colors cursor-pointer text-muted-foreground hover:bg-accent/50 hover:text-foreground disabled:opacity-50 disabled:cursor-not-allowed"
                >
                  {isAddingMonth
                    ? <CircleNotch className="size-5 animate-spin" />
                    : <Plus className="size-5" />}
                  <span className="text-xs font-semibold leading-tight text-center">
                    {t('goals.addPreviousMonth')}
                  </span>
                </button>
              )}
              {entries.map(entry => {
                const isSelected = selectedYm === entry.yearMonth
                const isCurrent = entry.yearMonth === currentYm
                const hasOverride = entry.override != null
                const hasManual = entry.manualActual != null
                const { color, pct, textColor } = getProgressColor(entry, true, locale)
                const effectiveText = entry.effective != null ? wholeEuros(entry.effective) : null
                const percentLabel = effectiveText != null
                  ? (pct > 1
                    ? `+${formatPercent((pct - 1) * 100, { fractionDigits: 0 }, locale)}`
                    : formatPercent(pct * 100, { fractionDigits: 0 }, locale))
                  : null

                return (
                  <button
                    key={entry.yearMonth}
                    type="button"
                    ref={isCurrent ? currentMonthRef : undefined}
                    aria-current={isCurrent ? 'date' : undefined}
                    onClick={() => onSelect(entry.yearMonth)}
                    className={cn(
                      'flex flex-col items-center justify-between gap-2.5 rounded-xl border px-3 py-3.5 transition-colors cursor-pointer scroll-mb-28',
                      isSelected ? 'border-primary bg-primary/5' : 'border-border hover:bg-accent/50',
                    )}
                  >
                    <span className={cn('text-sm font-semibold leading-none', isCurrent ? 'text-primary' : 'text-foreground')}>
                      {monthLongName(entry.yearMonth, locale)}
                    </span>
                    <div className="relative">
                      {hasOverride && !hasManual && (
                        <div className="absolute top-[3px] right-[3px] z-10 w-[9px] h-[9px] rounded-full bg-foreground border-2 border-background" />
                      )}
                      {hasManual && (
                        <div className="absolute top-[3px] right-[3px] z-10 w-[9px] h-[9px] rounded-full bg-primary border-2 border-background" />
                      )}
                      <ProgressRing pct={pct} color={color} />
                      <div className="absolute inset-0 flex flex-col items-center justify-center pointer-events-none gap-1">
                        {effectiveText != null ? (
                          <>
                            <span className="text-xs font-bold leading-none tabular-nums text-foreground">
                              {effectiveText}
                            </span>
                            <span className="text-xs font-semibold leading-none tabular-nums" style={{ color: textColor }}>
                              {percentLabel}
                            </span>
                          </>
                        ) : (
                          <span className="text-[13px] font-bold leading-none" style={{ color: COLORS.mutedFg }}>
                            –
                          </span>
                        )}
                      </div>
                    </div>
                    <span className="flex flex-wrap items-baseline justify-center gap-x-1 text-center text-xs leading-tight text-muted-foreground tabular-nums">
                      <span>{t('goals.objectiveShort')}</span>
                      {' '}
                      <span className="font-medium text-foreground">{wholeEuros(entry.objective ?? 0)}</span>
                    </span>
                  </button>
                )
              })}
            </div>
          </CardContent>
        </Card>
      ))}
      {years.length > 0 && (
        <div className="flex flex-wrap items-center gap-x-5 gap-y-2 px-1 text-xs text-muted-foreground">
          <span className="flex items-center gap-2">
            <ProgressRing pct={0.7} color={COLORS.mutedFg} size={16} stroke={3} />
            {t('goals.legendProgress')}
          </span>
          <span className="flex items-center gap-2">
            <ProgressRing pct={1.3} color={COLORS.success} size={16} stroke={3} />
            {t('goals.legendOvershoot')}
          </span>
        </div>
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// View: Timeline
// ---------------------------------------------------------------------------

function TimelineView({ months, selectedYm, onSelect }: {
  months: GoalMonthEntry[]; selectedYm: string | null; onSelect: (ym: string) => void
}) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const currentYm = currentYearMonth()
  const sorted = useMemo(() =>
    [...(months ?? [])].filter(e => isPastOrCurrent(e.yearMonth)).reverse(),
    [months]
  )

  return (
    <Card>
      <CardContent className="space-y-1.5">
        {sorted.map(entry => {
          const isSelected = selectedYm === entry.yearMonth
          const isCurrent = entry.yearMonth === currentYm
          const { color, pct, label, textColor } = getProgressColor(entry, true, locale)

          return (
            <button
              key={entry.yearMonth}
              type="button"
              aria-current={isCurrent ? 'date' : undefined}
              onClick={() => onSelect(entry.yearMonth)}
              className={cn(
                'w-full flex flex-col gap-2 rounded-lg px-3 py-2.5 text-left transition-colors cursor-pointer @xl:flex-row @xl:items-center @xl:gap-3',
                isSelected ? 'bg-primary/5' : 'hover:bg-accent/50',
              )}
            >
              <div className="flex items-center justify-between gap-2 @xl:w-36 @xl:shrink-0">
                <span className={cn('text-sm font-medium', isCurrent ? 'text-primary' : 'text-foreground')}>
                  {fullMonthName(entry.yearMonth, locale)}
                </span>
                <span
                  className="text-xs font-semibold tabular-nums @xl:hidden"
                  style={{ color: textColor }}
                >
                  {label ?? t('goals.noData')}
                </span>
              </div>

              <div className="h-2 w-full shrink-0 rounded-full bg-muted overflow-hidden @xl:flex-1">
                {entry.effective != null && pct > 0 && (
                  <div
                    className="h-full rounded-full transition-[width]"
                    style={{ width: `${Math.min(100, pct * 100)}%`, backgroundColor: color }}
                  />
                )}
              </div>

              <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 @xl:shrink-0 @xl:justify-end">
                <span
                  className="hidden min-w-12 shrink-0 text-right text-xs font-semibold tabular-nums @xl:inline"
                  style={{ color: textColor }}
                >
                  {label ?? t('goals.noData')}
                </span>

                <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 tabular-nums">
                  <span className="min-w-20 text-sm font-semibold text-foreground @xl:text-right">
                    {entry.effective != null
                      ? <CurrencyDisplay value={entry.effective} />
                      : <span className="text-muted-foreground">{t('goals.noData')}</span>}
                  </span>
                  <span className="text-xs text-muted-foreground">
                    {t('goals.objectiveShort')}{' '}
                    <CurrencyDisplay value={entry.objective ?? 0} className="font-medium text-foreground" />
                  </span>
                </div>

                {(entry.manualActual != null || entry.override != null) && (
                  <div className="flex items-center gap-1">
                    {entry.manualActual != null && (
                      <Badge variant="secondary">{t('goals.declared')}</Badge>
                    )}
                    {entry.override != null && (
                      <Badge variant="outline">{t('goals.modified')}</Badge>
                    )}
                  </div>
                )}
              </div>
            </button>
          )
        })}
      </CardContent>
    </Card>
  )
}

// ---------------------------------------------------------------------------
// View: Calendar Grid
// ---------------------------------------------------------------------------

function CalendarGridView({ months, selectedYm, onSelect }: {
  months: GoalMonthEntry[]; selectedYm: string | null; onSelect: (ym: string) => void
}) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const currentYm = currentYearMonth()
  const years = useMemo(() => groupByYear(months), [months])

  return (
    <div className="space-y-4">
      {years.map(({ year, entries }) => (
        <Card key={year}>
          <CardHeader className="pb-2">
            <CardTitle>{year}</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(10.5rem,1fr))] gap-3">
              {entries.map(entry => {
                const isSelected = selectedYm === entry.yearMonth
                const isCurrent = entry.yearMonth === currentYm
                const isPast = isPastOrCurrent(entry.yearMonth)
                const { color, pct, label, textColor } = getProgressColor(entry, isPast, locale)

                return (
                  <button
                    key={entry.yearMonth}
                    type="button"
                    aria-current={isCurrent ? 'date' : undefined}
                    onClick={() => onSelect(entry.yearMonth)}
                    className={cn(
                      'flex h-full min-w-0 flex-col justify-between gap-3 rounded-xl border p-3.5 text-left transition-colors cursor-pointer',
                      isSelected
                        ? 'border-primary bg-primary/5'
                        : isPast
                          ? 'border-border hover:bg-accent/50'
                          : 'border-border/70 bg-muted/25 hover:bg-accent/50',
                    )}
                  >
                    <div className="min-w-0 space-y-2.5">
                      <div className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5">
                        <span className={cn('text-sm font-semibold leading-none', isCurrent ? 'text-primary' : 'text-foreground')}>
                          {monthLongName(entry.yearMonth, locale)}
                        </span>
                        {label != null && (
                          <span className="shrink-0 text-xs font-semibold tabular-nums leading-none" style={{ color: textColor }}>
                            {label}
                          </span>
                        )}
                      </div>

                      <div className="h-2 w-full rounded-full bg-muted overflow-hidden">
                        {isPast && entry.effective != null && pct > 0 && (
                          <div
                            className="h-full rounded-full transition-[width]"
                            style={{ width: `${Math.min(100, pct * 100)}%`, backgroundColor: color }}
                          />
                        )}
                      </div>
                    </div>

                    <div className="min-w-0 space-y-1">
                      <div className="text-sm font-semibold leading-snug tabular-nums">
                        {entry.effective != null ? (
                          <CurrencyDisplay value={entry.effective} className="text-foreground" />
                        ) : (
                          <span className="text-muted-foreground">{t('goals.noData')}</span>
                        )}
                      </div>
                      <div className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5 text-xs leading-snug tabular-nums">
                        <span className="text-muted-foreground">{t('goals.objectiveShort')}</span>
                        {' '}
                        <CurrencyDisplay value={entry.objective ?? 0} className="font-medium text-foreground" />
                      </div>
                      {(entry.manualActual != null || entry.override != null) && (
                        <div className="flex flex-wrap gap-1 pt-1">
                          {entry.manualActual != null && <Badge variant="secondary">{t('goals.declared')}</Badge>}
                          {entry.override != null && <Badge variant="outline">{t('goals.modified')}</Badge>}
                        </div>
                      )}
                    </div>
                  </button>
                )
              })}
            </div>
          </CardContent>
        </Card>
      ))}
    </div>
  )
}

// ---------------------------------------------------------------------------
// Month Detail Panel
// ---------------------------------------------------------------------------

function MonthDetailPanel({ goalId, entry, onClose, className }: {
  goalId: number; entry: GoalMonthEntry; onClose: () => void; className?: string
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const setOverride = useSetMonthOverride()
  const deleteOverride = useDeleteMonthOverride()
  const setManual = useSetManualContribution()
  const deleteManual = useDeleteManualContribution()

  const [overrideValue, setOverrideValue] = useState(entry.override?.toString() ?? '')
  const [manualValue, setManualValue] = useState(entry.manualActual?.toString() ?? '')
  const [overrideValidationError, setOverrideValidationError] = useState<string | null>(null)
  const [manualValidationError, setManualValidationError] = useState<string | null>(null)

  const busy = setOverride.isPending || deleteOverride.isPending || setManual.isPending || deleteManual.isPending
  const overrideError = overrideValidationError
    ?? (setOverride.error ? extractErrorMessage(setOverride.error, t('common.error')) : null)
    ?? (deleteOverride.error ? extractErrorMessage(deleteOverride.error, t('common.error')) : null)
  const manualError = manualValidationError
    ?? (setManual.error ? extractErrorMessage(setManual.error, t('common.error')) : null)
    ?? (deleteManual.error ? extractErrorMessage(deleteManual.error, t('common.error')) : null)

  return (
    <Card className={className}>
      <CardHeader className="pb-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <CardTitle className="text-base">{fullMonthName(entry.yearMonth, locale)}</CardTitle>
            {entry.override != null && (
              <Badge variant="outline" className="text-xs">{t('goals.modified')}</Badge>
            )}
            {entry.manualActual != null && (
              <Badge variant="secondary" className="text-xs">{t('goals.declared')}</Badge>
            )}
          </div>
          <Button variant="ghost" size="icon-sm" aria-label={t('common.close')} onClick={onClose}>
            <X className="size-4" aria-hidden="true" />
          </Button>
        </div>
      </CardHeader>
      <Separator />
      <CardContent>
        <div className="grid grid-cols-1 gap-6">
          {/* Objective override */}
          <div className="space-y-3">
            <Label>{t('goals.monthlyObjective')}</Label>
            <p className="text-sm text-muted-foreground">
              {t('common.labelColon', { label: t('goals.calculatedObjective') })} <CurrencyDisplay value={entry.objective} className="text-foreground" />
            </p>
            <div className="relative">
              <NumericInput
                value={overrideValue}
                onChange={e => {
                  setOverrideValue(e.target.value)
                  setOverrideValidationError(null)
                  if (!busy) {
                    setOverride.reset?.()
                    deleteOverride.reset?.()
                  }
                }}
                placeholder={money.quantity(entry.objective)}
                className="pr-8"
              />
              <span className="absolute right-3 top-1/2 -translate-y-1/2 text-sm text-muted-foreground pointer-events-none">€</span>
            </div>
            {overrideError && (
              <p role="alert" className="text-sm text-destructive">{overrideError}</p>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  setOverrideValue(String(entry.objective))
                  setOverrideValidationError(null)
                  if (!busy) {
                    setOverride.reset?.()
                    deleteOverride.reset?.()
                  }
                }}
              >
                {t('goals.calculatedObjective')}
              </Button>
              <Button
                size="sm"
                disabled={busy}
                onClick={() => {
                  const amount = parseAmount(overrideValue)
                  if (!Number.isFinite(amount) || amount < 0) {
                    setOverrideValidationError(t('common.error'))
                    return
                  }
                  setOverrideValidationError(null)
                  deleteOverride.reset?.()
                  setOverride.mutate({ id: goalId, ym: entry.yearMonth, amount })
                }}
              >
                {setOverride.isPending && <CircleNotch className="size-3 animate-spin" />}
                {t('goals.saveOverride')}
              </Button>
              {entry.override != null && (
                <Button
                  variant="outline"
                  size="sm"
                  className="text-destructive hover:border-destructive/40 hover:bg-destructive/10 hover:text-destructive"
                  disabled={busy}
                  onClick={() => {
                    setOverrideValidationError(null)
                    setOverride.reset?.()
                    deleteOverride.mutate({ id: goalId, ym: entry.yearMonth })
                  }}
                >
                  <ArrowCounterClockwise className="size-3.5" aria-hidden="true" />
                  {t('goals.resetOverride')}
                </Button>
              )}
            </div>
          </div>

          {/* Manual contribution */}
          <div className="space-y-3">
            <Label>{t('goals.actual')}</Label>
            <p className="text-sm text-muted-foreground">
              {t('common.labelColon', { label: t('goals.fromAccounts') })} {entry.actual != null ? <CurrencyDisplay value={entry.actual} className="text-foreground" /> : t('goals.noData')}
            </p>
            <div className="relative">
              <NumericInput
                value={manualValue}
                onChange={e => {
                  setManualValue(e.target.value)
                  setManualValidationError(null)
                  if (!busy) {
                    setManual.reset?.()
                    deleteManual.reset?.()
                  }
                }}
                placeholder={entry.actual != null ? money.quantity(entry.actual) : ''}
                className="pr-8"
              />
              <span className="absolute right-3 top-1/2 -translate-y-1/2 text-sm text-muted-foreground pointer-events-none">€</span>
            </div>
            {manualError && (
              <p role="alert" className="text-sm text-destructive">{manualError}</p>
            )}
            <div className="flex flex-wrap gap-2">
              {entry.actual != null && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    setManualValue(entry.actual!.toString())
                    setManualValidationError(null)
                    if (!busy) {
                      setManual.reset?.()
                      deleteManual.reset?.()
                    }
                  }}
                >
                  {t('goals.fromAccounts')}
                </Button>
              )}
              <Button
                size="sm"
                disabled={busy}
                onClick={() => {
                  const amount = parseAmount(manualValue)
                  if (!Number.isFinite(amount) || amount < 0) {
                    setManualValidationError(t('common.error'))
                    return
                  }
                  setManualValidationError(null)
                  deleteManual.reset?.()
                  setManual.mutate({ id: goalId, ym: entry.yearMonth, amount })
                }}
              >
                {setManual.isPending && <CircleNotch className="size-3 animate-spin" />}
                {t('goals.saveManual')}
              </Button>
              {entry.manualActual != null && (
                <Button
                  variant="outline"
                  size="sm"
                  className="text-destructive hover:border-destructive/40 hover:bg-destructive/10 hover:text-destructive"
                  disabled={busy}
                  onClick={() => {
                    setManualValidationError(null)
                    setManual.reset?.()
                    deleteManual.mutate({ id: goalId, ym: entry.yearMonth })
                  }}
                >
                  <ArrowCounterClockwise className="size-3.5" aria-hidden="true" />
                  {t('goals.resetManual')}
                </Button>
              )}
            </div>
          </div>
        </div>
      </CardContent>
    </Card>
  )
}

// ---------------------------------------------------------------------------
// Goal Calendar Section (embedded in GoalDetailPage & GoalCalendarPage)
// ---------------------------------------------------------------------------

export function GoalCalendarSection({ goalId, goal }: { goalId: number; goal: GoalProgress }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)

  const { data: months, isLoading: monthsLoading } = useGoalMonths(goalId)
  const extendHistory = useExtendGoalHistory()
  const extendHistoryByMonth = useExtendGoalHistoryByMonth()

  const [viewMode, setViewMode] = useState<'grid' | 'timeline' | 'calendar'>('grid')
  const [selectedYm, setSelectedYm] = useState<string | null>(null)
  const [prevGoalId, setPrevGoalId] = useState(goalId)
  if (!Object.is(goalId, prevGoalId)) {
    setPrevGoalId(goalId)
    setSelectedYm(null)
  }

  // Track the `lg` breakpoint so the bottom sheet only opens on mobile/tablet —
  // on desktop the sticky side panel already shows the selected month.
  const [isDesktop, setIsDesktop] = useState(false)
  useEffect(() => {
    const mql = window.matchMedia('(min-width: 1024px)')
    const onChange = () => setIsDesktop(mql.matches)
    onChange()
    mql.addEventListener('change', onChange)
    return () => mql.removeEventListener('change', onChange)
  }, [])

  const selectedEntry = selectedYm ? (months ?? []).find(e => e.yearMonth === selectedYm) ?? null : null

  // The earliest rendered year drives the "+ Add <year>" backfill button.
  const earliestYear = (months ?? []).length
    ? Math.min(...(months ?? []).map(e => parseInt(e.yearMonth.split('-')[0])))
    : new Date().getFullYear()
  const yearToAdd = earliestYear - 1

  if (monthsLoading) {
    return (
      <div className="space-y-6">
        <Skeleton className="h-9 w-72" />
        <Card>
          <CardContent className="px-4">
            <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
              {Array.from({ length: 12 }).map((_, i) => (
                <div key={i} className="flex flex-col items-center gap-2.5 rounded-xl border border-border px-3 py-3.5">
                  <Skeleton className="h-3.5 w-10" />
                  <Skeleton className="size-[80px] rounded-full" />
                  <Skeleton className="h-3 w-20" />
                </div>
              ))}
            </div>
          </CardContent>
        </Card>
      </div>
    )
  }

  const pastMonths = (months ?? []).filter(e => isPastOrCurrent(e.yearMonth))
  const achievedCount = pastMonths.filter(
    e => e.effective != null && e.objective != null && e.effective >= e.objective
  ).length

  return (
    <div className="space-y-6">
      {/* Summary bar + compact view switcher */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3 text-sm">
          <span className="text-muted-foreground">
            {t('common.labelColon', { label: t('goals.monthlyObjective') })} <CurrencyDisplay value={goal.monthlyNeeded ?? 0} className="text-foreground" />
          </span>
          {pastMonths.length > 0 && (
            <Badge variant="secondary">
              {achievedCount}/{pastMonths.length} {t('goals.achieved')}
            </Badge>
          )}
        </div>

        <Tabs value={viewMode} onValueChange={(v) => setViewMode(v as typeof viewMode)}>
          <TabsList>
            <TabsTrigger value="grid">
              {t('goals.viewGrid')}
            </TabsTrigger>
            <TabsTrigger value="timeline">
              {t('goals.viewTimeline')}
            </TabsTrigger>
            <TabsTrigger value="calendar">
              {t('goals.viewCalendar')}
            </TabsTrigger>
          </TabsList>
        </Tabs>
      </div>

      {/* Backfill: extend history one year before the goal's creation */}
      <Card className="flex flex-row items-center justify-between gap-3 px-4 py-2.5">
        <p className="text-sm text-muted-foreground">{t('goals.backfillHint')}</p>
        <Button
          variant="outline"
          size="sm"
          className="shrink-0"
          disabled={extendHistory.isPending}
          onClick={() => extendHistory.mutate(goalId)}
        >
          {extendHistory.isPending && <CircleNotch className="size-3 animate-spin" />}
          {t('goals.addYear', { year: yearToAdd })}
        </Button>
      </Card>

      {/* Two-column layout: active view (left) + sticky edit panel (right, desktop) */}
      <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_360px] items-start">
        <div className="@container min-w-0 space-y-4">
          {viewMode === 'grid' && (
            <YearGridView
              months={months ?? []}
              selectedYm={selectedYm}
              onSelect={setSelectedYm}
              onAddPreviousMonth={() => extendHistoryByMonth.mutate(goalId)}
              isAddingMonth={extendHistoryByMonth.isPending}
            />
          )}
          {viewMode === 'timeline' && (
            <TimelineView months={months ?? []} selectedYm={selectedYm} onSelect={setSelectedYm} />
          )}
          {viewMode === 'calendar' && (
            <CalendarGridView months={months ?? []} selectedYm={selectedYm} onSelect={setSelectedYm} />
          )}
        </div>

        {/* Desktop: sticky side panel (does not collapse → no layout shift) */}
        <div className="hidden lg:block lg:sticky lg:top-4">
          {selectedEntry ? (
            <MonthDetailPanel key={selectedEntry.yearMonth} goalId={goalId} entry={selectedEntry} onClose={() => setSelectedYm(null)} />
          ) : (
            <Card className="flex items-center justify-center p-6">
              <p className="text-center text-sm text-muted-foreground">{t('goals.clickMonthHint')}</p>
            </Card>
          )}
        </div>
      </div>

      {/* Mobile/tablet: bottom sheet */}
      <Sheet
        open={!!selectedEntry && !isDesktop}
        onOpenChange={(open) => { if (!open) setSelectedYm(null) }}
      >
        <SheetContent
          side="bottom"
          showCloseButton={false}
          className="p-4"
        >
          <SheetHeader className="sr-only">
            <SheetTitle>{selectedEntry ? fullMonthName(selectedEntry.yearMonth, locale) : ''}</SheetTitle>
            <SheetDescription>{t('goals.calendar')}</SheetDescription>
          </SheetHeader>
          {selectedEntry && (
            <MonthDetailPanel
              key={selectedEntry.yearMonth}
              goalId={goalId}
              entry={selectedEntry}
              onClose={() => setSelectedYm(null)}
              className={cn('border-0 bg-transparent shadow-none')}
            />
          )}
        </SheetContent>
      </Sheet>
    </div>
  )
}

// ---------------------------------------------------------------------------
// Goal Calendar Page (standalone wrapper kept for backwards compatibility)
// ---------------------------------------------------------------------------

export function GoalCalendarPage() {
  const { id } = useParams<{ id: string }>()
  const goalId = Number(id)
  const { t } = useTranslation()

  const { data: goal, isLoading: goalLoading, error: goalError } = useGoal(goalId)

  if (goalLoading) {
    return (
      <div className="space-y-6">
        <PageHeader title={t('goals.calendar')} back={{ to: '/goals' }} />
        <Skeleton className="h-9 w-72" />
        <Card>
          <CardContent className="px-4">
            <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
              {Array.from({ length: 12 }).map((_, i) => (
                <div key={i} className="flex flex-col items-center gap-2.5 rounded-xl border border-border px-3 py-3.5">
                  <Skeleton className="h-3.5 w-10" />
                  <Skeleton className="size-[80px] rounded-full" />
                  <Skeleton className="h-3 w-20" />
                </div>
              ))}
            </div>
          </CardContent>
        </Card>
      </div>
    )
  }

  if (goalError || !goal) {
    return (
      <div className="space-y-6">
        <PageHeader title={t('goals.calendar')} back={{ to: '/goals' }} />
        <ErrorState message={goalError?.message ?? t('common.notFound')} onRetry={() => window.location.reload()} />
      </div>
    )
  }

  return (
    <div className="space-y-6">
      <PageHeader
        surtitle={t('goals.calendar')}
        title={goal.name}
        back={{ to: '/goals' }}
      />
      <GoalCalendarSection goalId={goalId} goal={goal} />
    </div>
  )
}
