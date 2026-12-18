import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { MemoryRouter } from 'react-router'
import type { ReactNode } from 'react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { setupApi } from '@/features/setup/api'
import en from '@/i18n/locales/en.json'
import { useAppStore } from '@/stores/app-store'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { SetupStepBoursoBank } from './SetupStepBoursoBank'
import { SetupStepCrypto } from './SetupStepCrypto'

const i18n = createInstance()

function renderStep(step: ReactNode) {
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
  return render(
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={client}>
        <MemoryRouter>{step}</MemoryRouter>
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
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('BoursoBank setup step', () => {
  it('says the connector answers and marks the service done', async () => {
    vi.spyOn(setupApi, 'checkBoursoBankSidecar').mockResolvedValue({ ok: true, url: '', hint: '' })
    renderStep(<SetupStepBoursoBank />)

    expect(await screen.findByText(en.setup.bourso.ok)).toBeInTheDocument()
    expect(useSetupFlowStore.getState().completedIntegrations).toContain('boursobank')
  })

  it('says what to start when the connector is down, even without a hint, and checks again on retry', async () => {
    const check = vi.spyOn(setupApi, 'checkBoursoBankSidecar').mockResolvedValue({ ok: false, url: '', hint: '' })
    renderStep(<SetupStepBoursoBank />)

    expect(await screen.findByText(en.setup.bourso.downHint)).toBeInTheDocument()
    expect(screen.getByText(en.setup.bourso.downTitle).closest('[role="alert"]')).not.toBeNull()

    check.mockResolvedValue({ ok: true, url: '', hint: '' })
    fireEvent.click(screen.getByRole('button', { name: en.setup.bourso.retry }))
    expect(await screen.findByText(en.setup.bourso.ok)).toBeInTheDocument()
    expect(check).toHaveBeenCalledTimes(2)
  })
})

describe('Crypto setup step', () => {
  it('says the key is already there and where it comes from', async () => {
    vi.spyOn(setupApi, 'generateCryptoKey').mockResolvedValue({ existed: true, path: 'PICSOU_CRYPTO_KEY' })
    renderStep(<SetupStepCrypto />)

    expect(await screen.findByText(en.setup.crypto.existed)).toBeInTheDocument()
    expect(screen.getByText('PICSOU_CRYPTO_KEY')).toBeInTheDocument()
    expect(useSetupFlowStore.getState().completedIntegrations).toContain('crypto')
  })

  it('offers to try again when the key cannot be prepared', async () => {
    const generate = vi.spyOn(setupApi, 'generateCryptoKey').mockRejectedValue(new Error('boom'))
    renderStep(<SetupStepCrypto />)

    expect(await screen.findByText(en.setup.crypto.error)).toBeInTheDocument()
    generate.mockResolvedValue({ existed: false, path: '/data/crypto.key' })
    fireEvent.click(screen.getByRole('button', { name: en.setup.crypto.generateCta }))
    await waitFor(() => expect(screen.getByText(en.setup.crypto.created)).toBeInTheDocument())
  })
})
