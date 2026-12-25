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

describe('Providers: a managed profile that can no longer be shown', () => {
  it("drops its figures when a refused request gives the admin their own profile back", async () => {
    const { api } = await import('@/lib/api-client')
    const { createQueryClient } = await import('@/lib/query-client')
    const { useAuthStore } = await import('@/stores/auth-store')
    const { useProfileStore } = await import('@/stores/profile-store')
    const queryClient = createQueryClient()
    const adapter = api.defaults.adapter
    try {
      useAuthStore.getState().login({ username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' })
      useProfileStore.getState().setActiveMember(5)
      queryClient.setQueryData(['accounts'], [{ name: 'Account of member 5' }])
      render(<Providers queryClient={queryClient}>{null}</Providers>)
      api.defaults.adapter = async (config) => Promise.reject({ config, response: { status: 403, data: {} } })
      await expect(api.post('/accounts', {})).rejects.toMatchObject({ response: { status: 403 } })
      expect(useProfileStore.getState().activeMemberId).toBeNull()
      expect(queryClient.getQueryData(['accounts'])).toBeUndefined()
    } finally {
      api.defaults.adapter = adapter
      useAuthStore.getState().logout()
      useProfileStore.getState().reset()
    }
  })
})

describe('Providers: a price retry under way when the profile changes', () => {
  // The retry waits 5, 15, then 60 seconds; the switch comes while its read is on its way.
  it.each([[1], [2], [3]])('never brings back the figures of the profile left, on retry %i', async (nth) => {
    const { api } = await import('@/lib/api-client')
    const { PENDING_RETRY_DELAYS_MS } = await import('@/lib/pending-prices')
    const { readAsNewProfile } = await import('@/features/family/profile-switch')
    const { useAuthStore } = await import('@/stores/auth-store')
    const { useProfileStore } = await import('@/stores/profile-store')
    const queryClient = createQueryClient()
    const adapter = api.defaults.adapter
    // Every answer says its prices are pending. The held one waits for the test.
    let hold = false
    let release = () => {}
    api.defaults.adapter = (config) => {
      const { memberId } = config.params as { memberId: number }
      const answer = { data: `figures of ${memberId}`, status: 200, statusText: 'OK', headers: { 'x-prices-pending': 'true' }, config }
      if (!hold) return Promise.resolve(answer)
      hold = false
      return new Promise((resolve) => { release = () => resolve(answer) })
    }
    function Accounts() {
      const { data } = useQuery({ queryKey: ['accounts'], queryFn: () => api.get<string>('/accounts').then((r) => r.data) })
      return <output>{data ?? 'loading'}</output>
    }
    vi.useFakeTimers()
    try {
      useAuthStore.getState().login({ username: 'chloe', role: 'ADMIN', memberId: 1, displayName: 'Chloe' })
      useProfileStore.getState().setActiveMember(2)
      const view = render(<Providers queryClient={queryClient}><Accounts /></Providers>)
      await act(() => vi.advanceTimersByTimeAsync(0))
      for (const delay of PENDING_RETRY_DELAYS_MS.slice(0, nth - 1)) await act(() => vi.advanceTimersByTimeAsync(delay))
      hold = true
      await act(() => vi.advanceTimersByTimeAsync(PENDING_RETRY_DELAYS_MS[nth - 1]))
      expect(hold).toBe(false)

      // The page is left before the switch: nothing on screen reads the query again.
      view.rerender(<Providers queryClient={queryClient}>{null}</Providers>)
      act(() => {
        useProfileStore.getState().setActiveMember(3)
        readAsNewProfile(queryClient)
      })
      release()
      await act(() => vi.advanceTimersByTimeAsync(0))
      expect(queryClient.getQueryData(['accounts'])).toBeUndefined()

      view.rerender(<Providers queryClient={queryClient}><Accounts /></Providers>)
      await act(() => vi.advanceTimersByTimeAsync(0))
      expect(screen.getByRole('status')).toHaveTextContent('figures of 3')

      // The new profile gets its own first retry, whatever step the other's had reached.
      hold = true
      await act(() => vi.advanceTimersByTimeAsync(PENDING_RETRY_DELAYS_MS[0]))
      expect(hold).toBe(false)
    } finally {
      vi.useRealTimers()
      api.defaults.adapter = adapter
      useProfileStore.getState().reset()
      useAuthStore.getState().logout()
    }
  })
})
