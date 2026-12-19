import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { getCachedDateTimeFormat, localeFromLanguage, toDate } from '@/lib/utils'
import type { RealEstatePropertyLine } from '@/types/api'

interface PropertyFinancingCardProps {
  line: RealEstatePropertyLine
}

/**
 * The loans a property was bought with, each a link to its own page.
 *
 * What is still owed and what is left once it is repaid are the figures under the property's
 * value, so they are not repeated here. One loan's balance would be that same "still owed": only
 * several loans state theirs, since they add up to it. Each loan is weighed by the member's share
 * of <em>that loan</em>, which need not match their share of the property.
 */
export function PropertyFinancingCard({ line }: PropertyFinancingCardProps) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)

  if (line.loans.length === 0) return null
  const showsBalances = line.loans.length > 1
  // « Jusqu'en août 2043 »: the month in letters reads as words. `toDate` keeps the
  // first of a month in that month whatever the time zone.
  const monthYear = getCachedDateTimeFormat(locale, 'month-year-long', { month: 'long', year: 'numeric' })

  return (
    <Card padding={5}>
      <List
        className="picsou-list-ends-card"
        density="compact"
        edge="outset"
        hasDividers
        header={<Heading level={2}>{t('property.financing.title')}</Heading>}
      >
        {line.loans.map(loan => {
          // Who lent and until when: two facts, one a line. Joined by « · », they read as one run.
          const lines = [
            loan.lenderName,
            loan.endDate ? t('property.financing.until', { date: monthYear.format(toDate(loan.endDate)) }) : null,
          ].filter((part): part is string => part != null && part !== '')
          return (
            <ListItem
              key={loan.accountId}
              href={`/accounts/${loan.accountId}`}
              // Nodes rather than strings: a string is cut to one line.
              label={<span>{loan.name}</span>}
              description={lines.length > 0 ? (
                <span className="flex flex-col">{lines.map((part) => <span key={part}>{part}</span>)}</span>
              ) : undefined}
              endContent={showsBalances ? (
                <Text weight="medium" hasTabularNumbers>{money.amount(loan.outstandingBalance)}</Text>
              ) : undefined}
            />
          )
        })}
      </List>
    </Card>
  )
}
