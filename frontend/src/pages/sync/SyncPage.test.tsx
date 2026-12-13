import '@testing-library/jest-dom/vitest'
import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, useNavigate, type InitialEntry } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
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
        {extra}
        <Routes>
          <Route path="/sync" element={<SyncPage />} />
          <Route path="/sync/louve/callback" element={<SyncPage />} />
          <Route path="/sync/callback" element={<SyncPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('SyncPage Louve Invest entry points', () => {
  it('opens the Louve Invest panel on its OAuth callback path', async () => {
    renderAt('/sync/louve/callback?code=c&state=s&iss=i')
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    expect(screen.queryByText('banks-panel')).not.toBeInTheDocument()
  })

  it('opens the Louve Invest panel from ?tab=louve, as the sync-all reconnect link does', async () => {
    renderAt('/sync?tab=louve')
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
  })

  it('lists Louve Invest among the connectors', async () => {
    renderAt('/sync')
    expect(screen.getAllByRole('tab', { name: 'sync.louve.title' }).length).toBeGreaterThan(0)
    expect(await screen.findByText('banks-panel')).toBeInTheDocument()
  })
})

describe('SyncPage on the Enable Banking callback path', () => {
  it('opens Banks, then still lets the user switch connector if the link failed', async () => {
    renderAt('/sync/callback?error=access_denied')
    expect(await screen.findByText('banks-panel')).toBeInTheDocument()
    fireEvent.click(screen.getAllByRole('tab', { name: 'sync.louve.title' })[0])
    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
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

  it('does not ask which banks are missing outside the desktop app', async () => {
    const fetchSpy = answerInfo()

    renderAt('/sync?tab=louve')

    expect(await screen.findByText('louve-panel')).toBeInTheDocument()
    expect(fetchSpy).not.toHaveBeenCalled()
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

    expect(screen.getAllByRole('tab', { name: 'Interactive Brokers' }).length).toBeGreaterThan(0)
    expect(screen.queryByRole('tab', { name: 'DEGIRO' })).not.toBeInTheDocument()
  })

  it.each([
    ['boursorama', 'BoursoBank'],
    ['transferwise', 'Wise Jars'],
  ])('finds a connector by alias keyword "%s"', (query, expectedName) => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: query } })

    expect(screen.getAllByRole('tab', { name: expectedName }).length).toBeGreaterThan(0)
  })

  it('matches text from the connector description', () => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'setup token' } })

    expect(screen.getAllByRole('tab', { name: 'SimpleFIN' }).length).toBeGreaterThan(0)
    expect(screen.queryByRole('tab', { name: 'Interactive Brokers' })).not.toBeInTheDocument()
  })
})

describe('SyncPage lazy tab loading', () => {
  it('loads a tab module only when that tab is selected', async () => {
    renderAt('/sync')
    expect(await screen.findByText('banks-panel')).toBeInTheDocument()
    expect(ibkrTabLoaded).not.toHaveBeenCalled()

    fireEvent.click(screen.getAllByRole('tab', { name: 'sync.ibkr.title' })[0])
    expect(await screen.findByText('ibkr-panel')).toBeInTheDocument()
    expect(ibkrTabLoaded).toHaveBeenCalledOnce()
  })
})

describe('SyncPage back control', () => {
  it('links back to the Sync settings by default and honors validated location.state.from', () => {
    const view = renderAt('/sync')
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/settings?tab=sync')
    view.unmount()

    renderAt({ pathname: '/sync', state: { from: '/accounts' } })
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
  })

  it('supports vertical arrow navigation and roving tabIndex on the connector tablist', async () => {
    renderAt('/sync')
    const verticalList = screen.getAllByRole('tablist').find((el) => el.getAttribute('aria-orientation') === 'vertical')!
    const tabs = Array.from(verticalList.querySelectorAll<HTMLButtonElement>('[role="tab"]'))
    // The accounts tab is pinned first; Banks stays the default, so it is the second tab.
    expect(tabs[0].tabIndex).toBe(-1)
    expect(tabs[1].tabIndex).toBe(0)
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[1].id)

    fireEvent.keyDown(tabs[1], { key: 'ArrowDown' })
    // The active tab comes from the URL, which the router updates in a transition.
    await waitFor(() => expect(tabs[2]).toHaveAttribute('aria-selected', 'true'))
    expect(tabs[2]).toHaveFocus()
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

  it('switches panels on ?tab= / callback navigation and updates URL on tab click', () => {
    renderAt('/sync', <NavHarness />)
    expect(screen.getByText('banks-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync?tab=louve' }))
    expect(screen.getByText('louve-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync' }))
    expect(screen.getByText('banks-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync/louve/callback?code=c&state=s&iss=i' }))
    expect(screen.getByText('louve-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '/sync/callback?code=c&state=s' }))
    expect(screen.getByText('banks-panel')).toBeInTheDocument()
    fireEvent.click(screen.getAllByRole('tab', { name: 'sync.louve.title' })[0])
    expect(screen.getByTestId('location')).toHaveTextContent('/sync/callback?tab=louve')
    expect(screen.getByText('louve-panel')).toBeInTheDocument()
  })
})

describe('SyncPage pinned accounts tab', () => {
  beforeEach(() => {
    translate.current = lookupEn
  })

  afterEach(() => {
    translate.current = (key: string) => key
  })

  const NAME = 'All current accounts'
  const lists = () => screen.getAllByRole('tablist', { hidden: true })
  const desktopList = () => lists().find((el) => el.getAttribute('aria-orientation') === 'vertical')!
  const mobileList = () => lists().find((el) => el.getAttribute('aria-orientation') !== 'vertical')!
  const spacers = (list: HTMLElement) => list.querySelectorAll('[aria-hidden="true"]:not(svg)')

  it.each(['all', 'banks', 'investing', 'cryptoAndWealth', 'imports'])(
    'renders the accounts tab first with the %s chip selected',
    (cat) => {
      renderAt('/sync')
      fireEvent.click(screen.getByRole('button', { name: en.sync.categories[cat as keyof typeof en.sync.categories] }))
      for (const list of [desktopList(), mobileList()]) {
        const tabs = list.querySelectorAll('[role="tab"]')
        expect(tabs[0]).toHaveTextContent(NAME)
        expect(tabs.length).toBeGreaterThan(1)
      }
    },
  )

  it('draws one decorative spacer between the pinned tab and the next one in both lists', () => {
    renderAt('/sync')
    for (const list of [desktopList(), mobileList()]) {
      const found = spacers(list)
      expect(found).toHaveLength(1)
      expect(found[0].previousElementSibling).toBe(list.querySelectorAll('[role="tab"]')[0])
      expect(found[0].nextElementSibling).toBe(list.querySelectorAll('[role="tab"]')[1])
      expect(found[0]).not.toHaveAttribute('role')
    }
  })

  it('hides the accounts tab and its spacer when the search does not match it', () => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'ibkr' } })
    expect(screen.queryByRole('tab', { name: NAME })).not.toBeInTheDocument()
    expect(spacers(desktopList())).toHaveLength(0)
  })

  it('draws no spacer when only the accounts tab matches', () => {
    renderAt('/sync')
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'masquer' } })
    expect(screen.getAllByRole('tab', { name: NAME }).length).toBeGreaterThan(0)
    expect(spacers(desktopList())).toHaveLength(0)
  })

  it('moves the arrow-key order with the visual order: the accounts tab first, then Banks', async () => {
    renderAt('/sync?tab=visibility')
    const tabs = Array.from(desktopList().querySelectorAll<HTMLButtonElement>('[role="tab"]'))
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(tabs[0], { key: 'ArrowDown' })
    await waitFor(() => expect(tabs[1]).toHaveAttribute('aria-selected', 'true'))
    expect(tabs[1]).toHaveTextContent(en.sync.banks.title)
    fireEvent.keyDown(tabs[1], { key: 'ArrowUp' })
    await waitFor(() => expect(tabs[0]).toHaveAttribute('aria-selected', 'true'))
  })

  it('still opens the accounts tab from ?tab=visibility and defaults to Banks', () => {
    renderAt('/sync?tab=visibility')
    expect(screen.getAllByRole('tab', { name: NAME, selected: true }).length).toBeGreaterThan(0)
  })
})
