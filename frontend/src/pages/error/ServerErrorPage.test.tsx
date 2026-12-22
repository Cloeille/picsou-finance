import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => (opts ? `${key} ${JSON.stringify(opts)}` : key),
  }),
}))

const { ServerErrorPage } = await import('./ServerErrorPage')

function renderAt(entry: string) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <ServerErrorPage />
    </MemoryRouter>,
  )
}

describe('ServerErrorPage', () => {
  it('names the problem in words and keeps the status for a report', () => {
    renderAt('/error/500?code=502')

    expect(screen.getByRole('heading', { level: 1, name: 'error.serverErrorTitle' })).toBeInTheDocument()
    expect(screen.getByText(/error\.serverErrorCode \{"code":"502"\}/)).toBeInTheDocument()
  })

  it('shows no text a crafted link puts in the address', () => {
    renderAt('/error/500?code=Call%200800%20000%20000')

    expect(screen.getByText(/error\.serverErrorCode \{"code":"500"\}/)).toBeInTheDocument()
    expect(screen.queryByText(/0800/)).not.toBeInTheDocument()
  })
})
