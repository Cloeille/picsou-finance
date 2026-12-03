import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, type InitialEntry } from 'react-router'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/mfa/hooks', () => ({
  useVerifyMfa: () => ({ mutateAsync: vi.fn(), isPending: false }),
}))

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

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/login')
  })

  it('always links to /login even when location.state.from is set', () => {
    renderPage({ pathname: '/login/mfa', state: { from: '/accounts' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/login')
  })

  it('exposes the page title as a level-1 heading landmark', () => {
    renderPage()

    expect(screen.getByRole('heading', { level: 1, name: 'auth.mfaTitle' })).toBeInTheDocument()
  })
})
