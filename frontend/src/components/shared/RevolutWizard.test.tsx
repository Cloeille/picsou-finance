import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RevolutWizard } from './AddAccountWizards'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

const { revolutStatus } = vi.hoisted(() => ({
  revolutStatus: { current: { data: undefined, isLoading: true } as { data: unknown, isLoading: boolean } },
}))

vi.mock('@/features/sync/hooks', () => ({
  useRevolutStatus: () => revolutStatus.current,
  useConfirmRevolutSync: () => ({ mutate: vi.fn(), isPending: false }),
}))

vi.mock('@/features/sync/use-revolut-discovery', () => ({
  useRevolutDiscovery: () => ({
    errorMsg: null, errorCode: null, setErrorMsg: vi.fn(), isSyncing: false, progress: { data: undefined },
    startPending: false, startDiscovery: vi.fn(), attachDiscovery: vi.fn(),
  }),
  useRevolutWebview: () => ({
    webviewState: 'IDLE', webviewInProgress: false, webviewStarting: false, startWebview: vi.fn(), cancelWebview: vi.fn(),
  }),
}))

function renderWizard() {
  return render(<MemoryRouter><RevolutWizard onDone={vi.fn()} onBack={vi.fn()} /></MemoryRouter>)
}

describe('RevolutWizard', () => {
  beforeEach(() => {
    revolutStatus.current = { data: undefined, isLoading: true }
  })

  it('waits for the Revolut status before choosing a way in, so the note never flashes before the button', () => {
    const { rerender } = renderWizard()
    expect(screen.getByText('common.loading')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()

    revolutStatus.current = { data: { connected: true, remembered: true, lastSyncedAt: null }, isLoading: false }
    rerender(<MemoryRouter><RevolutWizard onDone={vi.fn()} onBack={vi.fn()} /></MemoryRouter>)
    expect(screen.getByRole('button', { name: 'sync.revolut.sync' })).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('says the login window is unavailable, with no form, when nothing is remembered and no window can open', () => {
    revolutStatus.current = { data: { connected: false, remembered: false, lastSyncedAt: null }, isLoading: false }
    renderWizard()
    expect(screen.queryByText('common.loading')).not.toBeInTheDocument()
    expect(screen.getByText('sync.revolut.webview.unavailable')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })
})
