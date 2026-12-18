import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: { host?: string }) =>
      options?.host ? `${key} (${options.host})` : key,
  }),
}))

const api = vi.hoisted(() => ({ updateBoursoProxy: vi.fn() }))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))

const toastMock = vi.hoisted(() => ({ success: vi.fn() }))
vi.mock('sonner', () => ({ toast: toastMock }))

const { BoursoNetworkSection } = await import('./BoursoNetworkSection')

function renderSection(settings: { proxyConfigured: boolean; proxyHost: string | null }) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <BoursoNetworkSection settings={settings} />
    </QueryClientProvider>,
  )
}

const save = () => screen.getByRole('button', { name: 'admin.boursoNetwork.save' })
const clear = () => screen.getByRole('button', { name: 'admin.boursoNetwork.clear' })
const urlInput = () => screen.getByRole('textbox', { name: 'admin.boursoNetwork.urlLabel' })

describe('BoursoNetworkSection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateBoursoProxy.mockResolvedValue(undefined)
  })

  it('starts empty, without a clear button, and disables saving', () => {
    renderSection({ proxyConfigured: false, proxyHost: null })

    expect(urlInput()).toHaveValue('')
    expect(screen.queryByText(/admin\.boursoNetwork\.configured/)).toBeNull()
    expect(screen.queryByRole('button', { name: 'admin.boursoNetwork.clear' })).toBeNull()
    expect(save()).toHaveAttribute('aria-disabled', 'true')
  })

  it('shows the configured host, never the full stored URL', () => {
    renderSection({ proxyConfigured: true, proxyHost: 'proxy.example.com' })

    expect(
      screen.getByText('admin.boursoNetwork.configured (proxy.example.com)'),
    ).toBeInTheDocument()
    expect(urlInput()).toHaveValue('')
    expect(clear()).toBeInTheDocument()
  })

  it('saves a trimmed http(s) proxy URL', async () => {
    renderSection({ proxyConfigured: false, proxyHost: null })

    fireEvent.change(urlInput(), { target: { value: '  https://proxy.example.com:8443  ' } })
    fireEvent.click(save())

    await waitFor(() =>
      expect(api.updateBoursoProxy).toHaveBeenCalledWith('https://proxy.example.com:8443'),
    )
    await waitFor(() => expect(toastMock.success).toHaveBeenCalledWith('admin.boursoNetwork.saved'))
    expect(urlInput()).toHaveValue('')
  })

  it('clears the stored proxy', async () => {
    renderSection({ proxyConfigured: true, proxyHost: 'proxy.example.com' })

    fireEvent.click(clear())

    await waitFor(() => expect(api.updateBoursoProxy).toHaveBeenCalledWith(null))
    await waitFor(() =>
      expect(toastMock.success).toHaveBeenCalledWith('admin.boursoNetwork.cleared'),
    )
  })

  it('refuses a URL that is not http(s) without calling the API', () => {
    renderSection({ proxyConfigured: false, proxyHost: null })

    fireEvent.change(urlInput(), { target: { value: 'ftp://proxy.example.com' } })

    expect(screen.getByText('admin.boursoNetwork.invalid')).toBeInTheDocument()
    expect(save()).toHaveAttribute('aria-disabled', 'true')
    expect(api.updateBoursoProxy).not.toHaveBeenCalled()
  })

  it('refuses a URL with a path, query or fragment without calling the API', () => {
    renderSection({ proxyConfigured: false, proxyHost: null })

    fireEvent.change(urlInput(), { target: { value: 'https://proxy.example.com/path' } })

    expect(screen.getByText('admin.boursoNetwork.invalid')).toBeInTheDocument()
    expect(save()).toHaveAttribute('aria-disabled', 'true')
    expect(api.updateBoursoProxy).not.toHaveBeenCalled()
  })

  it('shows the translated invalid message when the server rejects the URL', async () => {
    renderSection({ proxyConfigured: false, proxyHost: null })
    api.updateBoursoProxy.mockRejectedValueOnce({
      response: { status: 422, data: { errors: { proxyUrl: 'must be a URL' } } },
    })

    fireEvent.change(urlInput(), { target: { value: 'http://proxy.example.com:8080' } })
    fireEvent.click(save())

    await waitFor(() =>
      expect(screen.getByText('admin.boursoNetwork.invalid')).toBeInTheDocument(),
    )
  })
})
