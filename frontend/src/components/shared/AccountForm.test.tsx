import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { ACCOUNT_TYPES } from '@/lib/constants'
import { StubImage } from '@/test/stubImage'
import type { Account } from '@/types/api'
import { AMOUNT_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'

const { institutionSearch } = vi.hoisted(() => ({
  institutionSearch: { current: { data: undefined as unknown } },
}))

vi.mock('@/features/sync/hooks', () => ({
  useSearchInstitutions: () => institutionSearch.current,
  useBankCountries: () => ({ data: ['FR'] }),
}))

vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => ({ data: { logoFetchEnabled: false } }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'fr', resolvedLanguage: 'fr' } }),
}))

vi.stubGlobal('ResizeObserver', class {
  observe() {}
  unobserve() {}
  disconnect() {}
})
Object.defineProperty(document, 'elementFromPoint', {
  configurable: true,
  value: vi.fn(() => document.body),
})
Object.defineProperty(window, 'matchMedia', {
  configurable: true,
  writable: true,
  value: vi.fn((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  })),
})

const { AccountForm } = await import('./AccountForm')
const { AccountCard } = await import('./AccountCard')

afterEach(() => {
  vi.restoreAllMocks()
})

// The selectors are Astryx ones, found by their label each time: the trigger names its list only
// once open.
const typeSelector = () => screen.getByRole('button', { name: /accounts\.accountType/ })
const currencySelector = () => screen.getByRole('button', { name: /common\.currency/ })
const chooseType = (type: (typeof ACCOUNT_TYPES)[number]['value']) =>
  chooseSelectorOption(typeSelector, ACCOUNT_TYPES.find((at) => at.value === type)!.labelKey)

const CREDIT_AGRICOLE = {
  id: 'Crédit Agricole::FR::personal',
  name: 'Crédit Agricole',
  bic: null,
  logoUrl: 'https://cdn.example/ca.png',
  country: 'FR',
  psuType: 'personal',
}

describe('AccountForm bank field', () => {
  /**
   * `provider` is written by BankPicker through setValue rather than being registered by the
   * input itself, so this is what proves the picked bank actually reaches the submitted
   * request — and that its catalog id rides along for the server-side logo lookup.
   */
  it('submits the picked bank and its institution id', async () => {
    institutionSearch.current = { data: [CREDIT_AGRICOLE] }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText('accounts.accountName'), {
      target: { value: 'Compte joint' },
    })
    fireEvent.change(screen.getByLabelText(/^accounts\.provider/), { target: { value: 'crédit a' } })
    fireEvent.click(screen.getByRole('button', { name: /Crédit Agricole/ }))
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      name: 'Compte joint',
      provider: 'Crédit Agricole',
      institutionId: 'Crédit Agricole::FR::personal',
    })
  })

  it('submits a hand-typed bank with no institution id', async () => {
    // Nothing picked from the catalog: the backend falls back to matching on the name alone.
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText('accounts.accountName'), {
      target: { value: 'Livret' },
    })
    fireEvent.change(screen.getByLabelText(/^accounts\.provider/), {
      target: { value: 'Ma banque locale' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      provider: 'Ma banque locale',
      institutionId: undefined,
    })
  })

  it('keeps investment and manual handoff choices but excludes debts for a synced wallet', async () => {
    institutionSearch.current = { data: undefined }
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={vi.fn()}
        defaultValues={{ name: 'Wallet', type: 'CRYPTO', isManual: false }}
        allowLiabilities={false}
      />,
    )
    const list = await openSelector(typeSelector)
    const labels = within(list).getAllByRole('option').map((option) => option.textContent)
    expect(labels).toContain('accountTypes.brokerage')
    expect(labels).toContain('accountTypes.peerLoan')
    expect(labels).not.toContain('accountTypes.loan')
    expect(labels).not.toContain('accountTypes.creditCard')
  })

  it('offers Livret A among the account types, under the savings books', async () => {
    institutionSearch.current = { data: undefined }
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={vi.fn()} />)

    const list = await openSelector(typeSelector)
    const savings = within(list).getByRole('group', { name: 'accounts.filters.SAVINGS' })
    expect(within(savings).getAllByRole('option').map((o) => o.textContent)).toContain('accountTypes.livretA')
  })

  it('submits an account in a Gulf currency (#718)', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    const offered = within(await openSelector(currencySelector))
      .getAllByRole('option')
      .map((o) => o.textContent?.slice(0, 3))
    expect(offered).toEqual(expect.arrayContaining(['AED', 'SAR', 'QAR', 'KWD', 'BHD', 'OMR']))
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Emirates NBD' } })
    await chooseSelectorOption(currencySelector, /^AED/)
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ name: 'Emirates NBD', currency: 'AED' })
  })

  it('asks for the amount owed on a credit card, like the remaining capital of a loan', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    await chooseType('CREDIT_CARD')
    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Card' } })
    fireEvent.change(screen.getByLabelText('accounts.currentDebt'), { target: { value: '800' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ type: 'CREDIT_CARD', currentBalance: 800 })
  })

  it('lets a member pick a French insurer for a manual assurance vie and renders it by name without a logo image (#798)', async () => {
    institutionSearch.current = { data: undefined }
    const originalImage = globalThis.Image
    vi.stubGlobal('Image', StubImage)
    try {
      const onSubmit = vi.fn()
      render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} defaultValues={{ isManual: true }} />)

      await chooseType('ASSURANCE_VIE')
      fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Contrat Avenir' } })

      const providerInput = screen.getByLabelText(/^accounts\.provider/)
      expect(providerInput).toHaveAttribute('placeholder', 'accounts.insurerPlaceholder')
      fireEvent.focus(providerInput)
      expect(screen.getByRole('list').querySelector('img')).not.toBeInTheDocument()
      fireEvent.click(screen.getByRole('button', { name: /CNP Assurances/ }))
      fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

      await waitFor(() => expect(onSubmit).toHaveBeenCalled())
      const submitted = onSubmit.mock.calls[0][0]
      expect(submitted).toMatchObject({
        name: 'Contrat Avenir',
        type: 'ASSURANCE_VIE',
        provider: 'CNP Assurances',
        institutionId: undefined,
        isManual: true,
      })

      const createdAccount: Account = {
        id: 99,
        name: submitted.name,
        type: submitted.type,
        provider: submitted.provider,
        currency: submitted.currency,
        currentBalance: 15000,
        currentBalanceEur: 15000,
        lastSyncedAt: null,
        isManual: true,
        color: submitted.color,
        ticker: null,
        logoUrl: null,
        logoKey: null,
        createdAt: '2026-01-01T00:00:00Z',
        hidden: false,
        listPosition: null,
        listCollapsed: false,
      }
      const { container, getByText } = render(<AccountCard account={createdAccount} />)
      expect(getByText('CNP Assurances')).toBeInTheDocument()
      expect(container.querySelector('img')).not.toBeInTheDocument()
      const dot = container.querySelector('[style*="background-color"]')
      expect(dot).toHaveStyle({ backgroundColor: createdAccount.color })
    } finally {
      vi.stubGlobal('Image', originalImage)
    }
  })

  it('explains the fixed bank and keeps it when switching back from the loan editor', async () => {
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        fixedProvider="CIC"
        defaultValues={{ name: 'Livret', type: 'SAVINGS', provider: 'CIC', currentBalance: 50, isManual: false }}
      />,
    )

    const bank = screen.getByLabelText(/^accounts\.provider/)
    expect(bank).toHaveAttribute('readonly')
    expect(bank).toHaveValue('CIC')
    expect(screen.getByText('accounts.providerFromSync')).toBeInTheDocument()

    // A loan has its own editable lender. Its value must not leak into the locked provider.
    await chooseType('LOAN')
    fireEvent.change(screen.getByLabelText(/^debt\.lenderName/), { target: { value: 'Other' } })
    await chooseType('SAVINGS')
    expect(screen.getByLabelText(/^accounts\.provider/)).toHaveValue('CIC')
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)
    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ provider: 'CIC', isManual: false })
  })

  it('allows correcting a synced bank label when the server leaves it editable', () => {
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={vi.fn()}
        defaultValues={{ name: 'Livret', type: 'SAVINGS', provider: 'Custom', isManual: false }}
      />,
    )
    const bank = screen.getByLabelText(/^accounts\.provider/)
    fireEvent.change(bank, { target: { value: 'CIC' } })
    expect(bank).toHaveValue('CIC')
    expect(screen.queryByText('accounts.providerFromSync')).not.toBeInTheDocument()
  })

  it('explains taking a synced Enable Banking cash account over by hand and submits it as manual (#560)', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        canTakeOver
        defaultValues={{ name: 'Livret A', type: 'SAVINGS', currentBalance: 1000, isManual: false }}
      />,
    )

    expect(screen.getByText('accounts.takeOverHint')).toBeInTheDocument()
    fireEvent.click(screen.getByLabelText('accounts.manual'))
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: true, type: 'SAVINGS' })
  })

  it('hides the manual toggle and take-over hint on synced accounts that cannot be taken over', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'Bourso Livret', type: 'SAVINGS', currentBalance: 1000, isManual: false }}
      />,
    )

    expect(screen.queryByLabelText('accounts.manual')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: false, type: 'SAVINGS' })
  })

  it('hides the manual toggle and take-over hint on synced investment accounts and drops a ticked flag if switched to PEA', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        canTakeOver
        defaultValues={{ name: 'Livret A', type: 'SAVINGS', currentBalance: 1000, isManual: false }}
      />,
    )

    fireEvent.click(screen.getByLabelText('accounts.manual'))
    await chooseType('PEA')

    expect(screen.queryByLabelText('accounts.manual')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: false, type: 'PEA' })
  })

  it('keeps a synced loan synced on edit instead of forcing isManual=true', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'Prêt immo', type: 'LOAN', currentBalance: 120000, isManual: false }}
      />,
    )

    expect(screen.queryByLabelText('accounts.manual')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: false, type: 'LOAN' })
  })

  it('keeps a synced real-estate account synced on edit instead of forcing isManual=true', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'Appartement', type: 'REAL_ESTATE', currentBalance: 250000, isManual: false }}
      />,
    )

    expect(screen.queryByLabelText('accounts.manual')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
    fireEvent.submit(screen.getByLabelText('accounts.accountName').closest('form')!)

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: false, type: 'REAL_ESTATE' })
  })

  it.each(['REAL_ESTATE', 'LOAN', 'SCPI', 'PEER_LOAN'] as const)(
    'does not force isManual=true when switching a synced account to %s',
    async (targetType) => {
      institutionSearch.current = { data: undefined }
      const onSubmit = vi.fn()
      render(
        <AccountForm
          open
          onOpenChange={vi.fn()}
          onSubmit={onSubmit}
          canTakeOver
          defaultValues={{ name: 'Livret A', type: 'SAVINGS', currentBalance: 1000, isManual: false }}
        />,
      )

      // Even if Manual was ticked before switching away from a cash-ledger type, switching to a
      // manual-only type hides the toggle and must submit isManual=false.
      fireEvent.click(screen.getByLabelText('accounts.manual'))
      await chooseType(targetType)

      expect(screen.queryByLabelText('accounts.manual')).not.toBeInTheDocument()
      expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
      const nameLabel = targetType === 'PEER_LOAN' ? 'accounts.beneficiary' : 'accounts.accountName'
      fireEvent.submit(screen.getByLabelText(nameLabel).closest('form')!)

      await waitFor(() => expect(onSubmit).toHaveBeenCalled())
      expect(onSubmit.mock.calls[0][0]).toMatchObject({ isManual: false, type: targetType })
    },
  )

  it('shows no take-over hint on a manual account', () => {
    institutionSearch.current = { data: undefined }
    render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={vi.fn()}
        defaultValues={{ name: 'Livret A', type: 'SAVINGS', isManual: true }}
      />,
    )
    expect(screen.queryByText('accounts.takeOverHint')).not.toBeInTheDocument()
  })

  it('preserves unsaved edits when defaultValues refreshes while open, and reloads fresh values on reopen', () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    const { rerender } = render(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'PEA', currentBalance: 1000 }}
      />,
    )

    const nameInput = screen.getByLabelText('accounts.accountName') as HTMLInputElement
    expect(nameInput.value).toBe('PEA')

    fireEvent.change(nameInput, { target: { value: 'PEA Renamed' } })
    expect(nameInput.value).toBe('PEA Renamed')

    // Simulate a background refetch producing a new defaultValues object while the modal is open.
    rerender(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'PEA', currentBalance: 1050 }}
      />,
    )
    expect((screen.getByLabelText('accounts.accountName') as HTMLInputElement).value).toBe('PEA Renamed')

    // Closing and reopening should mount fresh with the latest server values.
    rerender(
      <AccountForm
        open={false}
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'PEA Updated', currentBalance: 1050 }}
      />,
    )
    rerender(
      <AccountForm
        open
        onOpenChange={vi.fn()}
        onSubmit={onSubmit}
        defaultValues={{ name: 'PEA Updated', currentBalance: 1050 }}
      />,
    )
    expect((screen.getByLabelText('accounts.accountName') as HTMLInputElement).value).toBe('PEA Updated')
  })

  it('says on the balance field that a negative balance is refused, instead of silently blocking submit', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Compte courant' } })
    fireEvent.change(screen.getByLabelText('accounts.balance'), { target: { value: '-150,50' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect(await screen.findByText('accounts.form.amountInvalid')).toBeInTheDocument()
    expect(screen.getByLabelText('accounts.balance')).toHaveAttribute('aria-invalid', 'true')
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('keeps a saved balance masked while amounts are hidden, and saves it as stored', async () => {
    institutionSearch.current = { data: undefined }
    useAppStore.setState({ hideAmounts: true })
    const onSubmit = vi.fn()
    try {
      const { container } = render(
        <AccountForm
          open
          onOpenChange={vi.fn()}
          onSubmit={onSubmit}
          defaultValues={{ name: 'Livret', type: 'CHECKING', currentBalance: 8642.5, isManual: true }}
        />,
      )
      expect(screen.getByLabelText('accounts.balance')).toHaveValue(AMOUNT_MASK)
      expect(container.ownerDocument.body.innerHTML).not.toMatch(/8[\s\u00a0\u202f]?642/)

      fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
      await waitFor(() => expect(onSubmit).toHaveBeenCalled())
      expect(onSubmit.mock.calls[0][0]).toMatchObject({ currentBalance: 8642.5 })
    } finally {
      useAppStore.setState({ hideAmounts: false })
    }
  })

  it('reads a balance typed with a comma as a number', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Livret' } })
    fireEvent.change(screen.getByLabelText('accounts.balance'), { target: { value: '1 250,50' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalled())
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ currentBalance: 1250.5 })
  })

  it('asks for a name, and says when it is too long', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    expect(await screen.findByText('accounts.form.nameRequired')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'x'.repeat(101) } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    expect(await screen.findByText('accounts.form.nameTooLong')).toBeInTheDocument()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('refuses a loan rate above 100 % on its field', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    await chooseType('LOAN')
    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Prêt immo' } })
    fireEvent.change(screen.getByLabelText(/debt\.interestRate/), { target: { value: '120' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect(await screen.findByText('accounts.form.rateInvalid')).toBeInTheDocument()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it('shows the error the caller passes, in the form that stays open', () => {
    institutionSearch.current = { data: undefined }
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={vi.fn()} error="Refusé par le serveur" />)

    expect(screen.getByText('Refusé par le serveur').closest('[role="alert"]')).toBeInTheDocument()
    expect(screen.getByLabelText('accounts.accountName')).toBeInTheDocument()
  })

  it('submits boolean isManual=true for LOAN and REAL_ESTATE accounts without mutating the checkbox on type switch back', async () => {
    institutionSearch.current = { data: undefined }
    const onSubmit = vi.fn()
    render(<AccountForm open onOpenChange={vi.fn()} onSubmit={onSubmit} />)

    fireEvent.change(screen.getByLabelText('accounts.accountName'), { target: { value: 'Appartement' } })
    await chooseType('REAL_ESTATE')
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(onSubmit).toHaveBeenCalledTimes(1))
    expect(onSubmit.mock.calls[0][0]).toMatchObject({ type: 'REAL_ESTATE', isManual: true })
    expect(typeof onSubmit.mock.calls[0][0].isManual).toBe('boolean')

    // Switching back to CHECKING keeps the unchecked manual toggle intact.
    await chooseType('CHECKING')
    expect(screen.getByLabelText('accounts.manual')).not.toBeChecked()
  })
})
