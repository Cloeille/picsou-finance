import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Text } from '@astryxdesign/core/Text'
import { assetGroupLabelKey } from '@/features/accounts/asset-groups'
import { useMoney } from '@/hooks/use-money'
import { formatPercent } from '@/lib/utils'
import type { DashboardDistributionItem } from '@/types/api'
import { allocationRows } from './home-allocation'
import { CardTitleRow, CardLink } from '@/components/shared/CardTitleRow'

/**
 * Where the member's money sits, by the Accounts page's groups. Ranked bars in one green on a
 * shared baseline, where the old donut gave each account a hue of its own: a household reads
 * "half in investments" at a glance, and bars of close values stay comparable. Every bar runs
 * against the same whole, so its length is the share printed at its end.
 */
export function AllocationCard({ items }: { items: readonly DashboardDistributionItem[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  const rows = allocationRows(items)
  const shares = rows.map(row => formatPercent(row.share))
  // The share ends each bar, in a column as wide as the longest one, so the bars end on a
  // shared line. One `ch` per character is an upper bound: tabular digits are 1ch, and the
  // comma, the space and % are narrower.
  const shareWidth = `${Math.max(0, ...shares.map(share => share.length))}ch`

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('dashboard.allocation.title')}
        info={{ label: t('dashboard.allocation.helpLabel'), content: t('dashboard.allocation.help') }}
        action={<CardLink label={t('nav.analysis')} href="/analysis" />}
      />
      {rows.length === 0 ? (
        <Text color="secondary">{t('dashboard.allocation.empty')}</Text>
      ) : (
        <ul className="flex flex-col gap-4">
          {rows.map((row, i) => (
            <li key={row.group} className="flex flex-col gap-1.5">
              <div className="flex items-baseline justify-between gap-3">
                <Text>{t(assetGroupLabelKey(row.group))}</Text>
                <Text weight="medium" hasTabularNumbers>
                  {money.amount(row.value, undefined, { maximumFractionDigits: 0 })}
                </Text>
              </div>
              <div className="flex items-center gap-3">
                {/* The figures beside the bar say everything it shows, so assistive technology
                    skips it. It takes the colours of the page's progress bars, so the cards read
                    as one system. A nonzero share keeps 2 px, or a 0.1 % group would vanish. */}
                <div aria-hidden className="h-2 flex-1 overflow-hidden rounded-full bg-[var(--color-border-emphasized)]">
                  <div className="h-full rounded-full bg-[var(--color-accent)]" style={{ width: `max(2px, ${row.share}%)` }} />
                </div>
                <div className="shrink-0 text-end" style={{ minWidth: shareWidth }}>
                  <Text color="secondary" hasTabularNumbers>{shares[i]}</Text>
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}
