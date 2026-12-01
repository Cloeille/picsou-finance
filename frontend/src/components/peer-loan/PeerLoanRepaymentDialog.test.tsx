import '@testing-library/jest-dom/vitest'
import { afterEach, beforeAll, describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { PeerLoanRepaymentDialog } from './PeerLoanRepaymentDialog'

beforeAll(() => {
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
})

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

describe('PeerLoanRepaymentDialog default local date', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllEnvs()
  })

  it.each([
    ['Europe/Paris', '2026-06-14T22:30:00Z', '2026-06-15'],
    ['America/New_York', '2026-06-15T02:30:00Z', '2026-06-14'],
  ])('defaults paidOn to the local calendar date in %s', async (tz, instant, expectedDate) => {
    vi.stubEnv('TZ', tz)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(instant))

    const onSubmit = vi.fn()
    const props = { onOpenChange: () => {}, accruedInterest: 0, remainingDue: 1000, onSubmit }
    // The dialog seeds its fields on the closed -> open transition.
    const view = render(<PeerLoanRepaymentDialog open={false} {...props} />)
    view.rerender(<PeerLoanRepaymentDialog open {...props} />)

    fireEvent.change(screen.getByLabelText('peerLoan.fields.amount'), { target: { value: '100' } })
    fireEvent.click(screen.getByText('common.save'))

    await vi.waitFor(() => expect(onSubmit).toHaveBeenCalledOnce())
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ paidOn: expectedDate }))
  })
})
