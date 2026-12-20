import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { AxiosError } from 'axios'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { MemoryRouter, Route, Routes } from 'react-router'
import type { ReactNode } from 'react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { setupApi } from '@/features/setup/api'
import en from '@/i18n/locales/en.json'
import { useAppStore } from '@/stores/app-store'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { SetupStepEnableBanking } from '../SetupStepEnableBanking'
import { SetupStepRevolut } from '../SetupStepRevolut'
import { EBStep1Explain } from './EBStep1Explain'
import { EBStep2Credentials } from './EBStep2Credentials'
import { EBStep3Keypair } from './EBStep3Keypair'
import { EBStep4Redirect } from './EBStep4Redirect'
import { EBStep5Test } from './EBStep5Test'

const i18n = createInstance()
const eb = en.setup.enablebanking
const key = en.admin.enableBanking.key
const publicKeyPem = 'synthetic-public-key'
const privatePem = 'synthetic-private-key'
const applicationId = '00000000-0000-4000-8000-000000000000'

function renderStep(step: ReactNode) {
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
  return render(
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/setup/integrations/enablebanking']}>
          <Routes>
            <Route path="/setup/integrations/enablebanking" element={step} />
            <Route path="/setup/integrations/revolut" element={<SetupStepRevolut />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    </I18nextProvider>,
  )
}

beforeAll(async () => {
  await i18n.init({ lng: 'en', resources: { en: { translation: en } }, interpolation: { escapeValue: false } })
})

beforeEach(() => {
  useSetupFlowStore.getState().reset()
  useAppStore.setState({ desktopMode: false })
  delete (window as Window & { isTauri?: boolean }).isTauri
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

const alertWith = async (text: string) => (await screen.findByText(text)).closest('[role="alert"]')
const appIdInput = () => screen.getByRole('textbox', { name: en.admin.enableBanking.app.applicationId })
const openAdvanced = () => fireEvent.click(screen.getByRole('button', { name: key.advanced }))
function chooseKeyFile(content: string) {
  const input = document.querySelector('input[type="file"]') as HTMLInputElement
  fireEvent.change(input, { target: { files: [new File([content], `${applicationId}.pem`, { type: 'text/plain' })] } })
}

describe('Enable Banking setup', () => {
  it('takes the next step from its top, with the focus on its title', () => {
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
    renderStep(<SetupStepEnableBanking />)

    fireEvent.click(screen.getByRole('button', { name: eb.explain.haveAccount }))

    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1, name: eb.redirect.title }))
    expect(scrollTo).toHaveBeenCalledWith({ top: 0 })
  })

  it('explains email-link account creation after opening sign-in', () => {
    vi.spyOn(window, 'open').mockReturnValue(null)
    renderStep(<EBStep1Explain onNext={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: eb.explain.needAccount }))
    expect(window.open).toHaveBeenCalledWith('https://enablebanking.com/sign-in/', '_blank', 'noopener,noreferrer')
    expect(screen.getByText(eb.explain.magicLinkHint)).toBeVisible()
    expect(screen.getByRole('button', { name: eb.explain.continueAfterSignup })).toBeInTheDocument()
  })

  it('shows registration fields and activation before credentials, and copies the callback URL', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    try {
      renderStep(<EBStep4Redirect onNext={vi.fn()} onBack={vi.fn()} />)
      for (const text of [eb.redirect.environment, eb.redirect.description, eb.redirect.email,
        eb.redirect.policyUrls, eb.redirect.keyMethod, eb.redirect.activationBody, eb.redirect.restrictedMode]) {
        expect(screen.getByText(text)).toBeVisible()
      }
      expect(screen.getByRole('link', { name: /SECURITY\.md/ })).toHaveAttribute('href',
        'https://github.com/Cloeille/picsou-finance/blob/main/SECURITY.md')
      expect(screen.getByRole('link', { name: /LICENSE/ })).toHaveAttribute('href',
        'https://github.com/Cloeille/picsou-finance/blob/main/LICENSE')
      fireEvent.click(screen.getByRole('button', { name: eb.redirect.copy }))
      await waitFor(() => expect(writeText).toHaveBeenCalledWith(`${window.location.origin}/sync/callback`))
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('proposes the fixed HTTPS localhost callback URL on desktop and explains it does not need to exist', async () => {
    useAppStore.setState({ desktopMode: true })
    const writeText = vi.fn().mockResolvedValue(undefined)
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    try {
      renderStep(<EBStep4Redirect onNext={vi.fn()} onBack={vi.fn()} />)
      expect(document.body.textContent).toContain('https://localhost/sync/callback')
      expect(screen.getByText(eb.redirect.desktopNote)).toBeVisible()
      fireEvent.click(screen.getByRole('button', { name: eb.redirect.copy }))
      await waitFor(() => expect(writeText).toHaveBeenCalledWith('https://localhost/sync/callback'))
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('says under the ID and the Production box what is missing, and sends nothing', async () => {
    const writeConfig = vi.spyOn(setupApi, 'writeEnableBankingConfig').mockResolvedValue(undefined)
    renderStep(<EBStep2Credentials onNext={vi.fn()} onBack={vi.fn()} />)
    // Nothing is said before the first try.
    expect(screen.queryByText(en.admin.enableBanking.app.applicationIdRequired)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: eb.continue }))
    expect(await screen.findByText(en.admin.enableBanking.app.applicationIdRequired)).toBeInTheDocument()
    expect(screen.getByText(eb.creds.prodAcknowledgeRequired)).toBeInTheDocument()

    fireEvent.change(appIdInput(), { target: { value: 'not-an-id' } })
    expect(await screen.findByText(eb.appIdFormat)).toBeInTheDocument()
    expect(writeConfig).not.toHaveBeenCalled()
  })

  it('submits the fixed HTTPS localhost callback URL from credentials step on desktop, trimmed', async () => {
    useAppStore.setState({ desktopMode: true })
    const writeConfig = vi.spyOn(setupApi, 'writeEnableBankingConfig').mockResolvedValue(undefined)
    const onNext = vi.fn()
    renderStep(<EBStep2Credentials onNext={onNext} onBack={vi.fn()} />)

    fireEvent.change(appIdInput(), { target: { value: ` ${applicationId} ` } })
    fireEvent.click(screen.getByRole('checkbox', { name: eb.creds.prodAcknowledge }))
    fireEvent.click(screen.getByRole('button', { name: eb.continue }))

    await waitFor(() => {
      expect(writeConfig).toHaveBeenCalledWith({
        applicationId,
        redirectUri: 'https://localhost/sync/callback',
      })
    })
    expect(onNext).toHaveBeenCalledOnce()
  })

  it('shows a friendly Picsou network error when saving credentials fails', async () => {
    vi.spyOn(setupApi, 'writeEnableBankingConfig').mockRejectedValue(new AxiosError('Network Error', 'ERR_NETWORK'))
    const onNext = vi.fn()
    renderStep(<EBStep2Credentials onNext={onNext} onBack={vi.fn()} />)
    fireEvent.change(appIdInput(), { target: { value: applicationId } })
    fireEvent.click(screen.getByRole('checkbox', { name: eb.creds.prodAcknowledge }))
    fireEvent.click(screen.getByRole('button', { name: eb.continue }))

    expect(await alertWith(en.common.errors.network)).not.toBeNull()
    expect(onNext).not.toHaveBeenCalled()
  })

  it('imports the chosen key file at once, keeps only its public part, and restores it on back navigation', async () => {
    const generate = vi.spyOn(setupApi, 'generateEnableBankingKeyPair')
    const importKey = vi.spyOn(setupApi, 'importEnableBankingPrivateKey')
      .mockResolvedValue({ publicKeyPem, regenerated: false })
    const onNext = vi.fn()
    const view = renderStep(<EBStep3Keypair onNext={onNext} onBack={vi.fn()} />)

    chooseKeyFile(privatePem)

    expect(await screen.findByText(key.imported)).toBeInTheDocument()
    expect(importKey).toHaveBeenCalledWith({ privatePem })
    expect(generate).not.toHaveBeenCalled()
    expect(JSON.stringify(useSetupFlowStore.getState().ebDraft)).not.toContain(privatePem)
    fireEvent.click(screen.getByRole('button', { name: eb.continue }))
    expect(onNext).toHaveBeenCalledOnce()

    view.unmount()
    renderStep(<EBStep3Keypair onNext={onNext} onBack={vi.fn()} />)
    expect(screen.getByText(key.imported)).toBeInTheDocument()
  })

  it('imports a pasted key from Advanced', async () => {
    const importKey = vi.spyOn(setupApi, 'importEnableBankingPrivateKey')
      .mockResolvedValue({ publicKeyPem, regenerated: false })
    renderStep(<EBStep3Keypair onNext={vi.fn()} onBack={vi.fn()} />)
    openAdvanced()

    fireEvent.change(screen.getByRole('textbox', { name: key.pasteLabel }), { target: { value: privatePem } })
    fireEvent.click(screen.getByRole('button', { name: key.pasteImport }))

    expect(await screen.findByText(key.imported)).toBeInTheDocument()
    expect(importKey).toHaveBeenCalledWith({ privatePem })
  })

  it('makes a server key only on request, and shows its public part to register', async () => {
    const generate = vi.spyOn(setupApi, 'generateEnableBankingKeyPair')
      .mockResolvedValue({ publicKeyPem, regenerated: false })
    renderStep(<EBStep3Keypair onNext={vi.fn()} onBack={vi.fn()} />)
    openAdvanced()
    expect(generate).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: key.generate }))

    expect(await screen.findByText(key.uploadInstruction)).toBeInTheDocument()
    expect(document.body.textContent).toContain(publicKeyPem)
    // A key made here is never presented as an imported one.
    expect(screen.queryByText(key.imported)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: eb.keypair.uploadedCta })).toBeInTheDocument()
  })

  it('asks for the key again for an old draft without key provenance', async () => {
    sessionStorage.setItem('picsou_setup_flow', JSON.stringify({ state: {
      ebDraft: { applicationId, redirectUri: '', publicKeyPem, tested: false },
    }, version: 0 }))
    await useSetupFlowStore.persist.rehydrate()
    const onNext = vi.fn()
    renderStep(<EBStep3Keypair onNext={onNext} onBack={vi.fn()} />)
    expect(screen.queryByText(key.imported)).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: eb.continue }))

    expect(await screen.findByText(eb.keypair.required)).toBeInTheDocument()
    expect(onNext).not.toHaveBeenCalled()
  })

  it('holds back and continue while the key is being imported', async () => {
    let finishImport: (value: Awaited<ReturnType<typeof setupApi.importEnableBankingPrivateKey>>) => void = () => {
      throw new Error('Import has not started')
    }
    vi.spyOn(setupApi, 'importEnableBankingPrivateKey').mockImplementation(() => new Promise((resolve) => {
      finishImport = resolve
    }))
    renderStep(<EBStep3Keypair onNext={vi.fn()} onBack={vi.fn()} />)

    chooseKeyFile(privatePem)

    await waitFor(() => expect(screen.getByRole('button', { name: eb.back })).toHaveAttribute('aria-disabled', 'true'))
    expect(screen.getByRole('button', { name: eb.continue })).toHaveAttribute('aria-disabled', 'true')
    await act(async () => finishImport({ publicKeyPem, regenerated: false }))
    expect(await screen.findByText(key.imported)).toBeInTheDocument()
  })

  it('keeps a failed import retryable without exposing Axios text', async () => {
    vi.spyOn(setupApi, 'importEnableBankingPrivateKey').mockRejectedValue(new AxiosError('Network Error', 'ERR_NETWORK'))
    const onNext = vi.fn()
    renderStep(<EBStep3Keypair onNext={onNext} onBack={vi.fn()} />)

    chooseKeyFile(privatePem)

    expect(await screen.findByText(en.common.errors.network)).toBeInTheDocument()
    expect(document.body.textContent).not.toContain('Network Error')
    fireEvent.click(screen.getByRole('button', { name: eb.continue }))
    expect(onNext).not.toHaveBeenCalled()
  })

  it('keeps Enable Banking confirmation visible until Continue, then opens Revolut', async () => {
    vi.spyOn(setupApi, 'testEnableBanking').mockResolvedValue({ ok: true, code: '', hint: '' })
    useSetupFlowStore.getState().setIntegrations(['enablebanking', 'revolut'])
    renderStep(<EBStep5Test onBack={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: eb.test.run }))
    expect(await screen.findByText(eb.test.success)).toBeInTheDocument()
    expect(screen.getByText(eb.test.successBody)).toBeVisible()
    expect(screen.queryByRole('heading', { name: en.setup.revolut.title })).not.toBeInTheDocument()
    expect(useSetupFlowStore.getState().completedIntegrations).toContain('enablebanking')

    fireEvent.click(screen.getByRole('button', { name: eb.continue }))
    expect(await screen.findByRole('heading', { name: en.setup.revolut.title })).toBeVisible()
  })

  it('keeps a failed test retryable and reports the unreachable Picsou server', async () => {
    vi.spyOn(setupApi, 'testEnableBanking').mockRejectedValue(new AxiosError('Network Error', 'ERR_NETWORK'))
    renderStep(<EBStep5Test onBack={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: eb.test.run }))
    expect(await alertWith(en.common.errors.network)).not.toBeNull()
    expect(screen.getByRole('button', { name: eb.test.retry })).not.toHaveAttribute('aria-disabled', 'true')
    expect(useSetupFlowStore.getState().completedIntegrations).not.toContain('enablebanking')
  })
})
