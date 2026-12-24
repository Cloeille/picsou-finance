import '@testing-library/jest-dom/vitest'
import type { ReactElement } from 'react'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render as rtlRender, screen, fireEvent, act } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { RuleDialog } from './RuleDialog'
import type { RulePreviewRequest, RulePreviewResponse, RulePreviewTransaction } from '@/types/api'
import { SHOWN } from '@/test/visible-text'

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
  CurrencyDisplay: ({ value, currency }: { value: number; currency?: string }) => (
    <span data-currency={currency}>{value}</span>
  ),
}))

const noop = () => {}

/** The dialog, open on one operation filed in Courses. */
function RuleWordPicker({ label, onConfirm, onClose, isPending = false }: {
  label: string
  onConfirm: Parameters<typeof RuleDialog>[0]['onConfirm']
  onClose: () => void
  isPending?: boolean
}) {
  return (
    <RuleDialog
      source={{ id: 1, label, category: 'Courses' }}
      isPending={isPending}
      onConfirm={onConfirm}
      onClose={onClose}
    />
  )
}

const word = (name: string) => screen.getByRole('button', { name })
const mode = (name: RegExp) => screen.getByRole('radio', { name })

function render(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return rtlRender(<QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>)
}

function makeTx(id: number, label: string, amount = -15, date = '2026-06-15'): RulePreviewTransaction {
  return { id, label, date, amount, nativeCurrency: 'EUR', currentCategoryName: null }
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

// Astryx keeps a button that may not be pressed focusable and says so with aria-disabled.
const confirmBtn = () => screen.getByRole('button', { name: 'budget.rule.confirm' })
const isDisabled = (el: HTMLElement) => el.hasAttribute('disabled') || el.getAttribute('aria-disabled') === 'true'

describe('RuleDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    previewRuleMock.mockReset()
    vi.useFakeTimers()
    previewRuleMock.mockResolvedValue(previewOf())
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('tokenizes a simple label and offers each word', () => {
    render(<RuleWordPicker label="Netflix.com France" onConfirm={noop} onClose={noop} />)
    expect(word('Netflix')).toBeInTheDocument()
    expect(word('com')).toBeInTheDocument()
    expect(word('France')).toBeInTheDocument()
  })

  it('keeps every word but the identifiers by default', () => {
    render(<RuleWordPicker label="Netflix.com" onConfirm={noop} onClose={noop} />)
    expect(word('Netflix')).toHaveAttribute('aria-pressed', 'true')
    expect(word('com')).toHaveAttribute('aria-pressed', 'true')
  })

  it('skips UUID tokens (renders as muted, non-clickable)', () => {
    const uuid = '550e8400-e29b-41d4-a716-446655440000'
    render(<RuleWordPicker label={`To EUR MB:${uuid}`} onConfirm={noop} onClose={noop} />)
    // Shown shortened so the label reads whole, never offered as a word to keep.
    expect(screen.getByText(`${uuid.slice(0, 8)}…`)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: new RegExp(uuid.slice(0, 8)) })).toBeNull()
  })

  it('toggles a token off by clicking it', () => {
    render(<RuleWordPicker label="Netflix France" onConfirm={noop} onClose={noop} />)
    fireEvent.click(word('Netflix'))
    expect(word('Netflix')).toHaveAttribute('aria-pressed', 'false')
    fireEvent.click(word('Netflix'))
    expect(word('Netflix')).toHaveAttribute('aria-pressed', 'true')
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
    fireEvent.click(mode(/budget.rule.matchAny/))
    await flushTimers(0)
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [1, 2],
    })
  })

  it('says a word is needed rather than greying Confirm out, and confirms nothing', () => {
    const onConfirm = vi.fn()
    render(<RuleWordPicker label="Netflix" onConfirm={onConfirm} onClose={noop} />)
    // Deselect all
    fireEvent.click(word('Netflix'))
    expect(isDisabled(confirmBtn())).toBe(false)
    fireEvent.click(confirmBtn())
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getAllByText('budget.rule.noWord').length).toBeGreaterThan(0)

    fireEvent.click(word('Netflix'))
    expect(screen.queryByText('budget.rule.noWord', SHOWN)).not.toBeInTheDocument()
  })

  it('lists the other operations with their date and the category they leave, all kept by default', async () => {
    previewRuleMock.mockResolvedValue({
      matchCount: 2,
      transactions: [
        { id: 1, label: 'Netflix France', date: '2026-11-02', amount: -13.49, nativeCurrency: 'EUR', currentCategoryName: 'Loisirs' },
        { id: 2, label: 'Netflix France', date: '2026-10-02', amount: -2000, nativeCurrency: 'JPY', currentCategoryName: null },
      ],
    })
    render(<RuleWordPicker label="Netflix France" onConfirm={noop} onClose={noop} />)
    await flushTimers(0)

    expect(screen.getByText('2')).toBeInTheDocument()
    expect(screen.getByText('budget.rule.previewHint')).toBeInTheDocument()
    const boxes = screen.getAllByRole('checkbox')
    expect(boxes).toHaveLength(2)
    boxes.forEach((box) => expect(box).toBeChecked())
    expect(screen.getByText(/Loisirs/)).toBeInTheDocument()
    expect(screen.getByText('-2000')).toHaveAttribute('data-currency', 'JPY')
    expect(screen.getByRole('button', { name: 'common.cancel' })).toBeInTheDocument()
  })

  it('names the category the rule files into, closes on Cancel and shows the save in progress', () => {
    const onClose = vi.fn()
    const { rerender } = render(<RuleWordPicker label="Netflix" onConfirm={noop} onClose={onClose} />)
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(screen.getByText('budget.categorize.ruleHint')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(onClose).toHaveBeenCalledOnce()

    rerender(
      <QueryClientProvider client={new QueryClient()}>
        <RuleWordPicker label="Netflix" onConfirm={noop} onClose={onClose} isPending />
      </QueryClientProvider>,
    )
    expect(confirmBtn()).toHaveAttribute('aria-busy', 'true')
  })

  it('renders nothing while no operation is given', () => {
    render(<RuleDialog source={null} isPending={false} onConfirm={noop} onClose={noop} />)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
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
    fireEvent.click(mode(/budget.rule.matchAny/))
    await flushTimers(0)
    fireEvent.click(mode(/budget.rule.matchAll/))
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
    fireEvent.click(word('France'))
    await flushTimers(300)
    fireEvent.click(word('France'))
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
    expect(isDisabled(confirmBtn())).toBe(true)
    await resolvePreview(firstReq, makeTx(10, 'Netflix France A'), makeTx(20, 'Netflix France B'))
    expect(isDisabled(confirmBtn())).toBe(false)

    // Start slow KEYWORDS_ANY request, then edit tokens before it settles (enters 300ms debounce)
    fireEvent.click(mode(/budget.rule.matchAny/))
    await flushTimers(0)
    expect(isDisabled(confirmBtn())).toBe(true)

    fireEvent.click(word('France'))
    expect(anySignal?.aborted).toBe(true)
    expect(isDisabled(confirmBtn())).toBe(true)
    expect(screen.queryByText('Netflix France A')).not.toBeInTheDocument()

    // Superseded request resolving during debounce stays ignored and confirm stays disabled
    await resolvePreview(anyReq, makeTx(10, 'Netflix France A'), makeTx(99, 'France Telecom'))
    expect(isDisabled(confirmBtn())).toBe(true)
    expect(screen.queryByText('France Telecom')).not.toBeInTheDocument()
    fireEvent.click(confirmBtn())
    expect(onConfirm).not.toHaveBeenCalled()

    // After debounce, only ("KEYWORDS_ANY", "netflix") runs and stays disabled until it settles
    await flushTimers(300)
    expect(isDisabled(confirmBtn())).toBe(true)
    expect(previewRuleMock).toHaveBeenLastCalledWith(
      { matchType: 'KEYWORDS_ANY', pattern: 'netflix' },
      expect.any(AbortSignal),
    )

    await resolvePreview(narrowAnyReq, makeTx(10, 'Netflix France A'), makeTx(30, 'Netflix UK'))
    expect(isDisabled(confirmBtn())).toBe(false)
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
    fireEvent.click(word('Netflix'))
    fireEvent.click(word('France'))
    fireEvent.click(confirmBtn())
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.queryByText('Netflix A')).not.toBeInTheDocument()

    fireEvent.click(word('Netflix'))
    expect(isDisabled(confirmBtn())).toBe(true)
    await flushTimers(300)
    expect(isDisabled(confirmBtn())).toBe(true)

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
    fireEvent.click(mode(/budget.rule.matchAny/))
    await flushTimers(0)
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [99, 100, 30],
    })

    // Preview error -> never submits stale ids from earlier preview
    fireEvent.click(word('France'))
    await flushTimers(300)
    expect(screen.queryByText('Netflix Fresh')).not.toBeInTheDocument()
    expect(isDisabled(confirmBtn())).toBe(false)
    fireEvent.click(confirmBtn())
    expect(onConfirm).toHaveBeenLastCalledWith({
      pattern: 'netflix france',
      matchType: 'KEYWORDS_ANY',
      applyToIds: [],
    })
  })
})
