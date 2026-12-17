import { useState } from 'react'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NumericInput } from '@/components/shared/NumericInput'
import { DateInput } from '@/components/shared/DateInput'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { useIgnoreScpiFund, useUpdateScpiPosition } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { CaretDown, PencilSimple } from '@phosphor-icons/react'
import { formatApiError } from '@/lib/errors'
import { cn, formatDate, formatQuantity, localeFromLanguage, parseAmount } from '@/lib/utils'
import type { Account, DistributionFrequency, DividendPolicy, ScpiPositionRequest, ScpiProvider } from '@/types/api'

const selectControlClassName =
  'flex h-10 w-full rounded-md border border-input bg-background text-foreground px-4 text-sm [color-scheme:light] dark:[color-scheme:dark]'

const num = (v: string): number | undefined => (v.trim() === '' ? undefined : parseAmount(v))

function distributionFrequencyKey(frequency: DistributionFrequency | null | undefined): string {
  if (frequency === 'MONTHLY') return 'scpi.frequencyMonthly'
  if (frequency === 'QUARTERLY') return 'scpi.frequencyQuarterly'
  return 'scpi.frequencyNone'
}

/**
 * The share, the two prices, and nothing that belongs to a house.
 * The value at the head of the page is the withdrawal value, never the subscription price.
 */
export function ScpiDetailSection({ account }: { account: Account }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const money = useMoney()
  // Two columns on a phone, three wider, as a property's characteristics.
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const updatePosition = useUpdateScpiPosition()
  const ignoreFund = useIgnoreScpiFund()
  const [fundToIgnore, setFundToIgnore] = useState<{ provider: ScpiProvider; fundCode: string } | null>(null)
  const position = account.scpi
  const canEdit = account.isOwner !== false
  const [editing, setEditing] = useState(canEdit && !position)
  const [shareCount, setShareCount] = useState(position?.shareCount?.toString() ?? '')
  const [subscriptionPrice, setSubscriptionPrice] = useState(position?.subscriptionPriceEur?.toString() ?? '')
  const [withdrawalPrice, setWithdrawalPrice] = useState(position?.withdrawalPriceEur?.toString() ?? '')
  const [dividendPolicy, setDividendPolicy] = useState<DividendPolicy>(position?.dividendPolicy ?? 'CASH')
  const [annualDistribution, setAnnualDistribution] = useState(position?.annualDistributionPerShareEur?.toString() ?? '')
  const [distributionFrequency, setDistributionFrequency] = useState<DistributionFrequency | ''>(position?.distributionFrequency ?? '')
  const [jouissanceDate, setJouissanceDate] = useState(position?.jouissanceDate ?? '')
  const [isin, setIsin] = useState(position?.isin ?? '')
  const [managementCompany, setManagementCompany] = useState(position?.managementCompany ?? '')
  const [corumFundCode, setCorumFundCode] = useState(position?.corumFundCode ?? '')
  const [sofidyFundCode, setSofidyFundCode] = useState(position?.sofidyFundCode ?? '')
  const [louveFundCode, setLouveFundCode] = useState(position?.louveFundCode ?? '')
  const [showAdvanced, setShowAdvanced] = useState(false)

  function startEditing() {
    setShareCount(position?.shareCount?.toString() ?? '')
    setSubscriptionPrice(position?.subscriptionPriceEur?.toString() ?? '')
    setWithdrawalPrice(position?.withdrawalPriceEur?.toString() ?? '')
    setDividendPolicy(position?.dividendPolicy ?? 'CASH')
    setAnnualDistribution(position?.annualDistributionPerShareEur?.toString() ?? '')
    setDistributionFrequency(position?.distributionFrequency ?? '')
    setJouissanceDate(position?.jouissanceDate ?? '')
    setIsin(position?.isin ?? '')
    setManagementCompany(position?.managementCompany ?? '')
    setCorumFundCode(position?.corumFundCode ?? '')
    setSofidyFundCode(position?.sofidyFundCode ?? '')
    setLouveFundCode(position?.louveFundCode ?? '')
    setEditing(true)
  }

  const shares = num(shareCount)
  const distribution = num(annualDistribution)
  // Both set, or both empty. One without the other is a silent no-forecast.
  const amountSet = distribution != null
  const frequencySet = distributionFrequency !== ''
  const distributionPairOk = amountSet === frequencySet && (distribution == null || distribution >= 0)
  const canSave = shares != null && shares >= 0 && distributionPairOk

  async function save() {
    if (!canEdit || !canSave || shares == null) return
    const data: ScpiPositionRequest = {
      isin: isin.trim() || null,
      managementCompany: managementCompany.trim() || null,
      corumFundCode: corumFundCode.trim(),
      sofidyFundCode: sofidyFundCode.trim(),
      louveFundCode: louveFundCode.trim(),
      shareCount: shares,
      subscriptionPriceEur: num(subscriptionPrice) ?? null,
      withdrawalPriceEur: num(withdrawalPrice) ?? null,
      dividendPolicy,
      jouissanceDate: jouissanceDate || null,
      annualDistributionPerShareEur: distribution != null && distribution >= 0 ? distribution : null,
      distributionFrequency: distributionFrequency || null,
    }
    await updatePosition.mutateAsync({ id: account.id, data })
    setEditing(false)
  }

  return (
    <Card padding={5}>
      <div className="flex items-center justify-between gap-3">
        <Heading level={2}>{t('scpi.position')}</Heading>
        {canEdit && position && !editing && (
          // "Modifier" as the page header's is: the accessible name says which one this is.
          <Button
            label={t('scpi.editPosition')}
            variant="ghost"
            size="sm"
            icon={<Icon icon={PencilSimple} />}
            onClick={startEditing}
          >
            {t('common.edit')}
          </Button>
        )}
      </div>
      <div className="mt-4 space-y-4">
        {position?.valuationStatus === 'PRICE_INCOMPLETE' && (
          <Text type="supporting" color="secondary">{t('scpi.incomplete')}</Text>
        )}

        {/* The shares times the withdrawal price is the value at the head of the page: it is
            not repeated here. A provider's fund code is shown only once a sync has set one. */}
        {position && (!editing || !canEdit) && (
          <MetadataList ref={measure} columns={tier === 'narrow' ? 2 : 3}>
            <MetadataListItem label={t('scpi.shareCount')}>{money.quantity(formatQuantity(position.shareCount))}</MetadataListItem>
            <MetadataListItem label={t('scpi.withdrawalPrice')}>
              {position.withdrawalPriceEur != null ? <CurrencyDisplay value={position.withdrawalPriceEur} /> : '—'}
            </MetadataListItem>
            {position.subscriptionPriceEur != null && (
              <MetadataListItem label={t('scpi.subscriptionPrice')}>
                <CurrencyDisplay value={position.subscriptionPriceEur} />
              </MetadataListItem>
            )}
            <MetadataListItem label={t('scpi.dividendPolicy')}>
              {t(position.dividendPolicy === 'REINVEST' ? 'scpi.reinvest' : 'scpi.cash')}
            </MetadataListItem>
            {position.annualDistributionPerShareEur != null && (
              // The form's label carries "(€)" for its input; here the amount says it.
              <MetadataListItem label={t('scpi.annualDistributionPerShare')}>
                <CurrencyDisplay value={position.annualDistributionPerShareEur} />
              </MetadataListItem>
            )}
            <MetadataListItem label={t('scpi.distributionFrequency')}>
              {t(distributionFrequencyKey(position.distributionFrequency))}
            </MetadataListItem>
            {position.jouissanceDate && (
              <MetadataListItem label={t('scpi.jouissanceDate')}>{formatDate(position.jouissanceDate, locale)}</MetadataListItem>
            )}
            {([
              ['CORUM', 'scpi.corumFundCode', position.corumFundCode],
              ['SOFIDY', 'scpi.sofidyFundCode', position.sofidyFundCode],
              ['LOUVE', 'scpi.louveFundCode', position.louveFundCode],
            ] as const).filter(([, , code]) => code).map(([provider, label, code]) => (
              <MetadataListItem key={provider} label={t(label)}>
                <span className="flex flex-wrap items-center gap-2">
                  <span>{code}</span>
                  {canEdit && (
                    <Button
                      label={t('scpi.ignoreFund')}
                      variant="secondary"
                      size="sm"
                      isDisabled={ignoreFund.isPending}
                      onClick={() => setFundToIgnore({ provider, fundCode: code! })}
                    />
                  )}
                </span>
              </MetadataListItem>
            ))}
          </MetadataList>
        )}

        {canEdit && editing && (
          <div className="space-y-4">
            <div className="grid items-end grid-cols-2 gap-4">
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-company">{t('scpi.managementCompany')}</Label>
                <Input id="scpi-edit-company" value={managementCompany} onChange={(e) => setManagementCompany(e.target.value)} />
              </div>
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-isin">{t('scpi.isin')}</Label>
                <Input id="scpi-edit-isin" value={isin} maxLength={12} onChange={(e) => setIsin(e.target.value)} />
              </div>
            </div>
            <div className="grid items-end grid-cols-2 gap-4">
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-shares">{t('scpi.shareCount')}</Label>
                <NumericInput id="scpi-edit-shares" value={shareCount} onChange={(e) => setShareCount(e.target.value)} />
              </div>
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-withdrawal">{t('scpi.withdrawalPrice')}</Label>
                <NumericInput id="scpi-edit-withdrawal" value={withdrawalPrice} onChange={(e) => setWithdrawalPrice(e.target.value)} />
              </div>
            </div>
            <div className="rounded-lg border border-border/60 bg-muted/20">
              <button
                type="button"
                aria-expanded={showAdvanced}
                onClick={() => setShowAdvanced((v) => !v)}
                className="flex w-full cursor-pointer items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium text-muted-foreground transition-colors hover:text-foreground"
              >
                <span>{t('scpi.advancedLinks')}</span>
                <CaretDown
                  className={cn(
                    'size-4 shrink-0 text-muted-foreground transition-transform duration-150',
                    showAdvanced && 'rotate-180',
                  )}
                  aria-hidden="true"
                />
              </button>
              <div className={cn('space-y-4 border-t border-border/60 px-3.5 py-3', !showAdvanced && 'hidden')}>
                <div className="space-y-2">
                  <Label htmlFor="scpi-edit-corum-fund">{t('scpi.corumFundCode')}</Label>
                  <Input id="scpi-edit-corum-fund" value={corumFundCode} maxLength={40} onChange={(e) => setCorumFundCode(e.target.value)} />
                  <p className="text-sm text-muted-foreground">{t('scpi.corumFundHint')}</p>
                </div>
                <div className="space-y-2">
                  <Label htmlFor="scpi-edit-sofidy-fund">{t('scpi.sofidyFundCode')}</Label>
                  <Input id="scpi-edit-sofidy-fund" value={sofidyFundCode} maxLength={40} onChange={(e) => setSofidyFundCode(e.target.value)} />
                  <p className="text-sm text-muted-foreground">{t('scpi.sofidyFundHint')}</p>
                </div>
                <div className="space-y-2">
                  <Label htmlFor="scpi-edit-louve-fund">{t('scpi.louveFundCode')}</Label>
                  <Input id="scpi-edit-louve-fund" value={louveFundCode} maxLength={40} onChange={(e) => setLouveFundCode(e.target.value)} />
                  <p className="text-sm text-muted-foreground">{t('scpi.louveFundHint')}</p>
                </div>
              </div>
            </div>
            <div className="space-y-2">
              <Label htmlFor="scpi-edit-subscription">{t('scpi.subscriptionPrice')}</Label>
              <NumericInput id="scpi-edit-subscription" value={subscriptionPrice} onChange={(e) => setSubscriptionPrice(e.target.value)} />
              <p className="text-sm text-muted-foreground">{t('scpi.subscriptionHint')}</p>
            </div>
            <div className="grid items-end grid-cols-2 gap-4">
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-dividend">{t('scpi.dividendPolicy')}</Label>
                <NativeSelect
                  id="scpi-edit-dividend"
                  className={selectControlClassName}
                  value={dividendPolicy}
                  onChange={(e) => setDividendPolicy(e.target.value as DividendPolicy)}
                >
                  <option value="CASH">{t('scpi.cash')}</option>
                  <option value="REINVEST">{t('scpi.reinvest')}</option>
                </NativeSelect>
              </div>
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-jouissance">{t('scpi.jouissanceDate')}</Label>
                <DateInput id="scpi-edit-jouissance" value={jouissanceDate} onChange={setJouissanceDate} />
              </div>
            </div>
            <div className="grid items-end grid-cols-2 gap-4">
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-annual-distribution">{t('scpi.annualDistribution')}</Label>
                <NumericInput
                  id="scpi-edit-annual-distribution"
                  value={annualDistribution}
                  onChange={(e) => setAnnualDistribution(e.target.value)}
                />
              </div>
              <div className="space-y-2">
                <Label htmlFor="scpi-edit-distribution-frequency">{t('scpi.distributionFrequency')}</Label>
                <NativeSelect
                  id="scpi-edit-distribution-frequency"
                  className={selectControlClassName}
                  value={distributionFrequency}
                  onChange={(e) => setDistributionFrequency(e.target.value as DistributionFrequency | '')}
                >
                  <option value="">{t('scpi.frequencyNone')}</option>
                  <option value="MONTHLY">{t('scpi.frequencyMonthly')}</option>
                  <option value="QUARTERLY">{t('scpi.frequencyQuarterly')}</option>
                </NativeSelect>
              </div>
            </div>
            <p className="text-sm text-muted-foreground">{t('scpi.annualDistributionHint')}</p>
            {updatePosition.error && (
              <p className="text-sm text-destructive">{formatApiError(updatePosition.error, t, 'common.error')}</p>
            )}
            <div className="flex justify-end gap-2">
              {position && (
                <Button label={t('common.cancel')} variant="secondary" onClick={() => setEditing(false)} />
              )}
              <Button
                label={t('scpi.save')}
                variant="primary"
                isDisabled={!canSave}
                isLoading={updatePosition.isPending}
                onClick={() => void save()}
              />
            </div>
          </div>
        )}
      </div>
      <ConfirmDialog
        open={fundToIgnore != null}
        onOpenChange={(open) => { if (!open) setFundToIgnore(null) }}
        title={t('scpi.ignoreFund')}
        description={t('scpi.ignoreFundConfirm')}
        confirmLabel={t('scpi.ignoreFund')}
        loading={ignoreFund.isPending}
        error={ignoreFund.error ? formatApiError(ignoreFund.error, t, 'common.error') : undefined}
        onConfirm={() => {
          if (!fundToIgnore) return
          ignoreFund.mutate(fundToIgnore, { onSuccess: () => setFundToIgnore(null) })
        }}
      />
    </Card>
  )
}
