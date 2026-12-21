import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise } from '@phosphor-icons/react'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { toast } from 'sonner'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { useMoney } from '@/hooks/use-money'
import { useRefreshValuation } from '@/features/accounts/hooks'
import { formatApiError } from '@/lib/errors'
import { formatDate, formatDecimal, formatNumber, formatPercent, localeFromLanguage } from '@/lib/utils'
import type { PropertyValuation, RealEstateMetadata, ValuationConfidence } from '@/types/api'

interface PropertyValuationCardProps {
  accountId: number
  metadata: RealEstateMetadata
  /** How sure the last monthly estimate was, from the real-estate summary; null if never valued. */
  confidence: ValuationConfidence | null
}

/**
 * How the value at the head of the page is obtained, and the button that estimates it again.
 *
 * The value itself is not repeated: the card says whether the owner typed it or when it was last
 * estimated, and how reliable that estimate is. A new estimate the server applied becomes that
 * value, so a toast announces it rather than a sentence that stays; one it did not apply (manual
 * mode) is a different figure, shown for comparison.
 *
 * Every fact is a line of one table, the estimate's details included: they used to come as a row
 * of four columns under two lines of prose, and the reliability was said twice.
 */
export function PropertyValuationCard({ accountId, metadata, confidence }: PropertyValuationCardProps) {
  const money = useMoney()
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const refresh = useRefreshValuation()
  const [result, setResult] = useState<PropertyValuation | null>(null)
  const isManual = metadata.valuationMode === 'MANUAL'
  const valued = metadata.lastValuedAt != null
  // A property just added has no estimate yet, and a manual one is not estimated: a line under
  // the title says which. An estimated one gets its date and reliability as lines of the table.
  const status = isManual ? t('property.valuation.manualMode') : valued ? null : t('property.valuation.never')
  const estimate = result?.status === 'OK' ? result : null
  // The new estimate's reliability once there is one, so the table never says it twice.
  const shownConfidence = estimate?.confidence ?? confidence

  const onRefresh = () => {
    refresh.mutate(accountId, {
      onSuccess: (valuation) => {
        setResult(valuation)
        if (valuation.status === 'OK' && valuation.appliedToBalance) toast(t('property.valuation.applied'))
      },
    })
  }

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <Heading level={2}>{t('property.valuation.title')}</Heading>
          {status && <Text type="supporting" color="secondary">{status}</Text>}
        </div>
        <Button
          label={valued ? t('property.valuation.refresh') : t('property.valuation.estimateNow')}
          variant="secondary"
          size="sm"
          icon={<Icon icon={ArrowsClockwise} />}
          isLoading={refresh.isPending}
          onClick={onRefresh}
        />
      </div>

      {refresh.isError && (
        <div className="mt-4">
          <Banner status="error" title={formatApiError(refresh.error, t, 'property.valuation.error')} role="alert" />
        </div>
      )}

      {/* Not a failure of the app: what kept the estimate from running, and what to do about it. */}
      {result && result.status !== 'OK' && (
        <div className="mt-4">
          <Banner
            status="info"
            title={t(`property.valuation.status.${result.status}`)}
            description={result.status === 'UNSUPPORTED_AREA' ? t('property.valuation.status.UNSUPPORTED_AREA_hint') : undefined}
            role="status"
          />
        </div>
      )}

      {(estimate || (valued && !isManual)) && (
        <FactTable className="mt-4">
          {valued && !isManual && (
            <FactRow id="lastValued" label={t('property.valuation.lastValuedLabel')} value={formatDate(metadata.lastValuedAt!, locale)} />
          )}
          {/* Said in words, without a colour: a low confidence is a caveat, not a failure. */}
          {shownConfidence && (
            <FactRow
              id="confidence"
              label={t('property.valuation.confidenceLabel')}
              value={t(`property.valuation.confidenceLevel.${shownConfidence}`)}
            />
          )}
          {estimate && !estimate.appliedToBalance && (
            <FactRow id="estimate" label={t('property.valuation.estimate')} value={money.amount(estimate.estimatedValue ?? 0)} />
          )}
          {estimate?.lowValue != null && estimate.highValue != null && (
            <FactRow
              id="range"
              label={t('property.valuation.rangeLabel')}
              value={`${money.amount(estimate.lowValue)} – ${money.amount(estimate.highValue)}`}
            />
          )}
          {estimate?.pricePerSqm != null && (
            <FactRow id="pricePerSqm" label={t('property.valuation.pricePerSqm')} value={`${money.amount(Math.round(estimate.pricePerSqm))}/m²`} />
          )}
          {estimate?.sampleSize != null && (
            <FactRow id="sampleSize" label={t('property.valuation.sampleSize')} value={formatNumber(estimate.sampleSize, locale)} />
          )}
          {estimate?.sourceYear != null && (
            <FactRow id="sourceYear" label={t('property.valuation.sourceYear')} value={String(estimate.sourceYear)} />
          )}
          {estimate?.scale && (
            <FactRow id="scale" label={t('property.valuation.scale')} value={t(`property.valuation.scaleValue.${estimate.scale}`)} />
          )}
        </FactTable>
      )}

      {estimate && (isManual || estimate.adjustments.length > 0) && (
        <div className="mt-4 flex flex-col gap-3">
          {isManual && <Text type="supporting" color="secondary">{t('property.valuation.manualNotApplied')}</Text>}

          {estimate.adjustments.length > 0 && (
            <Collapsible trigger={<Text type="supporting" color="secondary">{t('property.valuation.method')}</Text>}>
              <div className="flex flex-col gap-2 pt-2">
                {/* Stated plainly: these coefficients encode market intuition, not a model
                    fitted on the open data, which records none of these features. */}
                <Text type="supporting" color="secondary">{t('property.valuation.methodDisclaimer')}</Text>
                <ul className="flex flex-col divide-y divide-border text-sm">
                  {estimate.adjustments.map(adj => (
                    <li key={adj.code} className="flex items-center justify-between gap-2 py-1.5">
                      <Text>{t(`property.adjustments.${adj.code}`, { defaultValue: adj.code })}</Text>
                      <Text color="secondary" hasTabularNumbers>
                        {adj.factor != null
                          ? formatPercent(adj.factor * 100, { signed: true }, locale)
                          : adj.sqm != null
                            ? `+${adj.sqm} m²`
                            : ''}
                      </Text>
                    </li>
                  ))}
                  {estimate.reindexRatio != null && (
                    <li className="flex items-center justify-between gap-2 py-1.5">
                      <Text>{t('property.valuation.reindexed')}</Text>
                      <Text color="secondary" hasTabularNumbers>×{formatDecimal(estimate.reindexRatio, 3, locale)}</Text>
                    </li>
                  )}
                </ul>
              </div>
            </Collapsible>
          )}
        </div>
      )}
    </Card>
  )
}
