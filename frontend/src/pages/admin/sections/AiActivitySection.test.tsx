import '@testing-library/jest-dom/vitest'
import { afterEach, describe, it, expect, vi } from 'vitest'
import { render, screen, fireEvent, within } from '@testing-library/react'
import { AiActivitySection } from './AiActivitySection'
import type { AiCallLog, AiCallLogPage } from '@/types/api'

// Keys come back as they are, followed by any interpolated values, so a test can tell them apart.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? [key, ...Object.entries(opts).filter(([k]) => k !== 'count').map(([, v]) => String(v))].join(' ') : key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))
vi.mock('@/hooks/use-mobile', () => ({ useIsMobile: () => false }))

function call(overrides: Partial<AiCallLog>): AiCallLog {
  return {
    id: 1,
    createdAt: '2026-06-26T10:00:00Z',
    memberId: 1,
    transactionId: 42,
    merchantLabel: 'GROCER',
    batchId: 'batch-001',
    provider: 'anthropic',
    model: 'claude-haiku',
    prompt: 'Categorize GROCER transaction',
    response: '{"slug":"groceries","confidence":0.97}',
    promptTokens: 38,
    completionTokens: 12,
    totalTokens: 50,
    latencyMs: 320,
    status: 'OK',
    error: null,
    chosenSlug: 'groceries',
    confidence: 0.97,
    applied: true,
    ...overrides,
  }
}

const FOUR_OUTCOMES: AiCallLogPage = {
  items: [
    call({ id: 1, merchantLabel: 'GROCER' }),
    call({ id: 2, merchantLabel: 'PHARMACY', applied: false, chosenSlug: 'health', confidence: 0.6 }),
    call({ id: 3, merchantLabel: 'TRANSFER', status: 'EMPTY', chosenSlug: null, confidence: null }),
    call({
      id: 4,
      merchantLabel: null,
      status: 'ERROR',
      error: 'Rate limit exceeded',
      response: null,
      completionTokens: null,
      totalTokens: null,
      latencyMs: null,
      chosenSlug: null,
      confidence: null,
      applied: false,
    }),
  ],
  total: 4,
  totalTokens: 150,
}

const state = vi.hoisted(() => ({
  page: null as AiCallLogPage | null,
  pages: null as Record<number, AiCallLogPage> | null,
  isLoading: false,
  isError: false,
  calls: [] as Array<{ limit: number; offset: number; enabled: boolean }>,
}))

vi.mock('@/features/admin/hooks', () => ({
  useAiCalls: (limit: number, offset: number, enabled: boolean) => {
    state.calls.push({ limit, offset, enabled })
    // As TanStack does, a disabled query holds no data.
    if (!enabled) return { data: undefined, isLoading: false, isError: false }
    const data = state.pages ? state.pages[offset] : state.page
    return { data: state.isLoading || state.isError ? undefined : data, isLoading: state.isLoading, isError: state.isError }
  },
}))

afterEach(() => {
  state.page = null
  state.pages = null
  state.isLoading = false
  state.isError = false
  state.calls = []
})

function openLog() {
  fireEvent.click(screen.getByRole('button', { name: 'admin.aiActivity.view' }))
}

describe('AiActivitySection', () => {
  it('reads the log only once the panel is open', () => {
    state.page = FOUR_OUTCOMES
    render(<AiActivitySection />)
    expect(state.calls.every((c) => !c.enabled)).toBe(true)
    expect(screen.queryByText('GROCER')).not.toBeInTheDocument()

    openLog()
    expect(state.calls.at(-1)).toEqual({ limit: 50, offset: 0, enabled: true })
    expect(screen.getByText('GROCER')).toBeInTheDocument()
  })

  it('sums up the requests and the tokens under the title', () => {
    state.page = FOUR_OUTCOMES
    render(<AiActivitySection />)
    openLog()
    expect(screen.getByText('admin.aiActivity.summary 4 150')).toBeInTheDocument()
  })

  it('says what became of each operation in words, with red kept for the failure', () => {
    state.page = FOUR_OUTCOMES
    render(<AiActivitySection />)
    openLog()

    const rows = screen.getAllByRole('listitem')
    expect(within(rows[0]).getByText('admin.aiActivity.statusApplied')).toBeInTheDocument()
    expect(within(rows[1]).getByText('admin.aiActivity.statusSuggested')).toBeInTheDocument()
    expect(within(rows[2]).getByText('admin.aiActivity.statusNone')).toBeInTheDocument()
    expect(within(rows[3]).getByText('admin.aiActivity.statusFailed')).toBeInTheDocument()
    // The raw server codes stay out of the page.
    expect(screen.queryByText('OK')).not.toBeInTheDocument()
    expect(screen.queryByText('ERROR')).not.toBeInTheDocument()
    // An operation without a label still gets a name.
    expect(within(rows[3]).getByText('admin.aiActivity.noLabel')).toBeInTheDocument()
  })

  it('shows a retired transaction outcome in neutral words', () => {
    state.page = {
      items: [
        call({
          id: 5,
          transactionId: null,
          status: 'TARGET_RETIRED',
          chosenSlug: null,
          confidence: null,
          applied: false,
        }),
      ],
      total: 1,
      totalTokens: 50,
    }
    render(<AiActivitySection />)
    openLog()

    const row = screen.getAllByRole('listitem')[0]
    expect(within(row).getByText('admin.aiActivity.statusRetired')).toBeInTheDocument()
    expect(screen.queryByText('TARGET_RETIRED')).not.toBeInTheDocument()
  })

  it('opens one request at a time, mounting its details only while open', () => {
    state.page = FOUR_OUTCOMES
    render(<AiActivitySection />)
    openLog()

    expect(screen.queryByText('Categorize GROCER transaction')).not.toBeInTheDocument()
    // Each row's own toggle: the card title's info button is another collapsed button.
    const [first, second] = screen.getAllByRole('listitem').map((row) => within(row).getByRole('button'))
    fireEvent.click(first)
    expect(first).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByText('Categorize GROCER transaction')).toBeInTheDocument()
    expect(screen.getByText('admin.aiActivity.categoryWithConfidence groceries 97%')).toBeInTheDocument()

    fireEvent.click(second)
    expect(first).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getAllByText('Categorize GROCER transaction')).toHaveLength(1)
  })

  it("shows a failed request's error", () => {
    state.page = FOUR_OUTCOMES
    render(<AiActivitySection />)
    openLog()

    const failed = screen.getAllByRole('listitem')[3]
    fireEvent.click(within(failed).getByRole('button'))
    expect(within(failed).getByText('Rate limit exceeded')).toBeInTheDocument()
  })

  it('says so when there is no request yet, and when the log cannot be read', () => {
    state.page = { items: [], total: 0, totalTokens: 0 }
    const { unmount } = render(<AiActivitySection />)
    openLog()
    expect(screen.getByText('admin.aiActivity.empty')).toBeInTheDocument()
    expect(screen.queryByText(/admin\.aiActivity\.summary/)).not.toBeInTheDocument()
    unmount()

    state.isError = true
    render(<AiActivitySection />)
    openLog()
    expect(screen.getByRole('alert')).toHaveTextContent('admin.aiActivity.loadError')
  })

  it('pages through fifty requests at a time, and has no pages when one is enough', () => {
    state.page = FOUR_OUTCOMES
    const { unmount } = render(<AiActivitySection />)
    openLog()
    expect(screen.queryByRole('navigation')).not.toBeInTheDocument()
    unmount()

    state.page = null
    state.pages = {
      0: { items: [call({ id: 1, merchantLabel: 'FIRST PAGE' })], total: 120, totalTokens: 6000 },
      50: { items: [call({ id: 51, merchantLabel: 'SECOND PAGE' })], total: 120, totalTokens: 6000 },
    }
    render(<AiActivitySection />)
    openLog()
    expect(screen.getByText('FIRST PAGE')).toBeInTheDocument()

    const pages = screen.getByRole('navigation')
    fireEvent.click(within(pages).getByRole('button', { name: /next/i }))
    expect(state.calls.at(-1)).toEqual({ limit: 50, offset: 50, enabled: true })
    expect(screen.getByText('SECOND PAGE')).toBeInTheDocument()
  })
})
