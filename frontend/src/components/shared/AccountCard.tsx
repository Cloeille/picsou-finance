import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { useMoney } from '@/hooks/use-money'
import { Warning } from '@phosphor-icons/react'
import type { CSSProperties, ReactNode } from 'react'
import type { Account, PropertyKind } from '@/types/api'
import { Card, CardContent, CardFooter } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { AccountTypeBadge } from '@/components/shared/AccountTypeBadge'
import { Avatar, AvatarImage, AvatarFallback } from '@/components/ui/avatar'
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui/tooltip'
import { NEGATIVE_AMOUNT_CLASS } from '@/lib/money'
import {
  cn,
  FRESHNESS_TEXT_CLASS,
  formatDate,
  formatPercent,
  formatSince,
  freshnessLevel,
  type FreshnessLevel,
} from '@/lib/utils'
import { SYNC_FRESHNESS_BOUNDS_MS, VALUATION_FRESHNESS_BOUNDS_MS } from '@/lib/constants'
import { logoKeyUrl, providerLogoUrl } from '@/lib/provider-logos'
import { PROPERTY_KIND_ICONS } from '@/lib/property-icons'
import { useInstitutionLogoUrl } from '@/features/accounts/hooks'

interface AccountCardProps {
  account: Account
  /** A closed peer loan: still in the list under Receivables, but no longer active. */
  closed?: boolean
  /** Optional in-flow action bar (e.g. reorder/collapse controls), never overlapping the header. */
  footer?: ReactNode
  /** Preferred navigation target: renders the account title as a stretched Link over the card. */
  to?: string
  onClick?: () => void
}

/**
 * Levels that earn the warning icon and its tooltip, on top of the colour. Colour alone
 * carries no meaning for a colour-blind reader, and live prices keep the numbers moving --
 * so without an explicit signal a dead provider session looks perfectly healthy.
 */
const WARNING_LEVELS: ReadonlySet<FreshnessLevel> = new Set<FreshnessLevel>(['stale', 'old'])

/**
 * The bundled asset the account itself points at (a wallet's `logoKey`) when it has one, else
 * the provider's own logo when the connector supplied one (Enable Banking), else the brand
 * asset bundled for that provider, else the account's color.
 */
function AccountAvatar(
  { logoKey, logoUrl, provider, institutionLogoSrc, color }:
    { logoKey: string | null; logoUrl: string | null; provider: string | null; institutionLogoSrc: string | null; color: string },
) {
  // The account's own key first: it is the only one a user picked by hand, so it outranks
  // both the connector's logo and the provider map.
  // The aggregator's own logo (none is bundled for SimpleFIN) never beats a brand asset, so
  // the bank behind the bridge is the last thing tried before the colour.
  const src = logoKeyUrl(logoKey) ?? logoUrl ?? providerLogoUrl(provider) ?? institutionLogoSrc
  return (
    <Avatar className="mt-1 size-10 shrink-0 bg-white">
      {src && <AvatarImage src={src} alt="" className="object-contain p-1" />}
      <AvatarFallback style={{ backgroundColor: color }} />
    </Avatar>
  )
}

/**
 * A property has no provider to borrow a logo from, so its kind is its mark: the account
 * color tints the disc and the glyph says what the asset is, which is what makes a house
 * tellable from a parking space at a glance in the grid.
 *
 * The glyph is the same hue as the disc, pushed to a readable lightness per theme with the
 * relative color syntax the theme ADR prescribes — the account palette runs from indigo to
 * yellow, and a raw yellow-500 mark on its own pale tint would be barely visible in light
 * mode.
 */
function PropertyAvatar({ kind, color }: { kind: PropertyKind; color: string }) {
  const Icon = PROPERTY_KIND_ICONS[kind]
  return (
    <Avatar className="mt-1 size-10 shrink-0">
      <AvatarFallback
        style={{ '--account-color': color } as CSSProperties}
        className="bg-[color-mix(in_oklch,var(--account-color)_16%,var(--card))] text-[color:oklch(from_var(--account-color)_calc(l_-_0.18)_c_h)] dark:text-[color:oklch(from_var(--account-color)_calc(l_+_0.12)_c_h)]"
      >
        <Icon className="size-5" data-property-icon={kind} aria-hidden />
      </AvatarFallback>
    </Avatar>
  )
}

export function AccountCard({ account, closed = false, footer, to, onClick }: AccountCardProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const institutionLogoUrl = useInstitutionLogoUrl()
  const isLoan = account.type === 'LOAN'
  const property = account.type === 'REAL_ESTATE' ? account.realEstate : undefined
  const propertyKind = property?.propertyKind ?? null

  // Every card reads the same way top to bottom: mark, name, who or what it is, balance,
  // when the figure was last refreshed. A property is manual, so it has no provider and no
  // lastSyncedAt to fill the middle and bottom lines -- its kind and city stand in for the
  // provider, and the valuation date for the sync date. Unrealised gain used to sit between
  // them, which no other account type shows; it lives on the detail page and the real-estate
  // summary card instead.
  const subtitle = property
    ? [propertyKind && t(`property.kind.${propertyKind}`), property.city]
        .filter(Boolean)
        .join(' · ')
    : account.institution
      // A bridge is not a bank: say which bank this is, and that the bridge delivered it.
      ? `${account.institution.name} · ${t('accounts.viaProvider', { provider: account.provider })}`
      : account.provider

  // Lazy initializer keeps the impure Date.now() out of render; the slow tick
  // lets a long-lived tab cross a threshold without a remount (the whole point
  // of the badge is catching sessions that die while the app sits open).
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 5 * 60 * 1000)
    return () => clearInterval(id)
  }, [])

  // A valuation is judged on its own scale, not the sync one: property estimates refresh
  // monthly against sources that move twice a year, so a 40-day-old figure is healthy where a
  // 40-day-old bank balance is not. Both are graded, though -- age is age, and an estimate
  // nobody has refreshed in six months is worth seeing.
  const freshness = property?.lastValuedAt
    ? { label: t('accounts.lastValuation'), date: property.lastValuedAt, bounds: VALUATION_FRESHNESS_BOUNDS_MS }
    : account.lastSyncedAt
      ? { label: t('accounts.lastSync'), date: account.lastSyncedAt, bounds: SYNC_FRESHNESS_BOUNDS_MS }
      : null

  const level = freshness ? freshnessLevel(freshness.date, freshness.bounds, now) : 'unknown'
  // The warning names a dead provider session and tells the user to reconnect, which is
  // meaningless for a figure they type in themselves. Manual accounts still get the colour.
  const warn = !account.isManual && WARNING_LEVELS.has(level)

  const interactiveButton = !to && Boolean(onClick)

  return (
    <Card
      role={interactiveButton ? 'button' : undefined}
      tabIndex={interactiveButton ? 0 : undefined}
      className={cn('h-full transition-colors', (to || onClick) && 'cursor-pointer hover:bg-muted/20', to && 'relative', closed && 'opacity-70')}
      onClick={!to ? onClick : undefined}
      onKeyDown={interactiveButton && onClick ? (e) => {
        if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); onClick() }
      } : undefined}
    >
      <CardContent className="flex flex-1 items-start gap-3">
        {propertyKind ? (
          <PropertyAvatar kind={propertyKind} color={account.color} />
        ) : (
          <AccountAvatar
            logoKey={account.logoKey}
            logoUrl={account.logoUrl}
            provider={account.provider}
            institutionLogoSrc={institutionLogoUrl(account)}
            color={account.color}
          />
        )}
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            {to ? (
              <Link to={to} className="truncate font-medium after:absolute after:inset-0">
                {account.name}
              </Link>
            ) : (
              <span className="truncate font-medium">{account.name}</span>
            )}
            <AccountTypeBadge type={account.type} />
            {closed && <Badge variant="secondary">{t('peerLoan.summary.closed')}</Badge>}
            {/* Present only below 100%, so the balance above is knowingly a shared figure. */}
            {account.sharePercent != null && (
              <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
                {formatPercent(Number(account.sharePercent), { fractionDigits: 0 })}
              </span>
            )}
          </div>
          {subtitle && (
            <p className="truncate text-xs text-muted-foreground">{subtitle}</p>
          )}
          <div className="mt-2">
            <CurrencyDisplay
              value={isLoan ? -account.currentBalanceEur : account.currentBalanceEur}
              currency={account.currency}
              className={cn('text-lg font-semibold', isLoan && NEGATIVE_AMOUNT_CLASS)}
            />
          </div>
          {isLoan && account.debt && (
            <p className="mt-1 text-xs text-muted-foreground">
              {t('common.labelColon', { label: t('debt.borrowedAmount') })}{' '}
              <span className="text-foreground tabular-nums">{money.amount(account.debt.borrowedAmount)}</span>
            </p>
          )}
          {freshness && (
            warn ? (
              <TooltipProvider>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <p className={`relative z-10 mt-1 flex w-fit items-center gap-1 text-xs ${FRESHNESS_TEXT_CLASS[level]}`}>
                      <Warning className="size-3 shrink-0" />
                      {t('accounts.syncedSince', { time: formatSince(freshness.date, t) })}
                    </p>
                  </TooltipTrigger>
                  <TooltipContent className="max-w-xs">{t('accounts.syncStaleTooltip')}</TooltipContent>
                </Tooltip>
              </TooltipProvider>
            ) : (
              <p className={`mt-1 text-xs ${FRESHNESS_TEXT_CLASS[level]}`}>
                {t('common.labelColon', { label: freshness.label })} {formatDate(freshness.date)}
              </p>
            )
          )}
        </div>
      </CardContent>
      {footer && (
        <CardFooter
          className="relative z-10 justify-end gap-1 border-t border-border/60 pt-3"
          onClick={(e) => e.stopPropagation()}
        >
          {footer}
        </CardFooter>
      )}
    </Card>
  )
}
