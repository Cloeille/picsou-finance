import { Fragment, Suspense, useEffect, useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useSearchParams } from 'react-router'
import { MagnifyingGlass, X } from '@phosphor-icons/react'
import { PageHeader } from '@/components/shared/PageHeader'
import { ScrollStrip } from '@/components/shared/ScrollStrip'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useTablist } from '@/hooks/use-tablist'
import { cn } from '@/lib/utils'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { useDesktopUnavailable } from '@/features/desktop/hooks'
import {
  CONNECTOR_CATALOG,
  SYNC_CATEGORIES,
  matchesConnectorSearch,
  type SyncCategory,
} from '@/features/sync/connector-catalog'

const LOUVE_CALLBACK_PATH = '/sync/louve/callback'

const BankSyncTab = lazyWithRetry(() => import('./BankSyncTab').then((m) => ({ default: m.BankSyncTab })))
const CryptoExchangeTab = lazyWithRetry(() => import('./CryptoExchangeTab').then((m) => ({ default: m.CryptoExchangeTab })))
const CryptoWalletTab = lazyWithRetry(() => import('./CryptoWalletTab').then((m) => ({ default: m.CryptoWalletTab })))
const TradeRepublicTab = lazyWithRetry(() => import('./TradeRepublicTab').then((m) => ({ default: m.TradeRepublicTab })))
const RevolutTab = lazyWithRetry(() => import('./RevolutTab').then((m) => ({ default: m.RevolutTab })))
const IbkrTab = lazyWithRetry(() => import('./IbkrTab').then((m) => ({ default: m.IbkrTab })))
const SimplefinTab = lazyWithRetry(() => import('./SimplefinTab').then((m) => ({ default: m.SimplefinTab })))
const YomoniTab = lazyWithRetry(() => import('./YomoniTab').then((m) => ({ default: m.YomoniTab })))
const WiseTab = lazyWithRetry(() => import('./WiseTab').then((m) => ({ default: m.WiseTab })))
const FinaryTab = lazyWithRetry(() => import('./FinaryTab').then((m) => ({ default: m.FinaryTab })))
const HomeBankTab = lazyWithRetry(() => import('./HomeBankTab').then((m) => ({ default: m.HomeBankTab })))
const BourseDirectTab = lazyWithRetry(() => import('./BourseDirectTab').then((m) => ({ default: m.BourseDirectTab })))
const AccountsVisibilityTab = lazyWithRetry(() => import('./AccountsVisibilityTab').then((m) => ({ default: m.AccountsVisibilityTab })))
const DegiroTab = lazyWithRetry(() => import('./DegiroTab').then((m) => ({ default: m.DegiroTab })))
const AmundiTab = lazyWithRetry(() => import('./AmundiTab').then((m) => ({ default: m.AmundiTab })))
const CmesTab = lazyWithRetry(() => import('./CmesTab').then((m) => ({ default: m.CmesTab })))
const GroupamaEsTab = lazyWithRetry(() => import('./GroupamaEsTab').then((m) => ({ default: m.GroupamaEsTab })))
const NatixisTab = lazyWithRetry(() => import('./NatixisTab').then((m) => ({ default: m.NatixisTab })))
const CicTab = lazyWithRetry(() => import('./CicTab').then((m) => ({ default: m.CicTab })))
const AmexTab = lazyWithRetry(() => import('./AmexTab').then((m) => ({ default: m.AmexTab })))
const CorumTab = lazyWithRetry(() => import('./CorumTab').then((m) => ({ default: m.CorumTab })))
const SofidyTab = lazyWithRetry(() => import('./SofidyTab').then((m) => ({ default: m.SofidyTab })))
const PremiereBriqueTab = lazyWithRetry(() => import('./PremiereBriqueTab').then((m) => ({ default: m.PremiereBriqueTab })))
const LouveTab = lazyWithRetry(() => import('./LouveTab').then((m) => ({ default: m.LouveTab })))
const BoursoTab = lazyWithRetry(() => import('./BoursoTab').then((m) => ({ default: m.BoursoTab })))
const CaisseEpargneTab = lazyWithRetry(() => import('./CaisseEpargneTab').then((m) => ({ default: m.CaisseEpargneTab })))
const BanquePopulaireTab = lazyWithRetry(() => import('./BanquePopulaireTab').then((m) => ({ default: m.BanquePopulaireTab })))
const LbpTab = lazyWithRetry(() => import('./LbpTab').then((m) => ({ default: m.LbpTab })))
const BnpTab = lazyWithRetry(() => import('./BnpTab').then((m) => ({ default: m.BnpTab })))
const FortuneoTab = lazyWithRetry(() => import('./FortuneoTab').then((m) => ({ default: m.FortuneoTab })))
const ActualBudgetTab = lazyWithRetry(() => import('./ActualBudgetTab').then((m) => ({ default: m.ActualBudgetTab })))

const VALID_IDS = new Set<string>(CONNECTOR_CATALOG.map((c) => c.id))

function TabFallback() {
  const { t } = useTranslation()
  const [revealed, setRevealed] = useState(false)
  useEffect(() => {
    const id = setTimeout(() => setRevealed(true), 200)
    return () => clearTimeout(id)
  }, [])
  if (!revealed) return null
  return (
    <div role="status" aria-label={t('common.loading')}>
      <Skeleton className="h-64 w-full rounded-xl" />
    </div>
  )
}

export function SyncPage() {
  const { t } = useTranslation()
  const [searchParams, setSearchParams] = useSearchParams()
  const { pathname } = useLocation()
  const rawTab = searchParams.get('tab')
  // Derive the active tab from the URL so Back/Forward, deep links, and OAuth
  // callbacks (/sync/callback, /sync/louve/callback) update while mounted.
  const tab =
    rawTab && VALID_IDS.has(rawTab)
      ? rawTab
      : pathname === LOUVE_CALLBACK_PATH
        ? 'louve'
        : 'banks'
  const [query, setQuery] = useState('')
  const [category, setCategory] = useState<SyncCategory>('all')
  const desktopUnavailable = useDesktopUnavailable()

  const setTab = (next: string) => {
    setSearchParams(
      next === 'banks' && pathname !== LOUVE_CALLBACK_PATH ? {} : { tab: next },
      { replace: true },
    )
  }

  const filtered = useMemo(() => {
    return CONNECTOR_CATALOG.filter((c) => {
      if (category !== 'all' && !c.pinned && c.syncCategory !== category) return false
      return matchesConnectorSearch(c, query, t)
    })
  }, [category, query, t])
  // Pinned entries lead the catalog, so `filtered` already is the visual order `useTablist` must follow.
  const pinnedCount = filtered.filter((c) => c.pinned).length
  const spacerAfterId = pinnedCount > 0 && filtered.length > pinnedCount ? filtered[pinnedCount - 1].id : null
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
      case 'yomoni': return <YomoniTab />
      case 'wise': return <WiseTab />
      case 'amundi': return <AmundiTab />
      case 'cmes': return <CmesTab />
      case 'groupama-es': return <GroupamaEsTab />
      case 'natixis': return <NatixisTab />
      case 'cic': return <CicTab />
      case 'fortuneo': return <FortuneoTab />
      case 'amex': return <AmexTab />
      case 'corum': return <CorumTab />
      case 'sofidy': return <SofidyTab />
      case 'premiere-brique': return <PremiereBriqueTab />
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
      <PageHeader title={t('sync.title')} back={{ to: '/settings?tab=sync' }} />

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
                <Fragment key={id}>
                  <button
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
                  {id === spacerAfterId && <div aria-hidden="true" className="mx-0.5 w-px self-stretch bg-border/60" />}
                </Fragment>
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
                <Fragment key={id}>
                  <button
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
                  {id === spacerAfterId && <div aria-hidden="true" className="my-1 border-t border-border/60" />}
                </Fragment>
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
          aria-label={filteredIds.includes(tab) ? undefined : t(CONNECTOR_CATALOG.find((c) => c.id === tab)?.labelKey ?? 'sync.title')}
          // A panel may hold only an explanation (a bank the desktop app does not ship).
          tabIndex={0}
          className="min-w-0"
        >
          <Suspense fallback={<TabFallback />}>
            {renderPanel()}
          </Suspense>
        </div>
      </div>
    </div>
  )
}
