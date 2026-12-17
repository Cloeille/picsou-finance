import { NativeSelect } from '@/components/shared/NativeSelect'
import { useTranslation } from 'react-i18next'
import { useBankCountryOptions } from '@/features/sync/bank-countries'
import { cn } from '@/lib/utils'

interface BankCountrySelectProps {
  value: string
  onChange: (country: string) => void
  /** Suppress the load-error caption when the country picker is an optional enhancement. */
  silentFallback?: boolean
  /** Replaces the fixed width, for a layout that stacks the picker under the search. */
  className?: string
  /** The height and corners of an Astryx field, for a picker that sits beside one. */
  compact?: boolean
}

/**
 * Country picker for the bank search step (AddAccountModal's BankWizard, BankSyncTab).
 * Options come live from `GET /api/sync/countries` (whatever the active provider actually
 * covers) rather than a hardcoded list, so coverage never drifts from reality. The backend
 * already returns codes sorted; this just pins the default market first for convenience.
 */
export function BankCountrySelect({ value, onChange, silentFallback = false, className, compact = false }: BankCountrySelectProps) {
  const { t } = useTranslation()
  const { options, hasCountries, isError, isSuccess } = useBankCountryOptions(value, onChange)

  // Show the "couldn't load" message whenever we're genuinely stuck on the France-only
  // fallback (the request failed, or it succeeded but came back empty) — but NOT while the
  // query is still loading, and NOT if we still have real (possibly stale) data from a prior
  // success, since the message would then be false ("showing France only" while the full
  // list is actually rendered).
  const showLoadError = !silentFallback && !hasCountries && (isError || isSuccess)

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
