import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { ProjectionSection } from './ProjectionSection'
import type { Projection, ProjectionScenario } from '@/types/api'

function renderProjection() {
  return render(
    <MemoryRouter>
      <ProjectionSection />
    </MemoryRouter>,
  )
}

const useProjection = vi.fn()
vi.mock('@/features/analysis/hooks', () => ({
  useProjection: (years: number) => useProjection(years),
  // Stubbed identity: the chart is mocked out below, so only the hook's presence matters here.
  useProjectionDateLabel: () => (date: string) => ({ date, age: null }),
}))

const goalsData = vi.fn<() => unknown[]>(() => [])
vi.mock('@/features/goals/hooks', () => ({
  useGoals: () => ({ data: goalsData() }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && typeof opts === 'object' ? `${key}:${Object.values(opts).join(',')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

// Recharts measures its container, which jsdom reports as 0x0; the chart body is not what these
// assertions are about.
vi.mock('@/components/ui/chart', () => ({
  ChartContainer: ({ children }: { children: React.ReactNode }) => <div data-slot="chart">{children}</div>,
  ChartTooltip: () => null,
  ChartTooltipContent: () => null,
}))

/** Two yearly points per scenario, each ending at its own value; contributions are shared. */
function scenario(key: ProjectionScenario['key'], annualPercent: number, final: number): ProjectionScenario {
  return {
    key,
    annualPercent,
    riskyDelta: 0,
    points: [
      { date: '2026-12-31', valueEur: 96400, contributedEur: 96400 },
      { date: '2046-12-31', valueEur: final, contributedEur: 168400 },
    ],
  }
}

function projection(overrides: Partial<Projection> = {}): Projection {
  return {
    baseValueEur: 96400,
    monthlyInflowEur: 300,
    years: 20,
    allocation: [],
    // Blended rates, not headline assumptions: what a scenario works out to depends on where the
    // money sits, so the payload carries the number and the client never restates it.
    scenarios: [
      scenario('PESSIMISTIC', 4.4, 342078.4),
      scenario('CAUTIOUS', 5.6, 417211),
      scenario('REFERENCE', 6.4, 475633.28),
      scenario('OPTIMISTIC', 8.2, 640933.1),
    ],
    ...overrides,
  }
}

describe('ProjectionSection', () => {
  beforeEach(() => {
    useProjection.mockReturnValue({ data: projection() })
    goalsData.mockReturnValue([])
  })

  it('opens on the reference amount at the horizon, to the thousand', () => {
    renderProjection()

    // "About 475 633 euros" would claim a precision the assumed rate cannot have.
    expect(screen.getByText(/^analysis\.projection\.conclusion:20,476\s000\s\u20ac$/)).toBeInTheDocument()
  })

  it('gives the reference rate, what was paid in, and the range from the lowest to the highest scenario', () => {
    renderProjection()

    // The paid-in total is known to the euro and keeps it; the two bounds are projections.
    expect(
      screen.getByText(/^analysis\.projection\.reference:6\.4%,168\s400\s\u20ac,342\s000\s\u20ac,641\s000\s\u20ac$/),
    ).toBeInTheDocument()
  })

  it('says what it projects from, and why that is not the net worth', () => {
    renderProjection()

    expect(screen.getByText(/^analysis\.projection\.basis:96\s400\s\u20ac,300\s\u20ac/)).toBeInTheDocument()
    expect(screen.getByText('analysis.projection.scope')).toBeInTheDocument()
  })

  it('lists every scenario with the rate the backend sent, on demand', () => {
    renderProjection()

    fireEvent.click(screen.getByText('analysis.projection.howTitle'))

    // The rates are never restated client-side: a label that disagrees with the curve behind it
    // is worse than no label. Payload order, not alphabetical.
    const names = ['PESSIMISTIC', 'CAUTIOUS', 'REFERENCE', 'OPTIMISTIC'].map((key) =>
      screen.getByText(`analysis.projection.scenarios.${key}`),
    )
    expect(names).toHaveLength(4)
    expect(screen.getByText(/^analysis\.projection\.scenarioValue:342\s000\s\u20ac,4\.4%$/)).toBeInTheDocument()
    expect(screen.getByText(/^analysis\.projection\.scenarioValue:417\s000\s\u20ac,5\.6%$/)).toBeInTheDocument()
    expect(screen.getByText(/^analysis\.projection\.scenarioValue:641\s000\s\u20ac,8\.2%$/)).toBeInTheDocument()
  })

  it('names one reference curve and one range, not four lines to tell apart', () => {
    renderProjection()

    // The reference's rate is in the sentence above; the legend names the curve alone, so the
    // rate is not read twice over the chart. The range's rates are said only here.
    const legend = screen.getByText('analysis.projection.series.reference').closest('ul')!
    expect(within(legend).queryByText(/6\.4%/)).not.toBeInTheDocument()
    expect(screen.getByText('analysis.projection.rangeLegend:4.4%,8.2%')).toBeInTheDocument()
    expect(screen.getByText('analysis.projection.contributed')).toBeInTheDocument()
    // No per-scenario switches any more: the range replaced the need to hide three curves to
    // compare two.
    expect(screen.queryByRole('button', { pressed: true })).not.toBeInTheDocument()
  })

  it('asks for a plan rather than drawing a flat line at zero', () => {
    useProjection.mockReturnValue({
      data: projection({ baseValueEur: 0, monthlyInflowEur: 0, detectedMonthlyInflowEur: null }),
    })
    renderProjection()

    expect(screen.getByText(/analysis\.projection\.nothingToProject/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'analysis.projection.createRecurringLink' })).toHaveAttribute(
      'href',
      '/goals?create=recurring',
    )
    expect(screen.queryByText(/analysis\.projection\.conclusion/)).not.toBeInTheDocument()
  })

  it('still projects a portfolio with no recurring plan, and says so', () => {
    useProjection.mockReturnValue({ data: projection({ monthlyInflowEur: 0 }) })
    renderProjection()

    expect(screen.queryByText(/analysis\.projection\.nothingToProject/)).not.toBeInTheDocument()
    expect(screen.getByText(/^analysis\.projection\.basisNoMonthly:96\s400\s\u20ac/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'analysis.projection.createRecurringLink' })).toHaveAttribute(
      'href',
      '/goals?create=recurring',
    )
  })

  it('offers the three horizons and defaults to twenty years', () => {
    renderProjection()

    expect(screen.getByRole('radio', { name: 'analysis.projection.years:20' })).toBeChecked()
    expect(screen.getByRole('radio', { name: 'analysis.projection.years:10' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'analysis.projection.years:30' })).toBeInTheDocument()
    expect(useProjection).toHaveBeenCalledWith(20)

    fireEvent.click(screen.getByRole('radio', { name: 'analysis.projection.years:30' }))
    expect(useProjection).toHaveBeenLastCalledWith(30)
  })

  it('switches to the mix and shows where each tier lands against its target', () => {
    useProjection.mockReturnValue({
      data: projection({
        allocation: [
          {
            date: '2026-12-31',
            tiers: [
              { tier: 'REAL_ESTATE', valueEur: 189351, percent: 79.2, targetPercent: 75 },
              { tier: 'EQUITY', valueEur: 42159, percent: 17.6, targetPercent: 18 },
              { tier: 'CRYPTO', valueEur: 7667, percent: 3.2, targetPercent: 5 },
              { tier: 'ALTERNATIVE', valueEur: 0, percent: 0, targetPercent: 2 },
              { tier: 'SAFETY_NET', valueEur: 16101, percent: 0, targetPercent: null },
            ],
          },
          {
            date: '2036-12-31',
            tiers: [
              { tier: 'REAL_ESTATE', valueEur: 189351, percent: 57.0, targetPercent: 75 },
              { tier: 'EQUITY', valueEur: 140000, percent: 37.0, targetPercent: 18 },
              { tier: 'CRYPTO', valueEur: 18000, percent: 5.0, targetPercent: 5 },
              { tier: 'ALTERNATIVE', valueEur: 0, percent: 0, targetPercent: null },
              { tier: 'SAFETY_NET', valueEur: 16101, percent: 1.0, targetPercent: null },
            ],
          },
        ],
      }),
    })
    renderProjection()

    fireEvent.click(screen.getByRole('radio', { name: 'analysis.projection.views.allocation' }))

    // The answer the wealth curve could not give: property drifts away from its target while
    // alternatives, which no plan funds, stay at zero however long the horizon.
    expect(screen.getByText('79.2%')).toBeInTheDocument()
    expect(screen.getByText('57.0%')).toBeInTheDocument()
    // A projected amount is rounded like every other one on the tab.
    expect(screen.getByText(/^189\s000\s\u20ac$/)).toBeInTheDocument()
    // The cushion is measured in euros against an absolute target, so it has no share to compare;
    // a tier without a target says so in words rather than with a dash.
    expect(screen.getByText('analysis.projection.targetInEuros')).toBeInTheDocument()
    expect(screen.getByText('analysis.projection.noTarget')).toBeInTheDocument()
  })

  it('renders the mix when the API omits a null target, as it actually does', () => {
    // The regression. The backend declares targetPercent nullable for the cushion, but the API
    // omits null fields: a null is not sent as null -- it is not sent at all. Every fixture here
    // wrote `targetPercent: null`, describing the DTO rather than the response, so `=== null`
    // passed in tests and threw in the browser.
    useProjection.mockReturnValue({
      data: projection({
        allocation: [
          {
            date: '2026-12-31',
            tiers: [
              { tier: 'EQUITY', valueEur: 42159, percent: 72.4, targetPercent: 18 },
              // No targetPercent key at all, exactly as the API sends it.
              { tier: 'SAFETY_NET', valueEur: 16101, percent: 27.6 },
            ],
          },
          {
            date: '2036-12-31',
            tiers: [
              { tier: 'EQUITY', valueEur: 140000, percent: 89.7, targetPercent: 18 },
              { tier: 'SAFETY_NET', valueEur: 16101, percent: 10.3 },
            ],
          },
        ] as never,
      }),
    })
    renderProjection()

    fireEvent.click(screen.getByRole('radio', { name: 'analysis.projection.views.allocation' }))

    expect(screen.getByText('89.7%')).toBeInTheDocument()
    expect(screen.getByText('analysis.projection.targetInEuros')).toBeInTheDocument()
  })

  it('applies a custom annual rate as it is typed, refuses one it cannot read, and drops it when emptied', () => {
    renderProjection()

    const input = screen.getByRole('textbox', { name: /analysis\.projection\.customRateLabel/ })
    expect(screen.getByText('analysis.projection.customRateHint')).toBeInTheDocument()

    fireEvent.change(input, { target: { value: '12,5' } })
    expect(screen.getByText('analysis.projection.series.custom')).toBeInTheDocument()
    expect(screen.getByText(/^analysis\.projection\.customRateResult:20,/)).toBeInTheDocument()
    expect(screen.queryByText('analysis.projection.customRateHint')).not.toBeInTheDocument()

    fireEvent.change(input, { target: { value: '150' } })
    expect(screen.getByText('analysis.projection.customRateInvalid')).toBeInTheDocument()
    expect(screen.queryByText('analysis.projection.series.custom')).not.toBeInTheDocument()
    // The field's own message says what is wrong; the hint beside it would say something else.
    expect(screen.queryByText('analysis.projection.customRateHint')).not.toBeInTheDocument()

    fireEvent.change(input, { target: { value: '' } })
    expect(screen.queryByText('analysis.projection.series.custom')).not.toBeInTheDocument()
    expect(screen.getByText('analysis.projection.customRateHint')).toBeInTheDocument()
  })

  it('offers no plan and no suggestion once recurring goals feed the projection', () => {
    useProjection.mockReturnValue({
      data: projection({
        monthlyInflowEur: 300,
        detectedMonthlyInflowEur: 200,
        detectedInflowActiveMonths: 3,
        detectedInflowAccountId: 2,
      }),
    })
    renderProjection()

    expect(screen.queryByRole('link', { name: 'analysis.projection.createRecurringLink' })).not.toBeInTheDocument()
    expect(screen.queryByText(/analysis\.projection\.detected/)).not.toBeInTheDocument()
  })

  it('suggests the detected amount with a prefilled plan, and no second empty one, at 0 EUR a month', () => {
    useProjection.mockReturnValue({
      data: projection({
        monthlyInflowEur: 0,
        detectedMonthlyInflowEur: 200,
        detectedInflowActiveMonths: 2,
        detectedInflowAccountId: 2,
      }),
    })
    renderProjection()

    expect(screen.getByText(/^analysis\.projection\.detected:200\s\u20ac$/)).toBeInTheDocument()
    const links = screen.getAllByRole('link', { name: 'analysis.projection.createRecurringLink' })
    expect(links).toHaveLength(1)
    expect(links[0]).toHaveAttribute('href', '/goals?create=recurring&amount=200&accountId=2')
  })

  it('also suggests the detected amount when existing recurring goals are significantly lower', () => {
    useProjection.mockReturnValue({
      data: projection({
        monthlyInflowEur: 100,
        detectedMonthlyInflowEur: 300,
        detectedInflowActiveMonths: 4,
        detectedInflowAccountId: 5,
      }),
    })
    renderProjection()

    expect(screen.getByRole('link', { name: 'analysis.projection.createRecurringLink' })).toHaveAttribute(
      'href',
      '/goals?create=recurring&amount=300&accountId=5',
    )
  })

  it('displays the member-weighted detected amount while prefilling the unweighted account amount', () => {
    useProjection.mockReturnValue({
      data: projection({
        monthlyInflowEur: 0,
        detectedMonthlyInflowEur: 200,
        detectedInflowPrefillAmountEur: 400,
        detectedInflowActiveMonths: 3,
        detectedInflowAccountId: 2,
      }),
    })
    renderProjection()

    expect(screen.getByText(/^analysis\.projection\.detected:200\s\u20ac$/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'analysis.projection.createRecurringLink' })).toHaveAttribute(
      'href',
      '/goals?create=recurring&amount=400&accountId=2',
    )
  })

  // A plan whose end date has passed pays nothing, so the projection shows 0 \u20ac a month. Before,
  // it then offered to create a plan, and the member made a second one for the same money.
  it('points at an ended plan instead of offering to create another one', () => {
    useProjection.mockReturnValue({
      data: projection({ monthlyInflowEur: 0, detectedMonthlyInflowEur: null }),
    })
    goalsData.mockReturnValue([
      {
        id: 7,
        name: 'PEA',
        type: 'RECURRING_INVESTMENT',
        startDate: '2019-11-29',
        endDate: '2019-11-30',
      },
    ])

    renderProjection()

    expect(screen.getByText(/analysis\.projection\.planEnded:PEA/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'analysis.projection.editPlanLink' })).toHaveAttribute(
      'href',
      '/goals?edit=7',
    )
    expect(screen.queryByRole('link', { name: 'analysis.projection.createRecurringLink' })).not.toBeInTheDocument()
  })
})
