import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import { RouterLink } from './RouterLink'

vi.mock('@/app/route-prefetch', () => ({ prefetchRoute: vi.fn() }))

function Destination() {
  const location = useLocation()
  return <p>from {(location.state as { from?: string } | null)?.from ?? 'nowhere'}</p>
}

describe('RouterLink', () => {
  it('tells the page it opens where it was followed from, for its Back control', () => {
    render(
      <MemoryRouter initialEntries={['/?tab=x']}>
        <Routes>
          <Route path="/" element={<RouterLink href="/goals/3">Voyage</RouterLink>} />
          <Route path="/goals/:id" element={<Destination />} />
        </Routes>
      </MemoryRouter>,
    )
    fireEvent.click(screen.getByRole('link', { name: 'Voyage' }))
    expect(screen.getByText('from /?tab=x')).toBeInTheDocument()
  })

  it('leaves another site as a plain link', () => {
    render(
      <MemoryRouter>
        <RouterLink href="https://example.com/notes">Notes</RouterLink>
      </MemoryRouter>,
    )
    expect(screen.getByRole('link', { name: 'Notes' })).toHaveAttribute('href', 'https://example.com/notes')
  })
})
