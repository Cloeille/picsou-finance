import type { ComponentType } from 'react'
import { Bank, Buildings, Eye, HouseLine, PencilSimpleLine } from '@phosphor-icons/react'
import {
  ActualBudgetLogo,
  AmexLogo,
  AmundiLogo,
  BanquePopulaireLogo,
  BienpreterLogo,
  BitcoinLogo,
  BnpParibasLogo,
  BourseDirectLogo,
  BoursoBankLogo,
  CaisseEpargneLogo,
  CicLogo,
  CmesLogo,
  CorumLogo,
  DegiroLogo,
  EnableBankingLogo,
  EthereumLogo,
  FinaryLogo,
  FortuneoLogo,
  HomeBankLogo,
  IbkrLogo,
  LaBanquePostaleLogo,
  NatixisLogo,
  PremiereBriqueLogo,
  RevolutLogo,
  SimplefinLogo,
  SofidyLogo,
  TradeRepublicLogo,
  WiseLogo,
  YomoniLogo,
} from '@/pages/setup/components/IntegrationLogos'

/** The groups of the Connections page, in the order it lists them. */
export type SyncCategory = 'banks' | 'investing' | 'cryptoAndWealth' | 'imports' | 'yourAccounts'
/**
 * The groups of the "Add account" dialog: the Connections page's own, so a connector sits under
 * the same heading on both, with the ways that are not a connection (a property, an account kept
 * by hand, an import from another app) last.
 */
export type AddAccountGroup = 'banks' | 'investing' | 'cryptoAndWealth' | 'other'

/**
 * Imports from another app come after the live connectors: a member connects a bank first and
 * moves from another app once. Which accounts are shown is about accounts already there, so it
 * closes the list.
 */
export const SYNC_CATEGORIES: SyncCategory[] = ['banks', 'investing', 'cryptoAndWealth', 'imports', 'yourAccounts']
export const ADD_ACCOUNT_GROUPS: AddAccountGroup[] = ['banks', 'investing', 'cryptoAndWealth', 'other']

export type SyncConnectorId =
  | 'banks' | 'sg' | 'bnp' | 'bourso' | 'fortuneo' | 'lbp' | 'caisse-epargne' | 'banque-populaire' | 'cic'
  | 'revolut' | 'amex' | 'wise' | 'simplefin' | 'tr' | 'bourse-direct' | 'degiro' | 'ibkr' | 'amundi'
  | 'cmes' | 'natixis' | 'exchanges' | 'wallets' | 'corum' | 'sofidy' | 'premiere-brique' | 'bienpreter' | 'louve' | 'finary' | 'actual'
  | 'homebank' | 'visibility' | 'yomoni'

export type AddAccountSourceKey =
  | 'banks' | 'sg' | 'bnp' | 'bourso' | 'fortuneo' | 'lbp' | 'caisseEpargne' | 'banquePopulaire' | 'revolut'
  | 'amex' | 'wise' | 'simplefin' | 'yomoni' | 'tr' | 'bourseDirect' | 'degiro' | 'ibkr' | 'amundi' | 'natixis'
  | 'corum' | 'sofidy' | 'premiereBrique' | 'bienpreter' | 'louve' | 'exchanges' | 'wallets' | 'finary' | 'property' | 'manual'

/** A connector's own page on the Connections page; the sync-all dialog's reconnect links open it too. */
export function connectorPath(id: SyncConnectorId): string {
  return `/sync?tab=${id}`
}

export interface ConnectorSearchable {
  labelKey: string
  descKey?: string
  keywords: string
}

type ConnectorBase = {
  id: SyncConnectorId
  syncCategory: SyncCategory
  labelKey: string
  icon: ComponentType<{ className?: string }>
  keywords: string
}

export type SyncConnectorEntry =
  | (ConnectorBase & { descKey?: string; addAccount?: undefined })
  | (ConnectorBase & {
      descKey: string
      addAccount: {
        key: Exclude<AddAccountSourceKey, 'property' | 'manual'>
      }
    })

export interface AddAccountSourceEntry extends ConnectorSearchable {
  key: AddAccountSourceKey
  group: AddAccountGroup
  icon: ComponentType<{ className?: string }>
  descKey: string
}

/**
 * Single source of truth for connector metadata, descriptions, and search keywords.
 * Both `SyncPage` and `AddAccountModal` derive their lists and search matching from here
 * so aliases (e.g. "ibkr", "boursorama", "transferwise") behave identically in both pickers.
 */
export const CONNECTOR_CATALOG: SyncConnectorEntry[] = [
  // Manages existing accounts rather than connecting a new one, so it has a group of its own.
  { id: 'visibility', syncCategory: 'yourAccounts', labelKey: 'sync.visibility.title', descKey: 'sync.visibility.description', icon: Eye, keywords: 'visibilite masquer afficher comptes' },

  { id: 'banks', syncCategory: 'banks', labelKey: 'sync.banks.title', descKey: 'addAccount.desc.banks', icon: EnableBankingLogo, keywords: 'enable banking psd2 open banking', addAccount: { key: 'banks' } },
  { id: 'bnp', syncCategory: 'banks', labelKey: 'sync.bnp.title', descKey: 'addAccount.desc.bnp', icon: BnpParibasLogo, keywords: 'bnp paribas hello bank', addAccount: { key: 'bnp' } },
  { id: 'bourso', syncCategory: 'banks', labelKey: 'sync.bourso.title', descKey: 'addAccount.desc.bourso', icon: BoursoBankLogo, keywords: 'boursobank boursorama', addAccount: { key: 'bourso' } },
  { id: 'fortuneo', syncCategory: 'banks', labelKey: 'sync.fortuneo.title', descKey: 'addAccount.desc.fortuneo', icon: FortuneoLogo, keywords: 'fortuneo pea', addAccount: { key: 'fortuneo' } },
  { id: 'lbp', syncCategory: 'banks', labelKey: 'sync.lbp.title', descKey: 'addAccount.desc.lbp', icon: LaBanquePostaleLogo, keywords: 'lbp la banque postale livret', addAccount: { key: 'lbp' } },
  { id: 'caisse-epargne', syncCategory: 'banks', labelKey: 'sync.caisseEpargne.title', descKey: 'addAccount.desc.caisseEpargne', icon: CaisseEpargneLogo, keywords: 'caisse epargne', addAccount: { key: 'caisseEpargne' } },
  { id: 'banque-populaire', syncCategory: 'banks', labelKey: 'sync.banquePopulaire.title', descKey: 'addAccount.desc.banquePopulaire', icon: BanquePopulaireLogo, keywords: 'banque populaire', addAccount: { key: 'banquePopulaire' } },
  { id: 'cic', syncCategory: 'banks', labelKey: 'sync.cic.title', icon: CicLogo, keywords: 'cic credit mutuel' },
  { id: 'sg', syncCategory: 'banks', labelKey: 'sync.sg.title', descKey: 'addAccount.desc.sg', icon: Bank, keywords: 'societe generale société sg', addAccount: { key: 'sg' } },
  { id: 'revolut', syncCategory: 'banks', labelKey: 'sync.revolut.title', descKey: 'addAccount.desc.revolut', icon: RevolutLogo, keywords: 'revolut neobanque', addAccount: { key: 'revolut' } },
  { id: 'amex', syncCategory: 'banks', labelKey: 'sync.amex.title', descKey: 'addAccount.desc.amex', icon: AmexLogo, keywords: 'amex american express carte', addAccount: { key: 'amex' } },
  { id: 'wise', syncCategory: 'banks', labelKey: 'sync.wise.title', descKey: 'addAccount.desc.wise', icon: WiseLogo, keywords: 'wise jars transferwise', addAccount: { key: 'wise' } },
  { id: 'simplefin', syncCategory: 'banks', labelKey: 'sync.simplefin.title', descKey: 'addAccount.desc.simplefin', icon: SimplefinLogo, keywords: 'simplefin us', addAccount: { key: 'simplefin' } },

  { id: 'yomoni', syncCategory: 'investing', labelKey: 'sync.yomoni.title', descKey: 'addAccount.desc.yomoni', icon: YomoniLogo, keywords: 'yomoni suravenir assurance vie gestion pilotee', addAccount: { key: 'yomoni' } },
  { id: 'tr', syncCategory: 'investing', labelKey: 'sync.tr.title', descKey: 'addAccount.desc.tr', icon: TradeRepublicLogo, keywords: 'trade republic etf', addAccount: { key: 'tr' } },
  { id: 'bourse-direct', syncCategory: 'investing', labelKey: 'sync.bourseDirect.title', descKey: 'addAccount.desc.bourseDirect', icon: BourseDirectLogo, keywords: 'bourse direct pea cto', addAccount: { key: 'bourseDirect' } },
  { id: 'degiro', syncCategory: 'investing', labelKey: 'sync.degiro.title', descKey: 'addAccount.desc.degiro', icon: DegiroLogo, keywords: 'degiro courtier', addAccount: { key: 'degiro' } },
  { id: 'ibkr', syncCategory: 'investing', labelKey: 'sync.ibkr.title', descKey: 'addAccount.desc.ibkr', icon: IbkrLogo, keywords: 'ibkr interactive brokers flex', addAccount: { key: 'ibkr' } },
  { id: 'amundi', syncCategory: 'investing', labelKey: 'sync.amundi.title', descKey: 'addAccount.desc.amundi', icon: AmundiLogo, keywords: 'amundi epargne salariale pee per', addAccount: { key: 'amundi' } },
  { id: 'cmes', syncCategory: 'investing', labelKey: 'sync.cmes.title', icon: CmesLogo, keywords: 'cmes credit mutuel cic epargne salariale' },
  { id: 'natixis', syncCategory: 'investing', labelKey: 'sync.natixis.title', descKey: 'addAccount.desc.natixis', icon: NatixisLogo, keywords: 'natixis interepargne pee per', addAccount: { key: 'natixis' } },

  { id: 'exchanges', syncCategory: 'cryptoAndWealth', labelKey: 'sync.exchanges.title', descKey: 'addAccount.desc.exchanges', icon: BitcoinLogo, keywords: 'binance meria okx crypto exchange', addAccount: { key: 'exchanges' } },
  { id: 'wallets', syncCategory: 'cryptoAndWealth', labelKey: 'sync.wallets.title', descKey: 'addAccount.desc.wallets', icon: EthereumLogo, keywords: 'bitcoin ethereum solana evm wallet', addAccount: { key: 'wallets' } },
  { id: 'corum', syncCategory: 'cryptoAndWealth', labelKey: 'sync.corum.title', descKey: 'addAccount.desc.corum', icon: CorumLogo, keywords: 'corum scpi assurance vie', addAccount: { key: 'corum' } },
  { id: 'sofidy', syncCategory: 'cryptoAndWealth', labelKey: 'sync.sofidy.title', descKey: 'addAccount.desc.sofidy', icon: SofidyLogo, keywords: 'sofidy scpi immobilier', addAccount: { key: 'sofidy' } },
  { id: 'premiere-brique', syncCategory: 'investing', labelKey: 'sync.premiereBrique.title', descKey: 'addAccount.desc.premiereBrique', icon: PremiereBriqueLogo, keywords: 'la premiere brique lpb crowdfunding crowdlending immobilier pret', addAccount: { key: 'premiereBrique' } },
  { id: 'bienpreter', syncCategory: 'investing', labelKey: 'sync.bienpreter.title', descKey: 'addAccount.desc.bienpreter', icon: BienpreterLogo, keywords: 'bienpreter bien preter crowdfunding crowdlending immobilier pret', addAccount: { key: 'bienpreter' } },
  { id: 'louve', syncCategory: 'cryptoAndWealth', labelKey: 'sync.louve.title', descKey: 'addAccount.desc.louve', icon: Buildings, keywords: 'louve invest scpi immobilier', addAccount: { key: 'louve' } },
  // A one-off move from another app, as the other imports, not a connector kept in sync.
  { id: 'finary', syncCategory: 'imports', labelKey: 'sync.finary.title', descKey: 'addAccount.desc.finary', icon: FinaryLogo, keywords: 'finary agregateur patrimoine', addAccount: { key: 'finary' } },

  { id: 'actual', syncCategory: 'imports', labelKey: 'sync.actual.title', icon: ActualBudgetLogo, keywords: 'actual budget import sqlite' },
  { id: 'homebank', syncCategory: 'imports', labelKey: 'sync.homebank.title', icon: HomeBankLogo, keywords: 'homebank import xhb' },
]

const MODAL_ONLY_SOURCES: AddAccountSourceEntry[] = [
  { key: 'property', group: 'other', icon: HouseLine, labelKey: 'property.add.source', descKey: 'addAccount.desc.property', keywords: 'immobilier maison appartement real estate' },
  { key: 'manual', group: 'other', icon: PencilSimpleLine, labelKey: 'addAccount.manualSource', descKey: 'addAccount.desc.manual', keywords: 'manuel manual' },
]

function addAccountSource(entry: SyncConnectorEntry): AddAccountSourceEntry[] {
  if (!entry.addAccount) return []
  return [{
    key: entry.addAccount.key,
    // An import is a way to add accounts once, not a connection kept in sync: it joins the
    // property and the hand-kept account rather than heading a group of one.
    // ('yourAccounts' manages accounts already there and never has an `addAccount`.)
    group: entry.syncCategory === 'imports' || entry.syncCategory === 'yourAccounts' ? 'other' : entry.syncCategory,
    icon: entry.icon,
    labelKey: entry.labelKey,
    descKey: entry.descKey,
    keywords: entry.keywords,
  }]
}

/**
 * Every source of the "Add account" dialog, in the catalog's order: the connectors, then the
 * property and the hand-kept account, then the imports, the last thing a newcomer reaches for.
 */
export const ADD_ACCOUNT_SOURCES: AddAccountSourceEntry[] = [
  ...CONNECTOR_CATALOG.filter((entry) => entry.syncCategory !== 'imports').flatMap(addAccountSource),
  ...MODAL_ONLY_SOURCES,
  ...CONNECTOR_CATALOG.filter((entry) => entry.syncCategory === 'imports').flatMap(addAccountSource),
]

export function normalizeSearchQuery(value: string): string {
  return value
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .trim()
}

export function connectorSearchText(entry: ConnectorSearchable, t: (key: string) => string): string {
  const parts = [t(entry.labelKey)]
  if (entry.descKey) parts.push(t(entry.descKey))
  if (entry.keywords) parts.push(entry.keywords)
  return normalizeSearchQuery(parts.join(' '))
}

export function matchesConnectorSearch(entry: ConnectorSearchable, query: string, t: (key: string) => string): boolean {
  const normalizedQuery = normalizeSearchQuery(query)
  if (!normalizedQuery) return true
  return connectorSearchText(entry, t).includes(normalizedQuery)
}
