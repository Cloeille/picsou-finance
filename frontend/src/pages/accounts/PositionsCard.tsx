import { useCallback, useDeferredValue, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { MagnifyingGlass, PiggyBank, Warning } from '@phosphor-icons/react'
import { useCrowdfundingLoansByAccount, usePortfolio, type PortfolioLine } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { signedAmountClass } from '@/lib/money'
import { cn, FRESHNESS_TEXT_CLASS, formatDate, formatPercent, formatQuantity } from '@/lib/utils'
import { formatApiError } from '@/lib/errors'
import { ErrorState } from '@/components/shared/ErrorState'
import { RefreshFailed } from '@/components/shared/RefreshFailed'
import { SlowLoadingNotice } from '@/components/shared/SlowLoadingNotice'
import { HoldingDetailSheet } from '@/components/shared/HoldingDetailSheet'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { ASSET_GROUP_OF } from '@/features/accounts/asset-groups'
import { GROUP_ICON } from './AccountRow'
import { PlatformLoanSheet } from '@/components/crowdfunding/PlatformLoanSheet'
import { isCollectingLine, isPlatformLoanLine, linePlatformName, loanForLine } from '@/components/crowdfunding/platform-line'
import { bundledHoldingLogoUrl } from '@/lib/provider-logos'

/** Past a phone screen of rows, a search earns its place; below it, it is one more control. */
const SEARCH_FROM = 9

interface PositionsCardProps {
  /** The accounts of the open tab: only their positions are listed. */
  accountIds: ReadonlySet<number>
}

/**
 * What the open tab's investment accounts hold, one row per line, largest first.
 *
 * It replaces a "Patrimoine" card with type pills of its own over the page's tabs, "Value" on
 * every row, a coloured dot and a type badge per line, and a "Euros" line that added the current
 * and savings accounts the list above already shows. The tab now filters it; the header names
 * the two figures once; a price is flagged only when it is not today's.
 */
export function PositionsCard({ accountIds }: PositionsCardProps) {
  const { t } = useTranslation()
  const { data, isLoading, isError, error, refetch } = usePortfolio()
  const [search, setSearch] = useState('')
  const deferredSearch = useDeferredValue(search)
  const [selected, setSelected] = useState<PortfolioLine | null>(null)
  const open = useCallback((line: PortfolioLine) => setSelected(line), [])

  const lines = useMemo(
    () =>
      (data ?? [])
        .filter((line) => line.accountId != null && accountIds.has(line.accountId))
        .sort((a, b) => b.valueEur - a.valueEur),
    [data, accountIds],
  )
  // A platform's loan reads 0 % by construction (worth the capital it still owes): its gain is
  // the loan's own, interest over what was invested, from its account's loans.
  const crowdfundingIds = useMemo(
    () => [...new Set(lines.filter(isPlatformLoanLine).map((line) => line.accountId))],
    [lines],
  )
  const loansByAccount = useCrowdfundingLoansByAccount(crowdfundingIds)
  const searchable = lines.length >= SEARCH_FROM
  const shown = useMemo(() => {
    // A search typed on a longer tab stays in the field's state; a tab short enough to show no
    // field must not stay filtered by a query the member can no longer see.
    const query = searchable ? deferredSearch.trim().toLowerCase() : ''
    if (!query) return lines
    return lines.filter((line) =>
      [line.nameKey ? t(line.nameKey) : line.name, line.ticker ?? '', line.accountName].some((text) =>
        text.toLowerCase().includes(query),
      ),
    )
  }, [lines, searchable, deferredSearch, t])

  if (isLoading) {
    return (
      <Card padding={5}>
        <SlowLoadingNotice />
        <div className="space-y-4" aria-busy>
          <Skeleton width={120} height={24} />
          {Array.from({ length: 3 }).map((_, index) => (
            <Skeleton key={index} height={48} />
          ))}
        </div>
      </Card>
    )
  }

  // Shown rather than hidden: an empty card would read as "nothing held", the wrong conclusion
  // when the positions could not be loaded.
  if (isError && !data) {
    return (
      <Card padding={5}>
        <Heading level={2}>{t('accounts.positions.title')}</Heading>
        <ErrorState title={t('error.crashTitle')} message={formatApiError(error, t)} onRetry={() => void refetch()} />
      </Card>
    )
  }

  if (lines.length === 0) return null

  return (
    <Card padding={5}>
      {/* The lines below were read before: they stay, and the card says the refresh failed. */}
      {isError && <div className="mb-4"><RefreshFailed onRetry={() => refetch()} /></div>}
      <List
        className="picsou-list-ends-card"
        density="compact"
        edge="outset"
        hasDividers
        header={
          <div className="mb-1 flex flex-col gap-3">
            {/* Wraps as a whole: where the names do not fit beside the title (German on a phone),
                they take their own line, still over the figures, rather than leave a word behind. */}
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
              <Heading level={2}>{t('accounts.positions.title')}</Heading>
              {/* Named once for every row: the value, and the gain since each line was bought. */}
              <Text type="supporting" color="secondary" className="ms-auto text-end">
                {t('accounts.positions.columns')}
              </Text>
            </div>
            {searchable && (
              <TextInput
                type="search"
                label={t('accounts.positions.search')}
                isLabelHidden
                placeholder={t('accounts.positions.search')}
                startIcon={MagnifyingGlass}
                value={search}
                onChange={setSearch}
                hasClear
              />
            )}
          </div>
        }
      >
        {shown.map((line) => (
          <PositionRow
            key={line.id}
            line={line}
            onOpen={line.isCash ? undefined : open}
            loanGainPercent={isPlatformLoanLine(line) ? loanForLine(loansByAccount.get(line.accountId), line)?.gainPercent ?? null : undefined}
          />
        ))}
      </List>
      {shown.length === 0 && (
        <Text type="supporting" color="secondary" className="block py-4 text-center">
          {t('common.noResults')}
        </Text>
      )}
      {/* A platform's loan opens its loan's sheet, as from its account's positions; a subscription
          still in collection, which no loan carries yet, the position's. */}
      {selected && (isPlatformLoanLine(selected) && !isCollectingLine(selected) ? (
        <PlatformLoanSheet
          line={selected}
          onClose={() => setSelected(null)}
          fallback={<HoldingDetailSheet line={selected} onClose={() => setSelected(null)} />}
        />
      ) : (
        <HoldingDetailSheet line={selected} onClose={() => setSelected(null)} />
      ))}
    </Card>
  )
}

/**
 * The issuer's or the coin's mark when one is known. Otherwise, as an account without a logo, a
 * neutral disc with the kind of asset: a euro fund's guaranteed capital, or its account's family.
 */
function PositionMark({ line, name }: { line: PortfolioLine; name: string }) {
  const kind = line.isCash ? 'EURO_FUND' : ASSET_GROUP_OF[line.accountType]
  const Glyph = line.isCash ? PiggyBank : GROUP_ICON[ASSET_GROUP_OF[line.accountType]]
  const glyph = <Glyph className="size-5" aria-hidden data-position-mark={kind} />
  // A euro fund has no issuer, so no mark to look up.
  if (line.isCash) {
    return (
      <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground">
        {glyph}
      </span>
    )
  }
  return (
    <HoldingLogo
      // A platform's line takes the platform's mark, found from its ticker, and is read as the
      // platform's name, not its internal ticker.
      logoUrl={line.logoUrl ?? (isPlatformLoanLine(line) ? bundledHoldingLogoUrl(line.ticker) : null)}
      logoUrlDark={line.logoUrlDark}
      ticker={linePlatformName(line.ticker) ?? line.ticker ?? name}
      name={name}
      fallback={glyph}
      // A logo sits on white inside a hairline, the glyph on a plain disc: an account's mark does the same.
      className="size-10 not-has-[img]:after:hidden has-[img]:bg-white [&>[data-slot=avatar-fallback]]:text-muted-foreground"
    />
  )
}

/**
 * One line: its mark, its name, what and where it is in two words ("NVDA · PEA", "0.032 BTC ·
 * Wallet"), its value and, under it, its gain. A share's count made a third word, and a run of
 * three read as a chain: it is in the position's sheet. A coin's count is its name in its own
 * unit, so it stays. A euro fund has no ticker, quantity or detail sheet.
 */
function PositionRow({ line, onOpen, loanGainPercent }: {
  line: PortfolioLine
  onOpen?: (line: PortfolioLine) => void
  /** A platform's loan: its own gain, null while unknown; undefined for any other line. */
  loanGainPercent?: number | null
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const name = line.nameKey ? t(line.nameKey) : line.name
  const quantity = line.quantity > 0 ? money.quantity(formatQuantity(line.quantity)) : null
  // A coin is counted in its own unit ("0,032 BTC"); "0,032 shares" of Bitcoin meant nothing.
  const inCoins = ASSET_GROUP_OF[line.accountType] === 'CRYPTO' && line.ticker != null
  // A crowdfunding platform's loan: its ticker is an internal key, and its gain is the loan's own
  // (the line's reads 0 by construction, worth the capital it still owes).
  const platformLoan = isPlatformLoanLine(line)
  const gainPercent = platformLoan ? loanGainPercent ?? null : line.pnlPercent
  const what = [
    line.isCash || platformLoan ? null : inCoins ? quantity && `${quantity} ${line.ticker}` : line.ticker,
    line.accountName,
  ]
    .filter(Boolean)
    .join(' · ')

  return (
    <ListItem
      // A crypto exchange can list a hundred lines: rows off screen skip layout and paint.
      className="[contain-intrinsic-size:auto_52px] [content-visibility:auto]"
      onClick={onOpen ? () => onOpen(line) : undefined}
      startContent={<PositionMark line={line} name={name} />}
      // A node, not a string: Astryx cuts a string label on one line ("iShares Core MSCI…"), and
      // the name wraps rather than being cut, as an account's does.
      label={<span>{name}</span>}
      description={
        <span className="flex flex-col gap-0.5">
          <span data-position-what>{what}</span>
          {/* Only a price that is not today's is worth a line: a live one needs none. */}
          {line.priceStale && line.priceAsOf && (
            <span className={cn('flex items-center gap-1 text-xs', FRESHNESS_TEXT_CLASS.stale)}>
              <Warning className="size-3.5 shrink-0" aria-hidden />
              {t('accounts.positions.priceFrom', { date: formatDate(line.priceAsOf) })}
            </span>
          )}
        </span>
      }
      endContent={
        <span className="flex flex-col items-end gap-0.5">
          <Text weight="medium" hasTabularNumbers>
            {money.amount(line.valueEur)}
          </Text>
          {gainPercent != null && (
            <Text type="supporting" hasTabularNumbers>
              {/* The header names it for the eye; a screen reader reaches the row on its own. */}
              <span className="sr-only">{t('accounts.unrealisedGain')} </span>
              <span className={signedAmountClass(gainPercent)}>
                {formatPercent(gainPercent, { signed: true })}
              </span>
            </Text>
          )}
        </span>
      }
    />
  )
}
