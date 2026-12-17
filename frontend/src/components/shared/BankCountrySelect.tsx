import { useTranslation } from 'react-i18next'
import { Selector } from '@astryxdesign/core/Selector'
import { useBankCountryOptions } from '@/features/sync/bank-countries'

interface BankCountrySelectProps {
  value: string
  onChange: (country: string) => void
  /** Suppress the load-error caption when the country picker is an optional enhancement. */
  silentFallback?: boolean
  /** Hidden where the search beside it hides its own label too (the add-account dialog). */
  isLabelHidden?: boolean
}

/**
 * Country picker for the bank search (the add-account dialog and the Sync tab), an Astryx
 * Selector like the fields around it: a Radix select's list would open behind an Astryx dialog,
 * out of reach. Options come live from `GET /api/sync/countries` (whatever the active provider
 * actually covers) rather than a hardcoded list, so coverage never drifts from reality; the
 * default market is pinned first.
 */
export function BankCountrySelect({ value, onChange, silentFallback = false, isLabelHidden = false }: BankCountrySelectProps) {
  const { t } = useTranslation()
  const { options, hasCountries, isError, isSuccess } = useBankCountryOptions(value, onChange)

  // Show the "couldn't load" message whenever we're genuinely stuck on the France-only
  // fallback (the request failed, or it succeeded but came back empty) — but NOT while the
  // query is still loading, and NOT if we still have real (possibly stale) data from a prior
  // success, since the message would then be false ("showing France only" while the full
  // list is actually rendered). A notice, not an error: France still searches.
  const showLoadError = !silentFallback && !hasCountries && (isError || isSuccess)

  return (
    <Selector
      label={t('sync.banks.country')}
      isLabelHidden={isLabelHidden}
      options={options.map((o) => ({ value: o.code, label: o.label }))}
      value={value}
      onChange={(next) => { if (next) onChange(next) }}
      hasSearch={options.length > 8}
      searchPlaceholder={t('common.search')}
      presentation="adaptive"
      width="100%"
      status={showLoadError ? { type: 'warning', message: t('sync.banks.countriesLoadError') } : undefined}
    />
  )
}
