import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AdminSecuritySettings } from '@/features/admin/api'
import en from '@/i18n/locales/en.json'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replaceAll(`{{${k}}}`, String(v)), str)
    },
  }),
}))

const api = vi.hoisted(() => ({ updateSecurity: vi.fn(), reloadCorsFromEnv: vi.fn(), getSettings: vi.fn() }))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))
const { toast } = vi.hoisted(() => ({ toast: { success: vi.fn(), error: vi.fn() } }))
vi.mock('sonner', () => ({ toast }))
const transport = vi.hoisted(() => ({ isPlainHttpRemote: vi.fn(() => false) }))
vi.mock('@/features/accessKeys/transport', () => transport)

const { SecuritySection } = await import('./SecuritySection')

const s = en.admin.security
const INITIAL: AdminSecuritySettings = { allowedOrigins: ['https://app.example'], secureCookies: false }

function renderSection(settings: AdminSecuritySettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const view = render(
    <QueryClientProvider client={qc}>
      <SecuritySection settings={settings} />
    </QueryClientProvider>,
  )
  const rerenderSettings = (next: AdminSecuritySettings) =>
    view.rerender(
      <QueryClientProvider client={qc}>
        <SecuritySection settings={next} />
      </QueryClientProvider>,
    )
  return { ...view, rerenderSettings }
}

const origin = (index: number) => screen.getByRole('textbox', { name: s.originLabel.replace('{{index}}', String(index)) })
const originCount = () => screen.getAllByRole('textbox').length
const httpsOnly = () => screen.getByRole('switch', { name: s.secureCookiesLabel })
const save = () => screen.getByRole('button', { name: en.common.save })
const addOrigin = () => fireEvent.click(screen.getByRole('button', { name: s.originAdd }))
function reloadFromEnv() {
  fireEvent.click(screen.getByRole('button', { name: s.advanced }))
  fireEvent.click(screen.getByRole('button', { name: s.reloadFromEnv }))
}

beforeEach(() => {
  vi.clearAllMocks()
  transport.isPlainHttpRemote.mockReturnValue(false)
  api.updateSecurity.mockResolvedValue(undefined)
  api.reloadCorsFromEnv.mockResolvedValue({ allowedOrigins: ['https://env-1.example', 'https://env-2.example'] })
})

describe('SecuritySection', () => {
  it('keeps unsaved edits when the settings refetch meanwhile', () => {
    const { rerenderSettings } = renderSection(INITIAL)

    fireEvent.change(origin(1), { target: { value: 'https://draft.example' } })
    addOrigin()
    fireEvent.change(origin(2), { target: { value: 'https://second.example' } })
    fireEvent.click(httpsOnly())
    rerenderSettings({ allowedOrigins: ['https://refetched.example'], secureCookies: false })

    expect(originCount()).toBe(2)
    expect(origin(1)).toHaveValue('https://draft.example')
    expect(origin(2)).toHaveValue('https://second.example')
    expect(httpsOnly()).toBeChecked()
    expect(save()).not.toHaveAttribute('aria-disabled')
  })

  it('takes in new server settings while untouched, without rebuilding the fields for an identical refetch', () => {
    const { rerenderSettings } = renderSection(INITIAL)
    const field = origin(1)

    rerenderSettings({ allowedOrigins: ['https://app.example'], secureCookies: false })
    expect(origin(1)).toBe(field)

    rerenderSettings({ allowedOrigins: ['https://remote.example'], secureCookies: true })
    expect(origin(1)).toHaveValue('https://remote.example')
    expect(httpsOnly()).toBeChecked()
    expect(save()).toHaveAttribute('aria-disabled', 'true')
  })

  it('saves the origins a browser sends, blanks and repeats left out, and sleeps until the next change', async () => {
    renderSection(INITIAL)

    fireEvent.change(origin(1), { target: { value: 'https://saved.example/' } })
    addOrigin()
    addOrigin()
    fireEvent.change(origin(3), { target: { value: 'https://saved.example/app' } })
    fireEvent.click(httpsOnly())
    fireEvent.click(save())

    await waitFor(() =>
      expect(api.updateSecurity).toHaveBeenCalledWith({ allowedOrigins: ['https://saved.example'], secureCookies: true }),
    )
    await waitFor(() => expect(save()).toHaveAttribute('aria-disabled', 'true'))
    expect(originCount()).toBe(1)
    expect(origin(1)).toHaveValue('https://saved.example')
    expect(toast.success).toHaveBeenCalledWith(s.saved)
  })

  it('refuses an address without its scheme, or with a wildcard, before any request', () => {
    renderSection(INITIAL)

    fireEvent.change(origin(1), { target: { value: 'picsou.example.com' } })
    fireEvent.click(save())

    expect(screen.getByRole('alert')).toHaveTextContent(s.originsInvalid)
    expect(api.updateSecurity).not.toHaveBeenCalled()
  })

  it('keeps unsaved edits when saving fails', async () => {
    api.updateSecurity.mockRejectedValueOnce(new Error('save failed'))
    renderSection(INITIAL)

    fireEvent.change(origin(1), { target: { value: 'https://unsaved.example' } })
    fireEvent.click(save())

    expect(await screen.findByRole('alert')).toHaveTextContent('save failed')
    expect(origin(1)).toHaveValue('https://unsaved.example')
    expect(save()).not.toHaveAttribute('aria-disabled')
  })

  it('replaces the origins with the server\'s own list, behind Advanced', async () => {
    renderSection(INITIAL)
    fireEvent.change(origin(1), { target: { value: 'https://dirty.example' } })

    reloadFromEnv()

    await waitFor(() => expect(originCount()).toBe(2))
    expect(origin(1)).toHaveValue('https://env-1.example')
    expect(origin(2)).toHaveValue('https://env-2.example')
    expect(save()).toHaveAttribute('aria-disabled', 'true')
    expect(toast.success).toHaveBeenCalledWith(s.reloadFromEnvDone)
  })

  it('keeps an unsaved HTTPS choice pending across the server\'s list', async () => {
    renderSection(INITIAL)
    fireEvent.click(httpsOnly())

    reloadFromEnv()

    await waitFor(() => expect(originCount()).toBe(2))
    expect(httpsOnly()).toBeChecked()
    expect(save()).not.toHaveAttribute('aria-disabled')
  })

  it('warns that HTTPS only would turn the next sign-in away when the page is plain HTTP', () => {
    transport.isPlainHttpRemote.mockReturnValue(true)
    renderSection(INITIAL)
    expect(screen.queryByText(s.secureCookiesHttpWarning)).not.toBeInTheDocument()

    fireEvent.click(httpsOnly())

    expect(screen.getByText(s.secureCookiesHttpWarning)).toBeInTheDocument()
  })
})
