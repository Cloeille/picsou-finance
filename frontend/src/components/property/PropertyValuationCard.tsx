import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise, CaretDown, Info } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { useRefreshValuation } from '@/features/accounts/hooks'
import { useWidthTier } from '@/hooks/use-width-tier'
import { formatApiError } from '@/lib/errors'
import { cn, formatDate, formatDecimal, formatNumber, formatPercent, localeFromLanguage } from '@/lib/utils'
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
  const [showMethod, setShowMethod] = useState(false)
  // The estimate's four details: two by two on a phone, in one row wider.
  const [measure, tier] = useWidthTier<HTMLDivElement>()

  const isManual = metadata.valuationMode === 'MANUAL'
  const status = isManual
    ? t('property.valuation.manualMode')
    : [
        metadata.lastValuedAt ? t('property.valuation.lastValued', { date: formatDate(metadata.lastValuedAt, locale) }) : null,
        confidence ? t(`property.valuation.confidence.${confidence}`) : null,
      ].filter(Boolean).join(' · ')

  const onRefresh = () => {
    refresh.mutate(accountId, { onSuccess: setResult })
  }

  return (
    <Card padding={5}>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <Heading level={2}>{t('property.valuation.title')}</Heading>
          {status && <Text type="supporting" color="secondary">{status}</Text>}
        </div>
        <Button
          label={t('property.valuation.refresh')}
          variant="secondary"
          size="sm"
          icon={<Icon icon={ArrowsClockwise} />}
          isLoading={refresh.isPending}
          onClick={onRefresh}
        />
      </div>

      {refresh.isError && (
        <p role="alert" className="mt-4 text-sm text-destructive">
          {formatApiError(refresh.error, t, 'property.valuation.error')}
        </p>
      )}

      {result && result.status !== 'OK' && (
        <div role="alert" className="mt-4 flex gap-2 rounded-md bg-muted/50 p-3 text-sm">
          <Info className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
          <div>
            <p>{t(`property.valuation.status.${result.status}`)}</p>
            {result.status === 'UNSUPPORTED_AREA' && (
              <p className="mt-1 text-muted-foreground">{t('property.valuation.status.UNSUPPORTED_AREA_hint')}</p>
            )}
          </div>
        </div>
      )}

      {result && result.status === 'OK' && (
        <div className="mt-4 space-y-3">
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
            <Text type="supporting" color="secondary">
              {[
                result.confidence ? t(`property.valuation.confidence.${result.confidence}`) : null,
                result.lowValue != null && result.highValue != null
                  ? `${t('property.valuation.range')} ${money.amount(result.lowValue)} – ${money.amount(result.highValue)}`
                  : null,
              ].filter(Boolean).join(' · ')}
            </Text>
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
            <div>
              <button
                type="button"
                onClick={() => setShowMethod(v => !v)}
                className="flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
                aria-expanded={showMethod}
              >
                <CaretDown className={cn('size-4 transition-transform', showMethod && 'rotate-180')} aria-hidden />
                {t('property.valuation.method')}
              </button>

              {showMethod && (
                <div className="mt-2 space-y-2 rounded-md border p-3">
                  {/* Stated plainly: these coefficients encode market intuition, not a
                      model fitted on the open data, which records none of these features. */}
                  <p className="text-sm text-muted-foreground">{t('property.valuation.methodDisclaimer')}</p>
                  <ul className="space-y-1 text-sm">
                    {result.adjustments.map(adj => (
                      <li key={adj.code} className="flex items-center justify-between gap-2">
                        <span>{t(`property.adjustments.${adj.code}`, { defaultValue: adj.code })}</span>
                        <span className="tabular-nums text-muted-foreground">
                          {adj.factor != null
                            ? formatPercent(adj.factor * 100, { signed: true }, locale)
                            : adj.sqm != null
                              ? `+${adj.sqm} m²`
                              : ''}
                        </span>
                      </li>
                    ))}
                    {result.reindexRatio != null && (
                      <li className="flex items-center justify-between gap-2 border-t pt-1">
                        <span>{t('property.valuation.reindexed')}</span>
                        <span className="tabular-nums text-muted-foreground">
                          ×{formatDecimal(result.reindexRatio, 3, locale)}
                        </span>
                      </li>
                    )}
                  </ul>
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </Card>
  )
}
