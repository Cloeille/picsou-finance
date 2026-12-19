import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { List, ListItem } from '@astryxdesign/core/List'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Bank } from '@phosphor-icons/react'
import type { AccountType } from '@/types/api'
import { Avatar, AvatarImage, AvatarFallback } from '@/components/ui/avatar'
import { DEFAULT_BANK_COUNTRY, useBankCountryOptions } from '@/features/sync/bank-countries'
import { useSearchInstitutions } from '@/features/sync/hooks'
import { INSURER_ACCOUNT_TYPES, matchInsurerProviders } from '@/lib/provider-logos'

interface BankPickerProps {
  /** The field's label: "Bank", or "Lender" on a loan. */
  label: string
  isOptional?: boolean
  /** The bank's name — what is stored on the account as `provider`. */
  value: string
  placeholder?: string
  /**
   * Account type being created or edited. When it is a life-insurance or retirement wrapper
   * (`ASSURANCE_VIE` or `PER`), the picker also proposes the curated French insurers list
   * alongside Enable Banking's catalog, available even when bank sync is not configured.
   */
  accountType?: AccountType
  /**
   * `institutionId` is the catalog's own id for the bank that was picked, and is undefined
   * whenever the name was typed or chosen from the curated insurers list. The backend consumes
   * it to resolve Enable Banking logos and never stores it.
   */
  onChange: (bankName: string, institutionId?: string) => void
}

interface PickerSuggestion {
  key: string
  name: string
  logoUrl: string | null
  badge: string
  institutionId?: string
}

function normalizeName(value: string): string {
  return value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().trim()
}

/**
 * The bank field of the manual account form: free text that also searches the institution
 * catalog, so picking a bank from the list is what gives a hand-entered account a real logo.
 * For life-insurance and PER accounts, it also surfaces the curated French insurers list so
 * manual contracts can pick their insurer name even when Enable Banking is not configured.
 *
 * <p>Free text first, list second — deliberately. The catalog only exists when Enable Banking
 * is configured, and a bank Picsou cannot sync (a foreign account, a broker, the local credit
 * union) still deserves a name on its card. So the input is never blocked on the search: an
 * empty, failed or unconfigured catalog simply means no catalog suggestions, exactly the
 * behaviour this field had before. See `docs/features/bank-logos.md`.
 */
export function BankPicker({ label, isOptional, value, placeholder, accountType, onChange }: BankPickerProps) {
  const { t } = useTranslation()
  const [country, setCountry] = useState(DEFAULT_BANK_COUNTRY)
  // Suggestions are dismissed on pick, and re-armed on the next keystroke (or focus for insurers):
  // without this, choosing "Crédit Agricole" leaves a list still matching "Crédit Agricole" open.
  const [showSuggestions, setShowSuggestions] = useState(false)

  const offersInsurers = accountType !== undefined && INSURER_ACCOUNT_TYPES.has(accountType)
  const { options: countryOptions } = useBankCountryOptions(country, setCountry)
  const showCountryPicker = countryOptions.length > 1
  const { data: institutions } = useSearchInstitutions(value.trim(), country)

  const suggestions = useMemo<PickerSuggestion[]>(() => {
    if (!showSuggestions) return []
    const items: PickerSuggestion[] = []
    const seen = new Set<string>()

    if (offersInsurers) {
      const badge = t('accounts.insurerBadge')
      for (const insurer of matchInsurerProviders(value)) {
        seen.add(normalizeName(insurer.name))
        items.push({
          key: `insurer:${insurer.name}`,
          name: insurer.name,
          logoUrl: null,
          badge,
        })
      }
    }

    for (const institution of institutions ?? []) {
      if (seen.has(normalizeName(institution.name))) continue
      items.push({
        key: institution.id,
        name: institution.name,
        logoUrl: institution.logoUrl,
        badge: institution.country,
        institutionId: institution.id,
      })
    }

    return items
  }, [showSuggestions, offersInsurers, value, institutions, t])

  // In a dialog the fields scroll: the list opens under the field, often below the fold, and
  // would go unseen. It is brought into view as it appears.
  const listRef = useRef<HTMLDivElement>(null)
  const hasSuggestions = suggestions.length > 0
  useEffect(() => {
    if (hasSuggestions) listRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [hasSuggestions])

  return (
    <div
      className="grid min-w-0 grid-cols-1 items-start gap-4 sm:grid-cols-2"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setShowSuggestions(false)
        }
      }}
    >
      {/* Two columns, like the rest of the account form: the suggestions sit right under the
          field they complete, the country, a field of its own, beside it, or under both on a
          phone. */}
      <div className="flex min-w-0 flex-col gap-2">
        <TextInput
          label={label}
          isOptional={isOptional}
          value={value}
          placeholder={placeholder}
          autoComplete="off"
          hasSpellCheck={false}
          onFocus={() => {
            if (offersInsurers) setShowSuggestions(true)
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape') setShowSuggestions(false)
          }}
          onChange={(next) => {
            setShowSuggestions(true)
            // The id belongs to the bank that was picked; the moment the text diverges from it
            // the account would otherwise be saved under one bank's name and another's logo.
            onChange(next, undefined)
          }}
        />
        {hasSuggestions && (
          <div
            ref={listRef}
            className="max-h-48 overflow-y-auto rounded-[10px] border border-[var(--color-border-control)] px-2"
          >
            <List density="compact" hasDividers>
              {suggestions.map((item) => (
                <ListItem
                  key={item.key}
                  // A node, not a string: Astryx cuts a string label on one line without a title.
                  label={<span>{item.name}</span>}
                  startContent={
                    <Avatar className="size-5 shrink-0 rounded-sm after:rounded-sm">
                      {item.logoUrl && (
                        <AvatarImage src={item.logoUrl} alt="" className="rounded-sm object-contain" />
                      )}
                      <AvatarFallback className="rounded-sm bg-transparent">
                        <Bank className="size-5 text-muted-foreground" />
                      </AvatarFallback>
                    </Avatar>
                  }
                  endContent={<Text type="supporting" color="secondary">{item.badge}</Text>}
                  onClick={() => {
                    setShowSuggestions(false)
                    onChange(item.name, item.institutionId)
                  }}
                />
              ))}
            </List>
          </div>
        )}
      </div>
      {showCountryPicker && (
        // Its own Selector rather than BankCountrySelect: it is shown only when there is more than
        // one country, which this component already knows from the same options.
        <div className="min-w-0">
          <Selector
            label={t('sync.banks.country')}
            options={countryOptions.map((o) => ({ value: o.code, label: o.label }))}
            value={country}
            onChange={setCountry}
            hasSearch={countryOptions.length > 8}
            searchPlaceholder={t('common.search')}
            presentation="adaptive"
            width="100%"
          />
        </div>
      )}
    </div>
  )
}
