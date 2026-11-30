import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AdminEnableBankingSettings } from '@/features/admin/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const api = vi.hoisted(() => ({
  updateEnableBanking: vi.fn(),
}))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))

const { EnableBankingSection } = await import('./EnableBankingSection')

const INITIAL_SETTINGS: AdminEnableBankingSettings = {
  applicationId: 'app-initial',
  redirectUri: 'https://initial.example/sync/callback',
  privateKeyPresent: false,
}

function renderSection(settings: AdminEnableBankingSettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const view = render(
    <QueryClientProvider client={qc}>
      <EnableBankingSection settings={settings} />
    </QueryClientProvider>,
  )
  const rerenderSettings = (next: AdminEnableBankingSettings) => {
    view.rerender(
      <QueryClientProvider client={qc}>
        <EnableBankingSection settings={next} />
      </QueryClientProvider>,
    )
  }
  return { ...view, rerenderSettings }
}

const appIdInput = () => screen.getByLabelText('admin.enableBanking.applicationId')
const redirectInput = () => screen.getByLabelText('admin.enableBanking.redirectUri')
const saveButton = () => screen.getByRole('button', { name: 'admin.enableBanking.save' })

describe('EnableBankingSection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateEnableBanking.mockResolvedValue(undefined)
  })

  it('preserves unsaved edits when settings refetch while the form is dirty', () => {
    const { rerenderSettings } = renderSection(INITIAL_SETTINGS)

    fireEvent.change(appIdInput(), { target: { value: 'app-draft' } })
    fireEvent.change(redirectInput(), { target: { value: 'https://draft.example/sync/callback' } })
    expect(saveButton()).toBeEnabled()

    // Simulate a background refetch of ['admin', 'settings'] (60s staleness, keypair update, or sibling save).
    rerenderSettings({
      applicationId: 'app-from-server',
      redirectUri: 'https://server.example/sync/callback',
      privateKeyPresent: true,
    })

    expect(appIdInput()).toHaveValue('app-draft')
    expect(redirectInput()).toHaveValue('https://draft.example/sync/callback')
    expect(saveButton()).toBeEnabled()
    expect(screen.getByText('admin.enableBanking.ready')).toBeInTheDocument()
  })

  it('syncs new server settings when the form is pristine', () => {
    const { rerenderSettings } = renderSection(INITIAL_SETTINGS)
    expect(saveButton()).toBeDisabled()

    rerenderSettings({
      applicationId: 'app-updated',
      redirectUri: 'https://updated.example/sync/callback',
      privateKeyPresent: true,
    })

    expect(appIdInput()).toHaveValue('app-updated')
    expect(redirectInput()).toHaveValue('https://updated.example/sync/callback')
    expect(saveButton()).toBeDisabled()
  })

  it('resets dirty state after a successful save without reverting to stale props', async () => {
    renderSection(INITIAL_SETTINGS)

    fireEvent.change(appIdInput(), { target: { value: 'app-saved' } })
    expect(saveButton()).toBeEnabled()

    fireEvent.click(saveButton())

    await waitFor(() =>
      expect(api.updateEnableBanking).toHaveBeenCalledWith({
        applicationId: 'app-saved',
        redirectUri: 'https://initial.example/sync/callback',
      }),
    )
    await waitFor(() => expect(saveButton()).toBeDisabled())
    expect(appIdInput()).toHaveValue('app-saved')
    expect(screen.getByText('admin.enableBanking.saved')).toBeInTheDocument()
  })

  it('keeps unsaved edits when saving fails', async () => {
    api.updateEnableBanking.mockRejectedValueOnce(new Error('save failed'))
    renderSection(INITIAL_SETTINGS)

    fireEvent.change(appIdInput(), { target: { value: 'app-unsaved' } })
    fireEvent.click(saveButton())

    await waitFor(() =>
      expect(screen.getByText('save failed')).toBeInTheDocument(),
    )
    expect(appIdInput()).toHaveValue('app-unsaved')
    expect(saveButton()).toBeEnabled()
  })
})
