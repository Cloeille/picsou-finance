import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RevolutWizard } from './AddAccountWizards'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

const { revolutStatus, webview } = vi.hoisted(() => ({
  revolutStatus: { current: { data: undefined, isLoading: true } as { data: unknown, isLoading: boolean } },
  webview: {
    current: {
      webviewState: 'IDLE', webviewInProgress: false, webviewStarting: false,
      webviewProcessId: null as string | null, webviewRemoteView: false,
    },
  },
}))

vi.mock('@/components/sync/RemoteLoginDialog', () => ({
  RemoteLoginDialog: ({ title }: { title: string }) => <div role="dialog" aria-label={title} />,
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
    ...webview.current, startWebview: vi.fn(), cancelWebview: vi.fn(),
  }),
}))

function renderWizard() {
  return render(<MemoryRouter><RevolutWizard onDone={vi.fn()} onBack={vi.fn()} /></MemoryRouter>)
}

describe('RevolutWizard', () => {
  beforeEach(() => {
    revolutStatus.current = { data: undefined, isLoading: true }
    webview.current = {
      webviewState: 'IDLE', webviewInProgress: false, webviewStarting: false, webviewProcessId: null, webviewRemoteView: false,
    }
  })

  it('waits for the Revolut status before choosing a way in, so the form never flashes before the button', () => {
    const { rerender } = renderWizard()
    expect(screen.getByText('common.loading')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()

    revolutStatus.current = { data: { connected: true, remembered: true, lastSyncedAt: null }, isLoading: false }
    rerender(<MemoryRouter><RevolutWizard onDone={vi.fn()} onBack={vi.fn()} /></MemoryRouter>)
    expect(screen.getByRole('button', { name: 'sync.revolut.sync' })).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('shows a not-available notice and no credentials form without a Revolut login on this install', () => {
    revolutStatus.current = { data: { connected: false, remembered: false, lastSyncedAt: null }, isLoading: false }
    renderWizard()
    expect(screen.queryByText('common.loading')).not.toBeInTheDocument()
    expect(screen.getByText('sync.revolut.unavailable')).toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('opens the remote login dialog once the remote browser is up', () => {
    revolutStatus.current = { data: { connected: false, remembered: false, lastSyncedAt: null, webviewLoginSupported: true, remoteLogin: true }, isLoading: false }
    webview.current = { ...webview.current, webviewState: 'WAITING', webviewInProgress: true, webviewProcessId: 'rv-1', webviewRemoteView: true }
    renderWizard()
    expect(screen.getByRole('dialog', { name: 'sync.revolut.webview.remoteWaiting' })).toBeInTheDocument()
  })

  it('shows the fetching state instead of the remote login dialog while the accounts are read', () => {
    revolutStatus.current = { data: { connected: false, remembered: false, lastSyncedAt: null, webviewLoginSupported: true, remoteLogin: true }, isLoading: false }
    webview.current = { ...webview.current, webviewState: 'FETCHING', webviewInProgress: true, webviewProcessId: 'rv-1', webviewRemoteView: true }
    renderWizard()
    expect(screen.getByText('sync.revolut.webview.fetching')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})
