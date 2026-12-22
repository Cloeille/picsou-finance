import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AdminEnableBankingSettings } from '@/features/admin/api'
import en from '@/i18n/locales/en.json'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      return typeof value === 'string' ? value : key
    },
  }),
}))

const api = vi.hoisted(() => ({
  updateEnableBanking: vi.fn(),
  importEnableBankingPrivateKey: vi.fn(),
  generateEnableBankingKeyPair: vi.fn(),
  getSettings: vi.fn(),
}))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))
const { toast } = vi.hoisted(() => ({ toast: { success: vi.fn(), error: vi.fn() } }))
vi.mock('sonner', () => ({ toast }))

const { EnableBankingSection } = await import('./EnableBankingSection')

const eb = en.admin.enableBanking
const EMPTY: AdminEnableBankingSettings = { applicationId: '', redirectUri: '', privateKeyPresent: false }
const INITIAL: AdminEnableBankingSettings = {
  applicationId: 'app-initial',
  redirectUri: 'https://initial.example/sync/callback',
  privateKeyPresent: false,
}
const PRIVATE_PEM = '-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----'
const PUBLIC_PEM = '-----BEGIN PUBLIC KEY-----\nBBBB\n-----END PUBLIC KEY-----\n'

function renderSection(settings: AdminEnableBankingSettings) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const view = render(
    <QueryClientProvider client={qc}>
      <EnableBankingSection settings={settings} />
    </QueryClientProvider>,
  )
  const rerenderSettings = (next: AdminEnableBankingSettings) =>
    view.rerender(
      <QueryClientProvider client={qc}>
        <EnableBankingSection settings={next} />
      </QueryClientProvider>,
    )
  return { ...view, rerenderSettings }
}

const appId = () => screen.getByRole('textbox', { name: eb.app.applicationId })
const redirect = () => screen.getByRole('textbox', { name: eb.app.redirectUri })
const save = () => screen.getByRole('button', { name: en.common.save })
const openAdvanced = () => fireEvent.click(screen.getByRole('button', { name: eb.key.advanced }))
function chooseKeyFile(content: string) {
  const input = document.querySelector('input[type="file"]') as HTMLInputElement
  fireEvent.change(input, { target: { files: [new File([content], 'app.pem', { type: 'application/x-pem-file' })] } })
}

beforeEach(() => {
  vi.clearAllMocks()
  api.updateEnableBanking.mockResolvedValue(undefined)
  api.importEnableBankingPrivateKey.mockResolvedValue({ publicKeyPem: PUBLIC_PEM, regenerated: false })
  api.generateEnableBankingKeyPair.mockResolvedValue({ publicKeyPem: PUBLIC_PEM, regenerated: false })
})

describe('EnableBankingSection', () => {
  it('says what is left and marks the step to do, from the stored settings', () => {
    const { rerenderSettings } = renderSection(EMPTY)
    expect(screen.getByText(eb.incomplete)).toBeInTheDocument()
    expect(screen.getByText(eb.app.title).closest('li')).toHaveAttribute('aria-current', 'step')

    rerenderSettings({ ...INITIAL })
    expect(screen.getByText(eb.key.title).closest('li')).toHaveAttribute('aria-current', 'step')

    rerenderSettings({ ...INITIAL, privateKeyPresent: true })
    expect(screen.getByText(eb.ready)).toBeInTheDocument()
    expect(screen.queryByText(eb.incomplete)).not.toBeInTheDocument()
  })

  it('keeps unsaved edits when the settings refetch while the form is dirty', () => {
    const { rerenderSettings } = renderSection(INITIAL)
    fireEvent.change(appId(), { target: { value: 'app-draft' } })

    rerenderSettings({ applicationId: 'app-from-server', redirectUri: 'https://server.example/cb', privateKeyPresent: true })

    expect(appId()).toHaveValue('app-draft')
    expect(redirect()).toHaveValue('https://initial.example/sync/callback')
    expect(save()).not.toHaveAttribute('aria-disabled')
  })

  it('takes in new server settings while the form is pristine', () => {
    const { rerenderSettings } = renderSection(INITIAL)
    expect(save()).toHaveAttribute('aria-disabled', 'true')

    rerenderSettings({ applicationId: 'app-updated', redirectUri: 'https://updated.example/cb', privateKeyPresent: false })

    expect(appId()).toHaveValue('app-updated')
    expect(redirect()).toHaveValue('https://updated.example/cb')
    expect(save()).toHaveAttribute('aria-disabled', 'true')
  })

  it('saves the trimmed values, says so, and sleeps', async () => {
    renderSection(INITIAL)
    fireEvent.change(appId(), { target: { value: '  app-saved ' } })
    fireEvent.click(save())

    await waitFor(() =>
      expect(api.updateEnableBanking).toHaveBeenCalledWith({
        applicationId: 'app-saved',
        redirectUri: 'https://initial.example/sync/callback',
      }),
    )
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith(eb.app.saved))
    expect(appId()).toHaveValue('app-saved')
    expect(save()).toHaveAttribute('aria-disabled', 'true')
  })

  it('refuses an empty ID and an address without its scheme, naming each', () => {
    renderSection(INITIAL)
    fireEvent.change(appId(), { target: { value: '  ' } })
    fireEvent.change(redirect(), { target: { value: 'picsou.example.com/sync/callback' } })
    fireEvent.click(save())

    expect(screen.getByText(eb.app.applicationIdRequired)).toBeInTheDocument()
    expect(screen.getByText(eb.app.redirectUriInvalid)).toBeInTheDocument()
    expect(api.updateEnableBanking).not.toHaveBeenCalled()
  })

  it('keeps the edits when the save fails', async () => {
    api.updateEnableBanking.mockRejectedValueOnce(new Error('save failed'))
    renderSection(INITIAL)
    fireEvent.change(appId(), { target: { value: 'app-unsaved' } })
    fireEvent.click(save())

    expect(await screen.findByText('save failed')).toBeInTheDocument()
    expect(appId()).toHaveValue('app-unsaved')
    expect(save()).not.toHaveAttribute('aria-disabled')
    expect(toast.success).not.toHaveBeenCalled()
  })

  it('imports the chosen key file at once', async () => {
    renderSection(INITIAL)
    chooseKeyFile(`${PRIVATE_PEM}\n`)

    await waitFor(() => expect(api.importEnableBankingPrivateKey).toHaveBeenCalledWith(PRIVATE_PEM))
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith(eb.key.imported))
  })

  it('says which file to choose when the one chosen is not a key', async () => {
    api.importEnableBankingPrivateKey.mockRejectedValueOnce(new Error('Invalid PKCS#8 key'))
    renderSection(INITIAL)
    chooseKeyFile('not a key')

    expect(await screen.findByText(eb.key.importError)).toBeInTheDocument()
    expect(screen.queryByText('Invalid PKCS#8 key')).not.toBeInTheDocument()
  })

  it('imports a pasted key behind Advanced, and clears its error on the next edit', async () => {
    api.importEnableBankingPrivateKey.mockRejectedValueOnce(new Error('Invalid PKCS#8 key'))
    renderSection(INITIAL)
    openAdvanced()
    const pasted = screen.getByRole('textbox', { name: eb.key.pasteLabel })
    const importButton = screen.getByRole('button', { name: eb.key.pasteImport })
    // Never greyed out: pressed with nothing pasted, it says so under the field.
    expect(importButton).not.toHaveAttribute('aria-disabled')
    fireEvent.click(importButton)
    expect(screen.getAllByText(eb.key.pasteEmpty).length).toBeGreaterThan(0)
    expect(api.importEnableBankingPrivateKey).not.toHaveBeenCalled()

    fireEvent.change(pasted, { target: { value: 'not a key' } })
    fireEvent.click(importButton)
    expect(await screen.findByText(eb.key.pasteError)).toBeInTheDocument()

    fireEvent.change(pasted, { target: { value: ` ${PRIVATE_PEM} ` } })
    expect(screen.queryByText(eb.key.pasteError)).not.toBeInTheDocument()
    fireEvent.click(importButton)

    await waitFor(() => expect(api.importEnableBankingPrivateKey).toHaveBeenLastCalledWith(PRIVATE_PEM))
    await waitFor(() => expect(pasted).toHaveValue(''))
    expect(toast.success).toHaveBeenCalledWith(eb.key.imported)
  })

  it('creates a server key when there is none, and shows its public part to copy or download', async () => {
    renderSection(INITIAL)
    openAdvanced()
    fireEvent.click(screen.getByRole('button', { name: eb.key.generate }))

    await waitFor(() => expect(api.generateEnableBankingKeyPair).toHaveBeenCalled())
    expect(await screen.findByText(eb.key.uploadInstruction)).toBeInTheDocument()
    expect(screen.getByText(/BEGIN PUBLIC KEY/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: eb.key.copy })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: eb.key.download })).toBeInTheDocument()
  })

  it('offers the stored key’s public part, never a new key, once a key is there', async () => {
    renderSection({ ...INITIAL, privateKeyPresent: true })
    expect(screen.getByText(eb.key.present)).toBeInTheDocument()
    openAdvanced()

    expect(screen.queryByRole('button', { name: eb.key.generate })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: eb.key.showPublic }))
    await waitFor(() => expect(api.generateEnableBankingKeyPair).toHaveBeenCalledTimes(1))
    expect(await screen.findByText(eb.key.uploadInstruction)).toBeInTheDocument()
  })

  it('drops a public part shown earlier once another key is imported', async () => {
    renderSection({ ...INITIAL, privateKeyPresent: true })
    openAdvanced()
    fireEvent.click(screen.getByRole('button', { name: eb.key.showPublic }))
    expect(await screen.findByText(eb.key.uploadInstruction)).toBeInTheDocument()

    chooseKeyFile(PRIVATE_PEM)

    await waitFor(() => expect(screen.queryByText(eb.key.uploadInstruction)).not.toBeInTheDocument())
    expect(within(document.body).getByRole('button', { name: eb.key.showPublic })).toBeInTheDocument()
  })
})
