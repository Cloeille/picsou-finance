import { useState, useEffect, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Check, Plus } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { CheckboxList, CheckboxListItem } from '@astryxdesign/core/CheckboxList'
import { Dialog, DialogHeader } from '@astryxdesign/core/Dialog'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { ToggleButton } from '@astryxdesign/core/ToggleButton'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { usePreviewRule } from '@/features/budget/hooks'
import { localeFromLanguage } from '@/lib/utils'
import { shortDay } from '@/pages/budget/operations'
import type { RuleMatchType } from '@/types/api'

export type RulePayload = { pattern: string; matchType: RuleMatchType; applyToIds: number[] }

/** The operation a rule is made from, and the category it was just filed in. */
export type RuleSource = { id: number; label: string; category: string }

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

/**
 * "Create a rule", offered after an operation was filed: the member taps the words of its label
 * that name the merchant, sees the other operations those words would file too (each can be left
 * out), and confirms. The category is the one just chosen, so the dialog does not ask for it.
 */
export function RuleDialog({
  source,
  isPending,
  onConfirm,
  onClose,
}: {
  /** Open while set. */
  source: RuleSource | null
  isPending: boolean
  onConfirm: (payload: RulePayload) => void
  onClose: () => void
}) {
  return (
    // Padding 6 (24 px), as the app's other dialogs: one step above the cards' 5. A form: a click
    // beside it must not drop the words already chosen, Escape still closes it.
    <Dialog isOpen={source != null} onOpenChange={(open) => { if (!open) onClose() }} width={560} padding={6} purpose="form">
      {/* Keyed by the operation: a rule for another one starts from its own words. */}
      {source && <RuleWordPicker key={source.id} source={source} isPending={isPending} onConfirm={onConfirm} onClose={onClose} />}
    </Dialog>
  )
}

function RuleWordPicker({
  source,
  isPending,
  onConfirm,
  onClose,
}: {
  source: RuleSource
  isPending: boolean
  onConfirm: (payload: RulePayload) => void
  onClose: () => void
}) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n?.resolvedLanguage ?? i18n?.language ?? 'fr')
  const tokens = useMemo(() => tokenize(source.label), [source.label])

  // Every word but the bank's identifiers, which differ from one operation to the next.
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
  // Confirm is never greyed out for want of a word: pressed with none kept, it says so.
  const [attempted, setAttempted] = useState(false)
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

  // Stale ids from an earlier preview must never be sent: no confirming while one is on its way.
  // That wait is the one thing that greys Confirm out; a missing word is said under the words.
  const noWord = trimmedPattern.length === 0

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

  function handleConfirm() {
    if (isPreviewLoading) return
    if (noWord) {
      setAttempted(true)
      return
    }
    onConfirm({ pattern, matchType, applyToIds: checkedPreviewIds })
  }

  const previewIds = currentTransactions.map((tx) => String(tx.id))

  return (
    <Layout
      header={
        <DialogHeader
          title={t('budget.categorize.createRule')}
          subtitle={t('budget.categorize.ruleHint', { category: source.category })}
          onOpenChange={(open) => { if (!open) onClose() }}
        />
      }
      content={
        <LayoutContent>
          <div className="flex min-w-0 flex-col gap-6">
            <div role="group" aria-labelledby="rule-words" className="flex min-w-0 flex-col gap-2">
              <Text id="rule-words" weight="medium">{t('budget.rule.wordPickerTitle')}</Text>
              <div className="flex flex-wrap gap-1.5">
                {tokens.map((tok, i) =>
                  UUID_RE.test(tok) ? (
                    // An identifier the bank generates: shown, so the label reads whole, but never
                    // offered, since no other operation carries it.
                    <Text key={i} type="supporting" color="secondary" className="self-center font-mono">
                      {tok.slice(0, 8)}…
                    </Text>
                  ) : (
                    // A plus on a word left out and a check on a word kept: Astryx's pressed fill
                    // alone left a word left out looking like plain text, not like a choice.
                    <ToggleButton
                      key={i}
                      label={tok}
                      size="sm"
                      icon={<Icon icon={Plus} />}
                      pressedIcon={<Icon icon={Check} />}
                      isPressed={selected.has(i)}
                      onPressedChange={() => toggleToken(i)}
                    />
                  ),
                )}
              </div>
              {attempted && noWord && (
                <FieldStatus type="error" variant="detached" message={t('budget.rule.noWord')} />
              )}
            </div>

            <div className="flex flex-col items-start gap-1">
              {/* Shown for sight, as an Astryx field label is drawn and spaced; the control
                  carries the same words as its name. */}
              <Text weight="medium" color="secondary" aria-hidden>{t('budget.rule.matchMode')}</Text>
              <SegmentedControl
                label={t('budget.rule.matchMode')}
                value={matchType}
                onChange={(v) => handleMatchTypeChange(v as RuleMatchType)}
                size="sm"
              >
                <SegmentedControlItem value="KEYWORDS_ALL" label={t('budget.rule.matchAll')} />
                <SegmentedControlItem value="KEYWORDS_ANY" label={t('budget.rule.matchAny')} />
              </SegmentedControl>
            </div>

            {trimmedPattern.length > 0 && (
              <div className="flex min-w-0 flex-col gap-2">
                <div className="flex flex-col gap-0.5" aria-live="polite">
                  <div className="flex items-center gap-2">
                    {/* "Match", not "will be filed": a row may already sit in the category, and its
                        own category shows under its name. */}
                    <Text weight="medium">
                      {isPreviewLoading
                        ? t('budget.rule.previewLoading')
                        : t('budget.rule.previewCount', { count: totalCount })}
                    </Text>
                    {isPreviewLoading && <Spinner size="sm" />}
                  </div>
                  {currentTransactions.length > 0 && (
                    <Text type="supporting" color="secondary">
                      {t('budget.rule.previewHint', { category: source.category })}
                    </Text>
                  )}
                </div>
                {currentTransactions.length > 0 && (
                  // A long list scrolls inside its frame, so the actions stay in view below it. The
                  // rows reach the frame's edges, as the checked rows' wash does in a table.
                  <div className="max-h-56 overflow-y-auto overflow-x-hidden rounded-[var(--radius-container)] border border-[var(--color-border)]">
                    <CheckboxList
                      label={t('budget.rule.previewList')}
                      isLabelHidden
                      density="compact"
                      hasDividers
                      value={previewIds.filter((id) => !uncheckedIds.has(Number(id)))}
                      onChange={(values) => {
                        const kept = new Set(values)
                        setUncheckedIds(new Set(currentTransactions.map((tx) => tx.id).filter((id) => !kept.has(String(id)))))
                      }}
                    >
                      {currentTransactions.map((tx) => (
                        <CheckboxListItem
                          key={tx.id}
                          value={String(tx.id)}
                          label={tx.label}
                          // The category it leaves, when the rule would move it from one.
                          description={[shortDay(tx.date, locale, true), tx.currentCategoryName].filter(Boolean).join(' · ')}
                          endContent={(
                            <Text weight="medium" hasTabularNumbers className="whitespace-nowrap">
                              <CurrencyDisplay value={tx.amount} currency={tx.nativeCurrency} showSign colorBySign="inflow" />
                            </Text>
                          )}
                        />
                      ))}
                    </CheckboxList>
                  </div>
                )}
                {totalCount > 200 && (
                  <Text type="supporting" color="secondary">
                    {t('budget.rule.previewCapped', { count: totalCount })}
                  </Text>
                )}
              </div>
            )}
          </div>
        </LayoutContent>
      }
      footer={
        <LayoutFooter>
          {/* Side by side from 640 px; below, stacked at full width with the primary action on
              top, as in the app's other dialogs. */}
          <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
            <Button label={t('common.cancel')} variant="secondary" onClick={onClose} className="picsou-touch-hit" />
            <Button
              label={t('budget.rule.confirm')}
              variant="primary"
              isDisabled={isPreviewLoading}
              isLoading={isPending}
              onClick={handleConfirm}
              className="picsou-touch-hit"
            />
          </div>
        </LayoutFooter>
      }
    />
  )
}
