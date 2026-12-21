import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import { RepaymentsChart } from './RepaymentsChart'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

describe('RepaymentsChart', () => {
  const bar = (month: string) => ({ month, capital: 0, gain: 0, capitalPartial: false, gainPartial: false })
  const quiet = [bar('2026-11'), bar('2026-12')]

  it('says nothing was ever repaid rather than drawing empty bars', () => {
    render(<RepaymentsChart bars={quiet} lastPaidMonth={null} />)
    expect(screen.getByText('crowdfunding.history.none')).toBeInTheDocument()
  })

  it('says nothing was repaid over the period, and when the last payment was', () => {
    render(<RepaymentsChart bars={quiet} lastPaidMonth="2025-04" />)
    expect(screen.getByText('crowdfunding.history.emptySince')).toBeInTheDocument()
  })
})
