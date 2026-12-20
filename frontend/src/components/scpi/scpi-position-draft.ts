import type { TFunction } from 'i18next'
import { editableAmount, parseAmount } from '@/lib/utils'
import type { DistributionFrequency, DividendPolicy, ScpiPosition, ScpiPositionRequest } from '@/types/api'

/** A position as its fields hold it: figures as typed, in the member's own decimal separator. */
export interface ScpiPositionDraft {
  managementCompany: string
  isin: string
  shareCount: string
  withdrawalPrice: string
  subscriptionPrice: string
  annualDistribution: string
  distributionFrequency: DistributionFrequency | ''
  dividendPolicy: DividendPolicy
  jouissanceDate: string
  corumFundCode: string
  sofidyFundCode: string
  louveFundCode: string
}

export type ScpiDraftErrors = Partial<Record<keyof ScpiPositionDraft, string>>

const FUND_CODE_MAX = 40
/** The fields the « Avancé » section holds: an error in one of them has to open it. */
export const FUND_CODE_FIELDS = ['corumFundCode', 'sofidyFundCode', 'louveFundCode'] as const

export const EMPTY_SCPI_DRAFT: ScpiPositionDraft = {
  managementCompany: '',
  isin: '',
  shareCount: '',
  withdrawalPrice: '',
  subscriptionPrice: '',
  annualDistribution: '',
  distributionFrequency: '',
  dividendPolicy: 'CASH',
  jouissanceDate: '',
  corumFundCode: '',
  sofidyFundCode: '',
  louveFundCode: '',
}

export function draftFromPosition(position: ScpiPosition | null | undefined, locale: string): ScpiPositionDraft {
  if (!position) return EMPTY_SCPI_DRAFT
  return {
    managementCompany: position.managementCompany ?? '',
    isin: position.isin ?? '',
    // "12,5" in French, as the member would type it, never the API's "12.5".
    shareCount: editableAmount(position.shareCount, locale),
    withdrawalPrice: editableAmount(position.withdrawalPriceEur, locale),
    subscriptionPrice: editableAmount(position.subscriptionPriceEur, locale),
    annualDistribution: editableAmount(position.annualDistributionPerShareEur, locale),
    distributionFrequency: position.distributionFrequency ?? '',
    dividendPolicy: position.dividendPolicy ?? 'CASH',
    jouissanceDate: position.jouissanceDate ?? '',
    corumFundCode: position.corumFundCode ?? '',
    sofidyFundCode: position.sofidyFundCode ?? '',
    louveFundCode: position.louveFundCode ?? '',
  }
}

const amountOf = (value: string): number | undefined => (value.trim() === '' ? undefined : parseAmount(value))
const isAmount = (value: number | undefined) => value == null || (Number.isFinite(value) && value >= 0)

/** What each field cannot take, in words; an empty object when the draft can be saved. */
export function validateScpiDraft(draft: ScpiPositionDraft, t: TFunction): ScpiDraftErrors {
  const errors: ScpiDraftErrors = {}
  const shares = amountOf(draft.shareCount)
  if (shares == null || !isAmount(shares)) errors.shareCount = t('scpi.validation.shareCount')
  if (!isAmount(amountOf(draft.withdrawalPrice))) errors.withdrawalPrice = t('accounts.form.amountInvalid')
  if (!isAmount(amountOf(draft.subscriptionPrice))) errors.subscriptionPrice = t('accounts.form.amountInvalid')
  // The amount and its frequency go together: one without the other forecasts nothing, silently.
  const distribution = amountOf(draft.annualDistribution)
  if (!isAmount(distribution)) errors.annualDistribution = t('accounts.form.amountInvalid')
  else if (distribution != null && draft.distributionFrequency === '') {
    errors.distributionFrequency = t('scpi.validation.frequencyRequired')
  } else if (distribution == null && draft.distributionFrequency !== '') {
    errors.annualDistribution = t('scpi.validation.distributionRequired')
  }
  const isin = draft.isin.trim()
  if (isin !== '' && isin.length !== 12) errors.isin = t('scpi.validation.isin')
  for (const field of FUND_CODE_FIELDS) {
    if (draft[field].trim().length > FUND_CODE_MAX) errors[field] = t('scpi.validation.codeTooLong', { max: FUND_CODE_MAX })
  }
  return errors
}

/**
 * The request for a draft `validateScpiDraft` accepted. `blankCode` is what an emptied fund code
 * sends: a new account has no link to keep (`null`), while on an existing one an empty string is
 * what detaches the fund, since `null` would leave the stored code as it is.
 */
export function scpiPositionRequest(draft: ScpiPositionDraft, blankCode: null | ''): ScpiPositionRequest {
  const code = (value: string) => value.trim() || blankCode
  return {
    isin: draft.isin.trim() || null,
    managementCompany: draft.managementCompany.trim() || null,
    corumFundCode: code(draft.corumFundCode),
    sofidyFundCode: code(draft.sofidyFundCode),
    louveFundCode: code(draft.louveFundCode),
    shareCount: amountOf(draft.shareCount) ?? 0,
    subscriptionPriceEur: amountOf(draft.subscriptionPrice) ?? null,
    withdrawalPriceEur: amountOf(draft.withdrawalPrice) ?? null,
    dividendPolicy: draft.dividendPolicy,
    jouissanceDate: draft.jouissanceDate || null,
    annualDistributionPerShareEur: amountOf(draft.annualDistribution) ?? null,
    distributionFrequency: draft.distributionFrequency || null,
  }
}
