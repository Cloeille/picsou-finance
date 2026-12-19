import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { AddScpiModal } from './AddScpiModal'
import { escapeRegExp } from '@/test/escape-regexp'

const { createAccount, updatePosition, navigate } = vi.hoisted(() => ({
  createAccount: vi.fn(),
  updatePosition: vi.fn(),
  navigate: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => (opts?.max != null ? `${key}:${opts.max}` : key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('react-router', () => ({
  useNavigate: () => navigate,
}))

vi.mock('@/features/accounts/hooks', () => ({
  useCreateAccount: () => ({ mutateAsync: createAccount, isPending: false }),
  useUpdateScpiPosition: () => ({ mutateAsync: updatePosition, isPending: false }),
  useScpiFunds: () => ({ data: [
    { provider: 'CORUM', fundCode: 'XL', label: 'CORUM XL', ignored: false, lastOutcome: 'AMBIGUOUS',
      lastSeenAt: null, lastSyncedAt: null, accountId: null, accountName: null },
    { provider: 'CORUM', fundCode: 'US', label: 'CORUM USA', ignored: true, lastOutcome: 'IGNORED',
      lastSeenAt: null, lastSyncedAt: null, accountId: null, accountName: null },
    { provider: 'SOFIDY', fundCode: 'DY', label: 'SOFIDYNAMIC', ignored: false, lastOutcome: 'UPDATED',
      lastSeenAt: null, lastSyncedAt: null, accountId: 5, accountName: 'SOFIDYNAMIC' },
  ] }),
}))

const field = (label: string) => screen.getByRole('textbox', { name: new RegExp(`^${escapeRegExp(label)}`) })
const save = () => screen.getByRole('button', { name: 'scpi.save' })

function fillRequired() {
  fireEvent.change(field('scpi.name'), { target: { value: 'Example SCPI' } })
  fireEvent.change(field('scpi.shareCount'), { target: { value: '10' } })
}

beforeEach(() => {
  createAccount.mockReset().mockResolvedValue({ id: 9 })
  updatePosition.mockReset().mockResolvedValue({})
  navigate.mockReset()
})

describe('AddScpiModal', () => {
  it('asks for the two prices and never for an address', () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)

    expect(field('scpi.shareCount')).toBeInTheDocument()
    expect(field('scpi.withdrawalPrice')).toBeInTheDocument()
    expect(field('scpi.subscriptionPrice')).toBeInTheDocument()
    expect(screen.queryByLabelText(/address/i)).toBeNull()
  })

  it('offers only unlinked funds a sync has seen, and fills the name and code from one', async () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)
    const picker = () => screen.getByRole('combobox', { name: /scpi\.seenFund/ })

    const list = await openSelector(picker)
    const offered = within(list).getAllByRole('option').map((option) => option.textContent ?? '')
    expect(offered.some((text) => /SOFIDYNAMIC/.test(text))).toBe(false)
    expect(offered.some((text) => /CORUM USA.*scpi\.seenFundIgnored/.test(text))).toBe(true)
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })

    await chooseSelectorOption(picker, /^CORUM XL/)
    expect(field('scpi.name')).toHaveValue('CORUM XL')
    expect(field('scpi.managementCompany')).toHaveValue('CORUM')
    // The advanced section opens on the code it filled, so the link is in sight.
    expect(field('scpi.corumFundCode')).toHaveValue('XL')
    expect(screen.queryByLabelText(/surface/i)).toBeNull()
  })

  it('marks the missing name and share count instead of saving', async () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)

    fireEvent.click(save())

    expect(await screen.findByText('accounts.form.nameRequired')).toBeInTheDocument()
    expect(screen.getByText('scpi.validation.shareCount')).toBeInTheDocument()
    expect(field('scpi.name')).toHaveAttribute('aria-invalid', 'true')
    expect(createAccount).not.toHaveBeenCalled()
  })

  it('marks the missing frequency when only the distribution amount is set', async () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)
    fillRequired()
    fireEvent.change(field('scpi.annualDistribution'), { target: { value: '12,5' } })

    fireEvent.click(save())

    expect(await screen.findByText('scpi.validation.frequencyRequired')).toBeInTheDocument()
    expect(createAccount).not.toHaveBeenCalled()
    expect(updatePosition).not.toHaveBeenCalled()
  })

  it('marks an ISIN that is not 12 characters long', async () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)
    fillRequired()
    fireEvent.change(field('scpi.isin'), { target: { value: 'fr00123' } })

    expect(field('scpi.isin')).toHaveValue('FR00123')
    fireEvent.click(save())

    expect(await screen.findByText('scpi.validation.isin')).toBeInTheDocument()
    expect(createAccount).not.toHaveBeenCalled()
  })

  it('sends a decimal-comma distribution and its frequency with the position, then opens the account', async () => {
    render(<AddScpiModal open onOpenChange={() => {}} />)
    fillRequired()
    fireEvent.change(field('scpi.annualDistribution'), { target: { value: '12,5' } })
    await chooseSelectorOption(() => screen.getByRole('combobox', { name: /scpi\.distributionFrequency/ }), /scpi\.frequencyQuarterly/)

    fireEvent.click(save())

    await waitFor(() => expect(updatePosition).toHaveBeenCalledWith({
      id: 9,
      data: expect.objectContaining({
        shareCount: 10,
        annualDistributionPerShareEur: 12.5,
        distributionFrequency: 'QUARTERLY',
        corumFundCode: null,
      }),
    }))
    expect(createAccount).toHaveBeenCalledWith(expect.objectContaining({ name: 'Example SCPI', type: 'SCPI' }))
    expect(navigate).toHaveBeenCalledWith('/accounts/9')
  })

  it('says a refused position in the dialog, and a retry completes the same account', async () => {
    updatePosition
      .mockRejectedValueOnce({ response: { status: 400, data: { message: 'Share count refused.' } } })
      .mockResolvedValueOnce({})
    render(<AddScpiModal open onOpenChange={() => {}} />)
    fillRequired()

    fireEvent.click(save())
    expect((await screen.findByText('Share count refused.')).closest('[role="alert"]')).not.toBeNull()

    fireEvent.click(save())
    await waitFor(() => expect(updatePosition).toHaveBeenCalledTimes(2))
    // The account the first try created is completed, not created a second time.
    expect(createAccount).toHaveBeenCalledTimes(1)
    expect(updatePosition.mock.calls[1][0].id).toBe(9)
  })
})
