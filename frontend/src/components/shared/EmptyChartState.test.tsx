import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import { EmptyChartState } from './EmptyChartState'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}))

describe('EmptyChartState', () => {
  it('renders description at full muted-foreground contrast without alpha dimming', () => {
    render(<EmptyChartState title="No data" description="Check back after the next sync" />)

    const description = screen.getByText('Check back after the next sync')
    expect(description.className).toContain('text-muted-foreground')
    expect(description.className).not.toMatch(/text-muted-foreground\/\d+/)
  })
})
