import { useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useSearchParams } from 'react-router'
import { MagnifyingGlass, X } from '@phosphor-icons/react'
import { PageHeader } from '@/components/shared/PageHeader'
import { ScrollStrip } from '@/components/shared/ScrollStrip'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { useTablist } from '@/hooks/use-tablist'
import { cn } from '@/lib/utils'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { useDesktopUnavailable } from '@/features/desktop/hooks'
import {
  CONNECTOR_CATALOG,
  SYNC_CATEGORIES,
  matchesConnectorSearch,
  type SyncCategory,
} from '@/features/sync/connector-catalog'
import { BankSyncTab } from './BankSyncTab'
import { CryptoExchangeTab } from './CryptoExchangeTab'
import { CryptoWalletTab } from './CryptoWalletTab'
import { TradeRepublicTab } from './TradeRepublicTab'
import { RevolutTab } from './RevolutTab'
import { IbkrTab } from './IbkrTab'
import { SimplefinTab } from './SimplefinTab'
import { WiseTab } from './WiseTab'
import { FinaryTab } from './FinaryTab'
import { HomeBankTab } from './HomeBankTab'
import { BourseDirectTab } from './BourseDirectTab'
import { AccountsVisibilityTab } from './AccountsVisibilityTab'
import { DegiroTab } from './DegiroTab'
import { AmundiTab } from './AmundiTab'
import { CmesTab } from './CmesTab'
import { NatixisTab } from './NatixisTab'
import { CicTab } from './CicTab'
import { AmexTab } from './AmexTab'
import { CorumTab } from './CorumTab'
import { SofidyTab } from './SofidyTab'
import { LouveTab } from './LouveTab'
import { LOUVE_CALLBACK_PATH } from '@/components/sync/LouvePanel'
import { BoursoTab } from './BoursoTab'
import { CaisseEpargneTab } from './CaisseEpargneTab'
import { BanquePopulaireTab } from './BanquePopulaireTab'
import { LbpTab } from './LbpTab'
import { BnpTab } from './BnpTab'
import { FortuneoTab } from './FortuneoTab'
import { ActualBudgetTab } from './ActualBudgetTab'

const VALID_IDS = new Set<string>(CONNECTOR_CATALOG.map((c) => c.id))

export function SyncPage() {
  const { t } = useTranslation()
  const [searchParams, setSearchParams] = useSearchParams()
  const { pathname } = useLocation()
  const initialTab = searchParams.get('tab')
  // Louve Invest's OAuth callback lands on its own path and opens its tab.
  const [selectedTab, setTabState] = useState(() => {
    if (pathname === LOUVE_CALLBACK_PATH) return 'louve'
    return initialTab && VALID_IDS.has(initialTab) ? initialTab : 'banks'
  })
  // The desktop Enable Banking window lands here in-app; open Banks once, then let the user switch.
  const [callbackPath, setCallbackPath] = useState<string | null>(null)
  if (pathname === '/sync/callback' && callbackPath !== pathname) {
    setCallbackPath(pathname)
    setTabState('banks')
  } else if (pathname !== '/sync/callback' && callbackPath !== null) {
    setCallbackPath(null)
  }
  const tab = selectedTab
  const [query, setQuery] = useState('')
  const [category, setCategory] = useState<SyncCategory>('all')
  const desktopUnavailable = useDesktopUnavailable()

  const setTab = (next: string) => {
    setTabState(next)
    setSearchParams(next === 'banks' ? {} : { tab: next }, { replace: true })
  }

  const filtered = useMemo(() => {
    return CONNECTOR_CATALOG.filter((c) => {
      if (category !== 'all' && c.syncCategory !== category) return false
      return matchesConnectorSearch(c, query, t)
    })
  }, [category, query, t])
  const panelId = useId()
  const filteredIds = useMemo<string[]>(() => filtered.map((c) => c.id), [filtered])
  const mobileTablist = useTablist({ ids: filteredIds, activeId: tab, onChange: setTab, panelId })
  const desktopTablist = useTablist({ ids: filteredIds, activeId: tab, onChange: setTab, orientation: 'vertical', panelId })

  // A bank the desktop app does not ship: its panel says so instead of offering a login that cannot work.
  const unavailableOnDesktop = (
    <Card size="sm">
      <CardContent>
        <p className="text-sm text-muted-foreground">{t('desktop.unavailableDetail')}</p>
      </CardContent>
    </Card>
  )

  const renderPanel = () => {
    if (desktopUnavailable(tab)) return unavailableOnDesktop
    switch (tab) {
      case 'banks': return <BankSyncTab onOpenWiseJars={() => setTab('wise')} />
      case 'exchanges': return <CryptoExchangeTab />
      case 'wallets': return <CryptoWalletTab />
      case 'tr': return <TradeRepublicTab />
      case 'revolut': return <RevolutTab />
      case 'bourso': return <BoursoTab />
      case 'caisse-epargne': return <CaisseEpargneTab />
      case 'banque-populaire': return <BanquePopulaireTab />
      case 'lbp': return <LbpTab />
      case 'bnp': return <BnpTab />
      case 'bourse-direct': return <BourseDirectTab />
      case 'degiro': return <DegiroTab />
      case 'ibkr': return <IbkrTab />
      case 'simplefin': return <SimplefinTab />
      case 'wise': return <WiseTab />
      case 'amundi': return <AmundiTab />
      case 'cmes': return <CmesTab />
      case 'natixis': return <NatixisTab />
      case 'cic': return <CicTab />
      case 'fortuneo': return <FortuneoTab />
      case 'amex': return <AmexTab />
      case 'corum': return <CorumTab />
      case 'sofidy': return <SofidyTab />
      case 'louve': return <LouveTab />
      case 'actual': return <ActualBudgetTab />
      case 'finary': return <FinaryTab />
      case 'homebank': return <HomeBankTab />
      case 'visibility': return <AccountsVisibilityTab />
      default: return <BankSyncTab onOpenWiseJars={() => setTab('wise')} />
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader title={t('sync.title')} back={{ to: '/' }} />

      <div className="space-y-3">
        <div className="relative">
          <MagnifyingGlass
            className="pointer-events-none absolute left-3.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t('sync.searchPlaceholder')}
            aria-label={t('sync.searchPlaceholder')}
            className="pl-10 pr-10"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery('')}
              aria-label={t('setup.integrations.clearSearch')}
              className="absolute right-1 top-1/2 inline-flex size-8 -translate-y-1/2 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
            >
              <X className="size-4" aria-hidden="true" />
            </button>
          )}
        </div>

        <div
          role="group"
          aria-label={t('sync.categoriesLabel')}
          className="flex w-full flex-wrap items-center gap-1 rounded-lg border border-border/60 bg-background/80 p-1"
        >
          {SYNC_CATEGORIES.map((cat) => {
            const active = category === cat
            return (
              <button
                key={cat}
                type="button"
                aria-pressed={active}
                onClick={() => setCategory(cat)}
                className={cn(
                  'inline-flex h-8 flex-auto items-center justify-center rounded-md px-3 text-sm font-medium whitespace-nowrap transition-[background-color,color]',
                  active
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:text-foreground'
                )}
              >
                {t(`sync.categories.${cat}`)}
              </button>
            )
          })}
        </div>
      </div>

      {/* Mobile horizontal selector */}
      <div className="lg:hidden">
        <ScrollStrip activeKey={tab}>
          <div role="tablist" aria-label={t('sync.title')} className="flex w-max gap-1.5">
            {filtered.map(({ id, labelKey, icon: Icon }, index) => {
              const active = tab === id
              return (
                <button
                  key={id}
                  role="tab"
                  type="button"
                  {...mobileTablist.getTabProps(id, index)}
                  className={cn(
                    'inline-flex h-9 items-center gap-2 rounded-lg border px-3 text-sm font-medium whitespace-nowrap transition-colors',
                    active
                      ? 'border-primary bg-primary text-primary-foreground'
                      : 'border-border/60 bg-card text-muted-foreground hover:text-foreground'
                  )}
                >
                  <Icon className="size-4 shrink-0" />
                  <span>{t(labelKey)}</span>
                  {desktopUnavailable(id) && <Badge variant="secondary" className="ml-1">{t('desktop.unavailable')}</Badge>}
                </button>
              )
            })}
          </div>
        </ScrollStrip>
      </div>

      <div className="grid gap-6 lg:grid-cols-[248px_minmax(0,1fr)] lg:items-start">
        {/* Desktop left connector list */}
        <div
          role="tablist"
          aria-orientation="vertical"
          aria-label={t('sync.title')}
          className="hidden max-h-[calc(100vh-14rem)] space-y-1 overflow-y-auto rounded-xl border border-border/60 bg-card p-2 lg:block"
        >
          {filtered.length > 0 ? (
            filtered.map(({ id, labelKey, icon: Icon }, index) => {
              const active = tab === id
              return (
                <button
                  key={id}
                  role="tab"
                  type="button"
                  {...desktopTablist.getTabProps(id, index)}
                  className={cn(
                    'flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm transition-colors',
                    active
                      ? 'bg-muted font-semibold text-foreground'
                      : 'font-medium text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                  )}
                >
                  <Icon className={cn('size-4 shrink-0', active ? 'text-foreground' : 'text-muted-foreground')} />
                  <span className="truncate">{t(labelKey)}</span>
                  {desktopUnavailable(id) && <Badge variant="secondary" className="ml-1">{t('desktop.unavailable')}</Badge>}
                </button>
              )
            })
          ) : (
            <div className="space-y-2 p-4 text-center">
              <p className="text-sm text-muted-foreground">{t('setup.integrations.empty')}</p>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => {
                  setQuery('')
                  setCategory('all')
                }}
              >
                {t('setup.integrations.resetFilter')}
              </Button>
            </div>
          )}
        </div>

        {/* Active connector panel */}
        <div
          role="tabpanel"
          id={panelId}
          aria-labelledby={filteredIds.includes(tab) ? desktopTablist.getTabId(tab) : undefined}
          className="min-w-0"
        >
          {renderPanel()}
        </div>
      </div>
    </div>
  )
}
