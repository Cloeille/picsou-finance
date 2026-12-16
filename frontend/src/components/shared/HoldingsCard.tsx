import { memo, useCallback, useDeferredValue, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { isGroupamaFund } from '@/features/accounts/employee-savings'
import { useMoney } from '@/hooks/use-money'
import { usePortfolio, type PortfolioLine } from '@/features/accounts/hooks'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { PriceFreshnessDot } from '@/components/shared/PriceFreshnessDot'
import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import {
  Item,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemGroup,
  ItemTitle,
} from '@/components/ui/item'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { MagnifyingGlass, TrendUp, TrendDown } from '@phosphor-icons/react'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent, formatQuantity } from '@/lib/utils'
import { HOLDINGS_CASH_ACCOUNT_TYPES, accountTypeLabelKey } from '@/lib/constants'
import { ErrorState } from '@/components/shared/ErrorState'
import { formatApiError } from '@/lib/errors'
import { HoldingDetailSheet } from '@/components/shared/HoldingDetailSheet'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import type { Account } from '@/types/api'

type FilterType = 'all' | Account['type'] | 'cash'

const FILTER_TABS: { value: FilterType; labelKey: string; match: (type: Account['type']) => boolean }[] = [
  { value: 'all', labelKey: 'dashboard.allHoldings', match: () => true },
  { value: 'PEA', labelKey: 'accountTypes.pea', match: (t) => t === 'PEA' },
  { value: 'COMPTE_TITRES', labelKey: 'accountTypes.compteTitres', match: (t) => t === 'COMPTE_TITRES' },
  { value: 'BROKERAGE', labelKey: 'accountTypes.brokerage', match: (t) => t === 'BROKERAGE' },
  { value: 'CRYPTO', labelKey: 'accountTypes.crypto', match: (t) => t === 'CRYPTO' },
  { value: 'cash', labelKey: 'portfolio.cash', match: (t) => HOLDINGS_CASH_ACCOUNT_TYPES.includes(t) },
]

const HoldingsItem = memo(function HoldingsItem({
  line,
  onSelect,
}: {
  line: PortfolioLine
  onSelect?: (line: PortfolioLine) => void
}) {
  const money = useMoney()
  const { t } = useTranslation()
  const displayName = line.nameKey ? t(line.nameKey) : line.name
  // The logo takes the ticker box's place, so the ticker moves into the description.
  const displayTicker = isGroupamaFund(line.ticker) ? null : line.ticker
  const logoTicker = !line.isCash && line.logoUrl ? displayTicker : null
  const description = [
    logoTicker,
    line.quantity > 0 ? `${money.quantity(formatQuantity(line.quantity))} ${t('dashboard.shares')}` : null,
    line.accountName,
  ].filter(Boolean).join(' · ')
  const handleActivate = onSelect ? () => onSelect(line) : undefined

  return (
    <div
      role="listitem"
      className="-m-1.5 p-1.5 [content-visibility:auto] [contain-intrinsic-size:auto_76px]"
    >
      <Item
        variant="muted"
        role={handleActivate ? 'button' : undefined}
        tabIndex={handleActivate ? 0 : undefined}
        className={cn(handleActivate && 'cursor-pointer hover:bg-muted/50 transition-colors')}
        onClick={handleActivate}
        onKeyDown={handleActivate ? (e) => {
          if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); handleActivate() }
        } : undefined}
      >
      <ItemMedia>
        {logoTicker ? (
          <HoldingLogo
            logoUrl={line.logoUrl}
            logoUrlDark={line.logoUrlDark}
            ticker={logoTicker}
            name={displayName}
            className="size-12"
          />
        ) : (
          <div className="flex size-12 items-center justify-center rounded-lg border text-sm font-semibold">
            {displayTicker ? displayTicker.slice(0, 4) : line.name.slice(0, 3).toUpperCase()}
          </div>
        )}
      </ItemMedia>
      {/* The account-type badge sits under the description on a list narrower than 30rem and
          beside the value from there: in a 380px card the badge, its gap and the value took 207px
          and left "iShares Core S&P 500" 80px, a word a line. Only one badge is displayed at a
          time, and `hidden` keeps the other out of the accessibility tree. */}
      <ItemContent>
        <ItemTitle>{displayName}</ItemTitle>
        <ItemDescription className="text-sm">{description}</ItemDescription>
        <Badge variant="outline" className="mt-1 @[30rem]:hidden">
          {t(accountTypeLabelKey(line.accountType))}
        </Badge>
      </ItemContent>
      <div className="flex shrink-0 items-center gap-6">
        <Badge variant="outline" className="hidden @[30rem]:inline-flex">
          {t(accountTypeLabelKey(line.accountType))}
        </Badge>
        <div className="flex flex-col items-end gap-0.5">
          <span className="text-sm text-muted-foreground">
            {t('portfolio.value')}
          </span>
          <div className="inline-flex items-center gap-1.5">
            <PriceFreshnessDot
              priceUpdatedAt={line.priceUpdatedAt}
              staleAsOf={line.priceStale ? line.priceAsOf : null}
            />
            <CurrencyDisplay value={line.valueEur} className="font-medium tabular-nums" />
          </div>
          {line.pnlPercent != null && (
            <span
              className={cn(
                'inline-flex items-center gap-1 text-xs font-medium tabular-nums',
                signedAmountClass(line.pnlPercent),
              )}
            >
              {line.pnlPercent >= 0
                ? <TrendUp className="size-3" />
                : <TrendDown className="size-3" />}
              {formatPercent(line.pnlPercent, { signed: true })}
            </span>
          )}
        </div>
      </div>
      </Item>
    </div>
  )
})

export function HoldingsCard() {
  const { t } = useTranslation()
  const { data: lines, isLoading, isError, error, refetch } = usePortfolio()
  const [search, setSearch] = useState('')
  const deferredSearch = useDeferredValue(search)
  const [filter, setFilter] = useState<FilterType>('all')
  const [selectedLine, setSelectedLine] = useState<PortfolioLine | null>(null)
  const handleSelectLine = useCallback((line: PortfolioLine) => setSelectedLine(line), [])

  const filtered = useMemo(() => {
    let result = lines ?? []
    const tab = FILTER_TABS.find(f => f.value === filter)
    if (tab) {
      result = result.filter(l => tab.match(l.accountType))
    }
    if (deferredSearch) {
      const q = deferredSearch.toLowerCase()
      result = result.filter(l =>
        (l.nameKey ? t(l.nameKey) : l.name).toLowerCase().includes(q) ||
        (l.ticker ?? '').toLowerCase().includes(q) ||
        l.accountName.toLowerCase().includes(q),
      )
    }
    return [...result].sort((a, b) => b.valueEur - a.valueEur)
  }, [lines, filter, deferredSearch, t])

  if (isLoading) {
    return (
      <Card>
        <CardHeader>
          <div className="flex flex-wrap items-center gap-3">
            <Skeleton className="h-5 w-36" />
            <Skeleton className="h-7 w-60 max-w-sm" />
          </div>
          <div className="flex gap-1">
            {Array.from({ length: 5 }).map((_, i) => (
              <Skeleton key={i} className="h-7 w-20" />
            ))}
          </div>
        </CardHeader>
        <CardContent>
          <div className="space-y-2">
            {Array.from({ length: 4 }).map((_, i) => (
              <Skeleton key={i} className="h-16 w-full rounded-xl" />
            ))}
          </div>
        </CardContent>
      </Card>
    )
  }

  // Rendered rather than hidden: an empty dashboard card reads as "nothing to show",
  // which is exactly the wrong conclusion when the holdings could not be loaded.
  if (isError) {
    return (
      <Card>
        <CardHeader>
          <CardTitle>{t('dashboard.holdings')}</CardTitle>
        </CardHeader>
        <CardContent>
          <ErrorState
            title={t('error.crashTitle')}
            message={formatApiError(error, t)}
            onRetry={() => void refetch()}
          />
        </CardContent>
      </Card>
    )
  }

  if (!lines || lines.length === 0) return null

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('dashboard.holdings')}</CardTitle>
        <div className="flex flex-wrap items-center gap-3">
          <div className="relative max-w-sm flex-1">
            <MagnifyingGlass className="absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
            <Input
              placeholder={t('dashboard.searchHoldings')}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              className="pl-9"
            />
          </div>
          <div
            role="group"
            aria-label={t('dashboard.holdings')}
            className="inline-flex flex-wrap items-center gap-1 rounded-lg border border-border/60 bg-background/80 p-1"
          >
            {FILTER_TABS.map(tab => (
              <button
                key={tab.value}
                type="button"
                aria-pressed={filter === tab.value}
                onClick={() => setFilter(tab.value)}
                className={cn(
                  'inline-flex h-8 items-center justify-center whitespace-nowrap rounded-md px-3.5 text-sm font-medium transition-[background-color,color]',
                  filter === tab.value
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:text-foreground',
                )}
              >
                {t(tab.labelKey)}
              </button>
            ))}
          </div>
        </div>
      </CardHeader>
      <CardContent>
        <ItemGroup className="@container">
          {filtered.map(line => (
            <HoldingsItem
              key={line.id}
              line={line}
              onSelect={line.isCash ? undefined : handleSelectLine}
            />
          ))}
        </ItemGroup>
        {filtered.length === 0 && lines.length > 0 && (
          <p className="py-4 text-center text-sm text-muted-foreground">{t('common.noResults')}</p>
        )}
      </CardContent>

      {selectedLine && (
        <HoldingDetailSheet line={selectedLine} onClose={() => setSelectedLine(null)} />
      )}
    </Card>
  )
}
