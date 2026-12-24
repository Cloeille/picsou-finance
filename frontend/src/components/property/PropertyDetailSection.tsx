import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { PencilSimple, Plus } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { EditPropertyDialog } from './EditPropertyDialog'
import { PropertyValuationCard } from './PropertyValuationCard'
import { PropertyFinancingCard } from './PropertyFinancingCard'
import { OwnershipEditor } from './OwnershipEditor'
import { useRealEstateSummary } from '@/features/accounts/hooks'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { useMoney } from '@/hooks/use-money'
import { formatNumber, localeFromLanguage } from '@/lib/utils'
import type { Account } from '@/types/api'

interface PropertyDetailSectionProps {
  account: Account
}

/**
 * Everything specific to a property, under its estimated value on the account page: the loans
 * that financed it, how the value is estimated, what the property is, and who owns it.
 *
 * <p>The value, its curve, the gain and the equity are the summary card's above: none of them is
 * repeated here. The page used to show the same estimate three times and draw two curves.
 */
export function PropertyDetailSection({ account }: PropertyDetailSectionProps) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [editing, setEditing] = useState(false)
  const { data: summary } = useRealEstateSummary()

  const metadata = account.realEstate
  const line = summary?.properties.find(p => p.accountId === account.id)
  // A co-owner reads the property but may not edit it, so write actions key off isOwner.
  const isOwner = account.isOwner !== false

  if (!metadata && !isOwner) {
    // A co-owner landing on a property whose owner has not filled in the details yet has
    // nothing to see and nothing they are allowed to do about it.
    return null
  }

  // One dialog for describing the property the first time and for editing it later, the fields the
  // add dialog asked in the same words.
  const dialog = (
    <EditPropertyDialog
      accountId={account.id}
      accountName={account.name}
      metadata={metadata}
      open={isOwner && editing}
      onClose={() => setEditing(false)}
    />
  )

  if (!metadata) {
    return (
      <Card padding={5}>
        <div className="flex flex-col items-start gap-3">
          {/* The card's title is the one it keeps once described; the action says what to do. */}
          <Heading level={2}>{t('property.details.title')}</Heading>
          <Text type="supporting" color="secondary">{t('property.form.intro')}</Text>
          <Button
            label={t('property.form.createTitle')}
            variant="primary"
            icon={<Icon icon={Plus} />}
            onClick={() => setEditing(true)}
          />
        </div>
        {dialog}
      </Card>
    )
  }

  // "12 rue de la République, 33000 Bordeaux": the postal code belongs with its town, on the
  // same line when the address wraps.
  const address = [metadata.address, [metadata.postalCode, metadata.city].filter(Boolean).join('\u00a0')]
    .filter(Boolean)
    .join(', ')

  return (
    <div className="space-y-4">
      {line && <PropertyFinancingCard line={line} />}

      {/* Re-valuing writes the account balance, so it is an owner-only action. */}
      {isOwner && (
        <PropertyValuationCard accountId={account.id} metadata={metadata} confidence={line?.lastConfidence ?? null} />
      )}

      <Card padding={5}>
        <div className="flex items-center justify-between gap-3">
          <Heading level={2}>{t('property.details.title')}</Heading>
          {isOwner && (
            // "Modifier" as the page header's is: the accessible name says which one this is.
            <Button
              label={t('property.details.edit')}
              variant="ghost"
              size="sm"
              icon={<Icon icon={PencilSimple} />}
              onClick={() => setEditing(true)}
            >
              {t('common.edit')}
            </Button>
          )}
        </div>
        {/* One fact a line, as the figures above: in three columns, eight short facts read as a
            grid of labels to pair with values. */}
        <FactTable className="mt-4">
          {metadata.propertyType && (
            <FactRow
              id="propertyType"
              label={t('property.form.propertyType')}
              value={t(`property.kind.${metadata.propertyType}`, { defaultValue: metadata.propertyType })}
            />
          )}
          {metadata.category && (
            <FactRow id="category" label={t('property.form.category')} value={t(`property.category.${metadata.category}`)} />
          )}
          {metadata.surfaceArea != null && (
            // The unit with the number, not in the label as the form has it ("(m²)").
            <FactRow id="surfaceArea" label={t('property.details.surfaceArea')} value={`${formatNumber(metadata.surfaceArea, locale)} m²`} />
          )}
          {metadata.rooms != null && <FactRow id="rooms" label={t('property.form.rooms')} value={String(metadata.rooms)} />}
          {metadata.constructionYear != null && (
            <FactRow id="constructionYear" label={t('property.form.constructionYear')} value={String(metadata.constructionYear)} />
          )}
          {metadata.energyClass && <FactRow id="energyClass" label={t('property.form.energyClass')} value={metadata.energyClass} />}
          {/* What the gain above is measured against, in the property's own currency. */}
          {metadata.costBasis > 0 && (
            <FactRow id="costBasis" label={t('property.details.costBasis')} value={money.amount(metadata.costBasis, account.currency)} />
          )}
          {address && <FactRow id="address" label={t('property.form.address')} value={address} />}
        </FactTable>
      </Card>

      <OwnershipEditor accountId={account.id} canEdit={isOwner} />
      {dialog}
    </div>
  )
}
