import type { TFunction } from 'i18next'
import { editableAmount, parseAmount } from '@/lib/utils'
import type {
  GeocodeSuggestion,
  PropertyCategory,
  PropertyKind,
  RealEstateMetadata,
  RealEstateMetadataRequest,
  ValuationMode,
} from '@/types/api'

/** Ordered for the picker; the glyphs are shared with the account card. */
export const PROPERTY_KINDS: readonly PropertyKind[] = ['HOUSE', 'APARTMENT', 'BUILDING', 'LAND', 'PARKING', 'COMMERCIAL']
export const PROPERTY_CATEGORIES: readonly PropertyCategory[] = [
  'PRIMARY_RESIDENCE', 'SECONDARY_RESIDENCE', 'RENTAL', 'LAND', 'OTHER',
]
export const ENERGY_CLASSES = ['A', 'B', 'C', 'D', 'E', 'F', 'G'] as const

/** A property as its fields hold it: figures as typed, in the member's own decimal separator. */
export interface PropertyDraft {
  propertyType: PropertyKind | ''
  /**
   * What an old row holds in place of a kind ("Maison" from before the enum) when the server
   * could not read it as one: sent back as it is until the member picks a kind, so saving
   * something else does not erase it.
   */
  unreadPropertyType: string
  category: PropertyCategory | ''
  description: string
  address: string
  postalCode: string
  city: string
  surfaceArea: string
  landArea: string
  rooms: string
  bedrooms: string
  bathrooms: string
  constructionYear: string
  floorNumber: string
  floorsTotal: string
  garageCount: string
  parkingCount: string
  energyClass: string
  hasElevator: boolean
  hasGarden: boolean
  hasTerrace: boolean
  hasBalcony: boolean
  purchasePrice: string
  purchaseDate: string
  agencyFees: string
  notaryFees: string
  worksCost: string
  rentalIncome: string
  valuationMode: ValuationMode
}

export type PropertyDraftErrors = Partial<Record<keyof PropertyDraft, string>>

export const EMPTY_PROPERTY_DRAFT: PropertyDraft = {
  propertyType: '',
  unreadPropertyType: '',
  category: '',
  description: '',
  address: '',
  postalCode: '',
  city: '',
  surfaceArea: '',
  landArea: '',
  rooms: '',
  bedrooms: '',
  bathrooms: '',
  constructionYear: '',
  floorNumber: '',
  floorsTotal: '',
  garageCount: '',
  parkingCount: '',
  energyClass: '',
  hasElevator: false,
  hasGarden: false,
  hasTerrace: false,
  hasBalcony: false,
  purchasePrice: '',
  purchaseDate: '',
  agencyFees: '',
  notaryFees: '',
  worksCost: '',
  rentalIncome: '',
  valuationMode: 'ESTIMATED',
}

const whole = (value: number | null | undefined) => (value == null ? '' : String(value))

export function draftFromMetadata(metadata: RealEstateMetadata | null | undefined, locale: string): PropertyDraft {
  if (!metadata) return EMPTY_PROPERTY_DRAFT
  return {
    // The kind the server read from the stored text, never the raw text itself.
    propertyType: metadata.propertyKind ?? '',
    unreadPropertyType: metadata.propertyKind == null ? metadata.propertyType ?? '' : '',
    category: metadata.category ?? '',
    description: metadata.description ?? '',
    address: metadata.address ?? '',
    postalCode: metadata.postalCode ?? '',
    city: metadata.city ?? '',
    // "85,5" in French, as the member would type it, never the API's "85.5".
    surfaceArea: editableAmount(metadata.surfaceArea, locale),
    landArea: editableAmount(metadata.landArea, locale),
    rooms: whole(metadata.rooms),
    bedrooms: whole(metadata.bedrooms),
    bathrooms: whole(metadata.bathrooms),
    constructionYear: whole(metadata.constructionYear),
    floorNumber: whole(metadata.floorNumber),
    floorsTotal: whole(metadata.floorsTotal),
    garageCount: whole(metadata.garageCount),
    parkingCount: whole(metadata.parkingCount),
    energyClass: metadata.energyClass ?? '',
    hasElevator: metadata.hasElevator ?? false,
    hasGarden: metadata.hasGarden ?? false,
    hasTerrace: metadata.hasTerrace ?? false,
    hasBalcony: metadata.hasBalcony ?? false,
    purchasePrice: editableAmount(metadata.purchasePrice, locale),
    purchaseDate: metadata.purchaseDate ?? '',
    agencyFees: editableAmount(metadata.agencyFees, locale),
    notaryFees: editableAmount(metadata.notaryFees, locale),
    worksCost: editableAmount(metadata.worksCost, locale),
    rentalIncome: editableAmount(metadata.rentalIncome, locale),
    valuationMode: metadata.valuationMode ?? 'ESTIMATED',
  }
}

const amountOf = (value: string): number | undefined => (value.trim() === '' ? undefined : parseAmount(value))

/** Only a house and a flat have a price per m² the estimate can use. */
export const isEstimable = (kind: PropertyDraft['propertyType']) => kind === 'HOUSE' || kind === 'APARTMENT'

/**
 * The estimate cannot run without the address and the living area: they are asked for whenever it
 * would run, a house or a flat valued automatically, and optional otherwise.
 */
export const needsPlaceAndArea = (draft: PropertyDraft) =>
  isEstimable(draft.propertyType) && draft.valuationMode === 'ESTIMATED'

/**
 * The errors still standing once `patch` is applied: a field the member changes loses its own,
 * and the address and the area lose theirs when the kind or the valuation stops asking for them.
 */
export function errorsAfterChange<E extends Partial<Record<keyof PropertyDraft, string>>>(
  errors: E,
  patch: Partial<PropertyDraft>,
): E {
  const next = { ...errors }
  const touched = Object.keys(patch) as (keyof PropertyDraft)[]
  if (touched.includes('propertyType') || touched.includes('valuationMode')) touched.push('address', 'surfaceArea')
  for (const key of touched) delete next[key]
  return next
}

type FieldCheck = (draft: PropertyDraft, t: TFunction) => string | undefined

// The amounts the server takes as decimals of zero or more.
const amount = (field: keyof PropertyDraft): FieldCheck => (draft, t) => {
  const value = amountOf(draft[field] as string)
  return value == null || (Number.isFinite(value) && value >= 0) ? undefined : t('accounts.form.amountInvalid')
}

// The server keeps counts, floors and years as 16-bit whole numbers: "2,5" pieces was refused by
// the save with a message about deserialising, so the field says it first.
const wholeNumber = (field: keyof PropertyDraft, min: number, max: number): FieldCheck => (draft, t) => {
  const value = amountOf(draft[field] as string)
  if (value == null) return undefined
  return Number.isInteger(value) && value >= min && value <= max
    ? undefined
    : t('property.validation.wholeNumber', { min, max })
}

const length = (field: keyof PropertyDraft, max: number): FieldCheck => (draft, t) =>
  (draft[field] as string).trim().length > max ? t('property.validation.tooLong', { max }) : undefined

const CHECKS: Partial<Record<keyof PropertyDraft, FieldCheck>> = {
  description: length('description', 5000),
  address: (draft, t) =>
    needsPlaceAndArea(draft) && draft.address.trim() === ''
      ? t('property.validation.addressRequired')
      : length('address', 500)(draft, t),
  postalCode: length('postalCode', 10),
  city: length('city', 120),
  surfaceArea: (draft, t) =>
    needsPlaceAndArea(draft) && draft.surfaceArea.trim() === ''
      ? t('property.validation.surfaceRequired')
      : amount('surfaceArea')(draft, t),
  landArea: amount('landArea'),
  rooms: wholeNumber('rooms', 0, 999),
  bedrooms: wholeNumber('bedrooms', 0, 999),
  bathrooms: wholeNumber('bathrooms', 0, 999),
  constructionYear: wholeNumber('constructionYear', 1000, 2200),
  floorNumber: wholeNumber('floorNumber', -10, 999),
  floorsTotal: wholeNumber('floorsTotal', 0, 999),
  garageCount: wholeNumber('garageCount', 0, 999),
  parkingCount: wholeNumber('parkingCount', 0, 999),
  purchasePrice: (draft, t) =>
    draft.purchasePrice.trim() === '' ? t('property.validation.purchasePrice') : amount('purchasePrice')(draft, t),
  agencyFees: amount('agencyFees'),
  notaryFees: amount('notaryFees'),
  worksCost: amount('worksCost'),
  rentalIncome: amount('rentalIncome'),
}

/**
 * What each of `fields` cannot take, in words; an empty object when they can be saved. The add
 * dialog checks one step's fields at a time, the edit dialog all of them.
 */
export function validatePropertyDraft(
  draft: PropertyDraft,
  t: TFunction,
  fields: readonly (keyof PropertyDraft)[] = Object.keys(CHECKS) as (keyof PropertyDraft)[],
): PropertyDraftErrors {
  const errors: PropertyDraftErrors = {}
  for (const field of fields) {
    const message = CHECKS[field]?.(draft, t)
    if (message) errors[field] = message
  }
  return errors
}

/** The request for a draft `validatePropertyDraft` accepted. */
export function propertyRequest(draft: PropertyDraft): RealEstateMetadataRequest {
  const isApartment = draft.propertyType === 'APARTMENT'
  const number = (value: string) => amountOf(value) ?? null
  return {
    purchasePrice: amountOf(draft.purchasePrice) ?? 0,
    purchaseDate: draft.purchaseDate || null,
    agencyFees: number(draft.agencyFees),
    notaryFees: number(draft.notaryFees),
    worksCost: number(draft.worksCost),
    propertyType: draft.propertyType || draft.unreadPropertyType || null,
    category: draft.category || null,
    description: draft.description.trim() || null,
    address: draft.address.trim() || null,
    postalCode: draft.postalCode.trim() || null,
    city: draft.city.trim() || null,
    country: 'FR',
    surfaceArea: number(draft.surfaceArea),
    // A plot only for a house, a floor and a lift only for a flat: the fields of another kind
    // are hidden, so what they held from before the kind changed is not sent.
    landArea: draft.propertyType === 'HOUSE' ? number(draft.landArea) : null,
    rooms: number(draft.rooms),
    bedrooms: number(draft.bedrooms),
    bathrooms: number(draft.bathrooms),
    constructionYear: number(draft.constructionYear),
    floorNumber: isApartment ? number(draft.floorNumber) : null,
    floorsTotal: isApartment ? number(draft.floorsTotal) : null,
    hasElevator: isApartment ? draft.hasElevator : null,
    garageCount: number(draft.garageCount),
    parkingCount: number(draft.parkingCount),
    hasGarden: draft.hasGarden,
    hasTerrace: draft.hasTerrace,
    hasBalcony: draft.hasBalcony,
    energyClass: draft.energyClass || null,
    valuationMode: draft.valuationMode,
    rentalIncome: number(draft.rentalIncome),
  }
}

/** What the property cost in all, the balance a new account starts from before its estimate. */
export function costBasis(draft: PropertyDraft): number {
  return [draft.purchasePrice, draft.notaryFees, draft.agencyFees, draft.worksCost]
    .reduce((sum, value) => sum + (amountOf(value) ?? 0), 0)
}

/**
 * The street part of an address suggestion. The national base labels a match "12 Rue de la
 * République 33000 Bordeaux"; postcode and town have fields of their own, and kept in the street
 * too they were shown twice on the property ("…33000 Bordeaux, 33000 Bordeaux").
 */
export function streetOf(suggestion: GeocodeSuggestion): string {
  const place = [suggestion.postcode, suggestion.city].filter(Boolean).join(' ')
  const label = suggestion.label.trim()
  return place && label.endsWith(` ${place}`) ? label.slice(0, -place.length).trim() : label
}
