import '@testing-library/jest-dom/vitest'
import { act, render, screen } from '@testing-library/react'
import { useQuery } from '@tanstack/react-query'
import { useLocale } from '@astryxdesign/core/i18n'
import { afterAll, describe, expect, it, vi } from 'vitest'
import { DEFAULT_LOCALE } from '@/i18n/locales'

// Pin detection to French before i18next loads (see i18n/lazy-locales.test.ts).
vi.stubGlobal('localStorage', {
  getItem: (key: string) => (key === 'picsou-locale' ? DEFAULT_LOCALE.code : null),
  setItem: () => {},
  removeItem: () => {},
})

const { default: i18n, i18nReady } = await import('@/i18n')
const { Providers } = await import('./providers')
const { createQueryClient } = await import('@/lib/query-client')
await i18nReady

function AstryxLocale() {
  return <span data-testid="astryx-locale">{useLocale()}</span>
}

afterAll(async () => {
  document.documentElement.classList.remove('dark')
  await i18n.changeLanguage(DEFAULT_LOCALE.code)
  vi.unstubAllGlobals()
})

describe('Providers: Astryx root', () => {
  it('themes the page with Picsou and follows the dark class lib/theme.ts writes', async () => {
    render(<Providers><AstryxLocale /></Providers>)
    const html = document.documentElement
    // The root Theme writes both on <html>, so portalled Astryx content is themed too.
    expect(html).toHaveAttribute('data-astryx-theme', 'picsou')
    expect(html).toHaveAttribute('data-theme', 'light')

    await act(async () => {
      html.classList.add('dark')
    })
    expect(html).toHaveAttribute('data-theme', 'dark')
  })

  it("speaks the app's language, its Astryx strings arriving with the app's", async () => {
    render(<Providers><AstryxLocale /></Providers>)
    expect(screen.getByTestId('astryx-locale')).toHaveTextContent('fr-FR')

    await act(async () => {
      await i18n.changeLanguage('de')
    })
    expect(screen.getByTestId('astryx-locale')).toHaveTextContent('de-DE')
  })
})

describe('Providers: prices still on their way', () => {
  it('reads the mounted priced views again a few seconds after a pending response, and no other', async () => {
    const { api } = await import('@/lib/api-client')
    const { PENDING_RETRY_DELAYS_MS } = await import('@/lib/pending-prices')
    const priced = vi.fn().mockResolvedValue(1)
    const other = vi.fn().mockResolvedValue(1)
    function Views() {
      useQuery({ queryKey: ['real-estate', 'summary'], queryFn: priced })
      useQuery({ queryKey: ['me'], queryFn: other })
      return null
    }
    const adapter = api.defaults.adapter
    vi.useFakeTimers()
    try {
      const queryClient = createQueryClient()
      // The home page, left just before: not read again now, but no longer fresh.
      queryClient.setQueryData(['dashboard'], {})
      render(<Providers queryClient={queryClient}><Views /></Providers>)
      await act(() => vi.advanceTimersByTimeAsync(0))
      api.defaults.adapter = async (config) =>
        ({ data: [], status: 200, statusText: 'OK', headers: { 'x-prices-pending': 'true' }, config })
      await api.get('/accounts')
      await act(() => vi.advanceTimersByTimeAsync(PENDING_RETRY_DELAYS_MS[0]))
      expect(priced).toHaveBeenCalledTimes(2)
      expect(other).toHaveBeenCalledTimes(1)
      expect(queryClient.getQueryState(['dashboard'])?.isInvalidated).toBe(true)
    } finally {
      api.defaults.adapter = adapter
      vi.useRealTimers()
    }
  })
})
