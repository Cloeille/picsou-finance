import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SidebarWhatsNewCard } from './SidebarWhatsNewCard'
import { useAppStore } from '@/stores/app-store'
import { getLatestWhatsNew } from '@/lib/whats-new'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

// jsdom has no matchMedia. Astryx's buttons also listen to it (a coarse pointer widens their
// hit area), hence the listener methods.
function reduceMotion(reduce: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: reduce && query.includes('reduce'),
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
}

function renderCard() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <SidebarWhatsNewCard />
    </QueryClientProvider>,
  )
}

describe('SidebarWhatsNewCard', () => {
  const latest = getLatestWhatsNew()

  beforeEach(() => {
    useAppStore.setState({ dismissedWhatsNewVersion: null, demoMode: true })
    reduceMotion(false)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('shows the release, its summary and a way to read on', () => {
    renderCard()

    expect(screen.getByText('whatsNew.cardLabel')).toBeInTheDocument()
    expect(screen.getByText(latest.summary.fr)).toBeInTheDocument()
    expect(screen.getByText('whatsNew.readMore')).toBeInTheDocument()
  })

  it('opens the release notes, and reading them does not hide the card', async () => {
    renderCard()

    fireEvent.click(screen.getByRole('button', { name: /whatsNew\.cardLabel/ }))

    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(screen.getByText(latest.highlights.fr[0])).toBeInTheDocument()
    expect(useAppStore.getState().dismissedWhatsNewVersion).toBeNull()
  })

  it('hides this version once closed, after the card has collapsed', () => {
    renderCard()

    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.dismiss' }))

    // Stored at once, so a reload in mid-collapse does not bring the card back.
    expect(useAppStore.getState().dismissedWhatsNewVersion).toBe(latest.version)
    const card = screen.getByRole('button', { name: /whatsNew\.cardLabel/ })
    const collapsing = card.closest('.grid')!
    expect(collapsing).toHaveClass('grid-rows-[0fr]')

    // Another property ending first (the fade) must not cut the collapse short.
    fireEvent.transitionEnd(collapsing, { propertyName: 'opacity' })
    expect(card).toBeInTheDocument()
    fireEvent.transitionEnd(collapsing, { propertyName: 'grid-template-rows' })
    expect(screen.queryByRole('button', { name: /whatsNew\.cardLabel/ })).not.toBeInTheDocument()
  })

  it('leaves at once under reduced motion, where no transition runs', () => {
    reduceMotion(true)
    renderCard()

    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.dismiss' }))

    expect(screen.queryByRole('button', { name: /whatsNew\.cardLabel/ })).not.toBeInTheDocument()
  })

  it('stays hidden for the closed version and comes back for the next one', () => {
    useAppStore.setState({ dismissedWhatsNewVersion: latest.version })
    const { unmount } = renderCard()
    expect(screen.queryByText('whatsNew.cardLabel')).not.toBeInTheDocument()
    unmount()

    useAppStore.setState({ dismissedWhatsNewVersion: '0.0.1' })
    renderCard()
    expect(screen.getByText('whatsNew.cardLabel')).toBeInTheDocument()
  })

  it('persists the closed version across reloads', () => {
    renderCard()
    fireEvent.click(screen.getByRole('button', { name: 'whatsNew.dismiss' }))

    // `partialize` in app-store is an allowlist: a field left out is silently not persisted.
    const stored = JSON.parse(localStorage.getItem('picsou-app') ?? '{}')
    expect(stored.state.dismissedWhatsNewVersion).toBe(latest.version)
  })
})
