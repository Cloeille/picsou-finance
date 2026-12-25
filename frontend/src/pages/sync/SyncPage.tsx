import { Suspense, useEffect, useMemo, useState, type ComponentType, type LazyExoticComponent } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigate, useSearchParams } from 'react-router'
import { Badge } from '@astryxdesign/core/Badge'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { CaretRight, MagnifyingGlass } from '@phosphor-icons/react'
import { PageHeader } from '@/components/shared/PageHeader'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { useDesktopUnavailable } from '@/features/desktop/hooks'
import {
  CONNECTOR_CATALOG,
  SYNC_CATEGORIES,
  matchesConnectorSearch,
  connectorPath,
  type SyncConnectorEntry,
  type SyncConnectorId,
} from '@/features/sync/connector-catalog'

// Both are OAuth redirect URIs registered with the providers: they must stay under /sync.
const BANK_CALLBACK_PATH = '/sync/callback'
const LOUVE_CALLBACK_PATH = '/sync/louve/callback'

const BankSyncTab = lazyWithRetry(() => import('./BankSyncTab').then((m) => ({ default: m.BankSyncTab })))

/** Every connector's panel but the banks one, which takes a prop. A new id fails to type-check until it has one. */
const PANELS: Record<Exclude<SyncConnectorId, 'banks'>, LazyExoticComponent<ComponentType>> = {
  exchanges: lazyWithRetry(() => import('./CryptoExchangeTab').then((m) => ({ default: m.CryptoExchangeTab }))),
  wallets: lazyWithRetry(() => import('./CryptoWalletTab').then((m) => ({ default: m.CryptoWalletTab }))),
  tr: lazyWithRetry(() => import('./TradeRepublicTab').then((m) => ({ default: m.TradeRepublicTab }))),
  revolut: lazyWithRetry(() => import('./RevolutTab').then((m) => ({ default: m.RevolutTab }))),
  ibkr: lazyWithRetry(() => import('./IbkrTab').then((m) => ({ default: m.IbkrTab }))),
  simplefin: lazyWithRetry(() => import('./SimplefinTab').then((m) => ({ default: m.SimplefinTab }))),
  yomoni: lazyWithRetry(() => import('./YomoniTab').then((m) => ({ default: m.YomoniTab }))),
  wise: lazyWithRetry(() => import('./WiseTab').then((m) => ({ default: m.WiseTab }))),
  finary: lazyWithRetry(() => import('./FinaryTab').then((m) => ({ default: m.FinaryTab }))),
  homebank: lazyWithRetry(() => import('./HomeBankTab').then((m) => ({ default: m.HomeBankTab }))),
  'bourse-direct': lazyWithRetry(() => import('./BourseDirectTab').then((m) => ({ default: m.BourseDirectTab }))),
  visibility: lazyWithRetry(() => import('./AccountsVisibilityTab').then((m) => ({ default: m.AccountsVisibilityTab }))),
  degiro: lazyWithRetry(() => import('./DegiroTab').then((m) => ({ default: m.DegiroTab }))),
  amundi: lazyWithRetry(() => import('./AmundiTab').then((m) => ({ default: m.AmundiTab }))),
  cmes: lazyWithRetry(() => import('./CmesTab').then((m) => ({ default: m.CmesTab }))),
  'groupama-es': lazyWithRetry(() => import('./GroupamaEsTab').then((m) => ({ default: m.GroupamaEsTab }))),
  natixis: lazyWithRetry(() => import('./NatixisTab').then((m) => ({ default: m.NatixisTab }))),
  cic: lazyWithRetry(() => import('./CicTab').then((m) => ({ default: m.CicTab }))),
  amex: lazyWithRetry(() => import('./AmexTab').then((m) => ({ default: m.AmexTab }))),
  corum: lazyWithRetry(() => import('./CorumTab').then((m) => ({ default: m.CorumTab }))),
  sofidy: lazyWithRetry(() => import('./SofidyTab').then((m) => ({ default: m.SofidyTab }))),
  'premiere-brique': lazyWithRetry(() => import('./PremiereBriqueTab').then((m) => ({ default: m.PremiereBriqueTab }))),
  louve: lazyWithRetry(() => import('./LouveTab').then((m) => ({ default: m.LouveTab }))),
  bourso: lazyWithRetry(() => import('./BoursoTab').then((m) => ({ default: m.BoursoTab }))),
  'caisse-epargne': lazyWithRetry(() => import('./CaisseEpargneTab').then((m) => ({ default: m.CaisseEpargneTab }))),
  'banque-populaire': lazyWithRetry(() => import('./BanquePopulaireTab').then((m) => ({ default: m.BanquePopulaireTab }))),
  lbp: lazyWithRetry(() => import('./LbpTab').then((m) => ({ default: m.LbpTab }))),
  bnp: lazyWithRetry(() => import('./BnpTab').then((m) => ({ default: m.BnpTab }))),
  sg: lazyWithRetry(() => import('./SgTab').then((m) => ({ default: m.SgTab }))),
  fortuneo: lazyWithRetry(() => import('./FortuneoTab').then((m) => ({ default: m.FortuneoTab }))),
  actual: lazyWithRetry(() => import('./ActualBudgetTab').then((m) => ({ default: m.ActualBudgetTab }))),
}

/**
 * Connectors whose page is one panel: a sign-in, or a file import (Actual Budget, Finary, HomeBank).
 * The panel has no box of its own: on the page it sits in a card, as it sits in the add-account
 * dialog, and keeps a form's width. The other pages are lists that bring their own cards.
 */
const SIGN_IN_PANELS = new Set<SyncConnectorId>([
  'actual', 'amex', 'amundi', 'banque-populaire', 'bnp', 'bourse-direct', 'bourso', 'caisse-epargne', 'cic', 'cmes',
  'corum', 'degiro', 'finary', 'fortuneo', 'groupama-es', 'homebank', 'ibkr', 'lbp', 'louve', 'natixis', 'premiere-brique', 'revolut',
  'simplefin', 'sg', 'sofidy', 'tr', 'wise', 'yomoni',
])

const BY_ID = new Map<string, SyncConnectorEntry>(CONNECTOR_CATALOG.map((c) => [c.id, c]))

/**
 * The member's connections, part of the Accounts area: a list of every connector grouped by kind,
 * and one connector's page at `?tab=`. The two used to share the screen, a column of 30 tabs beside
 * the open one, with category chips over both; on a phone the tabs became a strip to swipe through
 * and the chips a second filter row. Now the list is a page to scan and search, and each connector
 * gets the whole width, the same at every size.
 */
export function SyncPage() {
  const [searchParams] = useSearchParams()
  const { pathname } = useLocation()
  const rawTab = searchParams.get('tab')
  // The URL alone decides, so Back and Forward, deep links and the OAuth callbacks all land right.
  const entry = rawTab
    ? BY_ID.get(rawTab)
    : pathname === LOUVE_CALLBACK_PATH
      ? BY_ID.get('louve')
      : pathname === BANK_CALLBACK_PATH
        ? BY_ID.get('banks')
        : undefined
  // An unknown `?tab=` (a connector since removed) falls back to the list rather than a blank page.
  return entry ? <ConnectorPage entry={entry} /> : <ConnectionList />
}

function ConnectionList() {
  const { t } = useTranslation()
  const [query, setQuery] = useState('')
  const desktopUnavailable = useDesktopUnavailable()

  const groups = useMemo(
    () =>
      SYNC_CATEGORIES.map((category) => ({
        category,
        entries: CONNECTOR_CATALOG.filter(
          (c) => c.syncCategory === category && matchesConnectorSearch(c, query, t),
        ),
      })).filter((group) => group.entries.length > 0),
    [query, t],
  )

  return (
    <div className="space-y-6">
      <PageHeader title={t('sync.connections')} back={{ to: '/accounts' }} />

      <TextInput
        type="search"
        label={t('sync.searchPlaceholder')}
        isLabelHidden
        placeholder={t('sync.searchPlaceholder')}
        startIcon={MagnifyingGlass}
        value={query}
        onChange={setQuery}
        hasClear
      />

      {groups.length > 0 ? (
        // Two columns, read down the first then the second, as the account groups. A row holds
        // only a name and a caret, so they start narrower than the account groups' 65rem: at
        // 1280px one column put the caret 900px from the name.
        <div className="@container">
          <div className="-mb-4 [&>*]:mb-4 [&>*]:break-inside-avoid @min-[42rem]:columns-2 @min-[42rem]:gap-4">
            {groups.map(({ category, entries }) => (
              <Card key={category} padding={5}>
                <List
                  className="picsou-list-ends-card"
                  density="compact"
                  edge="outset"
                  hasDividers
                  header={<Heading level={2}>{t(`sync.categories.${category}`)}</Heading>}
                >
                  {entries.map((connector) => (
                    <ConnectorRow
                      key={connector.id}
                      connector={connector}
                      unavailable={desktopUnavailable(connector.id)}
                    />
                  ))}
                </List>
              </Card>
            ))}
          </div>
        </div>
      ) : (
        <Text type="supporting" color="secondary" className="block py-4 text-center">
          {t('common.noResults')}
        </Text>
      )}
    </div>
  )
}

function ConnectorRow({ connector, unavailable }: { connector: SyncConnectorEntry; unavailable: boolean }) {
  const { t } = useTranslation()
  const Logo = connector.icon
  return (
    <ListItem
      href={connectorPath(connector.id)}
      // A node label wraps; Astryx cuts a string one on a single line ("Crédit Mutuel / CIC Épa…").
      label={<span>{t(connector.labelKey)}</span>}
      startContent={
        // The logos are one-colour emblems: on the neutral disc of the account rows, they read
        // as marks rather than as a row of brand colours.
        <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-muted text-foreground">
          <Logo className="size-5" />
        </span>
      }
      // The caret says the row opens a page: unlike an account row, it has no figure to show.
      endContent={
        <span className="flex items-center gap-2">
          {unavailable && <Badge label={t('desktop.unavailable')} />}
          <CaretRight className="size-4 text-muted-foreground" aria-hidden="true" />
        </span>
      }
    />
  )
}

function ConnectorPage({ entry }: { entry: SyncConnectorEntry }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const desktopUnavailable = useDesktopUnavailable()
  const Panel = entry.id === 'banks' ? null : PANELS[entry.id]

  return (
    <div className="space-y-6">
      <PageHeader title={t(entry.labelKey)} back={{ to: '/sync' }} />
      {desktopUnavailable(entry.id) ? (
        // A bank the desktop app does not ship: say so instead of offering a login that cannot work.
        <Card padding={5}>
          <Text color="secondary">{t('desktop.unavailableDetail')}</Text>
        </Card>
      ) : (
        <Suspense fallback={<PanelFallback />}>
          {!Panel ? <BankSyncTab onOpenWiseJars={() => navigate(connectorPath('wise'))} />
            : SIGN_IN_PANELS.has(entry.id) ? <Card padding={5} className="max-w-2xl"><Panel /></Card>
              : <Panel />}
        </Suspense>
      )}
    </div>
  )
}

/** Shown only past 200 ms: a panel that loads at once never flashes a placeholder. */
function PanelFallback() {
  const { t } = useTranslation()
  const [revealed, setRevealed] = useState(false)
  useEffect(() => {
    const id = setTimeout(() => setRevealed(true), 200)
    return () => clearTimeout(id)
  }, [])
  if (!revealed) return null
  return (
    <div role="status" aria-label={t('common.loading')}>
      <Skeleton height={256} />
    </div>
  )
}
