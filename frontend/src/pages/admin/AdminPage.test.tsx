import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, type InitialEntry } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const hooks = vi.hoisted(() => ({
  useAdminSettings: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/admin/hooks', () => ({
  useAdminSettings: hooks.useAdminSettings,
}))

vi.mock('./sections/SecuritySection', () => ({ SecuritySection: () => null }))
vi.mock('./sections/EnableBankingSection', () => ({ EnableBankingSection: () => null }))
vi.mock('./sections/AiCategorizationSection', () => ({ AiCategorizationSection: () => null }))
vi.mock('./sections/MembersSection', () => ({ MembersSection: () => null }))
vi.mock('./sections/AiActivitySection', () => ({ AiActivitySection: () => null }))
vi.mock('./sections/TelemetrySection', () => ({ TelemetrySection: () => null }))
vi.mock('./sections/EnableBankingDebugSection', () => ({ EnableBankingDebugSection: () => null }))
vi.mock('./sections/SyncScheduleSection', () => ({ SyncScheduleSection: () => null }))

const { AdminPage } = await import('./AdminPage')

function renderPage(entry: InitialEntry = '/admin') {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/admin" element={<AdminPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('AdminPage back control', () => {
  beforeEach(() => {
    hooks.useAdminSettings.mockReturnValue({
      data: {
        security: {},
        enableBanking: {},
        ai: {},
        telemetry: {},
        syncSchedule: {},
      },
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
  })

  it('links back to /settings?tab=system by default', () => {
    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/settings?tab=system',
    )
  })

  it('returns to the caller when location.state.from is provided', () => {
    renderPage({ pathname: '/admin', search: '?tab=ai', state: { from: '/budget/transactions?show=toReview' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget/transactions?show=toReview',
    )
  })

  it('keeps the back link visible while loading', () => {
    hooks.useAdminSettings.mockReturnValue({
      data: undefined,
      isLoading: true,
      isError: false,
      refetch: vi.fn(),
    })

    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/settings?tab=system',
    )
  })

  it('keeps the back link visible on error', () => {
    hooks.useAdminSettings.mockReturnValue({
      data: undefined,
      isLoading: false,
      isError: true,
      refetch: vi.fn(),
    })

    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/settings?tab=system',
    )
    expect(screen.getByText('common.error')).toBeInTheDocument()
  })

  it('supports arrow-key tab navigation and wires tabpanel semantics', () => {
    renderPage()
    const tabs = screen.getAllByRole('tab')
    expect(tabs.map((el) => el.tabIndex)).toEqual([0, -1, -1, -1])
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[0].id)

    fireEvent.keyDown(tabs[0], { key: 'ArrowRight' })
    expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
    expect(tabs[1]).toHaveFocus()
  })
})
