import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: { get: apiGet, post: apiPost, delete: apiDelete },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

vi.mock('@novnc/novnc', () => ({
  default: class {
    scaleViewport = false
    resizeSession = true
    focusOnClick = true
    sendKey = vi.fn()
    _sendMouse = vi.fn()
    disconnect = vi.fn()
    addEventListener = vi.fn()
  },
}))

const { AmexPanel } = await import('./AmexPanel')
const { PortalContainerContext } = await import('@/lib/portal-container')

const DISCONNECTED = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
}
const ACTIVE = { ...DISCONNECTED, isActive: true }

/** `portal`: the element of the dialog the panel sits in, as the add-account dialog provides it. */
function renderPanel(portal: HTMLElement | null = null) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        <PortalContainerContext.Provider value={portal}>{children}</PortalContainerContext.Provider>
      </QueryClientProvider>
    )
  }
  return render(<AmexPanel />, { wrapper: Wrapper })
}

describe('AmexPanel', () => {
  beforeEach(() => {
    apiGet.mockReset()
    apiPost.mockReset()
    apiDelete.mockReset()
    apiGet.mockResolvedValue({ data: DISCONNECTED })
  })

  it('shows the classic credentials form in Web/Docker mode', async () => {
    renderPanel()
    expect(await screen.findByLabelText(/sync\.amex\.login/)).toBeInTheDocument()
    expect(screen.getByLabelText(/sync\.amex\.password/)).toBeInTheDocument()
    expect(screen.queryByText('sync.amex.webview.connect')).toBeNull()
  })

  it('uses the 1-click native WebView flow on Desktop and cancels cleanly', async () => {
    apiGet.mockResolvedValue({ data: { ...DISCONNECTED, webviewLoginSupported: true } })
    apiPost.mockImplementation((url: string) => {
      if (url === '/amex/webview/start') return Promise.resolve({ data: { processId: 'wv-amex-1', status: 'WAITING_LOGIN' } })
      if (url === '/amex/webview/cancel/wv-amex-1') return Promise.resolve({ data: { cancelled: true } })
      return Promise.reject(new Error(`unexpected ${url}`))
    })
    renderPanel()

    const connectBtn = await screen.findByText('sync.amex.webview.connect')
    expect(screen.queryByLabelText(/sync\.amex\.login/)).toBeNull()
    expect(screen.queryByLabelText(/sync\.amex\.password/)).toBeNull()

    fireEvent.click(connectBtn)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amex/webview/start', { viewport: { width: 1024, height: 602 } }))
    expect(await screen.findByText('sync.amex.webview.waiting')).toBeInTheDocument()

    fireEvent.click(screen.getByText('common.cancel'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/amex/webview/cancel/wv-amex-1'))
    expect(await screen.findByText('sync.amex.webview.connect')).toBeInTheDocument()
  })

  it('polls WebView status on Desktop and transitions smoothly into syncing', async () => {
    let statusCalls = 0
    apiGet.mockImplementation((url: string) => {
      if (url === '/amex/status') {
        statusCalls += 1
        return Promise.resolve({
          data:
            statusCalls === 1
              ? { ...DISCONNECTED, webviewLoginSupported: true }
              : { ...ACTIVE, syncStatus: 'RUNNING', webviewLoginSupported: true },
        })
      }
      if (url === '/amex/webview/status/wv-amex-2') {
        return Promise.resolve({ data: { status: 'SYNCING' } })
      }
      return Promise.reject(new Error(`unexpected ${url}`))
    })
    apiPost.mockResolvedValue({ data: { processId: 'wv-amex-2', status: 'WAITING_LOGIN' } })
    renderPanel()

    fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
    expect(await screen.findByText('sync.amex.webview.waiting')).toBeInTheDocument()

    await waitFor(
      () => expect(apiGet).toHaveBeenCalledWith('/amex/webview/status/wv-amex-2', expect.anything()),
      { timeout: 4000 },
    )
    expect(await screen.findByText('sync.amex.sessionActive')).toBeInTheDocument()
    expect(apiPost.mock.calls.filter(([url]) => String(url).startsWith('/amex/auth/'))).toHaveLength(0)
  })

  it('shows the remote browser instead of the spinner when start answers remoteView', async () => {
    apiGet.mockResolvedValue({ data: { ...DISCONNECTED, webviewLoginSupported: true } })
    apiPost.mockResolvedValue({
      data: { processId: 'rv-1', status: 'WAITING_LOGIN', remoteView: true },
    })
    renderPanel()

    fireEvent.click(await screen.findByText('sync.amex.webview.connect'))

    expect(await screen.findByLabelText('sync.remoteView.screen')).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'sync.amex.webview.remoteWaiting' })).toHaveClass('fixed', 'inset-0')
    expect(screen.getByLabelText('sync.remoteView.input')).toBeInTheDocument()
    expect(screen.queryByText('sync.amex.webview.waiting')).toBeNull()
    expect(screen.getByText('common.cancel')).toBeInTheDocument()
  })

  it('draws the remote browser inside the dialog the panel sits in, not behind it', async () => {
    // A modal <dialog> leaves the page around it inert: a remote view drawn in <body> would open
    // behind the add-account dialog, out of reach of the clicks it needs.
    const dialogElement = document.body.appendChild(document.createElement('div'))
    apiGet.mockResolvedValue({ data: { ...DISCONNECTED, webviewLoginSupported: true } })
    apiPost.mockResolvedValue({
      data: { processId: 'rv-1', status: 'WAITING_LOGIN', remoteView: true },
    })
    renderPanel(dialogElement)

    fireEvent.click(await screen.findByText('sync.amex.webview.connect'))

    const remote = await screen.findByRole('dialog', { name: 'sync.amex.webview.remoteWaiting' })
    expect(dialogElement).toContainElement(remote)
    dialogElement.remove()
  })

  it('shows the spinner card without the remote browser when remoteView is absent', async () => {
    apiGet.mockResolvedValue({ data: { ...DISCONNECTED, webviewLoginSupported: true } })
    apiPost.mockResolvedValue({ data: { processId: 'wv-3', status: 'WAITING_LOGIN' } })
    renderPanel()

    fireEvent.click(await screen.findByText('sync.amex.webview.connect'))

    expect(await screen.findByText('sync.amex.webview.waiting')).toBeInTheDocument()
    expect(screen.queryByLabelText('sync.remoteView.screen')).toBeNull()
  })

  describe('remote browser status polling', () => {
    beforeEach(() => {
      vi.useFakeTimers({ shouldAdvanceTime: true })
    })
    afterEach(() => {
      vi.useRealTimers()
    })

    function startRemote(statusImpl: () => Promise<unknown>) {
      apiGet.mockImplementation((url: string) => {
        if (url === '/amex/status') return Promise.resolve({ data: { ...DISCONNECTED, webviewLoginSupported: true } })
        if (url === '/amex/webview/status/rv-1') return statusImpl()
        return Promise.reject(new Error(`unexpected ${url}`))
      })
      apiPost.mockResolvedValue({ data: { processId: 'rv-1', status: 'WAITING_LOGIN', remoteView: true } })
    }

    it('keeps the remote view and the process id after a transient 502, then follows the next answer', async () => {
      let calls = 0
      startRemote(() => {
        calls += 1
        if (calls === 1) return Promise.reject({ response: { status: 502, data: {} } })
        return Promise.resolve({ data: { status: 'WAITING_LOGIN' } })
      })
      renderPanel()
      fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
      expect(await screen.findByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      await vi.advanceTimersByTimeAsync(1_600)
      await vi.advanceTimersByTimeAsync(1_600)
      await waitFor(() => expect(calls).toBeGreaterThanOrEqual(2))
      expect(screen.getByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      expect(apiGet.mock.calls.filter(([url]) => url === '/amex/webview/status/rv-1').length).toBeGreaterThanOrEqual(2)
    })

    it('ends the login on a terminal error such as a 404', async () => {
      startRemote(() => Promise.reject({ response: { status: 404, data: { detail: 'NOT_FOUND' } } }))
      renderPanel()
      fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
      expect(await screen.findByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      await vi.advanceTimersByTimeAsync(1_600)
      await waitFor(() => expect(screen.queryByLabelText('sync.remoteView.screen')).toBeNull())
    })

    it('keeps the remote view mounted while the attempt is FETCHING', async () => {
      startRemote(() => Promise.resolve({ data: { status: 'FETCHING' } }))
      renderPanel()
      fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
      expect(await screen.findByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      await vi.advanceTimersByTimeAsync(1_600)
      await waitFor(() => expect(apiGet).toHaveBeenCalledWith('/amex/webview/status/rv-1', expect.anything()))
      expect(screen.getByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      expect(screen.queryByText('sync.amex.webview.fetching')).toBeNull()
    })

    it('does not show the remote view of a cancelled attempt on the next, non-remote, login', async () => {
      startRemote(() => Promise.resolve({ data: { status: 'WAITING_LOGIN' } }))
      apiPost.mockImplementation((url: string) =>
        url.endsWith('/cancel/rv-1') || url.includes('/cancel')
          ? Promise.resolve({ data: { cancelled: true } })
          : Promise.resolve({
              data: apiPost.mock.calls.filter(([u]) => u === '/amex/webview/start').length === 1
                ? { processId: 'rv-1', status: 'WAITING_LOGIN', remoteView: true }
                : { processId: 'wv-2', status: 'WAITING_LOGIN' },
            }),
      )
      renderPanel()
      fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
      expect(await screen.findByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      fireEvent.click(screen.getByText('common.cancel'))
      fireEvent.click(await screen.findByText('sync.amex.webview.connect'))
      expect(await screen.findByText('sync.amex.webview.waiting')).toBeInTheDocument()
      expect(screen.queryByLabelText('sync.remoteView.screen')).toBeNull()
    })
  })
})
