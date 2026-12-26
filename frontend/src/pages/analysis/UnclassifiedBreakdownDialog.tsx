import { Fragment } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise, Tag } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { Text } from '@astryxdesign/core/Text'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { useRefreshSecurityProfiles } from '@/features/analysis/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatPercent } from '@/lib/utils'
import type { AxisUnclassifiedItem, Diversification } from '@/types/api'
import {
  axisUnclassifiedItems,
  axisUnclassifiedValue,
  type DiversificationAxis,
} from './unclassified'
import { lineCodeOrName, shownTicker } from '@/lib/line-code'

// Aggregates of whole holdings: cents would only lengthen every amount on the tab.
const WHOLE = { maximumFractionDigits: 0 }

const PANEL_ID = 'unclassified-axis-panel'
const AXES: DiversificationAxis[] = ['sectors', 'countries']

/**
 * The lines behind one axis's unclassified amount, in a side panel (a sheet on a phone): each
 * says why it could not be placed, and offers Classify unless its fund published only part of
 * its composition, where one hand-picked sector would overwrite the part that is known.
 */
export function UnclassifiedBreakdownDialog({
  open,
  axis,
  data,
  onAxisChange,
  onClassify,
  onClose,
}: {
  open: boolean
  axis: DiversificationAxis
  data: Diversification
  onAxisChange: (axis: DiversificationAxis) => void
  onClassify: (item: AxisUnclassifiedItem) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const refresh = useRefreshSecurityProfiles()

  const items = axisUnclassifiedItems(data, axis)
  const anyNoProfile = items.some((item) => item.reason === 'NO_PROFILE')
  const axisLabel = (a: DiversificationAxis) => t(`analysis.diversification.${a}`)

  return (
    <DetailPanel
      isOpen={open}
      onClose={onClose}
      title={t('analysis.diversification.unclassifiedDialogTitle')}
      subtitle={t('analysis.diversification.unclassifiedDialogDescription')}
      width={520}
      phoneHeight={items.length > 2 ? 'tall' : 'hug'}
      footer={
        anyNoProfile ? (
          <div className="flex w-full justify-end">
            <Button
              variant="secondary"
              icon={<Icon icon={ArrowsClockwise} />}
              label={t('analysis.classification.refresh')}
              isLoading={refresh.isPending}
              onClick={() =>
                refresh.mutate(undefined, {
                  onSuccess: (result) =>
                    toast.success(
                      result.alreadyRunning
                        ? t('analysis.classification.refreshAlready')
                        : t('analysis.classification.refreshQueued', { count: result.queuedTickers }),
                    ),
                })
              }
            />
          </div>
        ) : undefined
      }
    >
      <div className="flex flex-col gap-4">
        <TabList
          value={axis}
          onChange={(v) => onAxisChange(v as DiversificationAxis)}
          role="tablist"
          aria-label={t('analysis.diversification.unclassifiedDialogTitle')}
          // The first label lines up with the rows below rather than with its own padding.
          edge="outsetStart"
          hasDivider
        >
          {AXES.map((a) => {
            const count = axisUnclassifiedItems(data, a).length
            return (
              <Tab
                key={a}
                value={a}
                label={count > 0 ? t('analysis.diversification.axisCount', { label: axisLabel(a), count }) : axisLabel(a)}
                panelId={PANEL_ID}
              />
            )
          })}
        </TabList>

        <div id={PANEL_ID} role="tabpanel" aria-label={axisLabel(axis)} className="flex flex-col gap-3">
          <Text weight="semibold" hasTabularNumbers>
            {t('analysis.diversification.unclassifiedAmount', { amount: money.amount(axisUnclassifiedValue(data, axis), undefined, WHOLE) })}
          </Text>

          {items.length === 0 ? (
            <Text color="secondary">{t('analysis.diversification.unclassifiedDialogEmpty')}</Text>
          ) : (
            <ul className="flex flex-col">
              {items.map((item) => {
                const showIsin = Boolean(item.isin && item.isin !== item.ticker)
                const isIncomplete = item.reason === 'INCOMPLETE_COMPOSITION'
                const canClassify = item.accountId != null && !isIncomplete
                const share = formatPercent(item.unclassifiedPercent, {
                  fractionDigits: item.unclassifiedPercent === 100 ? 0 : 1,
                })
                const meta = [shownTicker(item.ticker), showIsin ? item.isin : null, item.accountName].filter(Boolean)
                return (
                  <li
                    key={item.ticker}
                    className="flex flex-col gap-2 border-b border-border py-3.5 first:pt-0 last:border-b-0 last:pb-0"
                  >
                    <div className="flex items-start justify-between gap-3">
                      <div className="flex min-w-0 flex-col gap-0.5">
                        <Text weight="medium" className="[overflow-wrap:anywhere]">{item.name ?? item.ticker}</Text>
                        <Text type="supporting" color="secondary" className="[overflow-wrap:anywhere]">
                          {meta.map((part, i) => (
                            <Fragment key={i}>
                              {i > 0 && ', '}
                              <span>{part}</span>
                            </Fragment>
                          ))}
                        </Text>
                      </div>
                      <div className="flex shrink-0 flex-col items-end gap-0.5">
                        <Text weight="medium" hasTabularNumbers>{money.amount(item.unclassifiedValueEur, undefined, WHOLE)}</Text>
                        <Text type="supporting" color="secondary" hasTabularNumbers>
                          {t('analysis.diversification.unclassifiedShare', { percent: share })}
                        </Text>
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <Badge variant="neutral" label={t(`analysis.diversification.unclassifiedReasons.${item.reason}`)} />
                      {canClassify && (
                        <Button
                          variant="secondary"
                          size="sm"
                          icon={<Icon icon={Tag} />}
                          label={t('analysis.classification.editAria', { ticker: lineCodeOrName(item.ticker, item.name) })}
                          onClick={() => onClassify(item)}
                        >
                          {t('analysis.classification.action')}
                        </Button>
                      )}
                    </div>
                    {isIncomplete && (
                      <Text color="secondary">{t('analysis.diversification.incompleteCompositionHint')}</Text>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      </div>
    </DetailPanel>
  )
}
