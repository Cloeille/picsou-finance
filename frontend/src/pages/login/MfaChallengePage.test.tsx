import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, type InitialEntry } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { verify } = vi.hoisted(() => ({ verify: { mutateAsync: vi.fn(), isPending: false } }))
vi.mock('@/features/mfa/hooks', () => ({ useVerifyMfa: () => verify }))

const { MfaChallengePage } = await import('./MfaChallengePage')

function renderPage(entry: InitialEntry = '/login/mfa') {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/login/mfa" element={<MfaChallengePage />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('MfaChallengePage back control', () => {
  it('links back to /login', () => {
    renderPage()

    expect(screen.getByRole('link', { name: 'auth.mfaBackToLogin' })).toHaveAttribute('href', '/login')
  })

  it('always links to /login even when location.state.from is set', () => {
    renderPage({ pathname: '/login/mfa', state: { from: '/accounts' } })

    expect(screen.getByRole('link', { name: 'auth.mfaBackToLogin' })).toHaveAttribute('href', '/login')
  })

  it('exposes the page title as a level-1 heading landmark', () => {
    renderPage()

    expect(screen.getByRole('heading', { level: 1, name: 'auth.mfaTitle' })).toBeInTheDocument()
  })
})

describe('MfaChallengePage code', () => {
  beforeEach(() => {
    verify.mutateAsync.mockReset()
  })

  it('asks for the six digits under the field before sending anything', () => {
    renderPage()

    fireEvent.change(screen.getByLabelText('auth.mfaCodeLabel'), { target: { value: '123' } })
    fireEvent.click(screen.getByRole('button', { name: 'auth.mfaVerifyButton' }))

    expect(screen.getByLabelText('auth.mfaCodeLabel')).toHaveAccessibleDescription('auth.mfaCodeMissing')
    expect(verify.mutateAsync).not.toHaveBeenCalled()
  })

  it('says under the field that a refused code is wrong, until it is changed', async () => {
    verify.mutateAsync.mockRejectedValue({ response: { status: 400, data: {} } })
    renderPage()

    const field = screen.getByLabelText('auth.mfaCodeLabel')
    fireEvent.change(field, { target: { value: '123 456' } })
    fireEvent.click(screen.getByRole('button', { name: 'auth.mfaVerifyButton' }))

    expect(verify.mutateAsync).toHaveBeenCalledWith({ code: '123456', isRecoveryCode: false, trustDevice: false })
    await vi.waitFor(() => expect(field).toHaveAccessibleDescription('auth.mfaInvalidCode'))
    // Shown once, under the field: no banner repeats it. (Astryx also reads field errors out
    // through a hidden live region of its own, left out here.)
    const shown = screen.getAllByText('auth.mfaInvalidCode').filter((el) => !el.closest('[data-astryx-live-region]'))
    expect(shown).toHaveLength(1)

    fireEvent.change(field, { target: { value: '12345' } })
    expect(field).not.toHaveAccessibleDescription('auth.mfaInvalidCode')
  })
})
