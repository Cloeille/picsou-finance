import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, expect, it, vi } from 'vitest'
import { useProfileStore } from '@/stores/profile-store'
import { AppLayout } from './AppLayout'

// The frame around the page has its own tests: here, only the page it holds.
vi.mock('./AppSidebar', () => ({ AppSidebar: () => null }))
vi.mock('./MobileBottomNav', () => ({ MobileBottomNav: () => null }))
vi.mock('@/components/shared/DegradedModeBanner', () => ({ DegradedModeBanner: () => null }))
vi.mock('@/components/shared/DesktopUpdateBanner', () => ({ DesktopUpdateBanner: () => null }))
vi.mock('@/components/shared/TelemetryRuntime', () => ({ TelemetryRuntime: () => null }))
vi.mock('@/components/shared/TelemetryConsentDialog', () => ({ TelemetryConsentDialog: () => null }))
vi.mock('@/components/shared/InstanceStatusDialog', () => ({ InstanceStatusDialog: () => null }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
}))

afterEach(() => useProfileStore.getState().reset())

it('starts the page over for another profile, so that a draft does not pass to the next member', () => {
  render(
    <MemoryRouter>
      <Routes>
        <Route element={<AppLayout />}>
          <Route index element={<input aria-label="draft" />} />
        </Route>
      </Routes>
    </MemoryRouter>,
  )
  fireEvent.change(screen.getByLabelText('draft'), { target: { value: 'income of A' } })
  act(() => useProfileStore.getState().setActiveMember(2))
  expect(screen.getByLabelText('draft')).toHaveValue('')
})
