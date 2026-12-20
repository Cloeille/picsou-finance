import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { toast } from 'sonner'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useWidthTier } from '@/hooks/use-width-tier'
import { formatApiError } from '@/lib/errors'
import { editableAmount, formatLocalDate, localeFromLanguage, parseAmount } from '@/lib/utils'
import type { RateBasis, SavingsConfig, SavingsConfigRequest, SavingsProduct } from '@/types/api'
import { useDeleteSavingsConfig, useSavingsInterest, useSetSavingsConfig } from './hooks'

const PRODUCTS: SavingsProduct[] = ['LIVRET_A', 'LDDS', 'LEP', 'COMMERCIAL']
const REGULATED: SavingsProduct[] = ['LIVRET_A', 'LDDS', 'LEP']

const DEFAULT_RATES: Record<SavingsProduct, number> = {
  LIVRET_A: 2.40,
  LDDS: 2.40,
  LEP: 3.50,
  COMMERCIAL: 2.00,
}

/** One column of fields, each as wide as what it holds; a phone gives them its whole width. */
const FIELD_WIDTH = 'min(100%, 16rem)'

interface SavingsConfigSectionProps {
  accountId: number
  initialConfig?: SavingsConfig | null
  /** Detector suggestion for an unconfigured account — pre-fills the form. */
  suggestedProduct?: SavingsProduct
  suggestedRate?: number | null
}

/**
 * A livret's "Rate and interest" tab: what the saved rate is expected to pay this year, then the
 * rate itself. The estimate comes first because it is what the member opens the tab for; the form
 * below is filled once and rarely touched again.
 */
export function SavingsConfigSection({
  accountId, initialConfig, suggestedProduct, suggestedRate,
}: SavingsConfigSectionProps) {
  const hasSavedConfig = !!initialConfig
  return (
    <div className="flex flex-col gap-4">
      {hasSavedConfig && <InterestCard accountId={accountId} />}
      <RateCard
        accountId={accountId}
        initialConfig={initialConfig}
        suggestedProduct={suggestedProduct}
        suggestedRate={suggestedRate}
      />
    </div>
  )
}

function InterestCard({ accountId }: { accountId: number }) {
  const { t } = useTranslation()
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const { data: interest, isLoading } = useSavingsInterest(accountId, true)
  const year = new Date().getFullYear()

  return (
    <Card padding={5}>
      <Heading level={2}>{t('savings.projectionTitle', { year })}</Heading>
      <div ref={measure} className="mt-4">
        {isLoading ? (
          <div aria-busy="true">
            <Skeleton height={48} />
          </div>
        ) : interest ? (
          // Three facts side by side from a tablet; on a phone they stack. The label stays above
          // its value in both: one column would put it beside the value, in a fixed-width column
          // that leaves the amount a few letters wide.
          <MetadataList columns={tier === 'narrow' ? 1 : 3} label={{ position: 'top' }}>
            <MetadataListItem label={t('savings.projectionYtd')}>
              {/* Interest already earned is growth: green, as every gain in Picsou. */}
              <CurrencyDisplay value={interest.estimatedInterestYtd} colorBySign="inflow" />
            </MetadataListItem>
            <MetadataListItem label={t('savings.projectionFullYear')}>
              <CurrencyDisplay value={interest.projectedInterestFullYear} />
            </MetadataListItem>
            <MetadataListItem label={t('savings.projectionNextCapitalization')}>
              {formatLocalDate(interest.nextCapitalizationDate)}
            </MetadataListItem>
          </MetadataList>
        ) : null}
      </div>
    </Card>
  )
}

function RateCard({
  accountId, initialConfig, suggestedProduct, suggestedRate,
}: SavingsConfigSectionProps) {
  const { t, i18n } = useTranslation()
  // Rates and the ceiling are shown as the member types them: "2,4" in French, not "2.4".
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const setConfig = useSetSavingsConfig()
  const deleteConfig = useDeleteSavingsConfig()

  // A saved config wins; otherwise fall back to the detector suggestion, then a sane default.
  const initialProduct: SavingsProduct = initialConfig?.product ?? suggestedProduct ?? 'LIVRET_A'
  const [product, setProduct] = useState<SavingsProduct>(initialProduct)
  const [annualRate, setAnnualRate] = useState<string>(() =>
    editableAmount(initialConfig?.annualRate ?? suggestedRate ?? DEFAULT_RATES[initialProduct], locale)
  )
  const [rateBasis, setRateBasis] = useState<RateBasis>(initialConfig?.rateBasis ?? 'NET')
  const [taxRatePct, setTaxRatePct] = useState<string>(() => editableAmount(initialConfig?.taxRatePct ?? 30, locale))
  const [ceiling, setCeiling] = useState<string>(() => editableAmount(initialConfig?.ceiling, locale))
  // Errors wait for the first press of Save, then follow each keystroke.
  const [attempted, setAttempted] = useState(false)

  const isRegulated = REGULATED.includes(product)
  const taxed = !isRegulated && rateBasis === 'GROSS'

  function changeProduct(next: SavingsProduct) {
    setProduct(next)
    // A product's usual rate replaces the one typed for another product.
    setAnnualRate(editableAmount(DEFAULT_RATES[next], locale))
    // Regulated products are always NET: the basis is not asked.
    if (REGULATED.includes(next)) setRateBasis('NET')
  }

  const rate = parseAmount(annualRate)
  const tax = taxRatePct.trim() === '' ? 30 : parseAmount(taxRatePct)
  const cap = ceiling.trim() === '' ? null : parseAmount(ceiling)
  const errors = {
    rate: !Number.isFinite(rate) || rate <= 0 || rate > 20 ? t('savings.errors.rate') : null,
    tax: taxed && (!Number.isFinite(tax) || tax < 0 || tax > 100) ? t('savings.errors.tax') : null,
    ceiling: cap != null && (!Number.isFinite(cap) || cap <= 0) ? t('savings.errors.ceiling') : null,
  }
  const status = (key: keyof typeof errors) =>
    attempted && errors[key] ? { type: 'error' as const, message: errors[key] } : undefined

  function save() {
    if (Object.values(errors).some(Boolean)) {
      setAttempted(true)
      return
    }
    setConfig.mutate(
      {
        accountId,
        data: {
          product,
          annualRate: rate,
          rateBasis: isRegulated ? 'NET' : rateBasis,
          taxRatePct: taxed ? tax : null,
          ceiling: cap,
        },
      },
      { onSuccess: () => toast(t('savings.saved')) },
    )
  }

  // Removing the rate only stops the estimate, and the same rate can be put back: it goes at once,
  // with Undo in the notice, rather than behind a confirmation.
  function remove() {
    if (!initialConfig) return
    const previous: SavingsConfigRequest = { ...initialConfig }
    deleteConfig.mutate(accountId, {
      onSuccess: () =>
        toast(t('savings.removed'), {
          action: { label: t('common.undo'), onClick: () => setConfig.mutate({ accountId, data: previous }) },
        }),
    })
  }

  const serverError = setConfig.error ?? deleteConfig.error

  return (
    <Card padding={5}>
      <Heading level={2}>{t('savings.configSection')}</Heading>
      <div className="mt-4 flex flex-col gap-4">
        <Selector
          label={t('savings.product')}
          options={PRODUCTS.map((p) => ({ value: p, label: t(`savings.products.${p}`) }))}
          value={product}
          onChange={(value) => { if (value) changeProduct(value as SavingsProduct) }}
          presentation="adaptive"
          width={FIELD_WIDTH}
        />
        <NumericField
          label={t('savings.annualRate')}
          description={isRegulated ? t('savings.regulatedNet') : undefined}
          value={annualRate}
          onChange={setAnnualRate}
          status={status('rate')}
          width={FIELD_WIDTH}
        />

        {/* Only a bank's own livret is quoted before tax; a regulated one is always net. */}
        {!isRegulated && (
          <div className="flex flex-col gap-1">
            {/* Drawn as an Astryx field label (medium, secondary) for the eye; the control carries the
                same words for a screen reader. */}
            <Text weight="medium" color="secondary" aria-hidden>{t('savings.rateBasis')}</Text>
            <SegmentedControl
              label={t('savings.rateBasis')}
              value={rateBasis}
              onChange={(value) => setRateBasis(value as RateBasis)}
              size="sm"
              className="self-start"
            >
              <SegmentedControlItem value="GROSS" label={t('savings.gross')} />
              <SegmentedControlItem value="NET" label={t('savings.net')} />
            </SegmentedControl>
          </div>
        )}

        {taxed && (
          <NumericField
            label={t('savings.taxRate')}
            description={t('savings.taxRateHint')}
            value={taxRatePct}
            onChange={setTaxRatePct}
            status={status('tax')}
            width={FIELD_WIDTH}
          />
        )}

        <PrivateAmountField
          label={t('savings.ceiling')}
          isOptional
          value={ceiling}
          onChange={setCeiling}
          status={status('ceiling')}
          width={FIELD_WIDTH}
        />

        {serverError && (
          <Text role="alert" color="inherit" className="text-destructive">
            {formatApiError(serverError, t, 'common.error')}
          </Text>
        )}

        <div className="flex flex-wrap gap-2">
          <Button label={t('savings.saveConfig')} variant="primary" isLoading={setConfig.isPending} onClick={save} />
          {initialConfig && (
            <Button
              label={t('savings.deleteConfig')}
              variant="secondary"
              isLoading={deleteConfig.isPending}
              onClick={remove}
            />
          )}
        </div>
      </div>
    </Card>
  )
}
