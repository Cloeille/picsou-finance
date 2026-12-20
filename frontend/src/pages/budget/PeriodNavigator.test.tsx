import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render, screen, fireEvent } from '@testing-library/react'
import { PeriodNavigator } from './PeriodNavigator'

// A fixed day: these tests must not change result with the calendar.
const NOW = new Date('2026-06-15T10:00:00')
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
})
afterEach(() => {
  vi.useRealTimers()
})

// ─── Hoisted mock config (accessible inside vi.mock factory) ─────────────────

const mockSettings = vi.hoisted(() => ({ cycleStartDay: 1 }))

// ─── Module mocks ─────────────────────────────────────────────────────────────

vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => ({ data: { cycleStartDay: mockSettings.cycleStartDay } }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

// Mock getLocale for deterministic en-US output.
vi.mock('@/lib/utils', () => ({
  getLocale: () => 'en-US',
  capitalizeFirst: (v: string, locale = 'en-US') => {
    const [first = '', ...rest] = Array.from(v)
    return first.toLocaleUpperCase(locale) + rest.join('')
  },
}))

// ─── Typing helper ────────────────────────────────────────────────────────────
// vi.fn() returns Mock<Procedure|Constructable> which TS does not directly assign to a
// typed callback prop. Cast at the JSX call site; keep the raw spy for assertions.
type AnchorSpy = ReturnType<typeof vi.fn>
function cb(spy: AnchorSpy): (anchorIso: string) => void {
  return spy as unknown as (anchorIso: string) => void
}

// The label is the menu's trigger; the menu lists the periods to jump to.
function openPeriods(label: RegExp): HTMLElement[] {
  fireEvent.click(screen.getByRole('button', { name: label }))
  return screen.getAllByRole('menuitemradio')
}

// ─── Helper: today as YYYY-MM-DD (mirrors component logic) ────────────────────
function getTodayIso(): string {
  const d = new Date(NOW)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

// ─── Test suites ──────────────────────────────────────────────────────────────

describe('PeriodNavigator', () => {
  // ── 1. CYCLE: past month (2024-03) ─────────────────────────────────────────
  describe('CYCLE past month — 2024-03', () => {
    let spy: AnchorSpy

    beforeEach(() => {
      spy = vi.fn()
    })

    it('renders a label "March 2024" (en-US locale)', () => {
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-01"
          to="2024-03-31"
          onAnchorChange={cb(spy)}
        />,
      )
      // The trigger button text is the Intl-formatted label
      expect(screen.getByRole('button', { name: /march 2024/i })).toBeInTheDocument()
    })

    it('Next is ENABLED for a past period (to < today)', () => {
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-01"
          to="2024-03-31"
          onAnchorChange={cb(spy)}
        />,
      )
      expect(screen.getByRole('button', { name: 'budget.period.next' })).not.toHaveAttribute('aria-disabled', 'true')
    })

    it('click Next → onAnchorChange("2024-04-01")', () => {
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-01"
          to="2024-03-31"
          onAnchorChange={cb(spy)}
        />,
      )
      fireEvent.click(screen.getByRole('button', { name: 'budget.period.next' }))
      expect(spy).toHaveBeenCalledWith('2024-04-01')
    })

    it('click Prev → onAnchorChange("2024-02-29") — addDays(from, -1) on a leap year', () => {
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-01"
          to="2024-03-31"
          onAnchorChange={cb(spy)}
        />,
      )
      fireEvent.click(screen.getByRole('button', { name: 'budget.period.prev' }))
      expect(spy).toHaveBeenCalledWith('2024-02-29')
    })
  })

  // ── 2. CYCLE: Next disabled when `to` >= today or undefined ────────────────
  describe('CYCLE — Next disabled', () => {
    it('Next is disabled when to is far in the future (to >= today)', () => {
      const spy = vi.fn()
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2999-12-01"
          to="2999-12-31"
          onAnchorChange={cb(spy)}
        />,
      )
      expect(screen.getByRole('button', { name: 'budget.period.next' })).toHaveAttribute('aria-disabled', 'true')
    })

    it('Next is disabled when to is undefined (period not yet resolved)', () => {
      const spy = vi.fn()
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-06-01"
          onAnchorChange={cb(spy)}
        />,
      )
      expect(screen.getByRole('button', { name: 'budget.period.next' })).toHaveAttribute('aria-disabled', 'true')
    })
  })

  // ── 3. YTD: past year 2024 ──────────────────────────────────────────────────
  describe('YTD — year 2024', () => {
    let spy: AnchorSpy

    beforeEach(() => {
      spy = vi.fn()
    })

    it('renders the label "2024"', () => {
      render(
        <PeriodNavigator
          period="YTD"
          from="2024-01-01"
          to="2024-12-31"
          onAnchorChange={cb(spy)}
        />,
      )
      // The trigger button text is just the year
      expect(screen.getByRole('button', { name: /^2024$/ })).toBeInTheDocument()
    })

    it('click Prev → onAnchorChange("2023-12-31")', () => {
      render(
        <PeriodNavigator
          period="YTD"
          from="2024-01-01"
          to="2024-12-31"
          onAnchorChange={cb(spy)}
        />,
      )
      fireEvent.click(screen.getByRole('button', { name: 'budget.period.prev' }))
      expect(spy).toHaveBeenCalledWith('2023-12-31')
    })

    it('click Next → emits an anchor starting with "2025-"', () => {
      render(
        <PeriodNavigator
          period="YTD"
          from="2024-01-01"
          to="2024-12-31"
          onAnchorChange={cb(spy)}
        />,
      )
      fireEvent.click(screen.getByRole('button', { name: 'budget.period.next' }))
      const emitted = spy.mock.calls[0]?.[0] as string
      // 2025 < currentYear (2026 at time of writing) → "2025-12-31"; safe anchor with /^2025-/
      expect(emitted).toMatch(/^2025-/)
    })
  })

  // ── 4. Jump dropdown — CYCLE (24 month items) ───────────────────────────────
  describe('Jump dropdown — CYCLE', () => {
    it('renders 24 month items and clicking one emits a YYYY-MM-01 anchor (cycleStartDay=1)', () => {
      const spy = vi.fn()
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-01"
          to="2024-03-31"
          onAnchorChange={cb(spy)}
        />,
      )
      const items = openPeriods(/march 2024/i)
      expect(items).toHaveLength(24)
      // The list covers the last 24 months: March 2024 is older, so no row is checked.
      expect(items.filter((item) => item.getAttribute('aria-checked') === 'true')).toHaveLength(0)

      // Click the first item (most recent month)
      fireEvent.click(items[0])
      const emitted = spy.mock.calls[0]?.[0] as string
      // cycleStartDay=1 → anchor ends in "-01"
      expect(emitted).toMatch(/^\d{4}-\d{2}-01$/)
    })
  })

  it('checks the month on screen in the menu', () => {
    render(<PeriodNavigator period="CYCLE" from="2026-05-01" to="2026-05-31" onAnchorChange={cb(vi.fn())} />)
    openPeriods(/may 2026/i)
    expect(screen.getByRole('menuitemradio', { name: 'May 2026' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('menuitemradio', { name: 'June 2026' })).toHaveAttribute('aria-checked', 'false')
  })

  // ── 5. Jump dropdown — YTD (6 year items) ───────────────────────────────────
  describe('Jump dropdown — YTD', () => {
    it('renders 6 year items; first item (current year) emits todayIso', () => {
      const spy = vi.fn()
      render(
        <PeriodNavigator
          period="YTD"
          from="2024-01-01"
          to="2024-12-31"
          onAnchorChange={cb(spy)}
        />,
      )
      const items = openPeriods(/^2024$/)
      expect(items).toHaveLength(6)
      expect(screen.getByRole('menuitemradio', { name: '2024' })).toHaveAttribute('aria-checked', 'true')

      // First item = current year → yearAnchor(currentYear, currentYear, todayIso) = todayIso
      fireEvent.click(items[0])
      const emitted = spy.mock.calls[0]?.[0] as string
      expect(emitted).toBe(getTodayIso())
    })
  })

  // ── 6. No future cycle in jump dropdown (cycleStartDay=25) ──────────────────
  describe('Jump dropdown — CYCLE no-future-cycle guard (cycleStartDay=25)', () => {
    beforeEach(() => {
      mockSettings.cycleStartDay = 25
    })

    afterEach(() => {
      mockSettings.cycleStartDay = 1
    })

    it('every rendered cycle item emits an anchor <= todayIso (calendar-safe)', () => {
      const spy = vi.fn()
      render(
        <PeriodNavigator
          period="CYCLE"
          from="2024-03-25"
          to="2024-04-24"
          onAnchorChange={cb(spy)}
        />,
      )
      const todayIso = getTodayIso()
      const count = openPeriods(/march 2024/i).length

      // Every item must emit an anchor that is not in the future. A pick closes the menu, so it
      // opens again before each one.
      for (let idx = 0; idx < count; idx++) {
        if (idx > 0) openPeriods(/march 2024/i)
        fireEvent.click(screen.getAllByRole('menuitemradio')[idx])
        const emitted = spy.mock.calls.at(-1)?.[0] as string
        expect(emitted <= todayIso).toBe(true)
      }
      expect(spy.mock.calls.length).toBeGreaterThan(0)
    })
  })
})
