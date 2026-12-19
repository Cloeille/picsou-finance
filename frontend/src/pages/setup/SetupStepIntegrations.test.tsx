import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { SetupStepIntegrations } from './SetupStepIntegrations'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      // Plurals as i18next picks them in English: `_one` for one, `_other` for the rest.
      const count = typeof opts?.count === 'number' ? opts.count : undefined
      const lookup = (k: string) =>
        k.split('.').reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const value = (count !== undefined && lookup(`${key}_${count === 1 ? 'one' : 'other'}`)) || lookup(key)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
  }),
}))

const cards = en.setup.integrations.cards

function renderStep() {
  render(
    <MemoryRouter initialEntries={['/setup/integrations']}>
      <Routes>
        <Route path="/setup/integrations" element={<SetupStepIntegrations />} />
        <Route path="/setup/integrations/:key" element={<p>sub-step</p>} />
        <Route path="/setup/done" element={<p>done step</p>} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('SetupStepIntegrations', () => {
  beforeEach(() => useSetupFlowStore.getState().reset())

  it('offers to skip while nothing is ticked, and goes to the last step', () => {
    renderStep()

    fireEvent.click(screen.getByRole('button', { name: en.setup.integrations.skipAll }))

    expect(screen.getByText('done step')).toBeInTheDocument()
  })

  it('ticks a service from its card and says how many are ticked', () => {
    renderStep()

    fireEvent.click(screen.getByRole('checkbox', { name: cards.revolut.title }))

    expect(screen.getByRole('checkbox', { name: cards.revolut.title })).toBeChecked()
    expect(screen.getByText('1 service ticked. Picsou then walks you through connecting it.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: en.setup.integrations.continue })).toBeInTheDocument()
  })

  it('narrows the list to a kind of service, then to a search', () => {
    renderStep()

    fireEvent.click(screen.getByRole('tab', { name: en.setup.integrations.categories.brokerage }))
    expect(screen.getByRole('checkbox', { name: cards.traderepublic.title })).toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: cards.revolut.title })).not.toBeInTheDocument()

    fireEvent.change(screen.getByRole('searchbox', { name: en.setup.integrations.searchLabel }), {
      target: { value: 'nothing like this' },
    })
    expect(screen.getByText(en.setup.integrations.empty)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: en.setup.integrations.resetFilter }))
    expect(screen.getByRole('checkbox', { name: cards.revolut.title })).toBeInTheDocument()
  })
})
