import type { ChainType, ExchangeType } from '@/types/api'

// The API speaks in enum codes; the member reads the names these platforms and networks go by.
// Proper names, so the same in every language.

export const EXCHANGE_NAMES: Record<ExchangeType, string> = {
  BINANCE: 'Binance',
  KRAKEN: 'Kraken',
  MERIA: 'Meria',
  OKX: 'OKX',
}

export const CHAIN_NAMES: Record<ChainType, string> = {
  BITCOIN: 'Bitcoin',
  // Not one network: a single address covers every EVM chain, which the form's hint lists.
  EVM: 'EVM',
  SOLANA: 'Solana',
}
