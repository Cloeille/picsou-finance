import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'

vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined })

const hooks = vi.hoisted(() => ({ useAdminSettings: vi.fn() }))

vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.mock('@/features/admin/hooks', () => ({ useAdminSettings: hooks.useAdminSettings }))
vi.mock('./sections/MembersSection', () => ({ MembersSection: () => <p>members</p> }))
vi.mock('./sections/SecuritySection', () => ({ SecuritySection: () => <p>sign-in policy</p> }))
vi.mock('./sections/EnableBankingSection', () => ({ EnableBankingSection: () => <p>enable banking</p> }))
vi.mock('./sections/BoursoNetworkSection', () => ({ BoursoNetworkSection: () => <p>bourso network</p> }))
vi.mock('./sections/SyncScheduleSection', () => ({ SyncScheduleSection: () => <p>sync times</p> }))
vi.mock('./sections/AiCategorizationSection', () => ({ AiCategorizationSection: () => <p>ai providers</p> }))
vi.mock('./sections/AiActivitySection', () => ({ AiActivitySection: () => <p>ai activity</p> }))
vi.mock('./sections/EnableBankingDebugSection', () => ({ EnableBankingDebugSection: () => <p>bank calls</p> }))
vi.mock('./sections/TelemetrySection', () => ({ TelemetrySection: () => <p>telemetry</p> }))

const { AdminSettingsSection } = await import('./AdminSettingsSection')

const SETTINGS = {
  security: {},
  enableBanking: {},
  ai: {},
  telemetry: {},
  syncSchedule: {},
  boursoNetwork: { proxyConfigured: false, proxyHost: null },
}

describe('AdminSettingsSection', () => {
  beforeEach(() => {
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    hooks.useAdminSettings.mockReturnValue({ data: SETTINGS, isLoading: false, isError: false, refetch: vi.fn() })
  })

  it('shows the blocks of the section asked for, and only those', () => {
    const { rerender } = render(<AdminSettingsSection section="members" />)
    expect(screen.getByText('members')).toBeInTheDocument()
    expect(screen.getByText('sign-in policy')).toBeInTheDocument()
    expect(screen.queryByText('enable banking')).not.toBeInTheDocument()

    // The sync times are set in Synchronisation, their one place.
    rerender(<AdminSettingsSection section="integrations" />)
    expect(screen.getByText('enable banking')).toBeInTheDocument()
    expect(screen.getByText('bourso network')).toBeInTheDocument()
    expect(screen.queryByText('sync times')).not.toBeInTheDocument()

    rerender(<AdminSettingsSection section="ai" />)
    expect(screen.getByText('ai providers')).toBeInTheDocument()
    expect(screen.getByText('ai activity')).toBeInTheDocument()

    rerender(<AdminSettingsSection section="diagnostics" />)
    expect(screen.getByText('bank calls')).toBeInTheDocument()
    expect(screen.getByText('telemetry')).toBeInTheDocument()
  })

  it('leaves the sign-in policy out of the desktop app, which has one member', () => {
    useAppStore.setState({ desktopMode: true, advancedMode: true })
    render(<AdminSettingsSection section="members" />)

    expect(screen.getByText('members')).toBeInTheDocument()
    expect(screen.queryByText('sign-in policy')).not.toBeInTheDocument()
  })

  it('offers a retry when the settings fail to load', () => {
    const refetch = vi.fn()
    hooks.useAdminSettings.mockReturnValue({ data: undefined, isLoading: false, isError: true, refetch })
    render(<AdminSettingsSection section="ai" />)

    expect(screen.getByText('common.error')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /common\.retry/ }))
    expect(refetch).toHaveBeenCalled()
  })
})
