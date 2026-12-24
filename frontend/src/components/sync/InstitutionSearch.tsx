import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { Avatar, AvatarImage, AvatarFallback } from '@/components/ui/avatar'
import { BankCountrySelect } from '@/components/shared/BankCountrySelect'
import { DEFAULT_BANK_COUNTRY } from '@/features/sync/bank-countries'
import { List, ListItem } from '@astryxdesign/core/List'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Bank, CaretRight, MagnifyingGlass } from '@phosphor-icons/react'
import { SourceDisc } from '@/components/shared/AddAccountSourceList'
import { extractErrorMessage, formatApiError, getErrorCode, getErrorDetail } from '@/lib/errors'
import { useBankCountries, useSearchInstitutions } from '@/features/sync/hooks'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import type { Institution } from '@/types/api'
import { formatCountryName } from '@/lib/utils'
import { settingsPath } from '@/pages/settings/settings-paths'

function isEnableBankingNotConfigured(err: unknown): boolean {
  if (getErrorCode(err) === 'ENABLE_BANKING_NOT_CONFIGURED') return true
  const detail = getErrorDetail(err) ?? ''
  return (
    detail.includes('Enable Banking is not fully configured') ||
    detail.includes('Enable Banking private key is missing')
  )
}

/** Where N26 shares its Spaces: its France entry gives the same customer the main account alone,
    without a word (#921). Not said of the other countries, whose entries nobody has compared. */
const N26_SPACES_COUNTRY = 'DE'
const N26_WITHOUT_SPACES = 'N26::FR::personal'

interface InstitutionSearchProps {
  onConnect: (institutionId: string, institutionName: string) => void
  connecting: boolean
  /** `page` is the Sync tab (a labelled search, a Connect button per bank); `modal` is the
      add-account dialog's list, as its source list, where a row leads to the next step. */
  layout: 'page' | 'modal'
  /** The search to start from: what the member already typed in the add-account source list. */
  initialQuery?: string
}

function InstitutionLogo({ logoUrl }: { logoUrl?: string | null }) {
  return (
    <Avatar className="size-5 shrink-0 rounded-sm after:rounded-sm">
      {logoUrl && <AvatarImage src={logoUrl} alt="" className="rounded-sm object-contain" />}
      <AvatarFallback className="rounded-sm bg-transparent">
        <Bank className="size-5" />
      </AvatarFallback>
    </Avatar>
  )
}

export function InstitutionSearch({ onConnect, connecting, layout, initialQuery = '' }: InstitutionSearchProps) {
  const { t } = useTranslation()
  const modal = layout === 'modal'
  const isAdmin = useAuthStore((s) => s.user?.role) === 'ADMIN'
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const showAdminConfig = isAdmin && isAdvancedMode
  const [searchQuery, setSearchQuery] = useState(initialQuery)
  const [country, setCountry] = useState(DEFAULT_BANK_COUNTRY)

  const {
    data: countries,
    isError: countriesFailed,
    isSuccess: countriesLoaded,
    error: countriesError,
  } = useBankCountries()

  const hasCountries = !!countries && countries.length > 0
  const enableBankingNotConfigured =
    !hasCountries && countriesFailed && isEnableBankingNotConfigured(countriesError)
  const showCountriesLoadError =
    !hasCountries && !enableBankingNotConfigured && (countriesFailed || countriesLoaded)
  // Restricted mode is the admin's setup at Enable Banking, in its own vocabulary ("Control
  // Panel"): it helps the person who configured it, and reads as noise to a member adding a bank,
  // who learns what it means from the error a restricted connection returns.
  const showRestrictedModeNote = showAdminConfig && countriesLoaded && hasCountries && !enableBankingNotConfigured

  const {
    data: institutions,
    isError: searchFailed,
    isLoading: searchLoading,
    error: searchError,
  } = useSearchInstitutions(searchQuery.trim(), country)

  const searchEnabled = searchQuery.trim().length >= 2

  function describe(inst: Institution) {
    if (inst.psuType === 'business') return <span>{t('sync.banks.proDescription')}</span>
    if (inst.id === N26_WITHOUT_SPACES && countries?.includes(N26_SPACES_COUNTRY)) {
      return <span>{t('sync.banks.n26SpacesDescription', { country: formatCountryName(N26_SPACES_COUNTRY) })}</span>
    }
    return undefined
  }

  return (
    <div className="flex flex-col gap-4">
      {/* Stacked on a phone, where the country beside the search would leave it a third of the
          width. In the dialog the search keeps the focus the member typed into on the previous
          screen; on the page it waits to be picked, as the other connectors' fields. */}
      <div className="flex flex-col gap-2 sm:flex-row sm:items-end">
        <div className="min-w-0 flex-1">
          <TextInput
            type="search"
            label={t('sync.banks.search')}
            isLabelHidden={modal}
            placeholder={t('sync.banks.searchPlaceholder')}
            startIcon={MagnifyingGlass}
            value={searchQuery}
            onChange={setSearchQuery}
            hasClear
            hasAutoFocus={modal && initialQuery === ''}
          />
        </div>
        <div className="w-full sm:w-40">
          <BankCountrySelect value={country} onChange={setCountry} silentFallback isLabelHidden={modal} />
        </div>
      </div>

      {enableBankingNotConfigured && (
        <Banner
          status="warning"
          role="alert"
          title={t(showAdminConfig ? 'sync.banks.notConfigured' : 'sync.banks.notConfiguredMember')}
          endContent={showAdminConfig ? (
            <Button label={t('sync.banks.configureEnableBanking')} variant="secondary" size="sm" href={settingsPath('integrations')} />
          ) : undefined}
        />
      )}

      {showCountriesLoadError && (
        <p role="alert">
          <Text type="supporting" color="secondary">{t('sync.banks.countriesLoadError')}</Text>
        </p>
      )}

      {searchLoading && (
        <div role="status" className="flex items-center gap-2">
          <Spinner size="sm" aria-hidden="true" />
          <Text type="supporting" color="secondary">{t('common.loading')}</Text>
        </div>
      )}

      {searchEnabled && searchFailed && !searchLoading && !(enableBankingNotConfigured && isEnableBankingNotConfigured(searchError)) && (
        <Banner
          status="error"
          role="alert"
          title={modal
            ? extractErrorMessage(searchError, t('sync.banks.searchError'))
            : formatApiError(searchError, t, 'sync.banks.searchError')}
        />
      )}

      {searchEnabled && !searchFailed && institutions && institutions.length > 0 && (
        <List density="compact" edge="outset" hasDividers>
          {institutions.map((inst) => (
            <ListItem
              key={inst.id}
              // In the dialog, picking a bank asks for nothing yet: the next screen says where it
              // leads. On the page, Connect leaves for the bank's site at once, so it says so.
              onClick={modal ? () => onConnect(inst.id, inst.name) : undefined}
              isDisabled={modal && connecting}
              // Nodes, not strings: Astryx cuts a string label or description on one line.
              label={<span>{inst.name}</span>}
              // Said in words rather than as a "Pro" badge whose meaning sat in a hover title,
              // which a touch screen never shows: the same bank often comes twice, once a side.
              description={describe(inst)}
              startContent={<SourceDisc><InstitutionLogo logoUrl={inst.logoUrl} /></SourceDisc>}
              endContent={modal
                ? <CaretRight data-slot="source-arrow" className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                : (
                  <Button
                    label={t('sync.banks.connect')}
                    variant="secondary"
                    size="sm"
                    isDisabled={connecting}
                    onClick={() => onConnect(inst.id, inst.name)}
                  />
                )}
            />
          ))}
        </List>
      )}

      {searchEnabled && !searchFailed && institutions && institutions.length === 0 && !searchLoading && (
        <Text type="supporting" color="secondary">{t('sync.banks.noResults')}</Text>
      )}

      {/* Last: the results come right under the search, the administrator's note after them. */}
      {showRestrictedModeNote && (
        <Text type="supporting" color="secondary">{t('sync.banks.restrictedModeNote')}</Text>
      )}
    </div>
  )
}
