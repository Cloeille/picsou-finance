import { useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import {
  Bank,
  ArrowsClockwise,
  ChartLineUp,
  Coins,
  CreditCard,
  CurrencyBtc,
  Buildings,
  HandCoins,
  PiggyBank,
  Receipt,
  UsersThree,
  Wallet,
  Warning,
  type Icon as PhosphorIcon,
} from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { useInstitutionLogoUrl } from '@/features/accounts/hooks'
import { ASSET_GROUP_OF, type AssetGroup } from '@/features/accounts/asset-groups'
import { SYNC_FRESHNESS_BOUNDS_MS, VALUATION_FRESHNESS_BOUNDS_MS, accountTypeLabelKey } from '@/lib/constants'
import { logoKeyUrl, providerLogoUrl } from '@/lib/provider-logos'
import { PROPERTY_KIND_ICONS } from '@/lib/property-icons'
import {
  cn,
  FRESHNESS_TEXT_CLASS,
  formatDate,
  formatPercent,
  formatSince,
  freshnessLevel,
} from '@/lib/utils'
import type { Account, AccountType, PeerLoanOverviewEntry } from '@/types/api'
import { listedAmount } from './account-list'

/**
 * The mark of an account with no logo: what kind of money it holds, never a colour of its own.
 * The positions card draws a holding without a mark the same way.
 */
export const GROUP_ICON: Record<AssetGroup, PhosphorIcon> = {
  CHECKING: Bank,
  SAVINGS: PiggyBank,
  STOCKS: ChartLineUp,
  CRYPTO: CurrencyBtc,
  METALS: Coins,
  REAL_ESTATE: Buildings,
  CROWDFUNDING: UsersThree,
  RECEIVABLES: HandCoins,
  OTHER: Wallet,
  DEBTS: Receipt,
}
const TYPE_ICON: Partial<Record<AccountType, PhosphorIcon>> = {
  CREDIT_CARD: CreditCard,
}

/**
 * The account's logo when it has one: the key the member picked, the connector's logo, the
 * brand asset bundled for its provider, then the bank behind a bridge. Otherwise a neutral disc
 * with the kind of property or the family of the account. The old cards fell back to the
 * account's own colour, a hue that meant nothing.
 */
function AccountMark({ account }: { account: Account }) {
  const institutionLogoUrl = useInstitutionLogoUrl()
  // The address that failed, not a flag: a flag would latch, and hide a logo that arrives later
  // (a backfilled bank logo, a new logo key) behind the glyph for good.
  const [failedSrc, setFailedSrc] = useState<string | null>(null)
  const kind = account.type === 'REAL_ESTATE' ? (account.realEstate?.propertyKind ?? null) : null
  const src = kind
    ? null
    : (logoKeyUrl(account.logoKey) ??
      account.logoUrl ??
      providerLogoUrl(account.provider) ??
      institutionLogoUrl(account))

  if (src && src !== failedSrc) {
    return (
      <span className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-full border border-border bg-white">
        <img src={src} alt="" className="size-full object-contain p-1" onError={() => setFailedSrc(src)} />
      </span>
    )
  }
  const Glyph = kind ? PROPERTY_KIND_ICONS[kind] : (TYPE_ICON[account.type] ?? GROUP_ICON[ASSET_GROUP_OF[account.type]])
  return (
    <span
      aria-hidden
      className="flex size-10 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground"
    >
      <Glyph className="size-5" data-account-mark={kind ?? account.type} />
    </span>
  )
}

/**
 * How old the figure is. A connected account always says when it last synced, in muted ink while
 * fresh and as a warning once stale: with no line at all, a healthy connected account read exactly
 * like a balance typed by hand, and the member could not tell which accounts sync (#1421). A
 * property says its valuation date only once it is two months old: its estimate comes from a
 * monthly job, not a session the member keeps alive. Colour is never the only signal: a glyph and a
 * sentence carry it, the old cards' green date told nothing until it went wrong.
 */
function FigureAge({ account }: { account: Account }) {
  const { t } = useTranslation()
  // Read once, then every five minutes: a tab left open crosses the threshold without a reload.
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 5 * 60 * 1000)
    return () => clearInterval(id)
  }, [])

  // A valuation is judged on its own, monthly scale: estimates refresh once a month against
  // sources that move twice a year, so a 40-day-old figure is healthy where a bank balance is not.
  const valuedAt = account.type === 'REAL_ESTATE' ? account.realEstate?.lastValuedAt : null
  if (valuedAt) {
    const level = freshnessLevel(valuedAt, VALUATION_FRESHNESS_BOUNDS_MS, now)
    if (level !== 'stale' && level !== 'old') return null
    return (
      <span className={cn('flex items-center gap-1 text-xs', FRESHNESS_TEXT_CLASS[level])}>
        <Warning className="size-3.5 shrink-0" aria-hidden />
        {t('common.labelColon', { label: t('accounts.lastValuation') })} {formatDate(valuedAt)}
      </span>
    )
  }

  // A figure the member types in has no session to lose: only a connected account warns.
  if (account.isManual || !account.lastSyncedAt) return null
  const level = freshnessLevel(account.lastSyncedAt, SYNC_FRESHNESS_BOUNDS_MS, now)
  const stale = level === 'stale' || level === 'old'
  const Glyph = stale ? Warning : ArrowsClockwise
  // No tooltip: the whole row is a link, and a tab stop inside a link is a second, nested
  // control. The account's page, one click away, has the reconnect button.
  return (
    <span
      className={cn('flex items-center gap-1 text-xs', stale ? FRESHNESS_TEXT_CLASS[level] : 'text-muted-foreground')}
      data-sync-stale={stale || undefined}
    >
      <Glyph className="size-3.5 shrink-0" aria-hidden />
      {t('accounts.syncedSince', { time: formatSince(account.lastSyncedAt, t) })}
    </span>
  )
}

/**
 * What the account is and who holds it: its type, then its bank, or a property's kind and city.
 * The type is left out where the group heading already says it ("Current accounts" over a
 * line reading "Current account · BNP Paribas"). Two words at most: the bridge that delivered a
 * bank's data made a third, and a run of three read as a chain; the account's page names it.
 */
function useAccountSubtitle(account: Account, showType: boolean): string {
  const { t } = useTranslation()
  const property = account.type === 'REAL_ESTATE' ? account.realEstate : undefined
  if (property) {
    return [property.propertyKind && t(`property.kind.${property.propertyKind}`), property.city]
      .filter(Boolean)
      .join(' · ')
  }
  // The bank too is left out when the name already says it: "Revolut" over "Revolut".
  const named = (bank: string | null | undefined) =>
    bank != null && account.name.toLocaleLowerCase().includes(bank.toLocaleLowerCase())
  // A bridge is not a bank: the bank it reaches is the one named.
  const bank = account.institution?.name ?? account.provider
  return [showType && t(accountTypeLabelKey(account.type)), !named(bank) && bank]
    .filter(Boolean)
    .join(' · ')
}

/**
 * How far a loan to a relative is repaid, and whether it is late. The date it is due back is on
 * the loan's page: joined to the share by « · », the two read as one run.
 */
function PeerLoanProgress({ loan }: { loan: PeerLoanOverviewEntry }) {
  const { t } = useTranslation()
  const behind = !loan.closedAt && loan.installmentsBehind != null ? loan.installmentsBehind : 0
  // A delay comes first, in red on a line of its own, the one state worth a colour (a loan on
  // time says nothing): as a badge it was cut to « 5 échéances de ret… » at 360px.
  return (
    <span className="flex flex-col">
      {behind > 0 && (
        <span className="font-medium text-destructive">{t('peerLoan.overview.status.behind', { count: behind })}</span>
      )}
      <span>{t('peerLoan.row.repaid', { pct: formatPercent(loan.repaidPct, { fractionDigits: 0 }) })}</span>
    </span>
  )
}

interface AccountRowProps {
  account: Account
  /**
   * A loan to a relative, as the overview describes it: a closed one is still listed under
   * Receivables, with a badge; one behind its plan says by how many instalments, in red, at the
   * head of the line under its name.
   */
  peerLoan?: PeerLoanOverviewEntry
  /** While the member arranges the list: the controls take the amount's place, the row no link. */
  controls?: ReactNode
  /** A collapsed account while arranging: shown, so it can be expanded again, but faded. */
  faded?: boolean
  /** Whether the line under the name names the type: only in a group that mixes several. */
  showType?: boolean
}

export function AccountRow({ account, peerLoan, controls, faded = false, showType = true }: AccountRowProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const subtitle = useAccountSubtitle(account, showType)

  return (
    <ListItem
      className={cn(faded && 'opacity-60')}
      href={controls ? undefined : `/accounts/${account.id}`}
      startContent={<AccountMark account={account} />}
      label={
        // The name wraps rather than being cut: the old cards ellipsised "Compte Cour…".
        <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
          <span>{account.name}</span>
          {/* Only below 100 %: the amount beside it is this part, as on the home page. */}
          {account.sharePercent != null && (
            <Badge
              label={t('accounts.shareBadge', {
                percent: formatPercent(Number(account.sharePercent), {
                  fractionDigits: 0,
                }),
              })}
            />
          )}
          {peerLoan?.closedAt && <Badge label={t('peerLoan.summary.closed')} />}
        </span>
      }
      description={
        <span className="flex flex-col gap-0.5">
          {subtitle && <span>{subtitle}</span>}
          {peerLoan && <PeerLoanProgress loan={peerLoan} />}
          {/* What was borrowed, beside what is left: how far along the loan is, in one glance. */}
          {account.type === 'LOAN' && account.debt && (
            <span>
              {t('common.labelColon', { label: t('accounts.borrowed') })}{' '}
              {/* Whole euros and unbroken: a contract figure read at a glance, the cents are on its page. */}
              <span className="whitespace-nowrap tabular-nums">
                {money.amount(account.debt.borrowedAmount, undefined, { maximumFractionDigits: 0 })}
              </span>
            </span>
          )}
          <FigureAge account={account} />
        </span>
      }
      endContent={
        controls ?? (
          <Text weight="medium" hasTabularNumbers>
            {money.amount(listedAmount(account))}
          </Text>
        )
      }
    />
  )
}

/** A wallet's sub-account, under its wallet and in line with its name: its own currency, no mark. */
export function PocketRow({ pocket }: { pocket: Account }) {
  const money = useMoney()
  return (
    <ListItem
      // Shorter than an account, still a comfortable finger target on a phone.
      className="min-h-10"
      href={`/accounts/${pocket.id}`}
      // The empty mark keeps the pocket's name on its wallet's name line.
      startContent={<span aria-hidden className="block w-10 shrink-0" />}
      label={<Text color="secondary">{pocket.name}</Text>}
      endContent={
        <Text color="secondary" hasTabularNumbers>
          {money.amount(pocket.currentBalance, pocket.currency)}
        </Text>
      }
    />
  )
}
