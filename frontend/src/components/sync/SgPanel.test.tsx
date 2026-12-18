import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi, beforeEach } from 'vitest'
import { render, screen, fireEvent } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import i18n from 'i18next'
import { initReactI18next, I18nextProvider } from 'react-i18next'
import en from '@/i18n/locales/en.json'

const initiateMutate = vi.fn()

vi.mock('@/features/sync/hooks', () => ({
  useProviderSession: () => ({
    status: { data: { isActive: false, syncStatus: 'IDLE' }, isLoading: false },
    initiate: { mutate: initiateMutate, isPending: false },
    complete: { mutate: vi.fn(), isPending: false },
    sync: { mutate: vi.fn(), isPending: false },
    logout: { mutate: vi.fn(), isPending: false },
    reconnect: { mutate: vi.fn(), isPending: false },
  }),
}))

const { SgPanel } = await import('./SgPanel')

function renderPanel() {
  const instance = i18n.createInstance()
  void instance.use(initReactI18next).init({
    lng: 'en',
    resources: { en: { translation: en } },
    interpolation: { escapeValue: false },
  })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={instance}>
        <MemoryRouter>
          <SgPanel />
        </MemoryRouter>
      </I18nextProvider>
    </QueryClientProvider>,
  )
}

describe('SgPanel', () => {
  beforeEach(() => {
    initiateMutate.mockReset()
  })

  it('requires terms confirmation before initiating sign-in', () => {
    renderPanel()
    expect(screen.getByText(en.sync.sg.termsWarning)).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText(en.sync.sg.login), { target: { value: '12345678' } })
    fireEvent.change(screen.getByLabelText(en.sync.sg.password), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: en.sync.sg.connect }))

    expect(initiateMutate).not.toHaveBeenCalled()
    expect(screen.getByText(en.sync.sg.termsRequired)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('checkbox', { name: en.sync.sg.termsConfirm }))
    fireEvent.click(screen.getByRole('button', { name: en.sync.sg.connect }))

    expect(initiateMutate).toHaveBeenCalledTimes(1)
    expect(initiateMutate.mock.calls[0][0]).toEqual({ login: '12345678', password: '123456' })
  })
})
