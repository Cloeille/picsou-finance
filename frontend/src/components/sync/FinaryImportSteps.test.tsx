import '@testing-library/jest-dom/vitest'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { openSelector } from '@/test/astryx-selector'
import { useAppStore } from '@/stores/app-store'
import { accountTypeLabelKey } from '@/lib/constants'
import { FinaryMappingStep, FinaryResultStep } from './FinaryImportSteps'
import type { FinaryAccountMapping, FinaryPreviewResponse } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en' } }),
}))

const preview: FinaryPreviewResponse = {
  accounts: [
    {
      finaryId: 'fin-1',
      finaryCategory: 'checking',
      finaryName: 'USD Checking',
      finaryInstitution: 'Bank',
      suggestedType: 'CHECKING',
      nativeCurrency: 'USD',
      currentBalance: 1200,
      transactionCount: 3,
    },
  ],
  existingPicsouAccounts: [
    {
      id: 7,
      name: 'Dollar Account',
      type: 'CHECKING',
      provider: null,
      currency: 'USD',
      currentBalance: 1200,
      currentBalanceEur: 1100,
      lastSyncedAt: null,
      isManual: true,
      color: '#000000',
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-01-01',
      isOwner: true,
      hidden: false,
      listPosition: null,
      listCollapsed: false,
    },
  ],
  totalTransactionCount: 3,
  fileToken: 'tok',
}

const mappings: FinaryAccountMapping[] = [
  {
    finaryId: 'fin-1',
    finaryName: 'USD Checking',
    finaryCategory: 'checking',
    action: 'MAP_EXISTING',
    targetAccountId: 7,
  },
]

afterEach(() => {
  cleanup()
  useAppStore.getState().setHideAmounts(false)
})

describe('FinaryMappingStep existing account option formatting', () => {
  it('formats existing account balance in its native currency and masks it under privacy mode', async () => {
    const { rerender } = render(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        hasIncomplete={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="page"
      />,
    )

    const trigger = () => screen.getByRole('combobox', { name: /^sync\.finary\.target/ })
    expect(trigger()).toHaveTextContent('Dollar Account')
    const option = within(await openSelector(trigger)).getByRole('option', { name: /Dollar Account/ })
    expect(option).toHaveTextContent(/\$1,200\.00/)
    expect(option.textContent).not.toContain('\u20ac')
    fireEvent.keyDown(option, { key: 'Escape' })

    act(() => {
      useAppStore.getState().setHideAmounts(true)
    })
    rerender(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        hasIncomplete={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="page"
      />,
    )

    const maskedOption = within(await openSelector(trigger)).getByRole('option', { name: /Dollar Account/ })
    expect(maskedOption).toHaveTextContent(/\$\*{5}/)
    expect(maskedOption.textContent).not.toContain('1,200')
  })
})

describe('FinaryMappingStep account line', () => {
  it("names the kind of account in Picsou's words, not Finary's category code", () => {
    render(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        hasIncomplete={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="modal"
      />,
    )
    // What and where in two words; the count on a line of its own.
    expect(screen.getByText(`Bank · ${accountTypeLabelKey('CHECKING')}`)).toBeInTheDocument()
    expect(screen.getByText('sync.finary.operations')).toBeInTheDocument()
  })

  it('offers the three choices as one control named after the account', () => {
    render(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        hasIncomplete={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="modal"
      />,
    )
    expect(screen.getByRole('radio', { name: 'sync.finary.mapExisting' })).toBeChecked()
  })
})

describe('FinaryResultStep', () => {
  it('says the type of each imported account in words', () => {
    render(
      <FinaryResultStep
        variant="modal"
        onDone={() => {}}
        result={{
          accountsCreated: 1,
          accountsMapped: 0,
          accountsSkipped: 0,
          transactionsImported: 3,
          importedAccounts: [{ id: 1, name: 'USD Checking', type: 'CHECKING', currentBalance: 1200, color: '#000000' }],
        } as never}
      />,
    )
    expect(screen.getByText(accountTypeLabelKey('CHECKING'))).toBeInTheDocument()
    expect(screen.queryByText('CHECKING')).not.toBeInTheDocument()
  })
})

describe('FinaryMappingStep import button', () => {
  function renderStep(state: { hasSkipAll: boolean; hasIncomplete: boolean }) {
    render(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        {...state}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="page"
      />,
    )
    return screen.getByRole('button', { name: 'sync.finary.import' })
  }

  // Import is never greyed out: a press says what holds it back, and nothing is imported.
  it('waits for every match to name its account, and says so when pressed', () => {
    const button = renderStep({ hasSkipAll: false, hasIncomplete: true })
    expect(button).not.toHaveAttribute('aria-disabled')
    expect(screen.queryByText('sync.finary.incomplete')).not.toBeInTheDocument()
    fireEvent.click(button)
    expect(screen.getAllByText('sync.finary.incomplete').length).toBeGreaterThan(0)
  })

  it('says there is nothing to import when every account is skipped', () => {
    fireEvent.click(renderStep({ hasSkipAll: true, hasIncomplete: false }))
    expect(screen.getAllByText('sync.finary.nothingToImport').length).toBeGreaterThan(0)
  })

  it('offers Import, with no note, once every row is ready', () => {
    expect(renderStep({ hasSkipAll: false, hasIncomplete: false })).not.toHaveAttribute('aria-disabled', 'true')
    expect(screen.queryByText('sync.finary.incomplete')).not.toBeInTheDocument()
  })
})
