import { useState, useEffect, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { CircleNotch } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { usePreviewRule } from '@/features/budget/hooks'
import { signedAmountClass } from '@/lib/money'
import { cn, formatDate, getLocale } from '@/lib/utils'
import type { RuleMatchType } from '@/types/api'

/**
 * RuleWordPicker — lets the user pick words from a transaction label to build
 * a KEYWORDS_ALL (AND) or KEYWORDS_ANY (OR) rule pattern.
 *
 * Props:
 *   label: string — the full display label (merchantLabel || counterparty || description)
 *   onConfirm: (payload: { pattern: string; matchType: RuleMatchType; applyToIds: number[] }) => void
 *   onClose: () => void
 */

// UUID pattern — used both for detection in source label and per-token matching
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const UUID_INLINE_RE = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi

/**
 * Tokenize a transaction label into words. UUIDs are extracted first as atomic tokens
 * so that the `-` separator does not fragment them.
 */
function tokenize(label: string): string[] {
  // Split around UUIDs: replace each UUID with a placeholder, tokenize the rest, then splice
  // UUIDs back in at their original positions.
  const tokens: string[] = []
  let last = 0
  let match: RegExpExecArray | null
  UUID_INLINE_RE.lastIndex = 0
  while ((match = UUID_INLINE_RE.exec(label)) !== null) {
    const before = label.slice(last, match.index)
    if (before.length > 0) {
      tokens.push(
        ...before
          .split(/[\s.,!?;:'"()[\]{}/\\@#$%^&*+=<>|~`-]+/)
          .filter((t) => t.length > 0)
      )
    }
    tokens.push(match[0]) // UUID as a single atomic token
    last = match.index + match[0].length
  }
  const tail = label.slice(last)
  if (tail.length > 0) {
    tokens.push(
      ...tail
        .split(/[\s.,!?;:'"()[\]{}/\\@#$%^&*+=<>|~`-]+/)
        .filter((t) => t.length > 0)
    )
  }
  return tokens
}

function buildPattern(tokens: string[], selected: Set<number>): string {
  return Array.from(selected)
    .filter((i) => i < tokens.length)
    .sort((a, b) => a - b)
    .map((i) => tokens[i].toLowerCase())
    .join(' ')
}

export function RuleWordPicker({
  label,
  onConfirm,
  onClose,
}: {
  label: string
  onConfirm: (payload: { pattern: string; matchType: RuleMatchType; applyToIds: number[] }) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const tokens = useMemo(() => tokenize(label), [label])

  const [selected, setSelected] = useState<Set<number>>(
    () =>
      new Set(
        tokens
          .map((tok, i) => ({ tok, i }))
          .filter(({ tok }) => !UUID_RE.test(tok))
          .map(({ i }) => i),
      ),
  )
  const [matchType, setMatchType] = useState<RuleMatchType>('KEYWORDS_ALL')
  const [uncheckedIds, setUncheckedIds] = useState<Set<number>>(() => new Set())
  const [debouncedPattern, setDebouncedPattern] = useState(() => buildPattern(tokens, selected))

  const pattern = useMemo(() => buildPattern(tokens, selected), [tokens, selected])
  const trimmedPattern = pattern.trim()

  // Debounce pattern edits before querying the preview endpoint
  useEffect(() => {
    if (trimmedPattern.length === 0 || pattern === debouncedPattern) return
    const timer = setTimeout(() => setDebouncedPattern(pattern), 300)
    return () => clearTimeout(timer)
  }, [pattern, trimmedPattern, debouncedPattern])

  const isDebouncing = trimmedPattern.length > 0 && pattern !== debouncedPattern
  const activePreviewPattern = isDebouncing ? '' : debouncedPattern
  const previewQuery = usePreviewRule(matchType, activePreviewPattern)
  const isPreviewLoading =
    isDebouncing || (trimmedPattern.length > 0 && (previewQuery.isPending || previewQuery.isFetching))

  const currentTransactions =
    !isPreviewLoading &&
    !previewQuery.isError &&
    trimmedPattern.length > 0 &&
    Array.isArray(previewQuery.data?.transactions)
      ? previewQuery.data.transactions
      : []

  const checkedPreviewIds = currentTransactions
    .map((tx) => tx.id)
    .filter((id) => !uncheckedIds.has(id))

  const totalCount =
    !isPreviewLoading && !previewQuery.isError && trimmedPattern.length > 0
      ? (previewQuery.data?.matchCount ?? 0)
      : 0

  const canConfirm = trimmedPattern.length > 0 && !isPreviewLoading

  function toggleToken(i: number) {
    const next = new Set(selected)
    if (next.has(i)) next.delete(i)
    else next.add(i)
    setSelected(next)
    setUncheckedIds(new Set())
    if (next.size === 0) {
      setDebouncedPattern('')
    }
  }

  function handleMatchTypeChange(next: RuleMatchType) {
    if (next === matchType) return
    setMatchType(next)
    setUncheckedIds(new Set())
  }

  function togglePreviewRow(id: number) {
    setUncheckedIds((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  function handleConfirm() {
    if (!canConfirm) return
    onConfirm({ pattern, matchType, applyToIds: checkedPreviewIds })
  }

  return (
    <div className="min-w-0 space-y-4">
      {/* Token picker */}
      <div>
        <p className="mb-2 text-sm font-medium">{t('budget.rule.wordPickerTitle')}</p>
        <div className="flex flex-wrap gap-1.5">
          {tokens.map((tok, i) => {
            const isUuid = UUID_RE.test(tok)
            if (isUuid) {
              return (
                <span
                  key={i}
                  className="max-w-full rounded px-2 py-0.5 text-xs bg-muted text-muted-foreground font-mono"
                >
                  {tok.slice(0, 8)}…
                </span>
              )
            }
            const isSel = selected.has(i)
            return (
              <button
                key={i}
                type="button"
                onClick={() => toggleToken(i)}
                className={`max-w-full break-all rounded px-2 py-0.5 text-left text-sm font-medium transition-colors ${
                  isSel
                    ? 'bg-primary text-primary-foreground'
                    : 'bg-muted text-muted-foreground hover:bg-muted/80'
                }`}
              >
                {tok}
              </button>
            )
          })}
        </div>
      </div>

      {/* AND/OR toggle */}
      <div>
        <p className="mb-2 text-sm font-medium">{t('budget.rule.matchMode')}</p>
        <div className="inline-flex rounded-md border overflow-hidden">
          <button
            type="button"
            onClick={() => handleMatchTypeChange('KEYWORDS_ALL')}
            className={`px-3 py-1.5 text-sm transition-colors ${
              matchType === 'KEYWORDS_ALL'
                ? 'bg-primary text-primary-foreground'
                : 'bg-background text-foreground hover:bg-muted'
            }`}
          >
            {t('budget.rule.matchAll')}
          </button>
          <button
            type="button"
            onClick={() => handleMatchTypeChange('KEYWORDS_ANY')}
            className={`px-3 py-1.5 text-sm transition-colors ${
              matchType === 'KEYWORDS_ANY'
                ? 'bg-primary text-primary-foreground'
                : 'bg-background text-foreground hover:bg-muted'
            }`}
          >
            {t('budget.rule.matchAny')}
          </button>
        </div>
      </div>

      {/* Pattern preview */}
      {pattern && (
        <p className="break-words text-sm text-muted-foreground">
          {t('common.labelColon', { label: t('budget.rule.pattern') })}{' '}
          <code className="break-all font-mono">{pattern}</code>
        </p>
      )}

      {/* Preview list */}
      {pattern && (
        <div className="min-w-0">
          <div className="flex items-center gap-2 mb-2">
            <p className="text-sm font-medium">
              {isPreviewLoading
                ? t('budget.rule.previewLoading')
                : t('budget.rule.previewCount', { count: totalCount })}
            </p>
            {isPreviewLoading && <CircleNotch className="size-3.5 animate-spin text-muted-foreground" />}
          </div>
          {currentTransactions.length > 0 && (
            <div className="max-h-48 overflow-x-hidden overflow-y-auto rounded-md border divide-y text-sm">
              {currentTransactions.map((tx) => (
                <label
                  key={tx.id}
                  className="flex min-w-0 items-center gap-3 px-3 py-2 cursor-pointer hover:bg-muted/50"
                >
                  <Checkbox
                    className="shrink-0"
                    checked={!uncheckedIds.has(tx.id)}
                    onCheckedChange={() => togglePreviewRow(tx.id)}
                  />
                  <span className="flex-1 min-w-0 truncate text-foreground" title={tx.label}>
                    {tx.label}
                  </span>
                  <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                    {formatDate(tx.date, getLocale())}
                  </span>
                  <span
                    className={cn(
                      'shrink-0 tabular-nums font-medium',
                      signedAmountClass(tx.amount, { negative: 'neutral' }),
                    )}
                  >
                    <CurrencyDisplay value={tx.amount} showSign />
                  </span>
                </label>
              ))}
            </div>
          )}
          {totalCount > 200 && (
            <p className="mt-1 text-sm text-muted-foreground">
              {t('budget.rule.previewCapped', { count: totalCount })}
            </p>
          )}
        </div>
      )}

      {/* Actions */}
      <div className="flex justify-end gap-2 pt-2">
        <Button type="button" variant="outline" size="sm" onClick={onClose}>
          {t('common.cancel')}
        </Button>
        <Button
          type="button"
          size="sm"
          disabled={!canConfirm}
          onClick={handleConfirm}
        >
          {t('budget.rule.createRule')}
        </Button>
      </div>
    </div>
  )
}
