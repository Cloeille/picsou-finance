import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { AlertBanner } from '@/components/shared/AlertBanner'
import { Input } from '@/components/ui/input'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { Avatar, AvatarImage, AvatarFallback } from '@/components/ui/avatar'
import { BankCountrySelect } from '@/components/shared/BankCountrySelect'
import { DEFAULT_BANK_COUNTRY } from '@/features/sync/bank-countries'
import { List, ListItem } from '@astryxdesign/core/List'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Bank, CaretRight, CircleNotch, MagnifyingGlass } from '@phosphor-icons/react'
import { SourceDisc } from '@/components/shared/AddAccountSourceList'
import { extractErrorMessage, formatApiError, getErrorCode, getErrorDetail } from '@/lib/errors'
import { useBankCountries, useSearchInstitutions } from '@/features/sync/hooks'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'

function isEnableBankingNotConfigured(err: unknown): boolean {
  if (getErrorCode(err) === 'ENABLE_BANKING_NOT_CONFIGURED') return true
  const detail = getErrorDetail(err) ?? ''
  return (
    detail.includes('Enable Banking is not fully configured') ||
    detail.includes('Enable Banking private key is missing')
  )
}

interface InstitutionSearchProps {
  onConnect: (institutionId: string, institutionName: string) => void
  connecting: boolean
  /** `page` is the Sync tab (labelled, card rows); `modal` is the add-account dialog's list, as its source list. */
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

  function renderRow(inst: NonNullable<typeof institutions>[number]) {
    const proBadge = inst.psuType === 'business' && (
      <Badge variant="outline" title={t('sync.banks.proBadgeTitle')}>
        {t('sync.banks.proBadge')}
      </Badge>
    )
    const connect = (
      <Button
        size="sm"
        className="justify-self-end"
        onClick={() => onConnect(inst.id, inst.name)}
        disabled={connecting}
      >
        {t('sync.banks.connect')}
      </Button>
    )
    const country = <span className="justify-self-center text-xs text-muted-foreground">{inst.country}</span>

    return (
      <Card key={inst.id} size="sm">
        <CardContent className="grid grid-cols-[minmax(0,1fr)_2.5rem_auto] items-center gap-4">
          <div className="flex min-w-0 items-center gap-3">
            <Bank className="size-5 shrink-0 text-muted-foreground" />
            <span className="min-w-0 text-sm font-medium leading-5">{inst.name}</span>
            {proBadge}
          </div>
          {country}
          {connect}
        </CardContent>
      </Card>
    )
  }

  return (
    <div className={modal ? 'space-y-4' : 'space-y-3'}>
      {!modal && <label className="text-sm font-medium">{t('sync.banks.search')}</label>}
      {modal ? (
        // Stacked on a phone, where the country beside the search would leave it a third of the
        // width; the search keeps the focus the member typed into on the previous screen.
        <div className="flex flex-col gap-2 sm:flex-row sm:items-start">
          <div className="min-w-0 flex-1">
            <TextInput
              type="search"
              label={t('sync.banks.search')}
              isLabelHidden
              placeholder={t('sync.banks.searchPlaceholder')}
              startIcon={MagnifyingGlass}
              value={searchQuery}
              onChange={setSearchQuery}
              hasClear
              hasAutoFocus={initialQuery === ''}
            />
          </div>
          <BankCountrySelect value={country} onChange={setCountry} silentFallback compact className="w-full sm:w-40" />
        </div>
      ) : (
        <div className="flex items-start gap-2">
          <div className="relative flex-1">
            <MagnifyingGlass className="absolute left-3 top-1/2 -translate-y-1/2 size-4 text-muted-foreground" />
            <Input
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder={t('sync.banks.searchPlaceholder')}
              className="pl-10"
            />
          </div>
          <BankCountrySelect value={country} onChange={setCountry} silentFallback />
        </div>
      )}

      {enableBankingNotConfigured && (
        <AlertBanner
          variant="roomy"
          role="alert"
          className="gap-3"
          action={
            showAdminConfig ? (
              <Button
                variant="outline"
                size="sm"
                asChild
                className="shrink-0 bg-background text-foreground hover:bg-muted"
              >
                <a href="/admin?tab=integrations">{t('sync.banks.configureEnableBanking')}</a>
              </Button>
            ) : undefined
          }
        >
          {t(showAdminConfig ? 'sync.banks.notConfigured' : 'sync.banks.notConfiguredMember')}
        </AlertBanner>
      )}

      {showCountriesLoadError && (
        <p role="alert" className="text-xs leading-snug text-destructive">
          {t('sync.banks.countriesLoadError')}
        </p>
      )}

      {showRestrictedModeNote && (
        <p className="text-sm text-muted-foreground">
          {t('sync.banks.restrictedModeNote')}
        </p>
      )}

      {searchLoading && (
        modal ? (
          <div className="flex items-center gap-2 text-sm text-muted-foreground">
            <CircleNotch className="size-4 animate-spin" />
            {t('common.loading')}
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">{t('common.loading')}</p>
        )
      )}

      {searchEnabled && searchFailed && !searchLoading && !(enableBankingNotConfigured && isEnableBankingNotConfigured(searchError)) && (
        <AlertBanner>
          {modal
            ? extractErrorMessage(searchError, t('sync.banks.searchError'))
            : formatApiError(searchError, t, 'sync.banks.searchError')}
        </AlertBanner>
      )}

      {searchEnabled && !searchFailed && institutions && institutions.length > 0 && (
        modal ? (
          <List density="compact" edge="outset" hasDividers>
            {institutions.map((inst) => (
              <ListItem
                key={inst.id}
                // Picking a bank asks for nothing yet: the next screen says where it leads.
                onClick={() => onConnect(inst.id, inst.name)}
                isDisabled={connecting}
                // Nodes, not strings: Astryx cuts a string label or description on one line.
                label={<span>{inst.name}</span>}
                // Said in words rather than as a "Pro" badge whose meaning sat in a hover title,
                // which a touch screen never shows: the same bank often comes twice, once a side.
                description={inst.psuType === 'business' ? <span>{t('sync.banks.proDescription')}</span> : undefined}
                startContent={<SourceDisc><InstitutionLogo logoUrl={inst.logoUrl} /></SourceDisc>}
                endContent={<CaretRight data-slot="source-arrow" className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />}
              />
            ))}
          </List>
        ) : (
          <div className="space-y-2">{institutions.map(renderRow)}</div>
        )
      )}

      {searchEnabled && !searchFailed && institutions && institutions.length === 0 && !searchLoading && (
        <p className="text-sm text-muted-foreground">{t('sync.banks.noResults')}</p>
      )}
    </div>
  )
}
