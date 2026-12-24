import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, useNavigationType } from 'react-router'
import { describe, expect, it } from 'vitest'
import { KeepHashRedirect } from './KeepHashRedirect'

function Probe() {
  const { pathname, search, hash } = useLocation()
  return <div data-testid="location">{`${useNavigationType()} ${pathname}${search}${hash}`}</div>
}

function renderAt(entry: string) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/budget/settings" element={<KeepHashRedirect to="/settings?tab=budget" />} />
        <Route path="/budget/review" element={<KeepHashRedirect to="/budget/transactions?show=toReview" />} />
        <Route path="/settings" element={<Probe />} />
        <Route path="/budget/transactions" element={<Probe />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('KeepHashRedirect', () => {
  it('keeps the anchor of the old address, so a link to the rules still reaches them', () => {
    renderAt('/budget/settings#rules')

    expect(screen.getByTestId('location')).toHaveTextContent('REPLACE /settings?tab=budget#rules')
  })

  it('replaces the old address instead of stacking it, so Back skips it', () => {
    renderAt('/budget/review')

    expect(screen.getByTestId('location')).toHaveTextContent('REPLACE /budget/transactions?show=toReview')
  })
})
