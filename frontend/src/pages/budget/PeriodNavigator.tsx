import { CaretLeft, CaretRight } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { DropdownMenu, DropdownMenuRadioGroup, DropdownMenuRadioItem } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { useBudgetSettings } from '@/features/budget/hooks'
import { capitalizeFirst, getLocale } from '@/lib/utils'
import type { CashflowPeriod } from '@/types/api'
import { pad2, addDays, yearOf, yearAnchor, cycleAnchor } from './period-navigator-helpers'

/** Today as YYYY-MM-DD in local time. */
function getTodayIso(): string {
  const d = new Date()
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`
}

// ─── Component ────────────────────────────────────────────────────────────────

export function PeriodNavigator({
  period,
  from,
  to,
  onAnchorChange,
}: {
  period: CashflowPeriod
  from?: string
  to?: string
  onAnchorChange: (anchorIso: string) => void
}) {
  const { t } = useTranslation()
  const { data: settings } = useBudgetSettings()
  const cycleStartDay = settings?.cycleStartDay ?? 1

  const todayIso = getTodayIso()
  const currentYear = Number(todayIso.slice(0, 4))
  const locale = getLocale()
  const effective = from ?? todayIso

  // ─── Label ─────────────────────────────────────────────────────────────────
  const label: string = (() => {
    if (period === 'CYCLE') {
      const [ey, em, ed] = effective.split('-').map(Number)
      return capitalizeFirst(
        new Intl.DateTimeFormat(locale, {
          month: 'long',
          year: 'numeric',
          timeZone: 'UTC',
        }).format(new Date(Date.UTC(ey, em - 1, ed))),
        locale,
      )
    }
    return effective.slice(0, 4)
  })()

  // ─── Next disabled: at or beyond the current period (or not yet resolved) ──
  const nextDisabled = !to || to >= todayIso

  // ─── Navigation handlers ───────────────────────────────────────────────────
  function handlePrev() {
    if (period === 'CYCLE') {
      onAnchorChange(addDays(effective, -1))
    } else {
      onAnchorChange(yearAnchor(yearOf(effective) - 1, currentYear, todayIso))
    }
  }

  function handleNext() {
    if (period === 'CYCLE') {
      onAnchorChange(addDays(to ?? todayIso, 1))
    } else {
      onAnchorChange(yearAnchor(yearOf(effective) + 1, currentYear, todayIso))
    }
  }

  // ─── Jump items ────────────────────────────────────────────────────────────
  const todayYear = Number(todayIso.slice(0, 4))
  const todayMonth = Number(todayIso.slice(5, 7))

  const jumpItems =
    period === 'CYCLE'
      ? Array.from({ length: 24 }, (_, i) => {
          // Subtract i months from today's year-month.
          const totalMonths = todayYear * 12 + (todayMonth - 1) - i
          const y = Math.floor(totalMonths / 12)
          const m = (totalMonths % 12) + 1
          const itemLabel = capitalizeFirst(
            new Intl.DateTimeFormat(locale, {
              month: 'long',
              year: 'numeric',
              timeZone: 'UTC',
            }).format(new Date(Date.UTC(y, m - 1, 1))),
            locale,
          )
          return { key: `${y}-${pad2(m)}`, label: itemLabel, anchor: cycleAnchor(y, m, cycleStartDay) }
        })
        .filter(({ anchor }) => anchor <= todayIso)
      : Array.from({ length: 6 }, (_, i) => {
          const y = currentYear - i
          return { key: String(y), label: String(y), anchor: yearAnchor(y, currentYear, todayIso) }
        })

  // The period on screen, as the menu keys it, so the menu shows which one it is.
  const currentKey = period === 'CYCLE' ? effective.slice(0, 7) : effective.slice(0, 4)

  return (
    <div className="flex items-center gap-1">
      <Button
        label={t('budget.period.prev')}
        icon={<Icon icon={CaretLeft} />}
        variant="ghost"
        isIconOnly
        onClick={handlePrev}
      />

      {/* The label doubles as the menu that jumps to another period. */}
      <DropdownMenu
        button={{ label, variant: 'ghost' }}
        hasChevron
        alignment="end"
        menuWidth={176}
        menuMaxHeight={288}
      >
        <DropdownMenuRadioGroup
          label={t('budget.period.label')}
          value={currentKey}
          onChange={(key) => {
            const item = jumpItems.find((candidate) => candidate.key === key)
            if (item) onAnchorChange(item.anchor)
          }}
        >
          {jumpItems.map((item) => (
            <DropdownMenuRadioItem key={item.key} value={item.key} label={item.label} />
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenu>

      <Button
        label={t('budget.period.next')}
        icon={<Icon icon={CaretRight} />}
        variant="ghost"
        isIconOnly
        onClick={handleNext}
        isDisabled={nextDisabled}
      />
    </div>
  )
}
