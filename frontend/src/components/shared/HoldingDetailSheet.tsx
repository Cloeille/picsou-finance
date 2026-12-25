import { useMemo, useState } from 'react'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Tag } from '@phosphor-icons/react'
import { useIsMobile } from '@/hooks/use-mobile'
import { useMoney } from '@/hooks/use-money'
import { usePriceHistory, useSecurityInsight, type PortfolioLine } from '@/features/accounts/hooks'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { HoldingInsightSection } from '@/components/shared/HoldingInsightSection'
import { HoldingPriceAliasField } from '@/components/shared/HoldingPriceAliasField'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { PeriodChange } from '@/components/shared/PeriodChange'
import { ValueChart, type ValuePoint } from '@/components/shared/ValueChart'
import { HoldingClassificationModal } from '@/pages/analysis/HoldingClassificationModal'
import { buildBackState } from '@/lib/back-navigation'
import { signedAmountClass } from '@/lib/money'
import { cn, formatDate, formatPercent, formatQuantity, toDate } from '@/lib/utils'
import { accountTypeLabelKey } from '@/lib/constants'
import { hasUnknownFundQuantity, isGroupamaFund, shownTicker } from '@/lib/line-code'

type ChartMode = 'price' | 'holding'

/**
 * A security's periods. Shorter than an account's (24 hours, 7 days) since a quote moves within
 * the day; the year to date is labelled with the year itself ("2026"), which fits a phone's row
 * where "since 1 January" would not.
 */
export type HoldingRange = '24H' | '7D' | '1M' | '3M' | 'YTD' | '1Y' | 'ALL'
const RANGES: readonly HoldingRange[] = ['24H', '7D', '1M', '3M', 'YTD', '1Y', 'ALL']

/** The account types whose reconstructed history follows a price alias (#1034). */
const PRICE_ALIAS_ACCOUNT_TYPES: ReadonlySet<PortfolioLine['accountType']> = new Set(['PEA', 'COMPTE_TITRES'])

/** Months of daily quotes to ask for: a month covers the week, a year the year to date. */
function monthsFor(range: HoldingRange, now: Date): number {
  if (range === 'ALL') return 1200
  if (range === '3M') return 3
  if (range === '1M' || range === '7D') return 1
  if (range === 'YTD') return now.getMonth() + 1
  return 12
}

/** First instant the period covers; null for everything, and for a day, whose series is its own. */
function rangeStart(range: HoldingRange, now: Date): Date | null {
  const [y, m, d] = [now.getFullYear(), now.getMonth(), now.getDate()]
  switch (range) {
    case '7D': return new Date(y, m, d - 7)
    case '1M': return new Date(y, m - 1, d)
    case '3M': return new Date(y, m - 3, d)
    case 'YTD': return new Date(y, 0, 1)
    case '1Y': return new Date(y - 1, m, d)
    default: return null
  }
}

interface HoldingDetailSheetProps {
  line: PortfolioLine | null
  onClose: () => void
  /** Today, injected so the periods and their tests agree on where a year starts. */
  now?: Date
}

/**
 * A position's details, in the same panel as an operation's: what one share is worth or what the
 * whole line is, its curve over a period with the change in words, the facts of the line (the
 * quantity, what went in, the unrealised gain, its account), what the security is made of, and
 * behind "Advanced" the two corrections a member rarely needs (the price a line follows, and how
 * the security is classified).
 */
export function HoldingDetailSheet({ line, onClose, now: nowProp }: HoldingDetailSheetProps) {
  const location = useLocation()
  const money = useMoney()
  const { t } = useTranslation()
  const isPhone = useIsMobile()
  const [now] = useState(() => nowProp ?? new Date())
  const [range, setRange] = useState<HoldingRange>('1Y')
  const [selectedMode, setMode] = useState<ChartMode>('price')
  const [classifying, setClassifying] = useState(false)
  // Kept while the panel slides out, so its content does not blank during the exit.
  const [kept, setKept] = useState(line)
  if (line && line !== kept) setKept(line)
  const shown = line ?? kept
  const valuationOnly = isGroupamaFund(shown?.ticker)
  const mode = valuationOnly ? 'holding' : selectedMode

  const lineId = line?.id ?? null
  const [prevLineId, setPrevLineId] = useState(lineId)
  if (lineId !== prevLineId) {
    setPrevLineId(lineId)
    if (lineId != null) {
      // Each line opens on its price over a year, whatever the last one showed.
      setRange('1Y')
      setMode('price')
      setClassifying(false)
    }
  }

  // The line drawn, so the price it follows is its own alias, not another line's sharing its ISIN.
  const priceLine = useMemo(
    () => (shown ? { accountId: shown.accountId, ticker: shown.ticker ?? null } : null),
    [shown],
  )
  // The security's kind, one of its facts; the same query feeds the composition below.
  const { data: insight } = useSecurityInsight(shown?.ticker ?? null, shown?.name ?? null, line != null, priceLine)

  const is24H = range === '24H'
  const { data: rawHistory, isLoading } = usePriceHistory(
    valuationOnly ? null : shown?.isin ?? shown?.ticker ?? null,
    monthsFor(range, now),
    range,
    priceLine,
  )

  const quantity = shown?.quantity ?? 0
  const unitPrice = shown && shown.quantity > 0 ? shown.valueEur / shown.quantity : 0
  const headline = mode === 'holding' ? (shown?.valueEur ?? 0) : unitPrice
  // What went in, drawn dashed beside the position's value: one figure, so a level line, since
  // the dated purchases are not known here.
  const invested = mode === 'holding' ? (shown?.costBasisEur ?? null) : null

  const shownHistory = useMemo(() => {
    if (!rawHistory) return null
    const start = is24H ? null : rangeStart(range, now)?.getTime() ?? null
    return rawHistory
      .map((p) => ({ t: toDate(p.date).getTime(), price: p.priceEur, followed: p.followed }))
      .filter((p) => start == null || p.t >= start)
  }, [rawHistory, is24H, range, now])

  // The instrument whose price the curve borrows, when the line follows one (#1034): said under
  // the curve, so a quote that is not the line's own is not taken for it.
  const followed = shownHistory?.find((p) => p.followed)?.followed ?? null

  const points = useMemo((): ValuePoint[] | null => {
    if (!shownHistory) return null
    return shownHistory
      .map((p) => ({
        t: p.t,
        total: mode === 'holding' ? p.price * quantity : p.price,
        ...(invested != null ? { plan: invested } : {}),
      }))
  }, [shownHistory, mode, quantity, invested])

  // The headline can come from sync, and even the curve can switch from a followed
  // instrument to the line's own quote. Comparing different sources invents a return.
  const comparable = shownHistory && shownHistory.length >= 2 &&
    shownHistory[0].followed === shownHistory[shownHistory.length - 1].followed
  const first = comparable && points ? points[0].total : null
  const last = comparable && points ? points[points.length - 1].total : null
  const delta = first != null && last != null ? last - first : null
  const share = first && last != null ? (last - first) / Math.abs(first) : null

  const accountPath = shown ? `/accounts/${shown.accountId}` : null
  const normalizedPathname = location.pathname.replace(/\/+$/, '') || '/'
  const canNavigateToAccount = accountPath != null && normalizedPathname !== accountPath
  const valueLabel = mode === 'holding' ? t('holdings.totalValue') : t('holdings.unitPrice')
  // Seven periods in words do not fit a phone's row: there, the short marks of a stock app
  // ("1M", "1A"), each segment as wide as its mark.
  const rangeLabel = (r: HoldingRange) =>
    r === 'YTD' ? String(now.getFullYear()) : t(isPhone ? `holdings.rangesShort.${r}` : `holdings.ranges.${r}`)

  return (
    <>
      <DetailPanel
        isOpen={line != null}
        onClose={onClose}
        title={shown?.name ?? ''}
        subtitle={shown
          ? [shownTicker(shown.ticker), t(accountTypeLabelKey(shown.accountType))].filter(Boolean).join(' · ')
          : undefined}
        width={560}
      >
        {shown && (
          <div className="flex min-w-0 flex-col gap-6">
            {!valuationOnly && (
              <SegmentedControl
                label={t('holdings.chartShows')}
                value={mode}
                onChange={(v) => setMode(v as ChartMode)}
                layout="fill"
              >
                <SegmentedControlItem value="price" label={t('holdings.assetPrice')} />
                <SegmentedControlItem value="holding" label={t('holdings.myPosition')} />
              </SegmentedControl>
            )}

            <div className="flex flex-col gap-4">
              <div className="flex items-center gap-3">
                {shown.ticker && !valuationOnly && (
                  <HoldingLogo
                    logoUrl={shown.logoUrl}
                    logoUrlDark={shown.logoUrlDark}
                    ticker={shown.ticker}
                    name={shown.name}
                    className="size-11 [&_[data-slot=avatar-fallback]]:text-sm"
                  />
                )}
                <div className="flex min-w-0 flex-col gap-1">
                  <Text type="label" color="secondary">{valueLabel}</Text>
                  <Text type="display-3" weight="semibold" hasTabularNumbers>{money.amount(headline)}</Text>
                </div>
              </div>
              {!valuationOnly && (
                <>
                  {delta != null && (
                    <PeriodChange delta={delta} share={share} period={t(`holdings.periodChange.${range}`)} />
                  )}
                  <SegmentedControl
                    label={t('dashboard.period')}
                    value={range}
                    onChange={(v) => setRange(v as HoldingRange)}
                    size="sm"
                    layout="fill"
                  >
                    {RANGES.map((r) => (
                      <SegmentedControlItem key={r} value={r} label={rangeLabel(r)} className={isPhone ? 'flex-auto' : undefined} />
                    ))}
                  </SegmentedControl>
                  {isLoading || points == null ? (
                    <Skeleton height={220} />
                  ) : points.length < 2 ? (
                    <div className="flex h-[220px] items-center justify-center">
                      <Text color="secondary">{t(is24H ? 'dashboard.marketsClosed' : 'dashboard.noHistoryForRange')}</Text>
                    </div>
                  ) : (
                    <ValueChart
                      points={points}
                      label={valueLabel}
                      planLabel={invested != null ? t('holdings.capitalInvested') : undefined}
                    />
                  )}
                  {followed && points != null && points.length >= 2 && (
                    <Text type="supporting" color="secondary">{t('holdings.followedPrice', { target: followed })}</Text>
                  )}
                </>
              )}
            </div>

            <FactTable>
              <FactRow label={t('holdings.quantity')} value={<><span className="tabular-nums">{hasUnknownFundQuantity(shown.ticker, shown.quantity) ? '—' : money.quantity(formatQuantity(shown.quantity))}</span></>} />
              <FactRow label={t('holdings.capitalInvested')} value={shown.costBasisEur != null ? (
                  <span className="flex flex-col">
                    <span className="tabular-nums">{money.amount(shown.costBasisEur)}</span>
                    {shown.averageBuyIn != null && (
                      <Text type="supporting" color="secondary" hasTabularNumbers>
                        {money.amount(shown.averageBuyIn)} {t('holdings.perShare')}
                      </Text>
                    )}
                  </span>
                ) : '–'} />
              {/* Since the money went in, not over the period: named, and apart from the change
                  under the figure. Its share goes under it, as the price per share goes under
                  what went in. */}
              {shown.pnlEur != null && (
                <FactRow label={t('accounts.unrealisedGain')} value={<><span className={cn('flex flex-col tabular-nums', signedAmountClass(shown.pnlEur))}>
                    <span>{shown.pnlEur > 0 ? '+' : ''}{money.amount(shown.pnlEur)}</span>
                    {shown.pnlPercent != null && (
                      <span className="text-sm">{formatPercent(shown.pnlPercent, { signed: true })}</span>
                    )}
                  </span></>} />
              )}
              <FactRow label={t('holdings.account')} value={canNavigateToAccount && accountPath ? (
                  <Link
                    to={accountPath}
                    state={buildBackState(location)}
                    onClick={onClose}
                    className="text-primary underline-offset-4 hover:underline"
                  >
                    {shown.accountName}
                  </Link>
                ) : shown.accountName} />
              {insight?.assetType && insight.assetType !== 'UNKNOWN' && (
                <FactRow
                  label={t('holdings.kind')}
                  value={insight.followed
                    ? t('holdings.kindFollowed', {
                        kind: t(`holdings.insight.assetTypes.${insight.assetType}`),
                        target: insight.followed,
                      })
                    : t(`holdings.insight.assetTypes.${insight.assetType}`)}
                />
              )}
              <FactRow label={t('holdings.lastUpdated')} value={shown.priceUpdatedAt ? formatDate(shown.priceUpdatedAt) : '–'} />
            </FactTable>

            {!valuationOnly && <HoldingInsightSection ticker={shown.ticker} name={shown.name} open={line != null} line={priceLine} />}

            {/* Two corrections a member rarely needs, folded away: the price a line without a
                quote of its own follows, and how the security is classified. */}
            {shown.ticker && !valuationOnly && (
              <div className="border-t border-border pt-2">
                <Collapsible trigger={<Text weight="semibold">{t('holdings.advanced')}</Text>} defaultIsOpen={false}>
                  <div className="flex flex-col gap-5 pt-2">
                    {/* Only the history of synced PEA and securities accounts reads a price alias yet. */}
                    {PRICE_ALIAS_ACCOUNT_TYPES.has(shown.accountType) && (
                      <HoldingPriceAliasField
                        // A new line starts from its own alias, not the previous line's draft or error.
                        key={`${shown.accountId}:${shown.ticker}`}
                        accountId={shown.accountId}
                        ticker={shown.ticker}
                        open={line != null}
                      />
                    )}
                    <div>
                      <Button
                        label={t('analysis.classification.action')}
                        variant="secondary"
                        icon={<Icon icon={Tag} />}
                        onClick={() => setClassifying(true)}
                        className="picsou-touch-hit"
                      />
                    </div>
                  </div>
                </Collapsible>
              </div>
            )}
          </div>
        )}
      </DetailPanel>

      {/* Over the panel, which stays open beneath: both are Astryx layers, stacked in order. */}
      <HoldingClassificationModal
        open={line != null && classifying}
        accountId={shown?.accountId ?? null}
        ticker={shown?.ticker ?? null}
        name={shown?.name}
        onClose={() => setClassifying(false)}
      />
    </>
  )
}
