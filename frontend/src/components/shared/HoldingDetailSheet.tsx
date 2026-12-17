import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useIsMobile } from '@/hooks/use-mobile'
import { useMoney } from '@/hooks/use-money'
import { usePriceHistory, type PortfolioLine } from '@/features/accounts/hooks'
import { NetWorthChart } from '@/components/shared/NetWorthChart'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { HoldingInsightSection } from '@/components/shared/HoldingInsightSection'
import { HoldingPriceAliasField } from '@/components/shared/HoldingPriceAliasField'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { Badge } from '@/components/ui/badge'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import { TrendUp, TrendDown, CircleNotch, Tag } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import { HoldingClassificationModal } from '@/pages/analysis/HoldingClassificationModal'
import { type TimeRange } from '@/components/shared/TimeRangeSelector'
import { buildBackState } from '@/lib/back-navigation'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS, signedAmountClass } from '@/lib/money'
import { cn, formatDate, formatPercent, formatQuantity, toDate } from '@/lib/utils'
import { accountTypeLabelKey } from '@/lib/constants'

type ChartMode = 'holding' | 'price'

/** The account types whose reconstructed history follows a price alias (#1034). */
const PRICE_ALIAS_ACCOUNT_TYPES: ReadonlySet<PortfolioLine['accountType']> = new Set(['PEA', 'COMPTE_TITRES'])

interface HoldingDetailSheetProps {
  line: PortfolioLine | null
  onClose: () => void
}

export function HoldingDetailSheet({ line, onClose }: HoldingDetailSheetProps) {
  const isMobile = useIsMobile()
  const location = useLocation()
  const money = useMoney()
  const { t } = useTranslation()
  const [range, setRange] = useState<TimeRange>('1Y')
  const [mode, setMode] = useState<ChartMode>('price')
  const [classifying, setClassifying] = useState(false)
  const lineId = line?.id ?? null
  // The sheet opens from a row, not from a Radix trigger, and Radix then hands the focus back to
  // nothing: a keyboard user closing it started over from the top of the page. The element that
  // had the focus when a line opened (layout effect: before the sheet takes it) gets it back.
  // Keyed on the line, so reopening after the classification dialog keeps the row, not the dialog.
  const openerRef = useRef<HTMLElement | null>(null)
  useLayoutEffect(() => {
    if (lineId == null) return
    const active = document.activeElement
    openerRef.current = active instanceof HTMLElement && active !== document.body ? active : null
  }, [lineId])
  const [prevLineId, setPrevLineId] = useState(lineId)
  if (lineId !== prevLineId) {
    setPrevLineId(lineId)
    setRange('1Y')
    setMode('price')
    setClassifying(false)
  }

  const months = range === 'ALL' ? 1200 : range === '3M' ? 3 : range === '1M' || range === '7D' ? 1 : range === 'YTD' ? new Date().getMonth() + 1 : 12
  const { data: rawHistory, isLoading } = usePriceHistory(line?.isin ?? line?.ticker ?? null, months, range)

  const is24H = range === '24H'

  // In "holding" mode we draw a horizontal dashed line at the current cost
  // basis -- per-ticker history isn't derivable cheaply (no dated lots) so a
  // static horizontal reference is the honest representation.
  // In "price" mode "invested" is meaningless (unit price has no cost basis)
  // and must be omitted so NetWorthChart hides the line + legend.
  const investedRef = mode === 'holding' && line?.costBasisEur != null ? line.costBasisEur : undefined

  const history = useMemo(() => {
    if (!rawHistory) return []
    return rawHistory.map(p => {
      const total = mode === 'holding' && line ? p.priceEur * line.quantity : p.priceEur
      return {
        date: p.date,
        total,
        // For a pure holding, value − cost basis IS its debt-free investment
        // pnl — emit it so the chart tooltip keeps its gain/loss row (the
        // tooltip reads `pnl` and never recomputes total − invested).
        ...(investedRef !== undefined ? { invested: investedRef, pnl: total - investedRef } : {}),
      }
    })
  }, [rawHistory, mode, line, investedRef])

  const intraday = useMemo(() => {
    if (!is24H || !rawHistory) return []
    return rawHistory.map(p => {
      const total = mode === 'holding' && line ? p.priceEur * line.quantity : p.priceEur
      return {
        timestamp: p.date,
        total,
        // Same as the history mapping above: value − cost basis is the holding's
        // debt-free pnl; the tooltip reads `pnl` and never recomputes it.
        ...(investedRef !== undefined ? { invested: investedRef, pnl: total - investedRef } : {}),
      }
    })
  }, [rawHistory, mode, line, is24H, investedRef])

  const visibleHistory = useMemo(() => {
    if (!rawHistory) return []
    if (range === '24H' || range === 'ALL') return rawHistory
    const now = new Date()
    let from: Date
    switch (range) {
      case '7D': from = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 7); break
      case '1M': from = new Date(now.getFullYear(), now.getMonth() - 1, now.getDate()); break
      case '3M': from = new Date(now.getFullYear(), now.getMonth() - 3, now.getDate()); break
      case 'YTD': from = new Date(now.getFullYear(), 0, 1); break
      case '1Y': from = new Date(now.getFullYear() - 1, now.getMonth(), now.getDate()); break
    }
    return rawHistory.filter(p => toDate(p.date) >= from)
  }, [rawHistory, range])

  const priceChange = useMemo(() => {
    if (visibleHistory.length < 2) return null
    const first = visibleHistory[0].priceEur
    const last = visibleHistory[visibleHistory.length - 1].priceEur
    if (first === 0) return null
    const diff = last - first
    const pct = (diff / first) * 100
    return { diff, pct, positive: diff >= 0 }
  }, [visibleHistory])

  const open = line != null
  const accountPath = line ? `/accounts/${line.accountId}` : null
  const normalizedPathname = location.pathname.replace(/\/+$/, '') || '/'
  const canNavigateToAccount = accountPath != null && normalizedPathname !== accountPath
  const unitPrice = line && line.quantity > 0 ? line.valueEur / line.quantity : 0

  return (
    <>
      {/* Close the sheet while the classification dialog is open so two Radix modal overlays never fight over focus trap / Escape. */}
      <Sheet open={open && !classifying} onOpenChange={(isOpen) => { if (!isOpen && !classifying) onClose() }}>
        <SheetContent
          side={isMobile ? 'bottom' : 'right'}
          size="lg"
          aria-describedby={undefined}
          className="p-0"
          onCloseAutoFocus={(event) => {
            // Closed for the classification dialog, which takes the focus itself.
            if (classifying) return
            const opener = openerRef.current
            if (!opener?.isConnected) return
            event.preventDefault()
            opener.focus()
          }}
        >
          {line ? (
            <div className="space-y-6 p-6">
              <SheetHeader className="p-0 pr-8">
                <div className="flex flex-wrap items-center gap-2.5">
                  {/* Only with a mark: the header has never carried an empty disc, unlike a table row. */}
                  {line.ticker && line.logoUrl && (
                    <HoldingLogo logoUrl={line.logoUrl} logoUrlDark={line.logoUrlDark} ticker={line.ticker} className="size-8" />
                  )}
                  <SheetTitle className="text-lg">{line.name}</SheetTitle>
                  {line.ticker && (
                    <Badge variant="outline" className="font-mono text-xs">
                      {line.ticker}
                    </Badge>
                  )}
                  {line.pnlPercent != null && (
                    <Badge
                      className={cn(
                        'gap-1',
                        line.pnlPercent > 0
                          ? cn('bg-emerald-500/10', POSITIVE_AMOUNT_CLASS)
                          : line.pnlPercent < 0
                            ? cn('bg-destructive/10', NEGATIVE_AMOUNT_CLASS)
                            : 'bg-muted text-muted-foreground',
                      )}
                    >
                      {line.pnlPercent >= 0 ? <TrendUp className="size-3" /> : <TrendDown className="size-3" />}
                      {formatPercent(line.pnlPercent, { signed: true })}
                    </Badge>
                  )}
                </div>
              </SheetHeader>

              {/* Price summary */}
              <div className="flex items-end justify-between gap-4">
                <div>
                  <p className="text-xs text-muted-foreground mb-1">
                    {mode === 'holding' ? t('holdings.totalValue') : t('holdings.unitPrice')}
                  </p>
                  <CurrencyDisplay
                    value={mode === 'holding' ? line.valueEur : unitPrice}
                    className="text-3xl sm:text-4xl font-semibold tabular-nums"
                  />
                </div>
                {mode === 'holding' && line.pnlEur != null ? (
                  <div className="text-right">
                    <span className="sr-only">{t('dashboard.portfolioPerformance')}</span>
                    <CurrencyDisplay
                      value={line.pnlEur}
                      showSign
                      colorBySign
                      className="text-xl font-medium tabular-nums"
                    />
                  </div>
                ) : mode === 'price' && priceChange && (is24H ? intraday.length > 0 : history.length > 0) ? (
                  <div className="text-right">
                    <p className="text-xs text-muted-foreground mb-1">{t('holdings.evolution')}</p>
                    <span className={cn('text-xl font-medium tabular-nums', signedAmountClass(priceChange.diff))}>
                      {formatPercent(priceChange.pct, { signed: true })}
                    </span>
                  </div>
                ) : null}
              </div>

              {/* Chart with mode toggle */}
              <div className="space-y-3">
                <div
                  role="group"
                  aria-label={t('holdings.assetPrice')}
                  className="inline-flex items-center gap-1 rounded-lg border border-border/60 bg-background/80 p-1"
                >
                  {([
                    { value: 'price' as ChartMode, label: t('holdings.assetPrice') },
                    { value: 'holding' as ChartMode, label: t('holdings.myPosition') },
                  ]).map(opt => (
                    <button
                      key={opt.value}
                      type="button"
                      aria-pressed={mode === opt.value}
                      onClick={() => setMode(opt.value)}
                      className={cn(
                        'inline-flex h-8 items-center justify-center whitespace-nowrap rounded-md px-3.5 text-sm font-medium transition-[background-color,color]',
                        mode === opt.value
                          ? 'bg-primary text-primary-foreground'
                          : 'text-muted-foreground hover:text-foreground',
                      )}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>

                {isLoading ? (
                  <div className="flex items-center justify-center py-12">
                    <CircleNotch className="size-6 animate-spin text-muted-foreground" />
                  </div>
                ) : (history.length > 0 || intraday.length > 0 || is24H) ? (
                  <NetWorthChart
                    data={history}
                    intraday={intraday}
                    range={range}
                    onRangeChange={setRange}
                    showInvested={mode === 'holding'}
                    totalLabel={mode === 'holding' ? t('holdings.totalValue') : t('holdings.unitPrice')}
                  />
                ) : null}
              </div>

              {/* Stats grid — 2 cols mobile, 3 cols desktop so the 672px drawer never crushes columns */}
              <div className="grid grid-cols-2 sm:grid-cols-3 gap-4 pt-4 border-t">
                <div>
                  <p className="text-xs text-muted-foreground mb-0.5">{t('holdings.quantity')}</p>
                  <p className="text-sm font-semibold tabular-nums">{money.quantity(formatQuantity(line.quantity))}</p>
                </div>
                <div>
                  <p className="text-xs text-muted-foreground mb-0.5">{t('holdings.capitalInvested')}</p>
                  {line.costBasisEur != null ? (
                    <>
                      <CurrencyDisplay value={line.costBasisEur} className="text-sm font-semibold tabular-nums" />
                      {line.averageBuyIn != null && (
                        <p className="text-xs text-muted-foreground tabular-nums mt-0.5">
                          <span className="text-foreground">{money.amount(line.averageBuyIn)}</span> {t('holdings.perShare')}
                        </p>
                      )}
                    </>
                  ) : (
                    <p className="text-sm font-semibold">{'\u2013'}</p>
                  )}
                </div>
                <div>
                  <p className="text-xs text-muted-foreground mb-0.5">{t('holdings.account')}</p>
                  {canNavigateToAccount && accountPath ? (
                    <Link
                      to={accountPath}
                      state={buildBackState(location)}
                      onClick={onClose}
                      className="block truncate text-sm font-semibold text-primary hover:underline"
                    >
                      {line.accountName}
                    </Link>
                  ) : (
                    <p className="text-sm font-semibold truncate">{line.accountName}</p>
                  )}
                </div>
                <div>
                  <p className="text-xs text-muted-foreground mb-0.5">{t('holdings.lastUpdated')}</p>
                  <p className="text-sm font-semibold">
                    {formatDate(line.priceUpdatedAt)}
                  </p>
                </div>
                <div>
                  <p className="text-xs text-muted-foreground mb-0.5">{t('holdings.type')}</p>
                  <Badge variant="outline">
                    {t(accountTypeLabelKey(line.accountType))}
                  </Badge>
                </div>
              </div>

              {/* Asset-type & ETF composition insight */}
              <HoldingInsightSection ticker={line.ticker} name={line.name} open={open} />

              {/* Only the history of synced PEA and securities accounts reads a price alias yet. */}
              {line.ticker && PRICE_ALIAS_ACCOUNT_TYPES.has(line.accountType) && (
                <div className="border-t border-border/60 pt-4">
                  <HoldingPriceAliasField
                    // A new line starts from its own alias, not the previous line's draft or error.
                    key={`${line.accountId}:${line.ticker}`}
                    accountId={line.accountId}
                    ticker={line.ticker}
                    open={open}
                  />
                </div>
              )}

              {/* The second way into the editor: correct a security where you are already
                  looking at it, rather than only from the coverage list on the Analysis page. */}
              {line.ticker && (
                <div className="flex justify-end border-t border-border/60 pt-4">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => setClassifying(true)}
                  >
                    <Tag className="size-4" aria-hidden="true" />
                    {t('analysis.classification.action')}
                  </Button>
                </div>
              )}
            </div>
          ) : null}
        </SheetContent>
      </Sheet>

      {/* Sibling, not nested: two overlays in one subtree fight over the focus trap. */}
      <HoldingClassificationModal
        open={open && classifying}
        accountId={line?.accountId ?? null}
        ticker={line?.ticker ?? null}
        name={line?.name}
        onClose={() => setClassifying(false)}
      />
    </>
  )
}
