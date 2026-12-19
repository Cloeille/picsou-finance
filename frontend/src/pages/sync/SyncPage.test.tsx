import '@testing-library/jest-dom/vitest'
import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, useNavigate, type InitialEntry } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import { LinkProvider } from '@astryxdesign/core/Link'
import { RouterLink } from '@/components/layout/RouterLink'
import { useAppStore } from '@/stores/app-store'

const { translate, ibkrTabLoaded } = vi.hoisted(() => ({
  translate: { current: (key: string) => key },
  ibkrTabLoaded: vi.fn(),
}))

function lookupEn(key: string): string {
  let cur: unknown = en
  for (const part of key.split('.')) {
    if (cur && typeof cur === 'object' && part in (cur as Record<string, unknown>)) {
      cur = (cur as Record<string, unknown>)[part]
    } else {
      return key
    }
  }
  return typeof cur === 'string' ? cur : key
}

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => translate.current(key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('./LouveTab', () => ({ LouveTab: () => <div>louve-panel</div> }))
vi.mock('./BankSyncTab', () => ({ BankSyncTab: () => <div>banks-panel</div> }))
vi.mock('./IbkrTab', () => {
  ibkrTabLoaded()
  return { IbkrTab: () => <div>ibkr-panel</div> }
})

vi.stubGlobal(
  'ResizeObserver',
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
)

const { SyncPage } = await import('./SyncPage')

function renderAt(entry: InitialEntry, extra?: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[entry]}>
        {/* As in AppLayout: Astryx links go through the router. */}
        <LinkProvider component={RouterLink}>
          {extra}
          <Routes>
            <Route path="/sync" element={<SyncPage />} />
            <Route path="/sync/louve/callback" element={<SyncPage />} />
            <Route path="/sync/callback" element={<SyncPage />} />
          </Routes>
        </LinkProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

const title = () => screen.getByRole('heading', { level: 1 })
const backLink = () => screen.getByRole('link', { name: 'common.back' })

describe('SyncPage connection list', () => {
  beforeEach(() => {
    translate.current = lookupEn
  })

  afterEach(() => {
    translate.current = (key: string) => key
  })

  it('lists every connector as a link to its own page, grouped by kind, imports and the shown accounts last', () => {
    renderAt('/sync')
    expect(title()).toHaveTextContent('Connections')
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
      'Banks',
      'Brokerage & Savings',
      'Crypto & Wealth',
      'Import from another app',
      'Your accounts',
    ])
    expect(screen.getByRole('link', { name: 'Interactive Brokers' })).toHaveAttribute('href', '/sync?tab=ibkr')
    // No tab strip and no category chips any more: one list to scan.
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
    expect(screen.queryByRole('tab')).not.toBeInTheDocument()
    expect(screen.queryByRole('group')).not.toBeInTheDocument()
  })

  it('files Finary with the other imports and the shown accounts in their own group', () => {
    renderAt('/sync')
    // Each group is a list named by its heading, which Astryx renders beside the list, not in it.
    const group = (name: string) => screen.getByRole('list', { name })
    expect(within(group('Import from another app')).getByRole('link', { name: 'Finary' })).toBeInTheDocument()
    expect(within(group('Your accounts')).getByRole('link', { name: 'Shown accounts' })).toHaveAttribute('href', '/sync?tab=visibility')
  })

  it('opens no connector until one is chosen', () => {
    renderAt('/sync')
    expect(screen.queryByText('banks-panel')).not.toBeInTheDocument()
    expect(ibkrTabLoaded).not.toHaveBeenCalled()
  })

  it('falls back to the list for a connector it no longer has', () => {
    renderAt('/sync?tab=gone')
    expect(title()).toHaveTextContent('Connections')
  })
})

describe('SyncPage connector search', () => {
  beforeEach(() => {
    translate.current = lookupEn
  })

  afterEach(() => {
    translate.current = (key: string) => key
  })

  it.each(['ibkr', 'IBKR', 'IbKr'])('finds Interactive Brokers when searching "%s"', (query) => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: query } })

    expect(screen.getByRole('link', { name: 'Interactive Brokers' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'DEGIRO' })).not.toBeInTheDocument()
    // A group with nothing left is not shown as an empty card.
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual(['Brokerage & Savings'])
  })

  it.each([
    ['boursorama', 'BoursoBank'],
    ['transferwise', 'Wise Jars'],
  ])('finds a connector by alias keyword "%s"', (query, expectedName) => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: query } })

    expect(screen.getByRole('link', { name: expectedName })).toBeInTheDocument()
  })

  it('matches text from the connector description', () => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'setup token' } })

    expect(screen.getByRole('link', { name: 'SimpleFIN' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Interactive Brokers' })).not.toBeInTheDocument()
  })

  it('says when nothing matches', () => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'no such bank' } })

    expect(screen.getByText('No results')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { level: 2 })).not.toBeInTheDocument()
  })
})

describe('SyncPage connector page', () => {
  it('opens a connector from the list, loading its panel only then, under its own name', async () => {
    renderAt('/sync')
    fireEvent.click(screen.getByRole('link', { name: 'sync.ibkr.title' }))

    expect(await screen.findByText('ibkr-panel')).toBeInTheDocument()
    expect(ibkrTabLoaded).toHaveBeenCalledOnce()
    expect(title()).toHaveTextContent('sync.ibkr.title')
    // Back to the list it was picked from.
    expect(backLink()).toHaveAttribute('href', '/sync')
  })

  it('opens the Louve Invest panel on its OAuth callback path', async () => {
    renderAt('/sync/louve/callback?code=c&state=s&iss=i')
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    expect(title()).toHaveTextContent('sync.louve.title')
  })

  it('opens the Louve Invest panel from ?tab=louve, as the sync-all reconnect link does', async () => {
    renderAt('/sync?tab=louve')
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
  })

  it('opens Banks on the Enable Banking callback, with the way back to every connector if the link failed', async () => {
    renderAt('/sync/callback?error=access_denied')
    expect(await screen.findByText('banks-panel')).toBeInTheDocument()
    expect(backLink()).toHaveAttribute('href', '/sync')
  })
})

describe('SyncPage back control', () => {
  it('goes back to Accounts by default and honors validated location.state.from', () => {
    const view = renderAt('/sync')
    expect(backLink()).toHaveAttribute('href', '/accounts')
    view.unmount()

    renderAt({ pathname: '/sync', state: { from: '/settings?tab=sync' } })
    expect(backLink()).toHaveAttribute('href', '/settings?tab=sync')
  })
})

describe('SyncPage inside the desktop app', () => {
  const info = { app: { desktop: 'true', 'desktop-unavailable': 'louve-auth' } }
  const answerInfo = () =>
    vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValue(new Response(JSON.stringify(info), { status: 200 }))

  afterEach(() => {
    useAppStore.setState({ desktopMode: false })
    vi.restoreAllMocks()
  })

  it('says a bank the app does not ship is unavailable instead of offering its login', async () => {
    useAppStore.setState({ desktopMode: true })
    answerInfo()

    renderAt('/sync?tab=louve')

    expect(await screen.findByText('desktop.unavailableDetail')).toBeInTheDocument()
    expect(screen.queryByText('louve-panel')).not.toBeInTheDocument()
  })

  it('marks that bank in the list', async () => {
    useAppStore.setState({ desktopMode: true })
    answerInfo()

    renderAt('/sync')

    const row = screen.getByRole('link', { name: 'sync.louve.title' }).closest('li')!
    expect(await within(row).findByText('desktop.unavailable')).toBeInTheDocument()
  })

  it('does not ask which banks are missing outside the desktop app', async () => {
    const fetchSpy = answerInfo()

    renderAt('/sync?tab=louve')

    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    expect(fetchSpy).not.toHaveBeenCalled()
  })
})

describe('SyncPage URL synchronization while mounted', () => {
  function NavHarness() {
    const navigate = useNavigate()
    const { pathname, search } = useLocation()
    return (
      <>
        <span data-testid="location">{pathname + search}</span>
        {(['/sync?tab=louve', '/sync', '/sync/louve/callback?code=c&state=s&iss=i', '/sync/callback?code=c&state=s'] as const).map(
          (to) => <button key={to} type="button" onClick={() => navigate(to)}>{to}</button>,
        )}
      </>
    )
  }

  it('follows ?tab= and the callbacks, and shows the list again on /sync', async () => {
    renderAt('/sync', <NavHarness />)
    expect(title()).toHaveTextContent('sync.connections')
    fireEvent.click(screen.getByRole('button', { name: '/sync?tab=louve' }))
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync' }))
    expect(title()).toHaveTextContent('sync.connections')
    fireEvent.click(screen.getByRole('button', { name: '/sync/louve/callback?code=c&state=s&iss=i' }))
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync/callback?code=c&state=s' }))
    expect(await screen.findByText('banks-panel')).toBeInTheDocument()
  })
})
