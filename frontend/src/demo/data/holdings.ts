import type { HoldingResponse } from '@/types/api'
import { DEMO_CROWDFUNDING_ACCOUNT_ID, demoCrowdfundingLines } from './crowdfunding'
import { isoDate } from './dates'

export const mockHoldings: Record<number, HoldingResponse[]> = {
  2: [
    {
      ticker: 'AAPL',
      name: 'Apple Inc.',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 15,
      averageBuyIn: 155.0,
      currentPrice: 182.5,
      currentValueEur: 2737.5,
      costBasisEur: 2325.0,
      pnlEur: 412.5,
      pnlPercent: 17.7,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'MSFT',
      name: 'Microsoft Corp.',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 8,
      averageBuyIn: 340.0,
      currentPrice: 415.0,
      currentValueEur: 3320.0,
      costBasisEur: 2720.0,
      pnlEur: 600.0,
      pnlPercent: 22.1,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'AMZN',
      name: 'Amazon.com Inc.',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 20,
      averageBuyIn: 145.0,
      currentPrice: 178.0,
      currentValueEur: 3560.0,
      costBasisEur: 2900.0,
      pnlEur: 660.0,
      pnlPercent: 22.8,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'NVDA',
      name: 'NVIDIA Corp.',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 10,
      averageBuyIn: 480.0,
      currentPrice: 880.0,
      currentValueEur: 8800.0,
      costBasisEur: 4800.0,
      pnlEur: 4000.0,
      pnlPercent: 83.3,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
  ],
  6: [
    {
      ticker: 'BTC',
      name: 'Bitcoin',
      logoUrl: 'https://coin-images.coingecko.com/coins/images/1/small/bitcoin.png?1696501400',
      // the CoinGecko image a real instance resolves
      quantity: 0.032,
      averageBuyIn: 52000.0,
      currentPrice: 84500.0,
      currentValueEur: 2704.0,
      costBasisEur: 1664.0,
      pnlEur: 1040.0,
      pnlPercent: 62.5,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'ETH',
      name: 'Ethereum',
      logoUrl: 'https://coin-images.coingecko.com/coins/images/279/small/ethereum.png?1696501400',
      // the CoinGecko image a real instance resolves
      quantity: 1.2,
      averageBuyIn: 1800.0,
      currentPrice: 2100.0,
      currentValueEur: 2520.0,
      costBasisEur: 2160.0,
      pnlEur: 360.0,
      pnlPercent: 16.7,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'SOL',
      name: 'Solana',
      logoUrl: 'https://coin-images.coingecko.com/coins/images/4128/small/solana.png?1718769756',
      // the CoinGecko image a real instance resolves
      quantity: 15,
      averageBuyIn: 95.0,
      currentPrice: 148.0,
      currentValueEur: 2220.0,
      costBasisEur: 1425.0,
      pnlEur: 795.0,
      pnlPercent: 55.8,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
  ],
  3: [
    {
      ticker: 'IWDA',
      name: 'iShares Core MSCI World',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 25,
      averageBuyIn: 72.0,
      currentPrice: 85.0,
      currentValueEur: 2125.0,
      costBasisEur: 1800.0,
      pnlEur: 325.0,
      pnlPercent: 18.1,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
    {
      ticker: 'EUNL',
      name: 'iShares Core S&P 500',
      logoUrl: null,
      // an equity: no logo source yet, so the ticker stands (issue #162)
      quantity: 30,
      averageBuyIn: 38.0,
      currentPrice: 44.0,
      currentValueEur: 1320.0,
      costBasisEur: 1140.0,
      pnlEur: 180.0,
      pnlPercent: 15.8,
      priceUpdatedAt: new Date().toISOString(),
      priceAsOf: isoDate(new Date()),
      priceStale: false,
    },
  ],
  // La Première Brique: one line per running loan at the capital it owes, and a subscription.
  [DEMO_CROWDFUNDING_ACCOUNT_ID]: demoCrowdfundingLines(),
}

/**
 * The demo quote `daysAgo` days back for a ticker quoted `price` today: about 18% lower a year
 * ago, with a mild wobble. Price charts, account balances and range P&L all read it.
 */
export function quoteDaysAgo(price: number, daysAgo: number): number {
  const factor = 0.82 ** (daysAgo / 365) * (1 + 0.03 * Math.sin(daysAgo / 9))
  return Number((price * factor).toFixed(price < 10 ? 4 : 2))
}

/** The demo quote `hoursAgo` hours back (0 to 23) for a ticker quoted `price` now. */
export function quoteHoursAgo(price: number, hoursAgo: number): number {
  const factor = 1 - 0.004 * (hoursAgo / 23) + 0.006 * Math.sin(hoursAgo / 2.5)
  return Number((price * factor).toFixed(price < 10 ? 4 : 2))
}

const round2 = (n: number) => Math.round(n * 100) / 100

function valueHoldings(accountIds: number[], quote: (price: number) => number): number {
  return round2(accountIds.flatMap(id => mockHoldings[id] ?? [])
    .reduce((sum, h) => sum + h.quantity * quote(h.currentPrice ?? 0), 0))
}

/** What the accounts' holdings were worth `daysAgo` days back, at today's quantities. */
export function holdingsValue(accountIds: number[], daysAgo = 0): number {
  return valueHoldings(accountIds, price => quoteDaysAgo(price, daysAgo))
}

/** What the accounts' holdings were worth `hoursAgo` hours back, at today's quantities. */
export function holdingsValueHoursAgo(accountIds: number[], hoursAgo: number): number {
  return valueHoldings(accountIds, price => quoteHoursAgo(price, hoursAgo))
}

export function holdingsCostBasis(accountId: number): number {
  return round2((mockHoldings[accountId] ?? []).reduce((sum, h) => sum + (h.costBasisEur ?? 0), 0))
}
