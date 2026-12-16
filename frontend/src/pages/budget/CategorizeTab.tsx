import { memo, useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { useLocation, useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { DropdownMenu, type DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { SelectorOptionType } from '@astryxdesign/core/Selector'
import { ArrowsClockwise, GearSix, MagnifyingGlass, SlidersHorizontal, Sparkle, Tray } from '@phosphor-icons/react'
import { toast } from 'sonner'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { RuleWordPicker } from '@/components/budget/RuleWordPicker'
import {
  useBudgetSettings,
  useCategories,
  useCategorize,
  useCategorizeAiStatus,
  useCategorizeMany,
  useMerchantLogoUrl,
  useRecategorize,
  useStartCategorizeAi,
  useUncategorized,
} from '@/features/budget/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { buildBackState } from '@/lib/back-navigation'
import { localeFromLanguage } from '@/lib/utils'
import { extractErrorMessage } from '@/lib/errors'
import type { Category, RuleMatchType, UncategorizedTransaction } from '@/types/api'
import { BUDGET_SETTINGS_PATH } from './budget-nav'
import { CategoryPicker } from './CategoryPicker'
import { UNDO_TOAST_MS, categoryOptions, shortDay } from './operations'

type RulePayload = {
  pattern: string
  matchType: RuleMatchType
  applyToIds: number[]
}

/** The operation just filed, and where: what "Create a rule" in its notice is about. */
type RuleTarget = { tx: UncategorizedTransaction; label: string; category: Category }

/**
 * Turn raw bank/broker descriptions (which often carry UUIDs, full IBANs, or English Trade Republic
 * boilerplate) into a clean human-readable title while preserving the original string as detail.
 */
function formatTransactionDisplay(raw: string, lang: string): { title: string; detail: string | null } {
  const trimmed = raw.trim()
  if (!trimmed) return { title: raw, detail: null }

  // Strip embedded UUIDs (e.g. "00000000-0000-7000-8000-000000000001") and parenthesized IBANs.
  let cleaned = trimmed
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, '')
    .replace(/\(\s*[a-z]{2}\d{2}[a-z0-9]{10,30}\s*\)/gi, '')
    .replace(/\s{2,}/g, ' ')
    .trim()

  if (lang.toLowerCase().startsWith('fr')) {
    const incoming = cleaned.match(/^Incoming\s+Transfer\s+From\s+(.+)$/i)
    const outgoing = cleaned.match(/^Outgoing\s+Transfer\s+(?:To|For)\s+(.+)$/i)
    const dividendIsin = cleaned.match(/^Cash\s+Dividend\s+For\s+Isin\s+([A-Z0-9]+)$/i)
    if (incoming) {
      cleaned = `Virement entrant de ${incoming[1].trim()}`
    } else if (outgoing) {
      cleaned = `Virement sortant vers ${outgoing[1].trim()}`
    } else if (/^Interest\s+Payment(\s+For\s+Payout\s+Collection)?$/i.test(cleaned)) {
      cleaned = "Versement d'intérêts"
    } else if (dividendIsin) {
      cleaned = `Dividende (${dividendIsin[1].toUpperCase()})`
    } else if (/^Dividend$/i.test(cleaned)) {
      cleaned = 'Dividende'
    } else if (/^Savings\s+Plan\s+Execution/i.test(cleaned)) {
      cleaned = cleaned.replace(/^Savings\s+Plan\s+Execution/i, "Plan d'épargne").trim()
    } else if (/^Card\s+Payment/i.test(cleaned)) {
      cleaned = cleaned.replace(/^Card\s+Payment/i, 'Paiement par carte').trim()
    } else if (/^Direct\s+Debit/i.test(cleaned)) {
      cleaned = cleaned.replace(/^Direct\s+Debit/i, 'Prélèvement').trim()
    }
  }

  const isPureUuid = cleaned === '' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(trimmed)
  const finalTitle = cleaned || (isPureUuid
    ? (lang.toLowerCase().startsWith('fr') ? 'Opération sans libellé' : 'Untitled transaction')
    : trimmed)
  const ibanMatch = trimmed.match(/\(([a-z]{2}\d{2}[a-z0-9]{10,30})\)/i)
  const detail = ibanMatch
    ? `IBAN …${ibanMatch[1].slice(-4).toUpperCase()}`
    : isPureUuid
      ? null
      : finalTitle !== trimmed
        ? trimmed
        : null

  return { title: finalTitle, detail }
}

/** The bank's wording a row is read from, and the one a rule is built from. */
function rawLabelOf(tx: UncategorizedTransaction): string {
  return tx.merchantLabel || tx.counterparty || tx.description
}

function useIsMobile() {
  const [isMobile, setIsMobile] = useState(() =>
    typeof window !== 'undefined' ? window.innerWidth < 768 : false
  )
  useEffect(() => {
    function onResize() {
      setIsMobile(window.innerWidth < 768)
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])
  return isMobile
}

interface InboxRowProps {
  tx: UncategorizedTransaction
  lang: string
  dateLocale: string
  logoUrl: string | null
  options: SelectorOptionType[]
  onFile: (tx: UncategorizedTransaction, categoryId: string) => void
}

/**
 * One operation to classify. Choosing its category is the whole gesture: the row is filed at once
 * and leaves the list, and the notice that follows offers to undo it or to make a rule of it.
 */
const InboxRow = memo(function InboxRow({ tx, lang, dateLocale, logoUrl, options, onFile }: InboxRowProps) {
  const { t } = useTranslation()
  const rawLabel = rawLabelOf(tx)
  const { title, detail } = useMemo(() => formatTransactionDisplay(rawLabel, lang), [rawLabel, lang])
  // Written as on the Operations tab; an operation left from an earlier year says which.
  const day = shortDay(tx.date, dateLocale, tx.date.slice(0, 4) !== String(new Date().getFullYear()))
  const amount = <CurrencyDisplay value={tx.amount} currency={tx.nativeCurrency} showSign colorBySign="inflow" />

  return (
    // One line from 36rem of list width, where the title keeps some 17rem beside the amount and the
    // category; the list is the container, so the sidebar's width counts. Below it, on a phone, the
    // category takes a line of its own, lined up with the title. The inline padding is the one other
    // cards give their text, 16px on a phone and 20px from 36rem, as the Operations table does; less
    // the card's 1px border, which Astryx also takes from a padded card's padding.
    <li
      data-tx={tx.id}
      className="flex flex-col gap-2 px-[calc(1rem-1px)] py-3 [content-visibility:auto] [contain-intrinsic-size:auto_72px] @[36rem]:flex-row @[36rem]:items-center @[36rem]:gap-4 @[36rem]:px-[calc(1.25rem-1px)]"
    >
      <div className="flex min-w-0 flex-1 items-center gap-3">
        <MerchantAvatar label={title} logoUrl={logoUrl} />
        <div className="min-w-0 flex-1">
          <Text as="p" weight="medium" maxLines={1} hasTruncateTooltip>{title}</Text>
          {/* The bank's own wording after the date, when the title is a cleaned-up version of it. */}
          <Text as="p" type="supporting" color="secondary" hasTabularNumbers maxLines={1} hasTruncateTooltip>
            {detail ? `${day} · ${detail}` : day}
          </Text>
        </div>
        <Text weight="semibold" hasTabularNumbers className="shrink-0 whitespace-nowrap">{amount}</Text>
      </div>
      <div className="ps-11 @[36rem]:w-56 @[36rem]:shrink-0 @[36rem]:ps-0">
        <CategoryPicker
          appearance="field"
          label={t('budget.operations.categoryOf', { label: title })}
          value={undefined}
          shown={t('budget.categorize.selectCategory')}
          isEmpty
          options={options}
          onChange={(id) => onFile(tx, id)}
        />
      </div>
    </li>
  )
})

export function CategorizeTab({ leading }: { leading?: ReactNode }) {
  const { t, i18n } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const setAdvancedMode = useAppStore((s) => s.setAdvancedMode)
  const { data: txs, isLoading, isError, refetch } = useUncategorized()
  const { data: categories } = useCategories()
  const { data: settings } = useBudgetSettings()
  const recategorize = useRecategorize()
  const { mutateAsync: categorizeMany } = useCategorizeMany()
  const learnRule = useCategorize()
  const logoUrlFor = useMerchantLogoUrl()
  const isMobile = useIsMobile()
  // No switch: configuring a provider is what makes the action available, and the job only runs
  // when the member picks it from this menu.
  const canRunAi = settings?.aiAvailable === true
  const aiStatus = useCategorizeAiStatus(canRunAi)
  const startAi = useStartCategorizeAi()
  const qc = useQueryClient()

  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  // Filed rows leave at once rather than when the list comes back from the server; one put back by
  // "Undo", or whose filing failed, shows again.
  const [hidden, setHidden] = useState<ReadonlySet<number>>(() => new Set())
  const [ruleTarget, setRuleTarget] = useState<RuleTarget | null>(null)
  const prevRunningRef = useRef<boolean | undefined>(undefined)
  const listRef = useRef<HTMLUListElement>(null)
  // The row whose category control takes the focus once the one filed has left: without it, the
  // focus falls back to the page and a keyboard user starts over from the top.
  const focusNext = useRef<number | null>(null)

  const lang = i18n?.resolvedLanguage ?? i18n?.language ?? 'fr'
  const dateLocale = localeFromLanguage(lang)
  const options = useMemo(() => categoryOptions(categories, t), [categories, t])

  const show = useCallback((id: number) => {
    setHidden((prev) => {
      if (!prev.has(id)) return prev
      const next = new Set(prev)
      next.delete(id)
      return next
    })
  }, [])

  const filteredTxs = useMemo(() => {
    const visible = (txs ?? []).filter((tx) => !hidden.has(tx.id))
    const q = deferredQuery.trim().toLowerCase()
    if (!q) return visible
    return visible.filter((tx) => {
      const raw = rawLabelOf(tx)
      const { title } = formatTransactionDisplay(raw, lang)
      return raw.toLowerCase().includes(q) || title.toLowerCase().includes(q)
    })
  }, [txs, hidden, deferredQuery, lang])

  // Read by the filing callback without making it, and every row, change with the list.
  const shownRef = useRef(filteredTxs)
  useLayoutEffect(() => {
    shownRef.current = filteredTxs
  }, [filteredTxs])

  const file = useCallback(async (tx: UncategorizedTransaction, id: string) => {
    const target = categories?.find((c) => String(c.id) === id)
    if (!target) return
    const shown = shownRef.current
    const at = shown.findIndex((row) => row.id === tx.id)
    focusNext.current = (shown[at + 1] ?? shown[at - 1])?.id ?? null
    setHidden((prev) => new Set(prev).add(tx.id))
    try {
      await categorizeMany([{ id: tx.id, categoryId: target.id }])
    } catch (err) {
      show(tx.id)
      toast.error(extractErrorMessage(err, t('common.error')))
      return
    }
    const label = formatTransactionDisplay(rawLabelOf(tx), lang).title
    toast.success(t('budget.operations.filed', { label, category: target.name }), {
      duration: UNDO_TOAST_MS,
      // The rule comes after the choice, never in its way: offered here, where it can be ignored.
      cancel: {
        label: t('budget.categorize.createRule'),
        onClick: () => setRuleTarget({ tx, label, category: target }),
      },
      action: {
        label: t('common.undo'),
        onClick: () => {
          categorizeMany([{ id: tx.id, categoryId: null }]).then(
            () => {
              show(tx.id)
              toast.success(t('budget.operations.undone'))
            },
            (err: unknown) => toast.error(extractErrorMessage(err, t('common.error'))),
          )
        },
      },
    })
  }, [categories, categorizeMany, lang, show, t])

  useLayoutEffect(() => {
    const id = focusNext.current
    if (id == null) return
    focusNext.current = null
    // Only when the filed row took the focus with it; a member who moved on keeps their place.
    if (document.activeElement && document.activeElement !== document.body) return
    listRef.current
      ?.querySelector<HTMLElement>(`[data-tx="${id}"] [aria-haspopup="listbox"]`)
      ?.focus()
  }, [hidden])

  const confirmRule = useCallback((payload: RulePayload) => {
    if (!ruleTarget) return
    const { tx, category } = ruleTarget
    learnRule.mutate(
      {
        id: tx.id,
        data: {
          categoryId: category.id,
          createRule: true,
          rulePattern: payload.pattern,
          ruleMatchType: payload.matchType,
          applyToTransactionIds: payload.applyToIds,
        },
      },
      {
        onSuccess: () => {
          setRuleTarget(null)
          toast.success(t('budget.categorize.ruleCreated', { category: category.name }))
        },
        onError: (err) => toast.error(extractErrorMessage(err, t('common.error'))),
      },
    )
  }, [learnRule, ruleTarget, t])

  const closeRule = useCallback(() => setRuleTarget(null), [])
  // The notice that opened the dialog is gone when it closes, so the focus would fall back to the
  // page: it goes to the first operation still to classify instead.
  const returnFocus = useCallback((event: Event) => {
    event.preventDefault()
    listRef.current?.querySelector<HTMLElement>('[aria-haspopup="listbox"]')?.focus()
  }, [])
  const onRuleOpenChange = useCallback((open: boolean) => {
    if (!open) setRuleTarget(null)
  }, [])

  useEffect(() => {
    const running = aiStatus.data?.running
    if (prevRunningRef.current === true && running === false) {
      void qc.invalidateQueries({ queryKey: ['budget'] })
      void qc.invalidateQueries({ queryKey: ['dashboard'] })
      void qc.invalidateQueries({
        predicate: (query) =>
          query.queryKey[0] === 'accounts' && query.queryKey[2] === 'transactions',
      })
    }
    prevRunningRef.current = running
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [aiStatus.data?.running])

  const automate: DropdownMenuOption[] = [
    ...(canRunAi
      ? [{
          label: t('budget.categorize.categorizeAi'),
          icon: <Icon icon={Sparkle} />,
          isDisabled: startAi.isPending,
          onClick: () => startAi.mutate(),
        }]
      : []),
    {
      label: t('budget.categorize.recategorize'),
      icon: <Icon icon={ArrowsClockwise} />,
      isDisabled: recategorize.isPending,
      onClick: () =>
        recategorize.mutate(undefined, {
          // The result is otherwise invisible when no rule matches, and the click looked like it
          // did nothing.
          onSuccess: ({ categorized }) =>
            categorized > 0
              ? toast.success(t('budget.categorize.recategorized', { count: categorized }))
              : toast(t('budget.categorize.recategorizedNone')),
          onError: (err) => toast.error(extractErrorMessage(err, t('common.error'))),
        }),
    },
    {
      label: t('budget.categorize.manageRules'),
      icon: <Icon icon={SlidersHorizontal} />,
      onClick: () => navigate(`${BUDGET_SETTINGS_PATH}#rules`),
    },
    ...(isAdmin && isAdvancedMode
      ? [
          { type: 'divider' as const },
          {
            label: canRunAi ? t('budget.categorize.aiSettings') : t('budget.categorize.configureAi'),
            icon: <Icon icon={GearSix} />,
            onClick: () => navigate('/admin?tab=ai', { state: buildBackState(location) }),
          },
        ]
      : []),
    ...(isAdmin && !isAdvancedMode && !canRunAi
      ? [
          { type: 'divider' as const },
          {
            label: t('budget.categorize.enableAdvancedMode'),
            description: t('budget.categorize.enableAdvancedModeHint'),
            icon: <Icon icon={GearSix} />,
            onClick: () => {
              setAdvancedMode(true)
              navigate('/admin?tab=ai', { state: buildBackState(location) })
            },
          },
        ]
      : []),
  ]

  // A handful of rows is read at a glance; the search only earns its place past that.
  const showSearch = !isLoading && !isError && (txs?.length ?? 0) > 3
  const remaining = (txs ?? []).filter((tx) => !hidden.has(tx.id)).length

  const rulePicker = ruleTarget && (
    <RuleWordPicker
      key={ruleTarget.tx.id}
      label={rawLabelOf(ruleTarget.tx)}
      onConfirm={confirmRule}
      onClose={closeRule}
    />
  )
  const ruleHint = ruleTarget && t('budget.categorize.ruleHint', { category: ruleTarget.category.name })

  return (
    <div className="flex flex-col gap-4">
      {/* The view switch and the menu share the first line; the search takes the second on a
          phone and sits between them from 40rem. */}
      <div className="flex flex-wrap items-center gap-3">
        {leading}
        {showSearch && (
          <div className="order-last basis-full sm:order-none sm:basis-auto sm:w-72">
            <TextInput
              type="search"
              label={t('common.search')}
              isLabelHidden
              placeholder={t('common.search')}
              startIcon={MagnifyingGlass}
              value={query}
              onChange={setQuery}
              hasClear
              width="100%"
            />
          </div>
        )}
        <div className="ms-auto">
          {aiStatus.data?.running ? (
            <Button
              variant="secondary"
              isLoading
              label={t('budget.categorize.aiProgress', {
                processed: aiStatus.data.processed,
                total: aiStatus.data.total,
              })}
            />
          ) : (
            <DropdownMenu
              button={{ label: t('budget.categorize.automate'), variant: 'secondary', icon: <Icon icon={Sparkle} /> }}
              hasChevron
              items={automate}
              alignment="end"
              presentation="adaptive"
              menuWidth={288}
            />
          )}
        </div>
      </div>

      {aiStatus.data?.error && <Banner status="error" title={aiStatus.data.error} />}

      {isLoading && <Skeleton height={240} />}

      {!isLoading && isError && (
        <ErrorState message={t('budget.categorize.error')} onRetry={() => void refetch()} />
      )}

      {!isLoading && !isError && (
        <Card padding={0}>
          {remaining === 0 || filteredTxs.length === 0 ? (
            <EmptyState
              className="py-10"
              icon={remaining === 0 ? <Tray className="size-10" /> : <MagnifyingGlass className="size-10" />}
              title={remaining === 0 ? t('budget.categorize.empty') : t('common.noResults')}
              description={remaining === 0 ? t('budget.categorize.emptyHint') : undefined}
            />
          ) : (
            <ul ref={listRef} className="@container divide-y divide-[var(--color-border)]">
              {filteredTxs.map((tx) => (
                <InboxRow
                  key={tx.id}
                  tx={tx}
                  lang={lang}
                  dateLocale={dateLocale}
                  logoUrl={logoUrlFor(tx.merchantBrandId)}
                  options={options}
                  onFile={file}
                />
              ))}
            </ul>
          )}
        </Card>
      )}

      {isMobile ? (
        <Sheet open={ruleTarget != null} onOpenChange={onRuleOpenChange}>
          <SheetContent side="bottom" className="max-h-[90dvh] overflow-x-hidden overflow-y-auto px-4 pt-4 pb-6" onCloseAutoFocus={returnFocus}>
            <SheetHeader className="mb-4 p-0">
              <SheetTitle>{t('budget.categorize.createRule')}</SheetTitle>
              <SheetDescription>{ruleHint}</SheetDescription>
            </SheetHeader>
            {rulePicker}
          </SheetContent>
        </Sheet>
      ) : (
        <Dialog open={ruleTarget != null} onOpenChange={onRuleOpenChange}>
          <DialogContent className="sm:max-w-xl" onCloseAutoFocus={returnFocus}>
            <DialogHeader>
              <DialogTitle>{t('budget.categorize.createRule')}</DialogTitle>
              <DialogDescription>{ruleHint}</DialogDescription>
            </DialogHeader>
            {rulePicker}
          </DialogContent>
        </Dialog>
      )}
    </div>
  )
}
