import { useTranslation } from 'react-i18next'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { DateField } from '@/components/shared/DateField'
import { Field } from '@astryxdesign/core/Field'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import type { DistributionFrequency, DividendPolicy } from '@/types/api'
import type { ScpiDraftErrors, ScpiPositionDraft } from './scpi-position-draft'

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

/** The Selector has no empty value: "not set" is an option of its own, mapped back to ''. */
const NO_FREQUENCY = 'NONE'

interface ScpiPositionFieldsProps {
  draft: ScpiPositionDraft
  onChange: (patch: Partial<ScpiPositionDraft>) => void
  errors: ScpiDraftErrors
  advancedOpen: boolean
  onAdvancedOpenChange: (open: boolean) => void
  /** Prefixes the ids, which the add dialog and the edit dialog could otherwise share on one page. */
  idPrefix: string
}

/**
 * The fields of one SCPI position, shared by the add and the edit dialogs so both ask the same
 * things in the same order. A field with a hint sits on a row of its own: Astryx puts the hint
 * between the label and the input, which would lower that input below its neighbour's.
 */
export function ScpiPositionFields({ draft, onChange, errors, advancedOpen, onAdvancedOpenChange, idPrefix }: ScpiPositionFieldsProps) {
  const { t } = useTranslation()

  return (
    <>
      <div className="grid gap-4 sm:grid-cols-2">
        <TextInput
          label={t('scpi.managementCompany')}
          value={draft.managementCompany}
          onChange={(value) => onChange({ managementCompany: value })}
          isOptional
          autoComplete="off"
        />
        <TextInput
          label={t('scpi.isin')}
          value={draft.isin}
          // An ISIN is written in capitals; a lower-case paste is the same code.
          onChange={(value) => onChange({ isin: value.toUpperCase() })}
          status={errorStatus(errors.isin)}
          isOptional
          autoComplete="off"
        />
        <PrivateAmountField
          label={t('scpi.shareCount')}
          value={draft.shareCount}
          onChange={(value) => onChange({ shareCount: value })}
          status={errorStatus(errors.shareCount)}
        />
        <NumericField
          label={t('scpi.withdrawalPrice')}
          value={draft.withdrawalPrice}
          onChange={(value) => onChange({ withdrawalPrice: value })}
          status={errorStatus(errors.withdrawalPrice)}
          isOptional
        />
      </div>
      <NumericField
        label={t('scpi.subscriptionPrice')}
        description={t('scpi.subscriptionHint')}
        value={draft.subscriptionPrice}
        onChange={(value) => onChange({ subscriptionPrice: value })}
        status={errorStatus(errors.subscriptionPrice)}
        isOptional
      />

      <div className="flex flex-col gap-2">
        <div className="grid gap-4 sm:grid-cols-2">
          <NumericField
            label={t('scpi.annualDistribution')}
            value={draft.annualDistribution}
            onChange={(value) => onChange({ annualDistribution: value })}
            status={errorStatus(errors.annualDistribution)}
            isOptional
          />
          <Selector
            label={t('scpi.distributionFrequency')}
            options={[
              { value: NO_FREQUENCY, label: t('scpi.frequencyNone') },
              { value: 'MONTHLY', label: t('scpi.frequencyMonthly') },
              { value: 'QUARTERLY', label: t('scpi.frequencyQuarterly') },
            ]}
            value={draft.distributionFrequency || NO_FREQUENCY}
            onChange={(value) => onChange({
              distributionFrequency: !value || value === NO_FREQUENCY ? '' : (value as DistributionFrequency),
            })}
            status={errorStatus(errors.distributionFrequency)}
            presentation="adaptive"
            width="100%"
          />
        </div>
        <Text type="supporting" color="secondary">{t('scpi.annualDistributionHint')}</Text>
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        {/* A visible label, as the date beside it has: the control alone names itself to screen
            readers only, and would sit a label's height above the field it pairs with. */}
        <Field label={t('scpi.dividendPolicy')} inputID={`${idPrefix}-dividends`} labelID={`${idPrefix}-dividends-label`} isGroupLabel>
          <SegmentedControl
            id={`${idPrefix}-dividends`}
            label={t('scpi.dividendPolicy')}
            value={draft.dividendPolicy}
            onChange={(value) => onChange({ dividendPolicy: value as DividendPolicy })}
            layout="fill"
          >
            <SegmentedControlItem value="CASH" label={t('scpi.cash')} />
            <SegmentedControlItem value="REINVEST" label={t('scpi.reinvest')} />
          </SegmentedControl>
        </Field>
        <DateField
          label={t('scpi.jouissanceDate')}
          value={(draft.jouissanceDate || undefined) as ISODateString | undefined}
          onChange={(value) => onChange({ jouissanceDate: value ?? '' })}
          isOptional
          width="100%"
        />
      </div>

      {/* Provider fund codes are a sync's business: a member types one only to force a link. */}
      <Collapsible
        trigger={<Text weight="semibold">{t('scpi.advancedLinks')}</Text>}
        isOpen={advancedOpen}
        onOpenChange={onAdvancedOpenChange}
      >
        <div className="flex flex-col gap-4 pt-2">
          <TextInput
            label={t('scpi.corumFundCode')}
            description={t('scpi.corumFundHint')}
            value={draft.corumFundCode}
            onChange={(value) => onChange({ corumFundCode: value.toUpperCase() })}
            status={errorStatus(errors.corumFundCode)}
            isOptional
            autoComplete="off"
          />
          <TextInput
            label={t('scpi.sofidyFundCode')}
            description={t('scpi.sofidyFundHint')}
            value={draft.sofidyFundCode}
            onChange={(value) => onChange({ sofidyFundCode: value.toUpperCase() })}
            status={errorStatus(errors.sofidyFundCode)}
            isOptional
            autoComplete="off"
          />
          <TextInput
            label={t('scpi.louveFundCode')}
            description={t('scpi.louveFundHint')}
            value={draft.louveFundCode}
            // Louve Invest's codes are lower-case slugs ("aurore").
            onChange={(value) => onChange({ louveFundCode: value.toLowerCase() })}
            status={errorStatus(errors.louveFundCode)}
            isOptional
            autoComplete="off"
          />
        </div>
      </Collapsible>
    </>
  )
}
