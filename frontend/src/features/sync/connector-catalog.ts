import type { ComponentType } from 'react'
import { Buildings, Eye, HouseLine, PencilSimpleLine } from '@phosphor-icons/react'
import {
  ActualBudgetLogo,
  AmexLogo,
  AmundiLogo,
  BanquePopulaireLogo,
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
export type AddAccountCategory = 'all' | 'banks' | 'investing' | 'crypto' | 'manual'

/**
 * Imports from another app come after the live connectors: a member connects a bank first and
 * moves from another app once. Which accounts are shown is about accounts already there, so it
 * closes the list.
 */
export const SYNC_CATEGORIES: SyncCategory[] = ['banks', 'investing', 'cryptoAndWealth', 'imports', 'yourAccounts']
export const ADD_ACCOUNT_CATEGORIES: AddAccountCategory[] = ['all', 'banks', 'investing', 'crypto', 'manual']

export type SyncConnectorId =
  | 'banks' | 'bnp' | 'bourso' | 'fortuneo' | 'lbp' | 'caisse-epargne' | 'banque-populaire' | 'cic'
  | 'revolut' | 'amex' | 'wise' | 'simplefin' | 'tr' | 'bourse-direct' | 'degiro' | 'ibkr' | 'amundi'
  | 'cmes' | 'natixis' | 'exchanges' | 'wallets' | 'corum' | 'sofidy' | 'premiere-brique' | 'louve' | 'finary' | 'actual'
  | 'homebank' | 'visibility' | 'yomoni'

export type AddAccountSourceKey =
  | 'banks' | 'bnp' | 'bourso' | 'fortuneo' | 'lbp' | 'caisseEpargne' | 'banquePopulaire' | 'revolut'
  | 'amex' | 'wise' | 'simplefin' | 'yomoni' | 'tr' | 'bourseDirect' | 'degiro' | 'ibkr' | 'amundi' | 'natixis'
  | 'corum' | 'sofidy' | 'premiereBrique' | 'louve' | 'exchanges' | 'wallets' | 'finary' | 'property' | 'manual'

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
        category: Exclude<AddAccountCategory, 'all'>
      }
    })

export interface AddAccountSourceEntry extends ConnectorSearchable {
  key: AddAccountSourceKey
  category: Exclude<AddAccountCategory, 'all'>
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

  { id: 'banks', syncCategory: 'banks', labelKey: 'sync.banks.title', descKey: 'addAccount.desc.banks', icon: EnableBankingLogo, keywords: 'enable banking psd2 open banking', addAccount: { key: 'banks', category: 'banks' } },
  { id: 'bnp', syncCategory: 'banks', labelKey: 'sync.bnp.title', descKey: 'addAccount.desc.bnp', icon: BnpParibasLogo, keywords: 'bnp paribas hello bank', addAccount: { key: 'bnp', category: 'banks' } },
  { id: 'bourso', syncCategory: 'banks', labelKey: 'sync.bourso.title', descKey: 'addAccount.desc.bourso', icon: BoursoBankLogo, keywords: 'boursobank boursorama', addAccount: { key: 'bourso', category: 'banks' } },
  { id: 'fortuneo', syncCategory: 'banks', labelKey: 'sync.fortuneo.title', descKey: 'addAccount.desc.fortuneo', icon: FortuneoLogo, keywords: 'fortuneo pea', addAccount: { key: 'fortuneo', category: 'banks' } },
  { id: 'lbp', syncCategory: 'banks', labelKey: 'sync.lbp.title', descKey: 'addAccount.desc.lbp', icon: LaBanquePostaleLogo, keywords: 'lbp la banque postale livret', addAccount: { key: 'lbp', category: 'banks' } },
  { id: 'caisse-epargne', syncCategory: 'banks', labelKey: 'sync.caisseEpargne.title', descKey: 'addAccount.desc.caisseEpargne', icon: CaisseEpargneLogo, keywords: 'caisse epargne', addAccount: { key: 'caisseEpargne', category: 'banks' } },
  { id: 'banque-populaire', syncCategory: 'banks', labelKey: 'sync.banquePopulaire.title', descKey: 'addAccount.desc.banquePopulaire', icon: BanquePopulaireLogo, keywords: 'banque populaire', addAccount: { key: 'banquePopulaire', category: 'banks' } },
  { id: 'cic', syncCategory: 'banks', labelKey: 'sync.cic.title', icon: CicLogo, keywords: 'cic credit mutuel' },
  { id: 'revolut', syncCategory: 'banks', labelKey: 'sync.revolut.title', descKey: 'addAccount.desc.revolut', icon: RevolutLogo, keywords: 'revolut neobanque', addAccount: { key: 'revolut', category: 'banks' } },
  { id: 'amex', syncCategory: 'banks', labelKey: 'sync.amex.title', descKey: 'addAccount.desc.amex', icon: AmexLogo, keywords: 'amex american express carte', addAccount: { key: 'amex', category: 'banks' } },
  { id: 'wise', syncCategory: 'banks', labelKey: 'sync.wise.title', descKey: 'addAccount.desc.wise', icon: WiseLogo, keywords: 'wise jars transferwise', addAccount: { key: 'wise', category: 'banks' } },
  { id: 'simplefin', syncCategory: 'banks', labelKey: 'sync.simplefin.title', descKey: 'addAccount.desc.simplefin', icon: SimplefinLogo, keywords: 'simplefin us', addAccount: { key: 'simplefin', category: 'banks' } },

  { id: 'yomoni', syncCategory: 'investing', labelKey: 'sync.yomoni.title', descKey: 'addAccount.desc.yomoni', icon: YomoniLogo, keywords: 'yomoni suravenir assurance vie gestion pilotee', addAccount: { key: 'yomoni', category: 'investing' } },
  { id: 'tr', syncCategory: 'investing', labelKey: 'sync.tr.title', descKey: 'addAccount.desc.tr', icon: TradeRepublicLogo, keywords: 'trade republic etf', addAccount: { key: 'tr', category: 'investing' } },
  { id: 'bourse-direct', syncCategory: 'investing', labelKey: 'sync.bourseDirect.title', descKey: 'addAccount.desc.bourseDirect', icon: BourseDirectLogo, keywords: 'bourse direct pea cto', addAccount: { key: 'bourseDirect', category: 'investing' } },
  { id: 'degiro', syncCategory: 'investing', labelKey: 'sync.degiro.title', descKey: 'addAccount.desc.degiro', icon: DegiroLogo, keywords: 'degiro courtier', addAccount: { key: 'degiro', category: 'investing' } },
  { id: 'ibkr', syncCategory: 'investing', labelKey: 'sync.ibkr.title', descKey: 'addAccount.desc.ibkr', icon: IbkrLogo, keywords: 'ibkr interactive brokers flex', addAccount: { key: 'ibkr', category: 'investing' } },
  { id: 'amundi', syncCategory: 'investing', labelKey: 'sync.amundi.title', descKey: 'addAccount.desc.amundi', icon: AmundiLogo, keywords: 'amundi epargne salariale pee per', addAccount: { key: 'amundi', category: 'investing' } },
  { id: 'cmes', syncCategory: 'investing', labelKey: 'sync.cmes.title', icon: CmesLogo, keywords: 'cmes credit mutuel cic epargne salariale' },
  { id: 'natixis', syncCategory: 'investing', labelKey: 'sync.natixis.title', descKey: 'addAccount.desc.natixis', icon: NatixisLogo, keywords: 'natixis interepargne pee per', addAccount: { key: 'natixis', category: 'investing' } },

  { id: 'exchanges', syncCategory: 'cryptoAndWealth', labelKey: 'sync.exchanges.title', descKey: 'addAccount.desc.exchanges', icon: BitcoinLogo, keywords: 'binance meria okx crypto exchange', addAccount: { key: 'exchanges', category: 'crypto' } },
  { id: 'wallets', syncCategory: 'cryptoAndWealth', labelKey: 'sync.wallets.title', descKey: 'addAccount.desc.wallets', icon: EthereumLogo, keywords: 'bitcoin ethereum solana evm wallet', addAccount: { key: 'wallets', category: 'crypto' } },
  { id: 'corum', syncCategory: 'cryptoAndWealth', labelKey: 'sync.corum.title', descKey: 'addAccount.desc.corum', icon: CorumLogo, keywords: 'corum scpi assurance vie', addAccount: { key: 'corum', category: 'investing' } },
  { id: 'sofidy', syncCategory: 'cryptoAndWealth', labelKey: 'sync.sofidy.title', descKey: 'addAccount.desc.sofidy', icon: SofidyLogo, keywords: 'sofidy scpi immobilier', addAccount: { key: 'sofidy', category: 'investing' } },
  { id: 'premiere-brique', syncCategory: 'investing', labelKey: 'sync.premiereBrique.title', descKey: 'addAccount.desc.premiereBrique', icon: PremiereBriqueLogo, keywords: 'la premiere brique lpb crowdfunding crowdlending immobilier pret', addAccount: { key: 'premiereBrique', category: 'investing' } },
  { id: 'louve', syncCategory: 'cryptoAndWealth', labelKey: 'sync.louve.title', descKey: 'addAccount.desc.louve', icon: Buildings, keywords: 'louve invest scpi immobilier', addAccount: { key: 'louve', category: 'investing' } },
  // A one-off move from another app, as the other imports, not a connector kept in sync.
  { id: 'finary', syncCategory: 'imports', labelKey: 'sync.finary.title', descKey: 'addAccount.desc.finary', icon: FinaryLogo, keywords: 'finary agregateur patrimoine', addAccount: { key: 'finary', category: 'manual' } },

  { id: 'actual', syncCategory: 'imports', labelKey: 'sync.actual.title', icon: ActualBudgetLogo, keywords: 'actual budget import sqlite' },
  { id: 'homebank', syncCategory: 'imports', labelKey: 'sync.homebank.title', icon: HomeBankLogo, keywords: 'homebank import xhb' },
]

const MODAL_ONLY_SOURCES: AddAccountSourceEntry[] = [
  { key: 'property', category: 'manual', icon: HouseLine, labelKey: 'property.add.source', descKey: 'addAccount.desc.property', keywords: 'immobilier maison appartement real estate' },
  { key: 'manual', category: 'manual', icon: PencilSimpleLine, labelKey: 'addAccount.manual', descKey: 'addAccount.desc.manual', keywords: 'manuel manual' },
]

const ADD_ACCOUNT_CATEGORY_ORDER: Array<Exclude<AddAccountCategory, 'all'>> = [
  'banks',
  'investing',
  'crypto',
  'manual',
]

export const ADD_ACCOUNT_SOURCES: AddAccountSourceEntry[] = [
  ...ADD_ACCOUNT_CATEGORY_ORDER.flatMap((category) =>
    CONNECTOR_CATALOG.flatMap((entry) => {
      if (!entry.addAccount || entry.addAccount.category !== category) return []
      return [{
        key: entry.addAccount.key,
        category,
        icon: entry.icon,
        labelKey: entry.labelKey,
        descKey: entry.descKey,
        keywords: entry.keywords,
      }]
    }),
  ),
  ...MODAL_ONLY_SOURCES,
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
