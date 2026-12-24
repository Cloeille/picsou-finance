import { describe, it, expect } from 'vitest'
import {
  HOLDING_PREFIX_LOGOS,
  HOLDING_TICKER_LOGOS,
  INSURER_ACCOUNT_TYPES,
  INSURER_PROVIDERS,
  LOGO_KEYS,
  PROVIDER_LOGOS,
  WALLET_LOGO_CHOICES,
  bundledHoldingLogoUrl,
  logoKeyUrl,
  matchInsurerProviders,
  providerLogoUrl,
} from './provider-logos'

/**
 * Vite expands this glob against the filesystem at transform time, so the keys are exactly
 * the image assets under `public/`. The loaders are never called — matching the paths is
 * the whole point, and it keeps the app's `node`-free tsconfig (`types: ["vite/client"]`)
 * as-is instead of pulling `node:fs` into a test that lives under `src/`.
 */
const bundledAssets = new Set(
  Object.keys(import.meta.glob('../../public/**/*.{svg,png}')).map((p) =>
    p.replace('../../public', ''),
  ),
)

describe('PROVIDER_LOGOS', () => {
  // A mapped-but-missing asset is invisible at runtime: Radix's Avatar just falls back to the
  // account's color circle, which is exactly what the card showed before the mapping existed.
  // This is the only thing that turns that silence into a failure.
  it.each(Object.entries(PROVIDER_LOGOS))('ships the asset mapped for %s', (provider, path) => {
    expect(path.startsWith('/'), `${provider}: path must be root-relative`).toBe(true)
    expect(bundledAssets, `missing frontend/public${path}`).toContain(path)
  })
})

describe('HOLDING_PREFIX_LOGOS', () => {
  it.each(Object.entries(HOLDING_PREFIX_LOGOS))('ships the asset mapped for %s', (prefix, path) => {
    expect(path.startsWith('/'), `${prefix}: path must be root-relative`).toBe(true)
    expect(bundledAssets, `missing frontend/public${path}`).toContain(path)
  })
})

describe('HOLDING_TICKER_LOGOS', () => {
  it.each(Object.entries(HOLDING_TICKER_LOGOS))('ships the asset mapped for %s', (ticker, path) => {
    expect(path.startsWith('/'), `${ticker}: path must be root-relative`).toBe(true)
    expect(bundledAssets, `missing frontend/public${path}`).toContain(path)
  })
})

describe('bundledHoldingLogoUrl', () => {
  // CorumLifeWriter.TICKER_PREFIX: every CORUM Life fund line's ticker starts with it.
  it('resolves a CORUM Life fund line by its ticker prefix', () => {
    expect(bundledHoldingLogoUrl('CORUM-LIFE-EURO')).toBe('/providers/corum.svg')
    expect(bundledHoldingLogoUrl('corum-life-ccp')).toBe('/providers/corum.svg')
  })

  it('resolves a La Première Brique loan line by its ticker prefix', () => {
    expect(bundledHoldingLogoUrl('LPB-OPERATION-3f9a2c')).toBe('/providers/la-premiere-brique.svg')
    expect(bundledHoldingLogoUrl('LPB-RENTAL-77aa01')).toBe('/providers/la-premiere-brique.svg')
  })

  it('resolves known crypto, currencies, and major European ETF tickers', () => {
    expect(bundledHoldingLogoUrl('BTC')).toBe('/holdings/btc.svg')
    expect(bundledHoldingLogoUrl('EUR')).toBe('/holdings/eur.svg')
    expect(bundledHoldingLogoUrl('WPEA.PA')).toBe('/holdings/ishares.svg')
    expect(bundledHoldingLogoUrl('ESE.PA')).toBe('/holdings/bnp.svg')
    expect(bundledHoldingLogoUrl('CW8.PA')).toBe('/holdings/amundi.svg')
    expect(bundledHoldingLogoUrl('VWCE.DE')).toBe('/holdings/vanguard.svg')
  })

  it('returns null for an unknown ticker', () => {
    expect(bundledHoldingLogoUrl('ACME')).toBeNull()
    expect(bundledHoldingLogoUrl('CORUM')).toBeNull()
    expect(bundledHoldingLogoUrl(null)).toBeNull()
    expect(bundledHoldingLogoUrl('')).toBeNull()
  })
})

describe('LOGO_KEYS', () => {
  it.each(Object.entries(LOGO_KEYS))('ships the asset mapped for %s', (key, path) => {
    expect(path.startsWith('/'), `${key}: path must be root-relative`).toBe(true)
    expect(bundledAssets, `missing frontend/public${path}`).toContain(path)
  })

  // The picker renders LOGO_KEYS[key] directly, so a choice pointing at a key that isn't in
  // the map would render a broken <img> rather than degrade to anything.
  it('offers wallets only keys the map resolves', () => {
    for (const { key } of WALLET_LOGO_CHOICES) {
      expect(LOGO_KEYS[key], `${key} is offered but unmapped`).toBeDefined()
    }
  })
})

describe('logoKeyUrl', () => {
  // 'blockchain' is WalletSyncService.DEFAULT_LOGO_KEY, written on every new wallet account
  // and backfilled by V75 — renaming it on either side drops every wallet's logo.
  it('resolves the key the wallet connector writes', () => {
    expect(logoKeyUrl('blockchain')).toBe('/wallets/blockchain.svg')
  })

  it('resolves the key the picker sets for a Ledger', () => {
    expect(logoKeyUrl('ledger')).toBe('/wallets/ledger.svg')
  })

  // The backend validates the key as a slug, not against this map, so an account can carry
  // one this build has never heard of (a downgrade, a hand-edited row). It falls back rather
  // than rendering a 404.
  it('returns null for an unknown or missing key', () => {
    expect(logoKeyUrl('trezor')).toBeNull()
    expect(logoKeyUrl('BLOCKCHAIN')).toBeNull()
    expect(logoKeyUrl(null)).toBeNull()
    expect(logoKeyUrl('')).toBeNull()
  })
})

describe('providerLogoUrl', () => {
  it('resolves the exchange name the backend writes as provider', () => {
    expect(providerLogoUrl('MERIA')).toBe('/exchanges/meria.svg')
  })

  // Copied verbatim from AmundiSyncService.PROVIDER. If either side is renamed — or the
  // accent drifts between Unicode normalisations — this fails instead of quietly showing
  // the color circle again.
  it('resolves the provider string the Amundi connector writes', () => {
    expect(providerLogoUrl('Amundi Épargne Salariale')).toBe('/providers/amundi.png')
  })

  // Copied verbatim from BoursoSyncService.PROVIDER. Every BoursoBank account —
  // current account, livret and PEA alike — carries it, so a rename on either
  // side would drop the logo from all of them at once.
  it('resolves the provider string the BoursoBank connector writes', () => {
    expect(providerLogoUrl('BoursoBank')).toBe('/providers/boursobank.png')
  })

  // Copied verbatim from LbpSyncService.PROVIDER. Every La Banque Postale
  // account — current account, livrets and LEP alike — carries it, so a
  // rename on either side would drop the logo from all of them at once.
  it('resolves the provider string the La Banque Postale connector writes', () => {
    expect(providerLogoUrl('La Banque Postale')).toBe('/providers/la-banque-postale.svg')
  })

  // Copied verbatim from the literal TradeRepublicSyncService.upsertAccount() writes.
  it('resolves the provider string the Trade Republic connector writes', () => {
    expect(providerLogoUrl('Trade Republic')).toBe('/providers/trade-republic.svg')
  })

  // NatixisSyncService.PROVIDER, accent included: the upper-casing must keep the É.
  it('resolves the provider the Natixis connector writes', () => {
    expect(providerLogoUrl('Natixis Interépargne')).toBe('/providers/natixis-interepargne.svg')
  })

  // Copied verbatim from ScpiProvider.CORUM.displayName(), which both the CORUM SCPI and the
  // CORUM Life connectors write as the account's provider.
  it('resolves the provider string the CORUM connectors write', () => {
    expect(providerLogoUrl('CORUM')).toBe('/providers/corum.svg')
  })

  // Copied verbatim from ScpiProvider.LOUVE.displayName(), which LouveSyncService writes as
  // the provider of every SCPI account it creates.
  it('resolves the provider string the La Première Brique connector writes', () => {
    expect(providerLogoUrl('La Première Brique')).toBe('/providers/la-premiere-brique.svg')
  })

  it('resolves the provider string the Louve Invest connector writes', () => {
    expect(providerLogoUrl('Louve Invest')).toBe('/providers/louve-invest.png')
  })

  it('resolves the provider string the E*TRADE connector writes', () => {
    expect(providerLogoUrl('E*TRADE')).toBe('/providers/etrade.svg')
    expect(providerLogoUrl('e*trade')).toBe('/providers/etrade.svg')
  })

  it('resolves the exchange name the backend writes as provider', () => {
    expect(providerLogoUrl('MERIA')).toBe('/exchanges/meria.svg')
  })

  it('matches case-insensitively', () => {
    expect(providerLogoUrl('Meria')).toBe('/exchanges/meria.svg')
    expect(providerLogoUrl('AMUNDI ÉPARGNE SALARIALE')).toBe('/providers/amundi.png')
    // The demo fixtures spell it 'BoursoBank'; the map keys on the upper-cased form.
    expect(providerLogoUrl('boursobank')).toBe('/providers/boursobank.png')
    expect(providerLogoUrl('TRADE REPUBLIC')).toBe('/providers/trade-republic.svg')
    expect(providerLogoUrl('Meria')).toBe('/exchanges/meria.svg')
  })

  it('returns null for a provider with no bundled logo', () => {
    expect(providerLogoUrl('Bourse Direct')).toBeNull()
    expect(providerLogoUrl('BNP Paribas')).toBeNull()
    expect(providerLogoUrl(null)).toBeNull()
    expect(providerLogoUrl('')).toBeNull()
  })

  it.each(INSURER_PROVIDERS)('returns null (no bundled logo) for French insurer $name', ({ name }) => {
    expect(providerLogoUrl(name)).toBeNull()
    expect(providerLogoUrl(name.toLowerCase())).toBeNull()
  })

  it('returns null for short French insurer aliases and parent banks', () => {
    expect(providerLogoUrl('CNP')).toBeNull()
    expect(providerLogoUrl('Predica')).toBeNull()
    expect(providerLogoUrl('Cardif')).toBeNull()
    expect(providerLogoUrl('BNP Paribas Cardif')).toBeNull()
    expect(providerLogoUrl('Sogecap')).toBeNull()
    expect(providerLogoUrl('Swiss Life')).toBeNull()
    expect(providerLogoUrl('Crédit Agricole')).toBeNull()
    expect(providerLogoUrl('Société Générale')).toBeNull()
  })
})

describe('matchInsurerProviders', () => {
  it('scopes curated insurer suggestions to ASSURANCE_VIE and PER', () => {
    expect([...INSURER_ACCOUNT_TYPES].sort()).toEqual(['ASSURANCE_VIE', 'PER'])
  })

  it('returns every curated insurer on an empty query', () => {
    expect(matchInsurerProviders('')).toEqual(INSURER_PROVIDERS)
    expect(matchInsurerProviders('   ')).toEqual(INSURER_PROVIDERS)
  })

  it('filters accent- and case-insensitively on canonical names and search keywords', () => {
    expect(matchInsurerProviders('cnp').map((p) => p.name)).toEqual(['CNP Assurances'])
    expect(matchInsurerProviders('aviva').map((p) => p.name)).toEqual(['Abeille Assurances'])
    expect(matchInsurerProviders('credit agricole').map((p) => p.name)).toEqual([
      'Spirica',
      'Predica (Crédit Agricole Assurances)',
    ])
    expect(matchInsurerProviders('societe generale').map((p) => p.name)).toEqual([
      'Sogecap (Société Générale)',
    ])
    expect(matchInsurerProviders('inexistant')).toEqual([])
  })
})
