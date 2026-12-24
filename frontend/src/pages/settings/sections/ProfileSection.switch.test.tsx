import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import type { MemberProfile } from '@/types/api'

const profileApi = vi.hoisted(() => ({ get: vi.fn(), save: vi.fn() }))
vi.mock('@/features/profile/api', () => ({ profileApi }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'fr', language: 'fr' } }),
}))
// jsdom lacks matchMedia, which DateInput probes for the touch/native date picker.
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false, media: query, onchange: null,
  addEventListener: () => {}, removeEventListener: () => {},
  addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
}))

const { ProfileSection } = await import('./ProfileSection')
const { readAsNewProfile } = await import('@/features/family/profile-switch')

const profile = (annualGrossIncome: number, marginalTaxRate: number) => ({
  birthDate: null, age: null, marginalTaxRate, householdStatus: null, taxHouseholdParts: null, dependents: null,
  annualGrossIncome, monthlyNetBeforeTax: null, withholdingTaxRate: null, monthlyNetIncome: null,
  monthlySavingsCapacity: null, targetRetirementAge: null, riskProfile: null,
}) as MemberProfile

const income = () => screen.queryByLabelText('settings.profile.annualGrossIncome')

it("never lets one member's income and tax rate be saved for the next", async () => {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  profileApi.get.mockResolvedValueOnce(profile(48000, 30))
  render(<QueryClientProvider client={queryClient}><ProfileSection /></QueryClientProvider>)
  await waitFor(() => expect(income()).toHaveValue('48000'))
  fireEvent.change(income()!, { target: { value: '50000' } })

  let answer: (next: MemberProfile) => void = () => {}
  profileApi.get.mockReturnValueOnce(new Promise((resolve) => { answer = resolve }))
  act(() => readAsNewProfile(queryClient))
  // Nothing to save until the next member's own situation is there.
  await waitFor(() => expect(income()).not.toBeInTheDocument())
  expect(screen.queryByRole('button', { name: 'common.save' })).not.toBeInTheDocument()

  await act(async () => answer(profile(21000, 11)))
  await waitFor(() => expect(income()).toHaveValue('21000'))
  expect(screen.getByLabelText('settings.profile.marginalTaxRate')).toHaveValue('11')
  expect(profileApi.save).not.toHaveBeenCalled()
})
