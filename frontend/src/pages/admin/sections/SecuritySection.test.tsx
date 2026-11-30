import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AdminSecuritySettings } from '@/features/admin/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const api = vi.hoisted(() => ({
  updateSecurity: vi.fn(),
  reloadCorsFromEnv: vi.fn(),
}))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))

// The Radix Switch measures itself; jsdom has no ResizeObserver.
vi.stubGlobal('ResizeObserver', class {
  observe() {}
  unobserve() {}
  disconnect() {}
})

const { SecuritySection } = await import('./SecuritySection')

const INITIAL_SETTINGS: AdminSecuritySettings = {
  allowedOrigins: ['https://app.example'],
  secureCookies: false,
}

function renderSection(settings: AdminSecuritySettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const view = render(
    <QueryClientProvider client={qc}>
      <SecuritySection settings={settings} />
    </QueryClientProvider>,
  )
  const rerenderSettings = (next: AdminSecuritySettings) => {
    view.rerender(
      <QueryClientProvider client={qc}>
        <SecuritySection settings={next} />
      </QueryClientProvider>,
    )
  }
  return { ...view, rerenderSettings }
}

const originInputs = () => screen.getAllByPlaceholderText('https://example.com')
const secureCookiesSwitch = () => screen.getByRole('switch')
const saveButton = () => screen.getByRole('button', { name: 'admin.security.save' })
const reloadButton = () => screen.getByRole('button', { name: 'admin.security.reloadFromEnv' })

describe('SecuritySection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateSecurity.mockResolvedValue(undefined)
    api.reloadCorsFromEnv.mockResolvedValue({
      allowedOrigins: ['https://env-1.example', 'https://env-2.example'],
    })
  })

  it('preserves unsaved edits when settings refetch while the form is dirty', () => {
    const { rerenderSettings } = renderSection(INITIAL_SETTINGS)

    fireEvent.change(originInputs()[0], { target: { value: 'https://draft.example' } })
    fireEvent.click(screen.getByRole('button', { name: 'admin.security.originAdd' }))
    fireEvent.change(originInputs()[1], { target: { value: 'https://second.example' } })
    fireEvent.click(secureCookiesSwitch())
    expect(saveButton()).toBeEnabled()

    // Simulate a background refetch of ['admin', 'settings'].
    rerenderSettings({
      allowedOrigins: ['https://refetched.example'],
      secureCookies: false,
    })

    expect(originInputs()).toHaveLength(2)
    expect(originInputs()[0]).toHaveValue('https://draft.example')
    expect(originInputs()[1]).toHaveValue('https://second.example')
    expect(secureCookiesSwitch()).toBeChecked()
    expect(saveButton()).toBeEnabled()
  })

  it('syncs new server settings when pristine without remounting on identical refetches', () => {
    const { rerenderSettings } = renderSection(INITIAL_SETTINGS)
    const initialInputNode = originInputs()[0]

    // Identical content in a new array reference must not reset useFieldArray keys.
    rerenderSettings({
      allowedOrigins: ['https://app.example'],
      secureCookies: false,
    })
    expect(originInputs()[0]).toBe(initialInputNode)

    rerenderSettings({
      allowedOrigins: ['https://remote.example'],
      secureCookies: true,
    })
    expect(originInputs()[0]).toHaveValue('https://remote.example')
    expect(secureCookiesSwitch()).toBeChecked()
    expect(saveButton()).toBeDisabled()
  })

  it('resets dirty state after a successful save without reverting to stale props', async () => {
    renderSection(INITIAL_SETTINGS)

    fireEvent.change(originInputs()[0], { target: { value: 'https://saved.example' } })
    fireEvent.click(secureCookiesSwitch())
    expect(saveButton()).toBeEnabled()

    fireEvent.click(saveButton())

    await waitFor(() =>
      expect(api.updateSecurity).toHaveBeenCalledWith({
        allowedOrigins: ['https://saved.example'],
        secureCookies: true,
      }),
    )
    await waitFor(() => expect(saveButton()).toBeDisabled())
    expect(originInputs()[0]).toHaveValue('https://saved.example')
    expect(secureCookiesSwitch()).toBeChecked()
    expect(screen.getByText('admin.security.saved')).toBeInTheDocument()
  })

  it('keeps unsaved edits when saving fails', async () => {
    api.updateSecurity.mockRejectedValueOnce(new Error('save failed'))
    renderSection(INITIAL_SETTINGS)

    fireEvent.change(originInputs()[0], { target: { value: 'https://unsaved.example' } })
    fireEvent.click(saveButton())

    await waitFor(() => expect(screen.getByText('save failed')).toBeInTheDocument())
    expect(originInputs()[0]).toHaveValue('https://unsaved.example')
    expect(saveButton()).toBeEnabled()
  })

  it('replaces dirty origins on reload-CORS success and clears dirty state', async () => {
    renderSection(INITIAL_SETTINGS)

    fireEvent.change(originInputs()[0], { target: { value: 'https://dirty.example' } })
    expect(saveButton()).toBeEnabled()

    fireEvent.click(reloadButton())

    await waitFor(() => expect(api.reloadCorsFromEnv).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(originInputs()).toHaveLength(2))
    expect(originInputs()[0]).toHaveValue('https://env-1.example')
    expect(originInputs()[1]).toHaveValue('https://env-2.example')
    expect(saveButton()).toBeDisabled()
    expect(screen.getByText('admin.security.reloadFromEnvDone')).toBeInTheDocument()
  })

  it('preserves an unsaved secureCookies toggle when reloading CORS from env', async () => {
    renderSection(INITIAL_SETTINGS)

    fireEvent.click(secureCookiesSwitch())
    expect(secureCookiesSwitch()).toBeChecked()
    expect(saveButton()).toBeEnabled()

    fireEvent.click(reloadButton())

    await waitFor(() => expect(originInputs()).toHaveLength(2))
    expect(originInputs()[0]).toHaveValue('https://env-1.example')
    expect(originInputs()[1]).toHaveValue('https://env-2.example')
    expect(secureCookiesSwitch()).toBeChecked()
    expect(saveButton()).toBeEnabled()
  })
})
