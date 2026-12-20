import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise } from '@phosphor-icons/react'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { useRefreshValuation } from '@/features/accounts/hooks'
import { useWidthTier } from '@/hooks/use-width-tier'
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
 * value, so it is announced rather than shown a second time; one it did not apply (manual mode)
 * is a different figure, shown for comparison.
 */
export function PropertyValuationCard({ accountId, metadata, confidence }: PropertyValuationCardProps) {
  const money = useMoney()
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const refresh = useRefreshValuation()
  const [result, setResult] = useState<PropertyValuation | null>(null)
  // The estimate's four details: two by two on a phone, in one row wider.
  const [measure, tier] = useWidthTier<HTMLDivElement>()

  const isManual = metadata.valuationMode === 'MANUAL'
  const valued = metadata.lastValuedAt != null
  // A property just added has no estimate yet: the card says so, rather than a title alone. The
  // date and the confidence are two facts, one a line: joined by « · », they read as one run.
  const status = isManual
    ? [t('property.valuation.manualMode')]
    : valued
      ? [
          t('property.valuation.lastValued', { date: formatDate(metadata.lastValuedAt!, locale) }),
          confidence ? t(`property.valuation.confidence.${confidence}`) : null,
        ].filter((line): line is string => line != null)
      : [t('property.valuation.never')]

  const onRefresh = () => {
    refresh.mutate(accountId, { onSuccess: setResult })
  }

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <Heading level={2}>{t('property.valuation.title')}</Heading>
          {status.map((line) => <Text key={line} type="supporting" color="secondary">{line}</Text>)}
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

      {result && result.status === 'OK' && (
        <div className="mt-4 flex flex-col gap-3">
          {result.appliedToBalance ? (
            <Text>{t('property.valuation.applied')}</Text>
          ) : (
            <p className="flex flex-wrap items-baseline gap-x-2">
              <Text type="supporting" color="secondary">{t('property.valuation.estimate')}</Text>
              <Text weight="semibold" size="lg" hasTabularNumbers>{money.amount(result.estimatedValue ?? 0)}</Text>
            </p>
          )}

          {/* Said in words, without a colour: a low confidence is a caveat, not a failure. */}
          {(result.confidence || (result.lowValue != null && result.highValue != null)) && (
            <div className="flex flex-col gap-0.5">
              {result.lowValue != null && result.highValue != null && (
                <Text type="supporting" color="secondary">
                  {`${t('property.valuation.range')} ${money.amount(result.lowValue)} – ${money.amount(result.highValue)}`}
                </Text>
              )}
              {result.confidence && (
                <Text type="supporting" color="secondary">{t(`property.valuation.confidence.${result.confidence}`)}</Text>
              )}
            </div>
          )}

          <MetadataList ref={measure} columns={tier === 'narrow' ? 2 : 4}>
            {result.pricePerSqm != null && (
              <MetadataListItem label={t('property.valuation.pricePerSqm')}>
                {`${money.amount(Math.round(result.pricePerSqm))}/m²`}
              </MetadataListItem>
            )}
            {result.sampleSize != null && (
              <MetadataListItem label={t('property.valuation.sampleSize')}>
                {formatNumber(result.sampleSize, locale)}
              </MetadataListItem>
            )}
            {result.sourceYear != null && (
              <MetadataListItem label={t('property.valuation.sourceYear')}>{String(result.sourceYear)}</MetadataListItem>
            )}
            {result.scale && (
              <MetadataListItem label={t('property.valuation.scale')}>
                {t(`property.valuation.scaleValue.${result.scale}`)}
              </MetadataListItem>
            )}
          </MetadataList>

          {isManual && <Text type="supporting" color="secondary">{t('property.valuation.manualNotApplied')}</Text>}

          {result.adjustments.length > 0 && (
            <Collapsible trigger={<Text type="supporting" color="secondary">{t('property.valuation.method')}</Text>}>
              <div className="flex flex-col gap-2 pt-2">
                {/* Stated plainly: these coefficients encode market intuition, not a model
                    fitted on the open data, which records none of these features. */}
                <Text type="supporting" color="secondary">{t('property.valuation.methodDisclaimer')}</Text>
                <ul className="flex flex-col divide-y divide-border text-sm">
                  {result.adjustments.map(adj => (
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
                  {result.reindexRatio != null && (
                    <li className="flex items-center justify-between gap-2 py-1.5">
                      <Text>{t('property.valuation.reindexed')}</Text>
                      <Text color="secondary" hasTabularNumbers>×{formatDecimal(result.reindexRatio, 3, locale)}</Text>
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
