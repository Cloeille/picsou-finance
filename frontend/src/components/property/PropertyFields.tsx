import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { DateField } from '@/components/shared/DateField'
import { Field } from '@astryxdesign/core/Field'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { SelectableCard } from '@astryxdesign/core/SelectableCard'
import { SelectableCardGroup } from '@astryxdesign/core/SelectableCardGroup'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextArea } from '@astryxdesign/core/TextArea'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { PROPERTY_KIND_ICONS } from '@/lib/property-icons'
import type { PropertyCategory, PropertyKind } from '@/types/api'
import { AddressAutocomplete } from './AddressAutocomplete'
import {
  ENERGY_CLASSES,
  PROPERTY_CATEGORIES,
  PROPERTY_KINDS,
  isEstimable,
  needsPlaceAndArea,
  streetOf,
  type PropertyDraft,
  type PropertyDraftErrors,
} from './property-draft'

/*
 * The fields of a property, shared by the add dialog, which asks for them in three steps, and the
 * edit dialog, which shows them all: both ask the same things, with the same words, in the same
 * order. A field with a hint sits on a row of its own: Astryx puts the hint between the label and
 * the input, which would lower that input below its neighbour's.
 */

export interface PropertyFieldsProps {
  draft: PropertyDraft
  onChange: (patch: Partial<PropertyDraft>) => void
  errors: PropertyDraftErrors
}

const errorStatus = (message: string | undefined) => (message ? { type: 'error' as const, message } : undefined)

/** The Selector has no empty value: "not set" is an option of its own, mapped back to ''. */
const NOT_SET = 'NONE'

/** A titled group of fields in the edit dialog, which shows them all at once. */
export function PropertySection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4">
      <Heading level={3}>{title}</Heading>
      {children}
    </section>
  )
}

export function PropertyKindField({ draft, onChange, errors, idPrefix }: PropertyFieldsProps & { idPrefix: string }) {
  const { t } = useTranslation()
  return (
    // data-invalid: the cards' group cannot take the focus itself, so the dialog sends it to the
    // first card's radio when the kind is the field to fix.
    <div className="flex flex-col gap-2" data-invalid={errors.propertyType ? 'true' : undefined}>
      <Field
        label={t('property.form.propertyType')}
        inputID={`${idPrefix}-kind`}
        labelID={`${idPrefix}-kind-label`}
        isGroupLabel
        status={errorStatus(errors.propertyType)}
      >
        <SelectableCardGroup
          id={`${idPrefix}-kind`}
          label={t('property.form.propertyType')}
          isLabelHidden
          value={draft.propertyType || null}
          onChange={(value) => onChange({ propertyType: value as PropertyKind })}
        >
          {/* Two columns on a phone, three wider: six kinds make two even rows either way. The
              group lays its children out in a row, so the grid asks for the whole width. */}
          <div className="grid w-full grid-cols-2 gap-2 sm:grid-cols-3">
            {PROPERTY_KINDS.map((kind) => (
              // Full height and centred: on a phone "Local commercial" takes two lines, and the
              // card beside it grows to match; its one line then sits in the middle, not the top.
              <SelectableCard key={kind} value={kind} label={t(`property.kind.${kind}`)} padding={3} height="100%">
                <span className="flex h-full items-center gap-2">
                  <Icon icon={PROPERTY_KIND_ICONS[kind]} size="sm" color="secondary" />
                  <Text>{t(`property.kind.${kind}`)}</Text>
                </span>
              </SelectableCard>
            ))}
          </div>
        </SelectableCardGroup>
      </Field>
      {draft.propertyType !== '' && !isEstimable(draft.propertyType) && (
        <Text type="supporting" color="secondary">{t('property.add.notEstimable')}</Text>
      )}
    </div>
  )
}

export function PropertyCategoryField({ draft, onChange }: PropertyFieldsProps) {
  const { t } = useTranslation()
  return (
    <Selector
      label={t('property.form.category')}
      options={[
        { value: NOT_SET, label: t('property.form.categoryNone') },
        ...PROPERTY_CATEGORIES.map((category) => ({ value: category, label: t(`property.category.${category}`) })),
      ]}
      value={draft.category || NOT_SET}
      onChange={(value) => onChange({ category: !value || value === NOT_SET ? '' : (value as PropertyCategory) })}
      presentation="adaptive"
      width="100%"
      isOptional
    />
  )
}

/** The address, and the postcode and town a suggestion fills in with it. */
export function PropertyPlaceFields({ draft, onChange, errors, geocodedInsee }: PropertyFieldsProps & { geocodedInsee?: string | null }) {
  const { t } = useTranslation()
  const required = needsPlaceAndArea(draft)
  return (
    <>
      <AddressAutocomplete
        label={t('property.form.street')}
        description={t('property.add.addressHint')}
        value={draft.address}
        onChange={(address) => onChange({ address })}
        placeholder={t('property.form.addressPlaceholder')}
        // Filling postcode and city from the same match keeps the three fields consistent: the
        // server geocodes again whenever any of them changes.
        onSelect={(suggestion) => onChange({
          address: streetOf(suggestion),
          ...(suggestion.postcode ? { postalCode: suggestion.postcode } : {}),
          ...(suggestion.city ? { city: suggestion.city } : {}),
        })}
        status={errorStatus(errors.address)}
        isOptional={!required}
      />
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField label={t('property.form.postalCode')} value={draft.postalCode} onChange={(postalCode) => onChange({ postalCode })} error={errors.postalCode} inputMode="numeric" />
        <TextField label={t('property.form.city')} value={draft.city} onChange={(city) => onChange({ city })} error={errors.city} />
      </div>
      {geocodedInsee && (
        <Text type="supporting" color="secondary">{t('property.form.geocoded', { insee: geocodedInsee })}</Text>
      )}
    </>
  )
}

/** Lays out the size and detail inputs, which callers put side by side in one grid. */
export function PropertyFieldGrid({ children }: { children: ReactNode }) {
  return <div className="grid gap-4 sm:grid-cols-2">{children}</div>
}

/** What the estimate reads first: the area, then the rooms. Inputs only, for a `PropertyFieldGrid`. */
export function PropertySizeFields({ draft, onChange, errors }: PropertyFieldsProps) {
  const { t } = useTranslation()
  const required = needsPlaceAndArea(draft)
  const number = (field: keyof PropertyDraft, label: string, options: { optional?: boolean; whole?: boolean } = {}) => (
    <NumericField
      label={label}
      value={draft[field] as string}
      onChange={(value) => onChange({ [field]: value })}
      status={errorStatus(errors[field])}
      isOptional={options.optional ?? true}
      // A count has no decimals: the phone shows the keypad without a separator.
      inputMode={options.whole ? 'numeric' : 'decimal'}
    />
  )
  return (
    <>
      {number('surfaceArea', t('property.form.surfaceArea'), { optional: !required })}
      {draft.propertyType === 'HOUSE' && number('landArea', t('property.form.landArea'))}
      {number('rooms', t('property.form.rooms'), { whole: true })}
      {number('bedrooms', t('property.form.bedrooms'), { whole: true })}
      {number('bathrooms', t('property.form.bathrooms'), { whole: true })}
      {draft.propertyType === 'APARTMENT' && number('floorNumber', t('property.form.floorNumber'), { whole: true })}
    </>
  )
}

/**
 * The rest of the description, asked only when editing: none of it changes the first estimate.
 * Inputs only, for the `PropertyFieldGrid` the size inputs are in, so the two flow as one.
 */
export function PropertyDetailFields({ draft, onChange, errors }: PropertyFieldsProps) {
  const { t } = useTranslation()
  const isApartment = draft.propertyType === 'APARTMENT'
  const whole = (field: keyof PropertyDraft, label: string) => (
    <NumericField
      label={label}
      value={draft[field] as string}
      onChange={(value) => onChange({ [field]: value })}
      status={errorStatus(errors[field])}
      isOptional
      inputMode="numeric"
    />
  )
  return (
    <>
      {whole('constructionYear', t('property.form.constructionYear'))}
      <Selector
        label={t('property.form.energyClass')}
        options={[
          { value: NOT_SET, label: t('property.form.unknown') },
          ...ENERGY_CLASSES.map((energyClass) => ({ value: energyClass, label: energyClass })),
        ]}
        value={draft.energyClass || NOT_SET}
        onChange={(value) => onChange({ energyClass: !value || value === NOT_SET ? '' : value })}
        presentation="adaptive"
        width="100%"
        isOptional
      />
      {isApartment && whole('floorsTotal', t('property.form.floorsTotal'))}
      {whole('garageCount', t('property.form.garageCount'))}
      {whole('parkingCount', t('property.form.parkingCount'))}
    </>
  )
}

/** What the property has around it, and the member's own words about it. */
export function PropertyAmenityFields({ draft, onChange, errors }: PropertyFieldsProps) {
  const { t } = useTranslation()
  const check = (field: 'hasElevator' | 'hasGarden' | 'hasTerrace' | 'hasBalcony', label: string) => (
    <CheckboxInput label={label} value={draft[field]} onChange={(checked) => onChange({ [field]: checked })} />
  )
  return (
    <>
      <div className="grid gap-3 sm:grid-cols-2">
        {draft.propertyType === 'APARTMENT' && check('hasElevator', t('property.form.hasElevator'))}
        {check('hasGarden', t('property.form.hasGarden'))}
        {check('hasTerrace', t('property.form.hasTerrace'))}
        {check('hasBalcony', t('property.form.hasBalcony'))}
      </div>
      <TextArea
        label={t('property.form.description')}
        value={draft.description}
        onChange={(description) => onChange({ description })}
        status={errorStatus(errors.description)}
        isOptional
        rows={3}
      />
    </>
  )
}

/** What the property cost: the gain is measured against the whole of it, fees included. */
export function PropertyCostFields({ draft, onChange, errors, withRent = false }: PropertyFieldsProps & { withRent?: boolean }) {
  const { t } = useTranslation()
  const amount = (field: keyof PropertyDraft, label: string, optional = true) => (
    <PrivateAmountField
      label={label}
      value={draft[field] as string}
      onChange={(value) => onChange({ [field]: value })}
      status={errorStatus(errors[field])}
      isOptional={optional}
    />
  )
  return (
    <div className="flex flex-col gap-2">
      <div className="grid gap-4 sm:grid-cols-2">
        {amount('purchasePrice', t('property.form.purchasePrice'), false)}
        <DateField
          label={t('property.form.purchaseDate')}
          value={(draft.purchaseDate || undefined) as ISODateString | undefined}
          onChange={(value) => onChange({ purchaseDate: value ?? '' })}
          isOptional
          width="100%"
        />
        {amount('notaryFees', t('property.form.notaryFees'))}
        {amount('agencyFees', t('property.form.agencyFees'))}
        {amount('worksCost', t('property.form.worksCost'))}
        {withRent && amount('rentalIncome', t('property.form.rentalIncome'))}
      </div>
      <Text type="supporting" color="secondary">{t('property.add.feesHint')}</Text>
    </div>
  )
}

export function PropertyValuationField({ draft, onChange }: PropertyFieldsProps) {
  const { t } = useTranslation()
  return (
    <CheckboxInput
      label={t('property.form.autoValuation')}
      description={t('property.form.autoValuationHint')}
      value={draft.valuationMode === 'ESTIMATED'}
      onChange={(checked) => onChange({ valuationMode: checked ? 'ESTIMATED' : 'MANUAL' })}
    />
  )
}

function TextField({ label, value, onChange, error, inputMode }: {
  label: string
  value: string
  onChange: (value: string) => void
  error?: string
  inputMode?: 'numeric'
}) {
  return (
    <TextInput
      label={label}
      value={value}
      onChange={onChange}
      status={errorStatus(error)}
      inputMode={inputMode}
      isOptional
      // The member's own address is not this property's: the browser's address book stays shut.
      autoComplete="off"
    />
  )
}
