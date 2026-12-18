import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { StrictMode } from 'react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import de from '@/i18n/locales/de.json'
import en from '@/i18n/locales/en.json'
import es from '@/i18n/locales/es.json'
import fr from '@/i18n/locales/fr.json'
import { SUPPORTED_LOCALES } from '@/i18n/locales'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      if (opts?.returnObjects) return value
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
  }),
}))

const setup = vi.hoisted(() => ({ getStatus: vi.fn() }))
vi.mock('@/features/setup/api', () => ({ setupApi: setup }))

const { HelloGreeting } = await import('./HelloGreeting')
const { SetupStepIntro } = await import('./SetupStepIntro')
const { SETUP_STATUS_KEY } = await import('@/features/setup/hooks')

function stubReducedMotion(matches: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query === '(prefers-reduced-motion: reduce)' ? matches : false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  }))
}

describe('HelloGreeting', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    setup.getStatus.mockReset()
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('shows a static greeting and finishes after 600ms when prefers-reduced-motion is enabled', () => {
    stubReducedMotion(true)
    const onFinish = vi.fn()

    render(
      <StrictMode>
        <HelloGreeting onFinish={onFinish} />
      </StrictMode>,
    )

    const greeting = screen.getByText(en.setup.greetings[0])
    expect(greeting).toBeInTheDocument()
    expect(greeting).not.toHaveClass('animate-hello-in')
    expect(greeting).not.toHaveClass('animate-hello-out')
    expect(onFinish).not.toHaveBeenCalled()

    act(() => {
      vi.advanceTimersByTime(599)
    })
    expect(onFinish).not.toHaveBeenCalled()
    expect(screen.getByText(en.setup.greetings[0])).toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(onFinish).toHaveBeenCalledTimes(1)

    // Watchdog and later interactions must not fire onFinish a second time.
    act(() => {
      vi.advanceTimersByTime(5000)
    })
    fireEvent.keyDown(window, { key: 'Enter' })
    expect(onFinish).toHaveBeenCalledTimes(1)
  })

  it('lets reduced-motion users skip early via click or keydown without double-calling onFinish', () => {
    stubReducedMotion(true)
    const onFinish = vi.fn()

    render(<HelloGreeting onFinish={onFinish} />)

    expect(screen.getByText(en.setup.greetings[0])).toBeInTheDocument()
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(onFinish).toHaveBeenCalledTimes(1)

    act(() => {
      vi.advanceTimersByTime(6000)
    })
    expect(onFinish).toHaveBeenCalledTimes(1)
  })

  it('transitions SetupStepIntro into the welcome content automatically under prefers-reduced-motion', () => {
    stubReducedMotion(true)
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    queryClient.setQueryData(SETUP_STATUS_KEY, {
      state: 'PENDING_ADMIN',
      needsSetup: true,
      integrations: {},
      desktopMode: false,
    })

    render(
      <StrictMode>
        <QueryClientProvider client={queryClient}>
          <MemoryRouter initialEntries={['/setup']}>
            <SetupStepIntro />
          </MemoryRouter>
        </QueryClientProvider>
      </StrictMode>,
    )

    expect(screen.getByText(en.setup.greetings[0])).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: en.setup.intro.title })).not.toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(600)
    })

    expect(screen.getByRole('heading', { name: en.setup.intro.title })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: en.setup.intro.cta })).toBeInTheDocument()
  })

  it('cycles greetings and finishes normally when prefers-reduced-motion is disabled', () => {
    stubReducedMotion(false)
    const onFinish = vi.fn()

    render(<HelloGreeting onFinish={onFinish} dwellMs={100} transitionMs={50} />)

    const first = screen.getByText(en.setup.greetings[0])
    expect(first).toHaveClass('animate-hello-in')

    // After transitionMs*2 + dwellMs = 200ms, advances to second greeting.
    act(() => {
      vi.advanceTimersByTime(200)
    })
    expect(screen.getByText(en.setup.greetings[1])).toBeInTheDocument()

    // Clicking skips straight to finish.
    fireEvent.click(window)
    expect(onFinish).toHaveBeenCalledTimes(1)
  })

  it('says every greeting before the watchdog would cut the cycle short, at the default cadence', () => {
    // Twelve greetings outlasted the 5 s watchdog, which ended the cycle halfway through.
    stubReducedMotion(false)
    const onFinish = vi.fn()
    render(<HelloGreeting onFinish={onFinish} />)

    const said: string[] = []
    let elapsed = 0
    while (!onFinish.mock.calls.length && elapsed < 5000) {
      const word = screen.queryByRole('status')?.textContent
      if (word && said.at(-1) !== word) said.push(word)
      act(() => {
        vi.advanceTimersByTime(50)
      })
      elapsed += 50
    }
    expect(said).toEqual(en.setup.greetings)
    expect(elapsed).toBeLessThan(5000)
  })

  it('sets the greeting in the heading face, as the title that follows it', () => {
    stubReducedMotion(true)
    render(<HelloGreeting onFinish={vi.fn()} />)
    expect(screen.getByText(en.setup.greetings[0])).toHaveClass('font-heading')
  })

  it('falls back to normal greeting flow when window.matchMedia is unavailable', () => {
    vi.stubGlobal('matchMedia', undefined)
    const onFinish = vi.fn()

    render(<HelloGreeting onFinish={onFinish} dwellMs={100} transitionMs={50} />)

    expect(screen.getByText(en.setup.greetings[0])).toBeInTheDocument()
    fireEvent.click(window)
    expect(onFinish).toHaveBeenCalledTimes(1)
  })
})

describe('setup.greetings', () => {
  const greetings: Record<string, string[]> = {
    fr: fr.setup.greetings,
    en: en.setup.greetings,
    de: de.setup.greetings,
    es: es.setup.greetings,
  }

  it('greets in the languages the app speaks, the reader\'s own first, then in the switcher\'s order', () => {
    const own = SUPPORTED_LOCALES.map(({ code }) => greetings[code]?.[0])
    expect(own).toEqual(['Bonjour', 'Hello', 'Hallo', 'Hola'])
    SUPPORTED_LOCALES.forEach(({ code }, i) => {
      expect(greetings[code]).toEqual([own[i], ...own.filter((_, j) => j !== i)])
    })
  })
})
