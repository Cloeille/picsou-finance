import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

const trackFeature = vi.hoisted(() => vi.fn())
vi.mock('@/lib/telemetry', () => ({ trackFeature }))
vi.mock('./OverviewTab', () => ({ OverviewTab: () => <div>Budget overview</div> }))
vi.mock('./SpendingSection', () => ({ SpendingSection: () => <div>Month spending</div> }))

const { BudgetOverviewPage } = await import('./BudgetOverviewPage')

describe('BudgetOverviewPage telemetry', () => {
  it('tracks one payload-free view event per mount', () => {
    const view = render(<BudgetOverviewPage />)
    view.rerender(<BudgetOverviewPage />)

    expect(trackFeature).toHaveBeenCalledTimes(1)
    expect(trackFeature).toHaveBeenCalledWith('budget_viewed')
    expect(JSON.stringify(trackFeature.mock.calls)).toBe(JSON.stringify([['budget_viewed']]))
  })
})

describe('BudgetOverviewPage layout', () => {
  it('puts the month spending under the recap, where the net card scrolls to', () => {
    render(<BudgetOverviewPage />)

    const recap = screen.getByText('Budget overview')
    const spending = screen.getByText('Month spending')
    expect(recap.compareDocumentPosition(spending) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(spending.closest('#budget-spending')).not.toBeNull()
  })
})
