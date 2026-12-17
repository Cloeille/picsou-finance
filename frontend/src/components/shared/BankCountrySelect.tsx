import { useEffect, useMemo } from 'react'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { useTranslation } from 'react-i18next'
import { useBankCountries } from '@/features/sync/hooks'
import { cn, formatCountryName } from '@/lib/utils'

interface BankCountrySelectProps {
  value: string
  onChange: (country: string) => void
  /** Suppress the load-error caption when the country picker is an optional enhancement (e.g. manual BankPicker). */
  silentFallback?: boolean
  /** Replaces the fixed width, for a layout that stacks the picker under the search. */
  className?: string
  /** The height and corners of an Astryx field, for a picker that sits beside one. */
  compact?: boolean
}

/** Picsou's primary market — the initial/fallback selection everywhere a country picker appears. */
export const DEFAULT_BANK_COUNTRY = 'FR'

const FALLBACK_COUNTRIES = [DEFAULT_BANK_COUNTRY]

/**
 * Country picker for the bank search step (AddAccountModal's BankWizard, BankSyncTab).
 * Options come live from `GET /api/sync/countries` (whatever the active provider actually
 * covers) rather than a hardcoded list, so coverage never drifts from reality. The backend
 * already returns codes sorted; this just pins the default market first for convenience.
 */
export function BankCountrySelect({ value, onChange, silentFallback = false, className, compact = false }: BankCountrySelectProps) {
  const { t } = useTranslation()
  const { data: countries, isError, isSuccess } = useBankCountries()
  const hasCountries = !!countries && countries.length > 0

  // Show the "couldn't load" message whenever we're genuinely stuck on the France-only
  // fallback (the request failed, or it succeeded but came back empty) — but NOT while the
  // query is still loading, and NOT if we still have real (possibly stale) data from a prior
  // success, since the message would then be false ("showing France only" while the full
  // list is actually rendered).
  const showLoadError = !silentFallback && !hasCountries && (isError || isSuccess)

  const options = useMemo(() => {
    const codes = hasCountries ? countries : FALLBACK_COUNTRIES
    const ordered = codes.includes(DEFAULT_BANK_COUNTRY)
      ? [DEFAULT_BANK_COUNTRY, ...codes.filter((c) => c !== DEFAULT_BANK_COUNTRY)]
      : codes
    return ordered.map((code) => ({ code, label: formatCountryName(code) }))
  }, [countries, hasCountries])

  // If the current value isn't in the loaded list (e.g. the active provider has no
  // DEFAULT_BANK_COUNTRY coverage), the native <NativeSelect> would render blank while searches
  // silently kept filtering by the invisible stale value — snap to the first real option.
  // `onChange` is a useState setter from both call sites (referentially stable across
  // renders), so including it here doesn't risk a thrashing loop.
  useEffect(() => {
    if (options.length > 0 && !options.some((o) => o.code === value)) {
      onChange(options[0].code)
    }
  }, [options, value, onChange])

  return (
    <div className={cn('flex w-32 shrink-0 flex-col gap-1', className)}>
      <NativeSelect
        value={value}
        onChange={(e) => onChange(e.target.value)}
        aria-label={t('sync.banks.country')}
        className={cn(
          'w-full border border-input bg-background px-3 text-sm text-foreground [color-scheme:light] dark:[color-scheme:dark]',
          compact
            ? 'h-8 rounded-[10px] border-[var(--color-border-control)] bg-[var(--color-background-surface)] hover:bg-[var(--color-background-surface)] dark:bg-[var(--color-background-surface)]'
            : 'h-10 rounded-md',
        )}
      >
        {options.map((o) => (
          <option key={o.code} value={o.code}>{o.label}</option>
        ))}
      </NativeSelect>
      {showLoadError && (
        <span className="text-xs leading-snug text-destructive">{t('sync.banks.countriesLoadError')}</span>
      )}
    </div>
  )
}
