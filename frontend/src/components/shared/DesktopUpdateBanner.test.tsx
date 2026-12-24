import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { DESKTOP_UPDATE_STATUS_EVENT, type DesktopUpdateStatus } from '@/features/desktop/updater'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (key) => m.get(key) ?? null,
    setItem: (key, value) => void m.set(key, String(value)),
    removeItem: (key) => void m.delete(key),
    clear: () => m.clear(),
    key: (index) => [...m.keys()][index] ?? null,
    get length() { return m.size },
  } as Storage
}

vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())
vi.stubGlobal('matchMedia', () => ({
  matches: false,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, string>) =>
      params?.version ? `${key}:${params.version}` : key,
    i18n: { language: 'fr', changeLanguage: vi.fn() },
  }),
}))

const toastError = vi.hoisted(() => vi.fn())
vi.mock('sonner', async (original) => {
  const sonner = await original<typeof import('sonner')>()
  return { ...sonner, toast: Object.assign(vi.fn(), sonner.toast, { error: toastError }) }
})

const mockGetInstanceStatus = vi.hoisted(() => vi.fn())
vi.mock('@/features/admin/api', () => ({
  adminApi: { getInstanceStatus: mockGetInstanceStatus },
}))
vi.mock('@/features/auth/hooks', () => ({
  useLogout: () => ({ mutate: vi.fn(), isPending: false }),
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (v: number) => String(v) }),
}))
vi.mock('@/pages/settings/security/SecuritySection', () => ({ SecuritySection: () => null }))
vi.mock('@/pages/settings/security/DesktopLockCard', () => ({ DesktopLockCard: () => null }))
vi.mock('@/pages/settings/sections/AccessKeysSection', () => ({ AccessKeysSection: () => null }))
vi.mock('@/pages/settings/sections/ProfileSection', () => ({ ProfileSection: () => null }))
vi.mock('@/pages/settings/sections/ConnectedAppsSection', () => ({ ConnectedAppsSection: () => null }))

const { DesktopUpdateBanner } = await import('./DesktopUpdateBanner')
const { SettingsPage } = await import('@/pages/settings/SettingsPage')
const { useAppStore } = await import('@/stores/app-store')
const { useAuthStore } = await import('@/stores/auth-store')
const { useDesktopUpdateStore } = await import('@/stores/desktop-update-store')

type StatusListener = (event: { payload: DesktopUpdateStatus }) => void

function installMockTauri(
  invokeImpl: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>,
  options?: {
    listenImpl?: (event: string, handler: StatusListener) => Promise<() => unknown>
  },
) {
  const listeners = new Map<string, Set<StatusListener>>()
  const unlistenSpies: Array<ReturnType<typeof vi.fn>> = []
  const invoke = vi.fn(invokeImpl)
  const listen = vi.fn(
    options?.listenImpl ??
      (async (event: string, handler: StatusListener) => {
        const bucket = listeners.get(event) ?? new Set<StatusListener>()
        bucket.add(handler)
        listeners.set(event, bucket)
        const unlisten = vi.fn(() => {
          bucket.delete(handler)
        })
        unlistenSpies.push(unlisten)
        return unlisten
      }),
  )

  Object.defineProperty(window, 'isTauri', { value: true, configurable: true })
  Object.defineProperty(window, '__TAURI__', {
    value: { core: { invoke }, event: { listen } },
    configurable: true,
  })

  return {
    invoke,
    listen,
    unlistenSpies,
    emit(status: DesktopUpdateStatus) {
      for (const fn of listeners.get(DESKTOP_UPDATE_STATUS_EVENT) ?? []) {
        fn({ payload: status })
      }
    },
  }
}

function clearMockTauri() {
  delete (window as Window & { isTauri?: boolean; __TAURI__?: unknown }).isTauri
  delete (window as Window & { isTauri?: boolean; __TAURI__?: unknown }).__TAURI__
}

function makeClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })
}

const ADMIN = { username: 'camille', role: 'ADMIN' as const, memberId: 1, displayName: 'Camille' }

describe('DesktopUpdateBanner', () => {
  beforeEach(() => {
    clearMockTauri()
    localStorage.clear()
    mockGetInstanceStatus.mockReset()
    useDesktopUpdateStore.getState().reset()
    useAuthStore.setState({ user: ADMIN, isAuthenticated: true })
    useAppStore.setState({
      demoMode: false,
      desktopMode: true,
      desktopLockEnabled: false,
      advancedMode: false,
      dismissedDesktopUpdateVersion: null,
    })
  })

  afterEach(() => {
    clearMockTauri()
    vi.restoreAllMocks()
  })

  it('stays hidden outside Tauri and when the desktop updater is disabled', async () => {
    const { unmount } = render(<DesktopUpdateBanner />)
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    unmount()

    installMockTauri(async () => ({
      enabled: false,
      currentVersion: '1.3.1',
      availableVersion: null,
      checked: false,
      installing: false,
      error: null,
    }))

    render(<DesktopUpdateBanner />)
    await waitFor(() => expect(useDesktopUpdateStore.getState().initialized).toBe(true))
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
  })

  it('appears live on watcher event, installs on click, and remembers dismissal per version', async () => {
    const tauri = installMockTauri(async (cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return {
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: null,
          checked: false,
          installing: false,
          error: null,
        }
      }
      if (cmd === 'install_desktop_update') return undefined
      throw new Error(`unexpected command: ${cmd}`)
    })

    render(<DesktopUpdateBanner />)
    await waitFor(() => expect(tauri.listen).toHaveBeenCalledWith(DESKTOP_UPDATE_STATUS_EVENT, expect.any(Function)))
    expect(screen.queryByRole('status')).not.toBeInTheDocument()

    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })

    expect(await screen.findByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'desktop.update.install' }))
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('install_desktop_update'))
    // Astryx keeps a button that may not be pressed focusable and says so with aria-disabled.
    expect(screen.getByRole('button', { name: 'desktop.update.installing' })).toHaveAttribute('aria-disabled', 'true')
    // No Close while the installer runs: hiding the banner would hide the only sign of it.
    expect(screen.queryByRole('button', { name: 'common.close' })).not.toBeInTheDocument()

    // When an install fails, the shell emits installing: false so Install and Close come back.
    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(screen.getByRole('button', { name: 'desktop.update.install' })).not.toHaveAttribute('aria-disabled')
    expect(screen.getByRole('button', { name: 'common.close' })).not.toHaveAttribute('aria-disabled')

    // Dismissing hides 1.4.0 persistently, but a later 1.5.0 reappears.
    fireEvent.click(screen.getByRole('button', { name: 'common.close' }))
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    expect(useAppStore.getState().dismissedDesktopUpdateVersion).toBe('1.4.0')

    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.5.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('desktop.update.bannerTitle:1.5.0')).toBeInTheDocument()
  })

  it('shows the banner immediately when get_desktop_update_status already returns a version and listens first', async () => {
    const order: string[] = []
    const tauri = installMockTauri(
      async (cmd) => {
        order.push(`invoke:${cmd}`)
        if (cmd === 'get_desktop_update_status') {
          return {
            enabled: true,
            currentVersion: '1.3.1',
            availableVersion: '1.4.0',
            checked: true,
            installing: false,
            error: null,
          }
        }
        throw new Error(`unexpected command: ${cmd}`)
      },
      {
        listenImpl: async () => {
          order.push('listen')
          return vi.fn<() => void>()
        },
      },
    )

    render(<DesktopUpdateBanner />)
    expect(await screen.findByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()
    expect(tauri.listen).toHaveBeenCalledTimes(1)
    expect(order).toEqual(['listen', 'invoke:get_desktop_update_status'])
  })

  it('calls unlisten on unmount, including unmount before listen resolves, and swallows unlisten rejections', async () => {
    // Case 1: unmount after listen resolves, with an unlisten promise that rejects.
    const rejectingUnlisten = vi.fn(() => Promise.reject(new Error('listener already closed')))
    installMockTauri(
      async () => ({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: null,
        checked: false,
        installing: false,
        error: null,
      }),
      {
        listenImpl: async () => rejectingUnlisten,
      },
    )

    const first = render(<DesktopUpdateBanner />)
    await waitFor(() => expect(useDesktopUpdateStore.getState().initialized).toBe(true))
    first.unmount()
    expect(rejectingUnlisten).toHaveBeenCalledTimes(1)

    // Case 2: unmount before listen resolves; unlisten must still run and initial sync must be skipped.
    useDesktopUpdateStore.getState().reset()
    let resolveListen!: (fn: () => void) => void
    const lateUnlisten = vi.fn()
    const tauri = installMockTauri(
      async () => ({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      }),
      {
        listenImpl: () =>
          new Promise<() => void>((resolve) => {
            resolveListen = resolve
          }),
      },
    )

    const second = render(<DesktopUpdateBanner />)
    expect(tauri.listen).toHaveBeenCalledTimes(1)
    second.unmount()

    await act(async () => {
      resolveListen(lateUnlisten)
    })
    expect(lateUnlisten).toHaveBeenCalledTimes(1)
    expect(tauri.invoke).not.toHaveBeenCalled()
  })

  it('does not let a late initial sync overwrite a newer live event', async () => {
    let resolveInitialSync!: (status: DesktopUpdateStatus) => void
    const tauri = installMockTauri((cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return new Promise<DesktopUpdateStatus>((resolve) => {
          resolveInitialSync = resolve
        })
      }
      return Promise.reject(new Error(`unexpected command: ${cmd}`))
    })

    render(<DesktopUpdateBanner />)
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('get_desktop_update_status'))

    // Live event arrives before the initial snapshot resolves.
    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()

    // Now the stale initial snapshot resolves with no available version.
    await act(async () => {
      resolveInitialSync({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: null,
        checked: false,
        installing: false,
        error: null,
      })
    })
    expect(screen.getByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()
    expect(useDesktopUpdateStore.getState().availableVersion).toBe('1.4.0')
  })

  it('ignores a stale check_desktop_update result when a newer live event arrived in flight', async () => {
    let resolveCheck!: (status: DesktopUpdateStatus) => void
    const tauri = installMockTauri((cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return Promise.resolve({
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: '1.4.0',
          checked: true,
          installing: false,
          error: null,
        })
      }
      if (cmd === 'check_desktop_update') {
        return new Promise<DesktopUpdateStatus>((resolve) => {
          resolveCheck = resolve
        })
      }
      return Promise.reject(new Error(`unexpected command: ${cmd}`))
    })

    render(<DesktopUpdateBanner />)
    expect(await screen.findByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()

    let checkPromise!: Promise<void>
    act(() => {
      checkPromise = useDesktopUpdateStore.getState().checkForUpdates()
    })
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('check_desktop_update'))

    // While check_desktop_update is in flight, an install starts from the tray.
    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: true,
        error: null,
      })
    })

    // The older check returns a stale error/up-to-date snapshot and must be ignored.
    await act(async () => {
      resolveCheck({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: null,
        checked: true,
        installing: false,
        error: 'stale timeout',
      })
      await checkPromise
    })

    const state = useDesktopUpdateStore.getState()
    expect(state.installing).toBe(true)
    expect(state.availableVersion).toBe('1.4.0')
    expect(state.error).toBeNull()
    expect(state.checking).toBe(false)
  })

  it('re-enables Install after an installing: false event following a failed install', async () => {
    const tauri = installMockTauri(async (cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return {
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: '1.4.0',
          checked: true,
          installing: false,
          error: null,
        }
      }
      if (cmd === 'install_desktop_update') return undefined
      throw new Error(`unexpected command: ${cmd}`)
    })

    render(<DesktopUpdateBanner />)
    const installBtn = await screen.findByRole('button', { name: 'desktop.update.install' })
    fireEvent.click(installBtn)
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('install_desktop_update'))
    expect(screen.getByRole('button', { name: 'desktop.update.installing' })).toHaveAttribute('aria-disabled', 'true')
    expect(screen.queryByRole('button', { name: 'common.close' })).not.toBeInTheDocument()

    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })

    const retryBtn = screen.getByRole('button', { name: 'desktop.update.install' })
    expect(retryBtn).not.toHaveAttribute('aria-disabled')
    expect(screen.getByRole('button', { name: 'common.close' })).not.toHaveAttribute('aria-disabled')

    // Retrying invokes install_desktop_update a second time.
    fireEvent.click(retryBtn)
    await waitFor(() =>
      expect(tauri.invoke.mock.calls.filter(([cmd]) => cmd === 'install_desktop_update')).toHaveLength(2),
    )
  })

  it('shares a single listen subscription when DesktopUpdateBanner and SettingsPage mount together', async () => {
    let resolveCheck!: (status: DesktopUpdateStatus) => void
    const tauri = installMockTauri((cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return Promise.resolve({
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: '1.4.0',
          checked: true,
          installing: false,
          error: null,
        })
      }
      if (cmd === 'check_desktop_update') {
        return new Promise<DesktopUpdateStatus>((resolve) => {
          resolveCheck = resolve
        })
      }
      return Promise.reject(new Error(`unexpected command: ${cmd}`))
    })

    const client = makeClient()
    const { rerender, unmount } = render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <DesktopUpdateBanner />
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(await screen.findByText('desktop.update.bannerTitle:1.4.0')).toBeInTheDocument()
    expect(tauri.listen).toHaveBeenCalledTimes(1)
    expect(tauri.invoke.mock.calls.filter(([cmd]) => cmd === 'get_desktop_update_status')).toHaveLength(1)

    // While checking for updates, both Install buttons (banner and Settings) are disabled.
    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.checkUpdates' }))
    await waitFor(() => {
      const installButtons = screen.getAllByRole('button', { name: 'desktop.update.install' })
      expect(installButtons).toHaveLength(2)
      // The banner's Astryx button says it with aria-disabled, the Settings one with disabled.
      for (const btn of installButtons) {
        expect(btn.hasAttribute('disabled') || btn.getAttribute('aria-disabled') === 'true').toBe(true)
      }
    })

    await act(async () => {
      resolveCheck({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })

    // Unmounting SettingsPage alone must keep the shared listener active for DesktopUpdateBanner.
    rerender(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <DesktopUpdateBanner />
        </MemoryRouter>
      </QueryClientProvider>,
    )
    expect(tauri.unlistenSpies[0]).not.toHaveBeenCalled()

    act(() => {
      tauri.emit({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.5.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('desktop.update.bannerTitle:1.5.0')).toBeInTheDocument()

    // Unmounting the last subscriber finally calls unlisten once.
    unmount()
    expect(tauri.unlistenSpies[0]).toHaveBeenCalledTimes(1)
  })

  it('fetches a fresh snapshot after the new listener on rapid unmount/remount and ignores the prior in-flight sync', async () => {
    const order: string[] = []
    const pendingSyncs: Array<(status: DesktopUpdateStatus) => void> = []

    const tauri = installMockTauri(
      (cmd) => {
        order.push(`invoke:${cmd}`)
        if (cmd === 'get_desktop_update_status') {
          return new Promise<DesktopUpdateStatus>((resolve) => {
            pendingSyncs.push(resolve)
          })
        }
        return Promise.reject(new Error(`unexpected command: ${cmd}`))
      },
      {
        listenImpl: async () => {
          order.push('listen')
          const unlisten = vi.fn(() => {
            order.push('unlisten')
          })
          return unlisten
        },
      },
    )

    // First mount registers a listener and starts initial sync #1, which stays in flight.
    const first = render(<DesktopUpdateBanner />)
    await waitFor(() => expect(pendingSyncs).toHaveLength(1))

    // Unmount drops bridgeRefCount to 0 while sync #1 is still pending, then immediately remount.
    first.unmount()
    render(<DesktopUpdateBanner />)
    await waitFor(() => expect(pendingSyncs).toHaveLength(2))

    expect(tauri.listen).toHaveBeenCalledTimes(2)
    expect(order).toEqual([
      'listen',
      'invoke:get_desktop_update_status',
      'unlisten',
      'listen',
      'invoke:get_desktop_update_status',
    ])

    // Stale sync #1 resolves first and must be ignored.
    await act(async () => {
      pendingSyncs[0]({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    expect(useDesktopUpdateStore.getState().availableVersion).toBeNull()

    // Fresh sync #2 resolves and updates the store and banner.
    await act(async () => {
      pendingSyncs[1]({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.5.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('desktop.update.bannerTitle:1.5.0')).toBeInTheDocument()
    expect(useDesktopUpdateStore.getState().availableVersion).toBe('1.5.0')
  })
})

describe('SettingsPage System tab desktop updater', () => {
  beforeEach(() => {
    clearMockTauri()
    localStorage.clear()
    mockGetInstanceStatus.mockReset()
    useDesktopUpdateStore.getState().reset()
    useAuthStore.setState({ user: ADMIN, isAuthenticated: true })
    useAppStore.setState({
      demoMode: false,
      desktopMode: true,
      desktopLockEnabled: false,
      advancedMode: false,
      dismissedDesktopUpdateVersion: null,
    })
  })

  afterEach(() => {
    clearMockTauri()
    vi.restoreAllMocks()
  })

  function renderSystemTab(nightly: boolean | null, saveChannel: () => Promise<void> = () => Promise.resolve()) {
    const status = {
      enabled: true,
      currentVersion: '1.3.16',
      availableVersion: null as string | null,
      checked: true,
      installing: false,
      error: null,
    }
    const tauri = installMockTauri((cmd) => {
      if (cmd === 'get_desktop_update_status') return Promise.resolve(status)
      if (cmd === 'get_desktop_nightly') return Promise.resolve(nightly)
      if (cmd === 'set_desktop_nightly') return saveChannel()
      if (cmd === 'check_desktop_update') {
        return Promise.resolve({ ...status, availableVersion: '1.3.17-nightly.202612231016' })
      }
      return Promise.reject(new Error(`unexpected command: ${cmd}`))
    })
    render(
      <QueryClientProvider client={makeClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )
    return tauri
  }

  it('joins the nightly channel and offers its version at once', async () => {
    const tauri = renderSystemTab(false)
    const nightly = await screen.findByRole('switch', { name: 'desktop.update.nightly' })
    expect(nightly).not.toBeChecked()

    fireEvent.click(nightly)
    expect(await screen.findByText('whatsNew.updateAvailable:v1.3.17-nightly.202612231016')).toBeInTheDocument()
    expect(nightly).toBeChecked()
    // Saved before the check, which reads the channel.
    expect(tauri.invoke.mock.calls.slice(-2)).toEqual([
      ['set_desktop_nightly', { enabled: true }],
      ['check_desktop_update'],
    ])
  })

  it('puts the nightly switch back when the choice is not saved', async () => {
    const tauri = renderSystemTab(true, () => Promise.reject(new Error('read-only folder')))
    const nightly = await screen.findByRole('switch', { name: 'desktop.update.nightly' })
    expect(nightly).toBeChecked()

    fireEvent.click(nightly)
    await waitFor(() => expect(toastError).toHaveBeenCalledWith('desktop.update.nightlyNotSaved'))
    expect(nightly).toBeChecked()
    expect(tauri.invoke).not.toHaveBeenCalledWith('check_desktop_update')
  })

  it('has no nightly switch in a build without a nightly channel', async () => {
    const tauri = renderSystemTab(null)
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('get_desktop_nightly'))
    expect(await screen.findByText('whatsNew.upToDate')).toBeInTheDocument()
    expect(screen.queryByRole('switch', { name: 'desktop.update.nightly' })).not.toBeInTheDocument()
  })

  it('checks via Tauri, shows checking -> up to date -> available with install, and skips backend instance status', async () => {
    let resolveCheck!: (status: DesktopUpdateStatus) => void
    const tauri = installMockTauri((cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return Promise.resolve({
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: null,
          checked: false,
          installing: false,
          error: null,
        })
      }
      if (cmd === 'check_desktop_update') {
        return new Promise<DesktopUpdateStatus>((resolve) => {
          resolveCheck = resolve
        })
      }
      if (cmd === 'install_desktop_update') {
        return Promise.resolve(undefined)
      }
      return Promise.reject(new Error(`unexpected command: ${cmd}`))
    })

    render(
      <QueryClientProvider client={makeClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const checkBtn = await screen.findByRole('button', { name: 'whatsNew.checkUpdates' })
    expect(mockGetInstanceStatus).not.toHaveBeenCalled()

    // First click: checking -> up to date
    fireEvent.click(checkBtn)
    // Astryx holds a busy button with aria-disabled: a second press does nothing.
    expect(await screen.findByRole('button', { name: 'desktop.update.checking' })).toHaveAttribute('aria-disabled', 'true')

    await act(async () => {
      resolveCheck({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: null,
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('whatsNew.upToDate')).toBeInTheDocument()

    // Second click: checking -> update available + install button
    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.checkUpdates' }))
    await act(async () => {
      resolveCheck({
        enabled: true,
        currentVersion: '1.3.1',
        availableVersion: '1.4.0',
        checked: true,
        installing: false,
        error: null,
      })
    })
    expect(await screen.findByText('whatsNew.updateAvailable:v1.4.0')).toBeInTheDocument()
    const installBtn = screen.getByRole('button', { name: 'desktop.update.install' })
    fireEvent.click(installBtn)
    await waitFor(() => expect(tauri.invoke).toHaveBeenCalledWith('install_desktop_update'))
  })

  it('surfaces check errors without showing the up-to-date badge', async () => {
    installMockTauri(async (cmd) => {
      if (cmd === 'get_desktop_update_status') {
        return {
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: null,
          checked: false,
          installing: false,
          error: null,
        }
      }
      if (cmd === 'check_desktop_update') {
        return {
          enabled: true,
          currentVersion: '1.3.1',
          availableVersion: null,
          checked: false,
          installing: false,
          error: 'network timeout',
        }
      }
      throw new Error(`unexpected command: ${cmd}`)
    })

    render(
      <QueryClientProvider client={makeClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    fireEvent.click(await screen.findByRole('button', { name: 'whatsNew.checkUpdates' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('desktop.update.checkFailed')
    expect(screen.queryByText('whatsNew.upToDate')).not.toBeInTheDocument()
  })

  it('keeps the web/Docker instance status update check unchanged outside Desktop', async () => {
    useAppStore.setState({ desktopMode: false, advancedMode: false })
    mockGetInstanceStatus.mockResolvedValue({
      currentVersion: '1.3.1',
      update: null,
      issues: [],
    })

    render(
      <QueryClientProvider client={makeClient()}>
        <MemoryRouter initialEntries={['/settings?tab=system']}>
          <SettingsPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(await screen.findByText('whatsNew.upToDate')).toBeInTheDocument()
    expect(mockGetInstanceStatus).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('button', { name: 'whatsNew.checkUpdates' })).toBeInTheDocument()
  })
})
