import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import type { HistoryGap } from '@/types/api'
import { HistoryGapsNotice } from './HistoryGapsNotice'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) =>
      values ? `${key} ${Object.values(values).join(' | ')}` : key,
  }),
}))

let gaps: HistoryGap[] | undefined

vi.mock('@/features/accounts/hooks', () => ({
  useAccountHistoryGaps: () => ({ data: gaps }),
}))

vi.mock('@/components/shared/HoldingPriceAliasField', () => ({
  HoldingPriceAliasField: ({ ticker }: { ticker: string }) => <div data-testid="alias-field">{ticker}</div>,
}))

vi.mock('@/lib/utils', () => ({
  formatDate: (date: string) => `on ${date}`,
}))

describe('HistoryGapsNotice', () => {
  beforeEach(() => {
    gaps = undefined
  })

  it('shows nothing while loading or when every day is drawn', () => {
    const { container, rerender } = render(<HistoryGapsNotice accountId={3} canFollow />)
    expect(container).toBeEmptyDOMElement()
    gaps = []
    rerender(<HistoryGapsNotice accountId={3} canFollow />)
    expect(container).toBeEmptyDOMElement()
  })

  it('names every line and its period, says why, and offers a price to follow once per line', () => {
    gaps = [
      { ticker: 'GONE1', name: 'Gone One SA', from: '2025-09-01', to: '2025-10-14' },
      { ticker: 'GONE2', from: '2025-10-01', to: '2025-11-27' },
      { ticker: 'GONE1', name: 'Gone One SA', from: '2025-12-01', to: '2025-12-19' },
    ]
    render(<HistoryGapsNotice accountId={3} canFollow />)

    expect(screen.getByText('accounts.historyGaps.title')).toBeInTheDocument()
    expect(screen.getByText('accounts.historyGaps.description')).toBeInTheDocument()
    expect(
      screen.getByText('accounts.historyGaps.line Gone One SA (GONE1) | on 2025-09-01 | on 2025-10-14'),
    ).toBeInTheDocument()
    expect(screen.getByText('accounts.historyGaps.line GONE2 | on 2025-10-01 | on 2025-11-27')).toBeInTheDocument()
    expect(screen.getAllByRole('listitem')).toHaveLength(3)
    expect(screen.getAllByTestId('alias-field').map(field => field.textContent)).toEqual(['GONE1', 'GONE2'])
    // The fields share their labels: each group says which line it is for.
    expect(within(screen.getByRole('group', { name: 'Gone One SA (GONE1)' })).getByTestId('alias-field')).toHaveTextContent('GONE1')
    expect(within(screen.getByRole('group', { name: 'GONE2' })).getByTestId('alias-field')).toHaveTextContent('GONE2')
  })

  it('names the lines to a co-owner without offering a price to follow', () => {
    gaps = [{ ticker: 'GONE1', from: '2025-09-01', to: '2025-10-14' }]
    render(<HistoryGapsNotice accountId={3} canFollow={false} />)
    expect(screen.getByText('accounts.historyGaps.line GONE1 | on 2025-09-01 | on 2025-10-14')).toBeInTheDocument()
    expect(screen.queryByTestId('alias-field')).toBeNull()
    expect(screen.queryByText('accounts.historyGaps.help')).toBeNull()
  })

  it('keeps the field of a line settled during the visit, so a wrong price can still be changed', () => {
    gaps = [{ ticker: 'GONE1', name: 'Gone One SA', from: '2025-09-01', to: '2025-10-14' }]
    const { rerender } = render(<HistoryGapsNotice accountId={3} canFollow />)
    gaps = []
    rerender(<HistoryGapsNotice accountId={3} canFollow />)
    expect(screen.getByText('accounts.historyGaps.settled')).toBeInTheDocument()
    expect(screen.queryByRole('listitem')).toBeNull()
    expect(screen.getAllByTestId('alias-field').map(field => field.textContent)).toEqual(['GONE1'])
  })
})
