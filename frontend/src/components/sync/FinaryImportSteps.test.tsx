import '@testing-library/jest-dom/vitest'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, render, screen } from '@testing-library/react'
import { useAppStore } from '@/stores/app-store'
import { FinaryMappingStep } from './FinaryImportSteps'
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
  it('formats existing account balance in its native currency and masks it under privacy mode', () => {
    const { rerender } = render(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="page"
      />,
    )

    const trigger = screen.getByRole('combobox')
    expect(trigger).toHaveTextContent(/Dollar Account \(CHECKING\) — \$1,200\.00/)
    expect(trigger.textContent).not.toContain('\u20ac')

    act(() => {
      useAppStore.getState().setHideAmounts(true)
    })
    rerender(
      <FinaryMappingStep
        preview={preview}
        mappings={mappings}
        loading={false}
        hasSkipAll={false}
        onBack={() => {}}
        onImport={() => {}}
        onActionChange={() => {}}
        onTargetChange={() => {}}
        onNewAccountField={() => {}}
        variant="page"
      />,
    )

    const maskedTrigger = screen.getByRole('combobox')
    expect(maskedTrigger).toHaveTextContent('Dollar Account (CHECKING) — $*****')
    expect(maskedTrigger.textContent).not.toContain('1,200')
  })
})
