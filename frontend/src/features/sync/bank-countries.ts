import { useEffect, useMemo } from 'react'
import { useBankCountries } from '@/features/sync/hooks'
import { formatCountryName } from '@/lib/utils'

/** Picsou's primary market — the initial/fallback selection everywhere a country picker appears. */
export const DEFAULT_BANK_COUNTRY = 'FR'

const FALLBACK_COUNTRIES = [DEFAULT_BANK_COUNTRY]

/**
 * The countries a bank search can cover, the default market first, with `value` kept among them:
 * a value the list no longer has moves to its first country. Shared by BankCountrySelect and by the
 * Astryx Selector of BankPicker, which lives in an Astryx dialog where a Radix select cannot open.
 */
export function useBankCountryOptions(value: string, onChange: (country: string) => void) {
  const { data: countries, isError, isSuccess } = useBankCountries()
  const hasCountries = !!countries && countries.length > 0

  const options = useMemo(() => {
    const codes = hasCountries ? countries : FALLBACK_COUNTRIES
    const ordered = codes.includes(DEFAULT_BANK_COUNTRY)
      ? [DEFAULT_BANK_COUNTRY, ...codes.filter((c) => c !== DEFAULT_BANK_COUNTRY)]
      : codes
    return ordered.map((code) => ({ code, label: formatCountryName(code) }))
  }, [countries, hasCountries])

  // If the current value isn't in the loaded list (e.g. the active provider has no
  // DEFAULT_BANK_COUNTRY coverage), the select would render blank while searches
  // silently kept filtering by the invisible stale value — snap to the first real option.
  // `onChange` is a useState setter from both call sites (referentially stable across
  // renders), so including it here doesn't risk a thrashing loop.
  useEffect(() => {
    if (options.length > 0 && !options.some((o) => o.code === value)) {
      onChange(options[0].code)
    }
  }, [options, value, onChange])

  return { options, hasCountries, isError, isSuccess }
}
