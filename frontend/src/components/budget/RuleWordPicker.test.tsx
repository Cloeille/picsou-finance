import '@testing-library/jest-dom/vitest'
import type { ReactElement } from 'react'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render as rtlRender, screen, fireEvent, act } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { RuleWordPicker } from './RuleWordPicker'
import type { RulePreviewRequest, RulePreviewResponse, RulePreviewTransaction } from '@/types/api'

const previewRuleMock = vi.fn<
  (data: RulePreviewRequest, signal?: AbortSignal) => Promise<RulePreviewResponse>
>()

// Mock the API so usePreviewRule's real TanStack Query keying and cancellation run under test
vi.mock('@/features/budget/api', () => ({
  budgetApi: {
    previewRule: (data: RulePreviewRequest, signal?: AbortSignal) =>
      previewRuleMock(data, signal),
  },
}))

// Mock i18n
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      if (opts?.count !== undefined) return `${opts.count}`
      return key
    },
  }),
}))

// Mock CurrencyDisplay
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value}</span>,
}))

// Mock utils
vi.mock('@/lib/utils', () => ({
  formatDate: (d: string) => d,
  getLocale: () => 'fr-FR',
  cn: (...args: unknown[]) => args.filter(Boolean).join(' '),
}))

const noop = () => {}

function render(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return rtlRender(<QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>)
}

function makeTx(id: number, label: string, amount = -15, date = '2026-06-15'): RulePreviewTransaction {
  return { id, label, date, amount, currentCategoryName: null }
}

function previewOf(...transactions: RulePreviewTransaction[]): RulePreviewResponse {
  return { matchCount: transactions.length, transactions }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((res) => {
    resolve = res
  })
  return { promise, resolve }
}

/** Flush debounce timers, let React commit, then flush TanStack Query's 0ms notifyManager timer. */
async function flushTimers(ms = 0) {
  await act(async () => {
    await Promise.resolve()
    await vi.advanceTimersByTimeAsync(ms)
  })
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
    await vi.advanceTimersByTimeAsync(0)
  })
}

async function resolvePreview(
  req: ReturnType<typeof deferred<RulePreviewResponse>>,
  ...txs: RulePreviewTransaction[]
) {
  req.resolve(previewOf(...txs))
  await flushTimers(0)
}

const confirmBtn = () => screen.getByRole('button', { name: /budget.rule.createRule/ })

describe('RuleWordPicker', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    previewRuleMock.mockReset()
    vi.useFakeTimers()
    previewRuleMock.mockResolvedValue(previewOf())
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('tokenizes a simple label and shows tokens', () => {
    render(<RuleWordPicker label="Netflix.com France" onConfirm={noop} onClose={noop} />)
    expect(screen.getByText('Netflix')).toBeTruthy()
    expect(screen.getByText('com')).toBeTruthy()
    expect(screen.getByText('France')).toBeTruthy()
  })

  it('all non-UUID tokens selected by default', () => {
    const label = 'Netflix.com'
    render(<RuleWordPicker label={label} onConfirm={noop} onClose={noop} />)
    // Both tokens should appear highlighted (bg-primary class)
    const netflixBtn = screen.getByRole('button', { name: 'Netflix' })
    expect(netflixBtn.className).toContain('bg-primary')
  })

  it('skips UUID tokens (renders as muted, non-clickable)', () => {
    const uuid = '550e8400-e29b-41d4-a716-446655440000'
    render(<RuleWordPicker label={`To EUR MB:${uuid}`} onConfirm={noop} onClose={noop} />)
    // UUID should not be a button
    expect(screen.queryByRole('button', { name: new RegExp(uuid.slice(0, 8)) })).toBeNull()
  })

  it('toggles a token off by clicking it', () => {
    render(<RuleWordPicker label="Netflix France" onConfirm={noop} onClose={noop} />)
    const netflixBtn = screen.getByRole('button', { name: 'Netflix' })
    // Initially selected
    expect(netflixBtn.className).toContain('bg-primary')
    // Click to deselect
    fireEvent.click(netflixBtn)
    expect(netflixBtn.className).not.toContain('bg-primary')
    // Click to re-select
    fireEvent.click(netflixBtn)
    expect(netflixBtn.className).toContain('bg-primary')
  })

  it('calls onConfirm with lowercase pattern and KEYWORDS_ALL by default', async () => {
    const onConfirm = vi.fn()
    previewRuleMock.mockResolvedValue(previewOf(makeTx(1, 'Netflix France')))
    render(<RuleWordPicker label="Netflix France" onConfirm={onConfirm} onClose={noop} />)
    await flushTimers(0)
    // Click confirm
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ALL',
      applyToIds: [1],
    })
  })

  it('switches to KEYWORDS_ANY when OR button clicked', async () => {
    const onConfirm = vi.fn()
    previewRuleMock.mockImplementation(async ({ matchType }) =>
      matchType === 'KEYWORDS_ANY'
        ? previewOf(makeTx(1, 'Netflix France'), makeTx(2, 'France Telecom'))
        : previewOf(makeTx(1, 'Netflix France')),
    )
    render(<RuleWordPicker label="Netflix France" onConfirm={onConfirm} onClose={noop} />)
    await flushTimers(0)
    // Click "Any word (OR)" toggle — it has text "budget.rule.matchAny"
    const anyBtn = screen.getByRole('button', { name: /budget.rule.matchAny/ })
    fireEvent.click(anyBtn)
    await flushTimers(0)
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [1, 2],
    })
  })

  it('does not call onConfirm with empty pattern', () => {
    const onConfirm = vi.fn()
    render(<RuleWordPicker label="Netflix" onConfirm={onConfirm} onClose={noop} />)
    // Deselect all
    fireEvent.click(screen.getByRole('button', { name: 'Netflix' }))
    expect(confirmBtn()).toBeDisabled()
    fireEvent.click(confirmBtn())
    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('constrains long IBAN tokens, pattern preview, and matching rows to prevent horizontal overflow', async () => {
    const longIban = 'FR7600000000000000000000000'
    const fullLabel = `Incoming Transfer From De Montclair (${longIban})`
    previewRuleMock.mockResolvedValue(
      previewOf(makeTx(1, fullLabel, 200, '2026-11-02'), makeTx(2, fullLabel, 200, '2026-10-02')),
    )

    const { container } = render(
      <RuleWordPicker label={fullLabel} onConfirm={noop} onClose={noop} />
    )
    await flushTimers(0)

    // Root wrapper shrinks inside CSS grid/flex dialogs
    expect(container.firstElementChild?.className).toContain('min-w-0')

    // Long IBAN word chip wraps instead of overflowing horizontally
    const ibanBtn = screen.getByRole('button', { name: longIban })
    expect(ibanBtn.className).toContain('max-w-full')
    expect(ibanBtn.className).toContain('break-all')

    // Pattern code preview wraps long unbroken strings
    const patternCode = container.querySelector('code')
    expect(patternCode).not.toBeNull()
    expect(patternCode?.className).toContain('break-all')

    // Preview list rows truncate long labels while keeping date and amount visible
    const previewLabels = screen.getAllByText(fullLabel)
    expect(previewLabels).toHaveLength(2)
    expect(previewLabels[0].className).toContain('min-w-0')
    expect(previewLabels[0].className).toContain('truncate')
    expect(screen.getByRole('button', { name: 'common.cancel' })).toBeInTheDocument()
    expect(confirmBtn()).toBeInTheDocument()
  })

  it('ignores out-of-order preview responses after switching match mode or editing tokens', async () => {
    const onConfirm = vi.fn()
    const [initialReq, anyReq, allAgainReq, broadReq, narrowReq] = Array.from({ length: 5 }, () =>
      deferred<RulePreviewResponse>(),
    )
    previewRuleMock
      .mockReturnValueOnce(initialReq.promise)
      .mockReturnValueOnce(anyReq.promise)
      .mockReturnValueOnce(allAgainReq.promise)
      .mockReturnValueOnce(broadReq.promise)
      .mockReturnValueOnce(narrowReq.promise)

    render(<RuleWordPicker label="Netflix France" onConfirm={onConfirm} onClose={noop} />)
    await resolvePreview(initialReq, makeTx(1, 'Netflix France'))

    // Switch to broader KEYWORDS_ANY (slow), then back to stricter KEYWORDS_ALL (fast)
    fireEvent.click(screen.getByRole('button', { name: /budget.rule.matchAny/ }))
    await flushTimers(0)
    fireEvent.click(screen.getByRole('button', { name: /budget.rule.matchAll/ }))
    await flushTimers(0)
    await resolvePreview(allAgainReq, makeTx(1, 'Netflix France'))
    await resolvePreview(anyReq, makeTx(1, 'Netflix France'), makeTx(2, 'France Telecom'))

    expect(screen.queryByText('France Telecom')).not.toBeInTheDocument()
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ALL',
      applyToIds: [1],
    })

    // Deselect "France" (slow broad "netflix"), then re-select (fast narrow "netflix france")
    fireEvent.click(screen.getByRole('button', { name: 'France' }))
    await flushTimers(300)
    fireEvent.click(screen.getByRole('button', { name: 'France' }))
    await flushTimers(300)
    await resolvePreview(narrowReq, makeTx(1, 'Netflix France'))
    await resolvePreview(broadReq, makeTx(1, 'Netflix France'), makeTx(9, 'Netflix USA'))

    expect(screen.queryByText('Netflix USA')).not.toBeInTheDocument()
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ALL',
      applyToIds: [1],
    })
  })

  it('disables confirmation while debouncing or fetching and cancels superseded requests', async () => {
    const onConfirm = vi.fn()
    const [firstReq, anyReq, narrowAnyReq] = Array.from({ length: 3 }, () =>
      deferred<RulePreviewResponse>(),
    )
    let anySignal: AbortSignal | undefined
    previewRuleMock
      .mockReturnValueOnce(firstReq.promise)
      .mockImplementationOnce((_data, signal) => {
        anySignal = signal
        return anyReq.promise
      })
      .mockReturnValueOnce(narrowAnyReq.promise)

    render(<RuleWordPicker label="Netflix France" onConfirm={onConfirm} onClose={noop} />)
    expect(confirmBtn()).toBeDisabled()
    await resolvePreview(firstReq, makeTx(10, 'Netflix France A'), makeTx(20, 'Netflix France B'))
    expect(confirmBtn()).toBeEnabled()

    // Start slow KEYWORDS_ANY request, then edit tokens before it settles (enters 300ms debounce)
    fireEvent.click(screen.getByRole('button', { name: /budget.rule.matchAny/ }))
    await flushTimers(0)
    expect(confirmBtn()).toBeDisabled()

    fireEvent.click(screen.getByRole('button', { name: 'France' }))
    expect(anySignal?.aborted).toBe(true)
    expect(confirmBtn()).toBeDisabled()
    expect(screen.queryByText('Netflix France A')).not.toBeInTheDocument()

    // Superseded request resolving during debounce stays ignored and confirm stays disabled
    await resolvePreview(anyReq, makeTx(10, 'Netflix France A'), makeTx(99, 'France Telecom'))
    expect(confirmBtn()).toBeDisabled()
    expect(screen.queryByText('France Telecom')).not.toBeInTheDocument()
    fireEvent.click(confirmBtn())
    expect(onConfirm).not.toHaveBeenCalled()

    // After debounce, only ("KEYWORDS_ANY", "netflix") runs and stays disabled until it settles
    await flushTimers(300)
    expect(confirmBtn()).toBeDisabled()
    expect(previewRuleMock).toHaveBeenLastCalledWith(
      { matchType: 'KEYWORDS_ANY', pattern: 'netflix' },
      expect.any(AbortSignal),
    )

    await resolvePreview(narrowAnyReq, makeTx(10, 'Netflix France A'), makeTx(30, 'Netflix UK'))
    expect(confirmBtn()).toBeEnabled()
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenCalledWith({
      pattern: 'netflix',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [10, 30],
    })
  })

  it('clears preview on deselect-all, resets cherry-picks on mode change, and drops stale ids on error', async () => {
    const onConfirm = vi.fn()
    const freshReq = deferred<RulePreviewResponse>()
    previewRuleMock
      .mockResolvedValueOnce(previewOf(makeTx(10, 'Netflix A'), makeTx(20, 'Netflix B')))
      .mockReturnValueOnce(freshReq.promise)
      .mockResolvedValueOnce(
        previewOf(makeTx(99, 'Netflix Fresh'), makeTx(100, 'Netflix Other'), makeTx(30, 'Netflix C')),
      )
      .mockRejectedValueOnce(new Error('Preview failed'))

    render(<RuleWordPicker label="Netflix France" onConfirm={onConfirm} onClose={noop} />)
    await flushTimers(0)

    // Deselect all words -> clears preview; re-select "Netflix" -> must wait for fresh preview
    fireEvent.click(screen.getByRole('button', { name: 'Netflix' }))
    fireEvent.click(screen.getByRole('button', { name: 'France' }))
    expect(confirmBtn()).toBeDisabled()
    expect(screen.queryByText('Netflix A')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Netflix' }))
    expect(confirmBtn()).toBeDisabled()
    await flushTimers(300)
    expect(confirmBtn()).toBeDisabled()

    await resolvePreview(freshReq, makeTx(99, 'Netflix Fresh'), makeTx(100, 'Netflix Other'))
    // Uncheck second row (100) -> submits only [99]
    fireEvent.click(screen.getAllByRole('checkbox')[1])
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix',
      matchType: 'KEYWORDS_ALL',
      applyToIds: [99],
    })

    // Switch match mode -> unchecked id 100 resets so every matching row is included
    fireEvent.click(screen.getByRole('button', { name: /budget.rule.matchAny/ }))
    await flushTimers(0)
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [99, 100, 30],
    })

    // Preview error -> never submits stale ids from earlier preview
    fireEvent.click(screen.getByRole('button', { name: 'France' }))
    await flushTimers(300)
    expect(screen.queryByText('Netflix Fresh')).not.toBeInTheDocument()
    expect(confirmBtn()).toBeEnabled()
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [],
    })
  })
})
