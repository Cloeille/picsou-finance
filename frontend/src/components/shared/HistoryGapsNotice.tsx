import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Card } from '@astryxdesign/core/Card'
import { Text } from '@astryxdesign/core/Text'
import { HoldingPriceAliasField } from '@/components/shared/HoldingPriceAliasField'
import { useAccountHistoryGaps } from '@/features/accounts/hooks'
import { formatDate } from '@/lib/utils'
import type { HistoryGap } from '@/types/api'

interface HistoryGapsNoticeProps {
  accountId: number
  /** The owner only: a co-owner can neither set an alias nor read one of a line sold since. */
  canFollow: boolean
}

/** The ticker tells apart two lines of one name (a share before and after a change of ISIN). */
const nameOf = (gap: HistoryGap) => (gap.name ? `${gap.name} (${gap.ticker})` : gap.ticker)

/**
 * Why a synced securities account's curve starts or resumes late (#1513): a day on which one held
 * line has no price is left undrawn rather than drawn short. Names every such line and its period,
 * nothing estimated, with the "follows the price of" field (#1034) that lets the member price a
 * line from a listed equivalent; saving it rebuilds the history and refreshes this list. A line
 * settled that way leaves the list but keeps its field for the rest of the visit: a sold line has
 * no holding panel where a wrong price to follow could be corrected.
 */
export function HistoryGapsNotice({ accountId, canFollow }: HistoryGapsNoticeProps) {
  const { t } = useTranslation()
  const id = useId()
  const { data: gaps } = useAccountHistoryGaps(accountId)
  // One alias field per line, however many periods it blocks, by ticker with its name.
  const [lines, setLines] = useState<Array<{ ticker: string; name: string }>>([])
  const unseen = (gaps ?? []).filter(gap => !lines.some(line => line.ticker === gap.ticker))
  if (unseen.length > 0) {
    // Adjusting state while rendering: React re-renders at once, before painting.
    setLines([...lines, ...unseen
      .filter((gap, index) => unseen.findIndex(other => other.ticker === gap.ticker) === index)
      .map(gap => ({ ticker: gap.ticker, name: nameOf(gap) }))])
  }
  const open = gaps ?? []
  if (open.length === 0 && (!canFollow || lines.length === 0)) return null
  return (
    <Card padding={5}>
      <div className="flex flex-col gap-4">
        {open.length > 0 ? (
          <Banner
            status="info"
            role="note"
            title={t('accounts.historyGaps.title')}
            description={t('accounts.historyGaps.description')}
          />
        ) : (
          <Banner status="success" role="status" title={t('accounts.historyGaps.settled')} />
        )}
        {open.length > 0 && (
          <ul className="flex flex-col gap-1">
            {open.map(gap => (
            <li key={`${gap.ticker}-${gap.from}`}>
              <Text>
                {t('accounts.historyGaps.line', {
                  name: nameOf(gap),
                  from: formatDate(gap.from),
                  to: formatDate(gap.to),
                })}
              </Text>
              </li>
            ))}
          </ul>
        )}
        {canFollow && (
          <>
            <Text type="supporting" color="secondary">{t('accounts.historyGaps.help')}</Text>
            {lines.map((line, index) => (
              <div key={line.ticker} role="group" aria-labelledby={`${id}-${index}`} className="flex flex-col gap-1">
                <Text id={`${id}-${index}`} weight="medium">{line.name}</Text>
                <HoldingPriceAliasField accountId={accountId} ticker={line.ticker} open />
              </div>
            ))}
          </>
        )}
      </div>
    </Card>
  )
}
