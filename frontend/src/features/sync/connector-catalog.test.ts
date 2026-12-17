import { describe, expect, it } from 'vitest'
import de from '@/i18n/locales/de.json'
import en from '@/i18n/locales/en.json'
import es from '@/i18n/locales/es.json'
import fr from '@/i18n/locales/fr.json'
import { SUPPORTED_EXCHANGES } from '@/types/api'
import {
  ADD_ACCOUNT_SOURCES,
  CONNECTOR_CATALOG,
  connectorSearchText,
  matchesConnectorSearch,
} from './connector-catalog'

const LOCALES = { en, fr, de, es } as const

function lookup(tree: unknown, key: string): string | undefined {
  let cur: unknown = tree
  for (const part of key.split('.')) {
    if (cur && typeof cur === 'object' && part in (cur as Record<string, unknown>)) {
      cur = (cur as Record<string, unknown>)[part]
    } else {
      return undefined
    }
  }
  return typeof cur === 'string' ? cur : undefined
}

const tEn = (key: string) => lookup(en, key) ?? key
const tFr = (key: string) => lookup(fr, key) ?? key

describe('connector-catalog', () => {
  it('has unique connector ids and AddAccount source keys', () => {
    expect(new Set(CONNECTOR_CATALOG.map((c) => c.id)).size).toBe(CONNECTOR_CATALOG.length)
    expect(new Set(ADD_ACCOUNT_SOURCES.map((s) => s.key)).size).toBe(ADD_ACCOUNT_SOURCES.length)
  })

  it('references translation keys that exist in all four locales', () => {
    const missing: string[] = []
    for (const [locale, tree] of Object.entries(LOCALES)) {
      for (const entry of [...CONNECTOR_CATALOG, ...ADD_ACCOUNT_SOURCES]) {
        if (!lookup(tree, entry.labelKey)) {
          missing.push(`${locale}: ${entry.labelKey}`)
        }
        if (entry.descKey && !lookup(tree, entry.descKey)) {
          missing.push(`${locale}: ${entry.descKey}`)
        }
      }
    }
    expect(missing).toEqual([])
  })

  it.each(Object.entries(LOCALES))('lists every exchange and explains Bitvavo access in %s', (_locale, tree) => {
    for (const { type } of SUPPORTED_EXCHANGES) {
      expect(tree.addAccount.desc.exchanges.toUpperCase()).toContain(type)
      expect(tree.setup.integrations.cards.crypto.description.toUpperCase()).toContain(type)
    }
    expect(tree.sync.exchanges.bitvavoKeyHelp).toContain('View access')
  })

  it('keeps search text identical between SyncPage and AddAccountModal for shared connectors', () => {
    const byAddKey = new Map(ADD_ACCOUNT_SOURCES.map((s) => [s.key, s]))

    for (const connector of CONNECTOR_CATALOG) {
      if (!connector.addAccount) continue
      const source = byAddKey.get(connector.addAccount.key)
      expect(source, `missing AddAccount source for ${connector.id}`).toBeDefined()
      expect(connectorSearchText(connector, tEn)).toBe(connectorSearchText(source!, tEn))
      expect(connectorSearchText(connector, tFr)).toBe(connectorSearchText(source!, tFr))
    }
  })

  it.each(['ibkr', 'IBKR', 'IbKr', '  ibkr  '])(
    'matches Interactive Brokers on "%s" in both catalogs',
    (query) => {
      const syncIbkr = CONNECTOR_CATALOG.find((c) => c.id === 'ibkr')!
      const modalIbkr = ADD_ACCOUNT_SOURCES.find((s) => s.key === 'ibkr')!

      expect(matchesConnectorSearch(syncIbkr, query, tEn)).toBe(true)
      expect(matchesConnectorSearch(modalIbkr, query, tEn)).toBe(true)
      expect(matchesConnectorSearch(syncIbkr, query, tFr)).toBe(true)
      expect(matchesConnectorSearch(modalIbkr, query, tFr)).toBe(true)
    },
  )

  it.each([
    ['boursorama', 'bourso', 'bourso'],
    ['transferwise', 'wise', 'wise'],
    ['amex', 'amex', 'amex'],
    ['lbp', 'lbp', 'lbp'],
    ['Bitvavo', 'exchanges', 'exchanges'],
  ])('matches alias keyword "%s" in both catalogs', (query, syncId, modalKey) => {
    const syncEntry = CONNECTOR_CATALOG.find((c) => c.id === syncId)!
    const modalEntry = ADD_ACCOUNT_SOURCES.find((s) => s.key === modalKey)!

    expect(matchesConnectorSearch(syncEntry, query, tEn)).toBe(true)
    expect(matchesConnectorSearch(modalEntry, query, tEn)).toBe(true)
  })

  it('matches description text and ignores accents', () => {
    const simplefin = CONNECTOR_CATALOG.find((c) => c.id === 'simplefin')!
    const amundi = CONNECTOR_CATALOG.find((c) => c.id === 'amundi')!

    expect(matchesConnectorSearch(simplefin, 'setup token', tEn)).toBe(true)
    expect(matchesConnectorSearch(amundi, 'Épargne salariale', tFr)).toBe(true)
    expect(matchesConnectorSearch(amundi, 'epargne salariale', tFr)).toBe(true)
  })

  it('pins the accounts tab first and keeps it out of the Add Account modal', () => {
    expect(CONNECTOR_CATALOG[0].id).toBe('visibility')
    expect(CONNECTOR_CATALOG.filter((c) => c.pinned).map((c) => c.id)).toEqual(['visibility'])
    expect(CONNECTOR_CATALOG[0].addAccount).toBeUndefined()
    expect(ADD_ACCOUNT_SOURCES.some((s) => s.labelKey === 'sync.visibility.title')).toBe(false)
  })

  it.each([
    ['en', 'All current accounts'],
    ['fr', 'Tous les comptes actuels'],
    ['de', 'Alle aktuellen Konten'],
    ['es', 'Todas las cuentas actuales'],
  ] as const)('names the accounts tab in %s', (locale, name) => {
    expect(lookup(LOCALES[locale], 'sync.visibility.title')).toBe(name)
  })
})
