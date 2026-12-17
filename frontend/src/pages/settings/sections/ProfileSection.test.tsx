import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { MemberProfile } from '@/types/api'

const state = vi.hoisted(() => ({ profile: null as unknown, mutate: vi.fn(), saveError: null as Error | null }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/features/profile/hooks', () => ({
  useMemberProfile: () => ({ data: state.profile, isLoading: false }),
  useSaveMemberProfile: () => ({ mutate: state.mutate, isPending: false, error: state.saveError }),
}))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value}</span>,
}))

// jsdom lacks matchMedia, which DateInput probes for the touch/native date picker.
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

const { ProfileSection } = await import('./ProfileSection')

const filled: MemberProfile = {
  birthDate: '1990-05-14',
  age: 36,
  marginalTaxRate: 30,
  householdStatus: 'COUPLE',
  taxHouseholdParts: 2.5,
  dependents: 0,
  annualGrossIncome: 48000,
  monthlyNetBeforeTax: 2750.5,
  withholdingTaxRate: 7.3,
  monthlyNetIncome: 2549.71,
  monthlySavingsCapacity: 500,
  targetRetirementAge: 64,
  riskProfile: 'BALANCED',
} as MemberProfile

const empty = Object.fromEntries(Object.keys(filled).map((key) => [key, null])) as unknown as MemberProfile

afterEach(() => {
  document.documentElement.lang = ''
  state.mutate.mockReset()
})

function renderIn(lang: string, profile: MemberProfile) {
  document.documentElement.lang = lang
  state.profile = profile
  render(<ProfileSection />)
}

const save = () => screen.getByRole('button', { name: 'common.save' })

function saved() {
  fireEvent.click(save())
  expect(state.mutate).toHaveBeenCalledTimes(1)
  return state.mutate.mock.calls[0][0]
}

// The fields seed in the member's notation ("2,5" in French) and must parse back to the same
// number: a seed of "2,5" read as 25, or "2.750,5" read as NaN, would silently rewrite the profile.
describe.each([
  ['fr', '2,5', '2750,5', '7,3'],
  ['de', '2,5', '2750,5', '7,3'],
  ['es', '2,5', '2750,5', '7,3'],
  ['en', '2.5', '2750.5', '7.3'],
])('ProfileSection in %s', (lang, parts, net, withholding) => {
  it('seeds the amounts in the locale notation, ungrouped', () => {
    renderIn(lang, filled)

    expect(screen.getByLabelText('settings.profile.taxHouseholdParts')).toHaveValue(parts)
    expect(screen.getByLabelText('settings.profile.marginalTaxRate')).toHaveValue('30')
    expect(screen.getByLabelText('settings.profile.monthlyNetBeforeTax')).toHaveValue(net)
    expect(screen.getByLabelText('settings.profile.withholdingTaxRate')).toHaveValue(withholding)
    expect(screen.getByLabelText('settings.profile.annualGrossIncome')).toHaveValue('48000')
    expect(screen.getByLabelText('settings.profile.savingsCapacity')).toHaveValue('500')
  })

  it('allows entering any country-neutral marginal tax rate manually', () => {
    renderIn(lang, empty)
    const rateInput = screen.getByLabelText('settings.profile.marginalTaxRate')
    fireEvent.change(rateInput, { target: { value: lang === 'en' ? '24.5' : '24,5' } })
    expect(saved()).toEqual(expect.objectContaining({ marginalTaxRate: 24.5 }))
  })

  // Read back as numbers, the seed is the stored profile again: nothing to save, so the button
  // sleeps. A seed misread ("2,5" as 25) would wake it and rewrite the profile on the next save.
  it('reads its own seed back unchanged, with nothing to save', () => {
    renderIn(lang, filled)
    expect(save()).toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(save())
    expect(state.mutate).not.toHaveBeenCalled()
  })

  it('saves a change with every other figure as it was', () => {
    renderIn(lang, filled)
    fireEvent.change(screen.getByLabelText('settings.profile.dependents'), { target: { value: '1' } })
    expect(saved()).toEqual({
      birthDate: '1990-05-14',
      marginalTaxRate: 30,
      householdStatus: 'COUPLE',
      taxHouseholdParts: 2.5,
      dependents: 1,
      annualGrossIncome: 48000,
      monthlyNetBeforeTax: 2750.5,
      withholdingTaxRate: 7.3,
      monthlySavingsCapacity: 500,
      targetRetirementAge: 64,
      riskProfile: 'BALANCED',
    })
  })

  it('saves unstated fields as null, not zero', () => {
    renderIn(lang, empty)
    fireEvent.change(screen.getByLabelText('settings.profile.savingsCapacity'), { target: { value: '500' } })
    expect(saved()).toEqual({
      birthDate: null,
      marginalTaxRate: null,
      householdStatus: null,
      taxHouseholdParts: null,
      dependents: null,
      annualGrossIncome: null,
      monthlyNetBeforeTax: null,
      withholdingTaxRate: null,
      monthlySavingsCapacity: 500,
      targetRetirementAge: null,
      riskProfile: null,
    })
  })
})

describe('ProfileSection when a save fails', () => {
  it('says so under the form and keeps what was typed', () => {
    state.saveError = new Error('Le serveur ne répond pas')
    renderIn('fr', empty)
    fireEvent.change(screen.getByLabelText('settings.profile.dependents'), { target: { value: '2' } })
    // Astryx fields keep live regions of their own: the message is found by its text, in an alert.
    expect(screen.getByText('Le serveur ne répond pas').closest('[role="alert"]')).not.toBeNull()
    expect(screen.getByLabelText('settings.profile.dependents')).toHaveValue('2')
    state.saveError = null
  })
})
