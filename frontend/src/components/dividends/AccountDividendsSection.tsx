import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useUpcomingDividends } from '@/features/dividends/hooks'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { formatDate, localeFromLanguage } from '@/lib/utils'
import type { HoldingResponse, UpcomingDividend } from '@/types/api'

/** The next few payments are what the reader came for; the rest of the year waits behind a button. */
const SHOWN_FIRST = 4

interface AccountDividendsSectionProps {
  accountId: number
  /**
   * Holdings already loaded on the account page. Used only to reuse {@link HoldingLogo};
   * a missing list, or a ticker with no mark, falls back to the empty disc.
   */
  holdings?: HoldingResponse[]
}

function logoFor(holdings: HoldingResponse[] | undefined, ticker: string | null): HoldingResponse | undefined {
  if (!ticker || !holdings) return undefined
  const key = ticker.toUpperCase()
  return holdings.find((holding) => holding.ticker.toUpperCase() === key)
}

/**
 * Upcoming dividends for one compte-titres or PEA, as a short list: when each is paid, by whom,
 * how much, and whether that amount is announced or estimated.
 *
 * It replaces a carousel of cards, one per payment, that showed a card and a half on a phone and
 * four badges, two dates and a per-share amount on each. The page decides which account types
 * mount this. The horizon is a year, not the budget card's 60 days: a securities account is
 * where the reader comes to see the next payment, not a household total. A failed forecast stays
 * inside the card.
 */
export function AccountDividendsSection({ accountId, holdings }: AccountDividendsSectionProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [showsAll, setShowsAll] = useState(false)
  const query = useUpcomingDividends({ horizonDays: 366, accountId })
  const rows = query.data ?? []
  const total = rows.reduce((sum, row) => sum + row.amountEur, 0)
  const loaded = !query.isLoading && !query.isError && rows.length > 0
  // A PEA keeps every payment, so the envelope is said once for the list rather than on each row.
  const allKept = loaded && rows.every((row) => !row.countsInBudget)
  const shown = showsAll ? rows : rows.slice(0, SHOWN_FIRST)
  const hidden = rows.length - shown.length

  return (
    <Card padding={5}>
      <div className="flex flex-col gap-1">
        <Heading level={2}>{t('accounts.dividends.title')}</Heading>
        {loaded && (
          <Text type="supporting" color="secondary">
            <CurrencyDisplay value={total} className="font-medium text-foreground" />
            {' '}
            {t('accounts.dividends.yearTotal')}
          </Text>
        )}
        {/* A fact of its own, so a line of its own: joined to the total by « · » it read as one run. */}
        {allKept && <Text type="supporting" color="secondary">{t('accounts.dividends.keptInEnvelope')}</Text>}
      </div>
      {query.isLoading ? (
        <div className="mt-4 space-y-3" aria-busy>
          <Skeleton height={44} />
          <Skeleton height={44} />
        </div>
      ) : query.isError ? (
        <Text type="supporting" color="secondary" className="mt-3 block">{t('accounts.dividends.error')}</Text>
      ) : rows.length === 0 ? (
        <div className="mt-3 flex flex-col gap-1">
          <Text>{t('accounts.dividends.empty')}</Text>
          <Text type="supporting" color="secondary">{t('accounts.dividends.refreshWeekly')}</Text>
        </div>
      ) : (
        <>
          <List density="compact" edge="outset" hasDividers className="mt-2">
            {shown.map((row) => (
              <DividendRow
                key={row.id}
                row={row}
                locale={locale}
                holding={logoFor(holdings, row.ticker)}
                saysEnvelope={!allKept && !row.countsInBudget}
              />
            ))}
          </List>
          {hidden > 0 && (
            <div className="mt-3">
              <Button
                variant="secondary"
                label={t('accounts.dividends.showMore', { count: hidden })}
                onClick={() => setShowsAll(true)}
              />
            </div>
          )}
        </>
      )}
    </Card>
  )
}

/**
 * When the money comes: the payment date, "around" it when the date is the forecast's own guess,
 * and the ex-date when no payment date is known at all. "Detached on" says by itself that it is
 * not the payment date: "payment date unknown" is said only when there is no date at all.
 */
function whenPaid(row: UpcomingDividend, locale: string, t: TFunction) {
  if (row.paymentDate) {
    const date = formatDate(row.paymentDate, locale)
    return row.paymentDateEstimated
      ? t('accounts.dividends.paidAround', { date })
      : t('accounts.dividends.paidOn', { date })
  }
  return row.exDate
    ? t('accounts.dividends.detachedOn', { date: formatDate(row.exDate, locale) })
    : t('accounts.dividends.paymentDateUnknown')
}

function DividendRow({
  row,
  locale,
  holding,
  saysEnvelope,
}: {
  row: UpcomingDividend
  locale: string
  holding: HoldingResponse | undefined
  saysEnvelope: boolean
}) {
  const { t } = useTranslation()
  const when = whenPaid(row, locale, t)
  // Announced by the issuer, or projected from a holding's past payments; a figure from neither
  // (an SCPI's declared distribution) needs no word.
  const basis = row.basis === 'ANNOUNCED'
    ? t('accounts.dividends.announced')
    : row.source === 'HOLDING' ? t('accounts.dividends.estimatedBasis') : null

  return (
    <ListItem
      startContent={
        <HoldingLogo
          logoUrl={holding?.logoUrl}
          logoUrlDark={holding?.logoUrlDark}
          ticker={row.ticker ?? row.name}
          name={row.name}
        />
      }
      // A node, not a string: Astryx cuts a string label on one line, and a name wraps instead.
      label={<span>{row.name}</span>}
      // The date, then the envelope on a line of its own: joined, the two read as one run.
      description={
        <span className="flex flex-col">
          <span>{when}</span>
          {saysEnvelope && <span>{t('budget.overview.staysInEnvelope')}</span>}
        </span>
      }
      endContent={
        <span className="flex flex-col items-end gap-0.5">
          <Text weight="medium" hasTabularNumbers>
            <CurrencyDisplay value={row.amountEur} />
          </Text>
          {/* The amount itself is what is announced or estimated, so it says so under it. */}
          {basis && <Text type="supporting" color="secondary">{basis}</Text>}
        </span>
      }
    />
  )
}
