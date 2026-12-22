import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

const navigate = vi.fn()

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}))

vi.mock('react-router', async (importOriginal) => {
  const actual = await importOriginal<typeof import('react-router')>()
  return {
    ...actual,
    useNavigate: () => navigate,
  }
})

const { ErrorScreen } = await import('./ErrorScreen')
const { LockSimple } = await import('@phosphor-icons/react')

function renderScreen() {
  return render(
    <MemoryRouter initialEntries={['/error/403']}>
      <ErrorScreen icon={LockSimple} title="Restricted" message="Forbidden" />
    </MemoryRouter>,
  )
}

describe('ErrorScreen', () => {
  afterEach(() => {
    navigate.mockReset()
    window.history.replaceState(null, '')
  })

  it('hides the history Back button when there is no prior in-app entry', () => {
    window.history.replaceState({ idx: 0 }, '')

    renderScreen()

    expect(screen.queryByRole('button', { name: 'common.back' })).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'error.backToDashboard' })).toHaveAttribute('href', '/')
  })

  it('hides the history Back button when history.state is null', () => {
    window.history.replaceState(null, '')

    renderScreen()

    expect(screen.queryByRole('button', { name: 'common.back' })).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'error.backToDashboard' })).toHaveAttribute('href', '/')
  })

  it('shows the history Back button when window.history.state.idx > 0 and navigates back on click', () => {
    window.history.replaceState({ idx: 2 }, '')

    renderScreen()

    const backButton = screen.getByRole('button', { name: 'common.back' })
    expect(backButton).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'error.backToDashboard' })).toHaveAttribute('href', '/')

    fireEvent.click(backButton)
    expect(navigate).toHaveBeenCalledWith(-1)
  })
})
