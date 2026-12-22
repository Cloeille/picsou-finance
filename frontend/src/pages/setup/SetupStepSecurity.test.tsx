import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
  }),
}))

const setup = vi.hoisted(() => ({ submitSecurity: vi.fn(), getStatus: vi.fn() }))
vi.mock('@/features/setup/api', () => ({ setupApi: setup }))

const { SetupStepSecurity } = await import('./SetupStepSecurity')

function renderStep() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/setup/security']}>
        <Routes>
          <Route path="/setup/security" element={<SetupStepSecurity />} />
          <Route path="/setup/integrations" element={<p>integrations step</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

const address = (index: number) => screen.getByLabelText(`Address ${index}`)

describe('SetupStepSecurity', () => {
  beforeEach(() => {
    setup.submitSecurity.mockReset()
    setup.getStatus.mockReset()
    setup.submitSecurity.mockResolvedValue(undefined)
    setup.getStatus.mockResolvedValue({ state: 'IN_PROGRESS', needsSetup: true, integrations: {} })
  })

  it('starts from the address the wizard is open at, with the HTTPS-only session off over HTTP', () => {
    renderStep()

    expect(address(1)).toHaveValue(window.location.origin)
    expect(screen.getByRole('switch', { name: en.setup.security.secureCookiesLabel })).not.toBeChecked()
  })

  it('says under an address what is wrong with it, and sends nothing', () => {
    renderStep()
    fireEvent.change(address(1), { target: { value: 'picsou.example.com' } })

    fireEvent.click(screen.getByRole('button', { name: en.setup.security.cta }))

    expect(address(1)).toHaveAccessibleDescription(expect.stringContaining(en.setup.security.originFormat))
    expect(setup.submitSecurity).not.toHaveBeenCalled()
  })

  it('sends each address as the origin a browser sends, once, then moves on', async () => {
    renderStep()
    fireEvent.change(address(1), { target: { value: 'https://picsou.example.com/' } })
    fireEvent.click(screen.getByRole('button', { name: en.setup.security.originAdd }))
    fireEvent.change(address(2), { target: { value: 'https://picsou.example.com/login' } })

    fireEvent.click(screen.getByRole('button', { name: en.setup.security.cta }))

    await waitFor(() =>
      expect(setup.submitSecurity).toHaveBeenCalledWith({
        allowedOrigins: ['https://picsou.example.com'],
        secureCookies: false,
      }),
    )
    expect(await screen.findByText('integrations step')).toBeInTheDocument()
  })
})
