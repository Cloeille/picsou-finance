import { useCallback, useEffect, useMemo, useRef } from 'react'
import { useBudgetSettings } from '@/features/budget/hooks'
import { useQuery, useQueries, useMutation, useQueryClient } from '@tanstack/react-query'
import type { QueryKey } from '@tanstack/react-query'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { accountsApi, realEstateApi, type PriceLine } from './api'
import type { AccountRequest, Account, CrowdfundingLoan, CrowdfundingLoanDetail, DebtRequest, ManualLoanRequest, HoldingResponse, OwnershipRequest, RealEstateMetadataRequest, ScpiPositionRequest, ScpiProvider, TransactionImportRequest, TransactionRequest } from '@/types/api'
import { managedMemberId } from '@/lib/managed-member'
import { euroFundLabelKey, hasSyncedEuroFund } from './euro-fund'
import { HOLDING_ACCOUNT_TYPES, QUERY_STALE_TIMES } from '@/lib/constants'

export interface HoldingWithAccount extends HoldingResponse {
  accountName: string
  accountId: number
  accountType: Account['type']
}

export interface PortfolioLine {
  id: string
  name: string
  /** Translation key for a synthetic portfolio label, when it is not a provider name. */
  nameKey?: string
  ticker: string | null
  /** The key the line's price history is recorded under when it has one (#702). */
  isin?: string | null
  /** Cash-only rows have a balance but no tradable unit-price detail view. */
  isCash?: boolean
  /** The holding's mark, as in `HoldingResponse`. Absent on a euro fund. */
  logoUrl?: string | null
  logoUrlDark?: string | null
  quantity: number
  /** Needed to classify the line: the write is authorised by the account it was reached through. */
  accountId: number
  accountName: string
  accountType: Account['type']
  accountColor: string
  valueEur: number
  costBasisEur: number | null
  averageBuyIn: number | null
  quoteCurrency: string | null
  pnlEur: number | null
  pnlPercent: number | null
  priceUpdatedAt: string | null
  priceAsOf?: string | null
  priceStale?: boolean
}

/** Maps a single account holding row into the PortfolioLine shape expected by HoldingDetailSheet. */
export function holdingToPortfolioLine(
  holding: HoldingResponse,
  account: Pick<Account, 'id' | 'name' | 'type' | 'color'>,
): PortfolioLine {
  // Never multiply an unqualified non-EUR native quote as EUR (see docs/features/live-prices-holdings.md).
  const valueEur = holding.currentValueEur ?? (
    holding.currentPrice != null && holding.quoteCurrency === 'EUR'
      ? holding.currentPrice * holding.quantity
      : 0
  )
  return {
    id: `${account.id}-${holding.ticker}`,
    name: holding.name ?? holding.ticker,
    ticker: holding.ticker,
    isin: holding.isin ?? null,
    logoUrl: holding.logoUrl,
    logoUrlDark: holding.logoUrlDark ?? null,
    quantity: holding.quantity,
    accountId: account.id,
    accountName: account.name,
    accountType: account.type,
    accountColor: account.color,
    valueEur,
    costBasisEur: holding.costBasisEur,
    averageBuyIn: holding.averageBuyIn,
    quoteCurrency: holding.quoteCurrency ?? null,
    pnlEur: holding.pnlEur,
    pnlPercent: holding.pnlPercent,
    priceUpdatedAt: holding.priceUpdatedAt,
    priceAsOf: holding.priceAsOf ?? null,
    priceStale: holding.priceStale ?? false,
  }
}


// Single source of truth: recompute the (value, cost, pnl, pct) trio from a live price.
// Keeps all four derived numbers consistent with the same price snapshot.
function recomputeWithLivePrice(
  input: { quantity: number; costBasisEur: number | null },
  livePrice: number,
) {
  const costBasisEur = input.costBasisEur
  const currentValueEur = input.quantity * livePrice
  const pnlEur = costBasisEur != null ? currentValueEur - costBasisEur : null
  // Math.abs: a short position has a negative cost basis — dividing by it would flip
  // the sign and show a winning short as a loss. Mirrors the backend formula.
  const pnlPercent = costBasisEur != null && costBasisEur !== 0
    ? (pnlEur! / Math.abs(costBasisEur)) * 100
    : null
  return { currentValueEur, costBasisEur, pnlEur, pnlPercent }
}

// The backend prices a CRYPTO account crypto-only (AccountService.quotesFor). The generic /prices
// route hands a symbol CoinGecko does not map to Yahoo Finance, so its quote would revalue a token
// at the share price of the stock trading under the same symbol.
function takesGenericQuotes(accountType: Account['type']): boolean {
  return accountType !== 'CRYPTO'
}

// Whether a line is repriced through its ticker's generic quote. A non-crypto line with an ISIN
// never is (#706): its ticker may be another listing of the same fund (#683), so the backend's
// ISIN or bank value stands. Mirrors the backend rule in ledger::valuation.
function isPricedByTicker(line: { accountType: Account['type']; ticker?: string | null; isin?: string | null }): boolean {
  return takesGenericQuotes(line.accountType)
    && !line.isin
    && line.ticker != null
    && line.ticker !== 'EUR'
}

const HOLDING_VALUE_FIELDS: readonly (keyof HoldingResponse)[] = [
  'quantity', 'currentPrice', 'quoteCurrency', 'currentValueEur', 'costBasisEur',
  'pnlEur', 'pnlPercent', 'priceAsOf', 'priceStale',
]

function holdingsValueChanged(previous: HoldingResponse[], current: HoldingResponse[]): boolean {
  if (previous.length !== current.length) return true

  const previousByTicker = new Map(previous.map(holding => [holding.ticker, holding]))
  return current.some(holding => {
    const previousHolding = previousByTicker.get(holding.ticker)
    return !previousHolding || HOLDING_VALUE_FIELDS.some(field =>
      !Object.is(previousHolding[field], holding[field]),
    )
  })
}

function portfolioValueChangedAccountIds(previous: PortfolioLine[], current: PortfolioLine[]): number[] {
  const previousById = new Map(previous.map(line => [line.id, line]))
  const currentById = new Map(current.map(line => [line.id, line]))
  const lineIds = new Set([...previousById.keys(), ...currentById.keys()])
  const affectedAccountIds = new Set<number>()

  for (const lineId of lineIds) {
    const previousLine = previousById.get(lineId)
    const currentLine = currentById.get(lineId)
    if (
      previousLine
      && currentLine
      && Object.is(previousLine.valueEur, currentLine.valueEur)
      && previousLine.accountId === currentLine.accountId
    ) continue

    for (const line of [previousLine, currentLine]) {
      if (line) affectedAccountIds.add(line.accountId)
    }
  }

  return [...affectedAccountIds]
}

function invalidatePortfolioDependentQueries(
  queryClient: ReturnType<typeof useQueryClient>,
  accountIds: number[],
) {
  if (accountIds.length === 0) return Promise.resolve()

  const affectedAccountIds = new Set(accountIds)
  const queryHasAffectedAccount = (query: { queryKey: readonly unknown[] }) => {
    const [key, accountFilter, resource] = query.queryKey
    if (key === 'accounts' && resource === 'history') {
      return typeof accountFilter === 'number' && affectedAccountIds.has(accountFilter)
    }
    return Array.isArray(accountFilter) && accountFilter.some(
      accountId => typeof accountId === 'number' && affectedAccountIds.has(accountId),
    )
  }

  return Promise.all([
    queryClient.invalidateQueries({ queryKey: ['dashboard'] }),
    queryClient.invalidateQueries({ queryKey: ['history'], predicate: queryHasAffectedAccount }),
    queryClient.invalidateQueries({ queryKey: ['pnl'], predicate: queryHasAffectedAccount }),
    queryClient.invalidateQueries({ queryKey: ['net-worth-intraday'], predicate: queryHasAffectedAccount }),
    ...accountIds.map(accountId => queryClient.invalidateQueries({
      queryKey: ['accounts', accountId, 'history'],
    })),
  ])
}

// Balance and price screens opt into focus refetching: a mounted page in an installed web
// app must refresh when it comes back to the foreground. staleTime still gates each refetch,
// and the global default stays off so unrelated queries and form drafts are left alone.
export function usePortfolio() {
  const queryClient = useQueryClient()
  const previousPortfolio = useRef<PortfolioLine[] | undefined>(undefined)
  const query = useQuery({
    queryKey: ['accounts', 'portfolio'],
    queryFn: async (): Promise<PortfolioLine[]> => {
      // Share the ['accounts'] query cache/in-flight request with useAccounts() (e.g.
      // FavouriteAccounts on Dashboard) instead of issuing a second parallel GET /api/accounts,
      // while still refreshing stale data on the 2-minute portfolio poll.
      const accounts = await queryClient.fetchQuery({
        queryKey: ['accounts'],
        queryFn: accountsApi.list,
        staleTime: QUERY_STALE_TIMES.accounts,
        retry: false,
      })
      const lines: PortfolioLine[] = []

      // Accounts with holdings — expand each holding as a line in one batched request.
      const holdingAccounts = accounts.filter(a => HOLDING_ACCOUNT_TYPES.includes(a.type))
      // No partial fallback: dropping a failed account's holdings silently understated
      // every total built from these lines (portfolio value, allocation, P&L) with nothing
      // on screen saying so. A failure rejects the query and the surfaces render their
      // error state instead of a plausible-looking wrong number.
      if (holdingAccounts.length > 0) {
        const holdingsByAccount = await accountsApi.holdingsBatch(holdingAccounts.map(a => a.id))
        for (const account of holdingAccounts) {
          const holdings = holdingsByAccount[String(account.id)] ?? []
          for (const h of holdings) {
            lines.push({
              id: `${account.id}-${h.ticker}`,
              name: h.name ?? h.ticker,
              ticker: h.ticker,
              isin: h.isin ?? null,
              logoUrl: h.logoUrl,
              logoUrlDark: h.logoUrlDark,
              quantity: h.quantity,
              accountId: account.id,
              accountName: account.name,
              accountType: account.type,
              accountColor: account.color,
              valueEur: h.currentValueEur ?? 0,
              costBasisEur: h.costBasisEur,
              averageBuyIn: h.averageBuyIn,
              quoteCurrency: h.quoteCurrency ?? null,
              pnlEur: h.pnlEur,
              pnlPercent: h.pnlPercent,
              priceUpdatedAt: h.priceUpdatedAt,
              priceAsOf: h.priceAsOf ?? null,
              priceStale: h.priceStale ?? false,
            })
          }
        }
      }

      // PER accounts, and synced BPCE insurer assurance vie contracts, keep the euro-fund
      // balance separately from their account total. Do not use currentBalanceEur here: it
      // already includes unit-linked holdings in the same contract.
      for (const account of accounts) {
        if (!hasSyncedEuroFund(account) || account.cashBalance == null || account.cashBalance <= 0) continue
        lines.push({
          id: `per-euro-fund-${account.id}`,
          name: account.name,
          nameKey: euroFundLabelKey(account),
          ticker: 'EUR',
          isCash: true,
          quantity: 0,
          accountId: account.id,
          accountName: account.name,
          accountType: account.type,
          accountColor: account.color,
          valueEur: account.cashBalance,
          costBasisEur: null,
          averageBuyIn: null,
          quoteCurrency: 'EUR',
          pnlEur: null,
          pnlPercent: null,
          priceUpdatedAt: null,
        })
      }

      // Fetch live prices for all tickers
      const allTickers = [...new Set(lines
        .filter(isPricedByTicker)
        .map(l => l.ticker)
        .filter((t): t is string => t != null))]
      let livePrices: Record<string, number> = {}
      if (allTickers.length > 0) {
        try {
          livePrices = await accountsApi.prices(allTickers)
        } catch { /* keep backend prices */ }
      }

      const now = new Date().toISOString()
      const enriched = lines.map(l => {
        if (!l.ticker || !isPricedByTicker(l)) return l
        const livePrice = livePrices[l.ticker]
        if (livePrice == null) return l // keep backend priceUpdatedAt
        const recomputed = recomputeWithLivePrice(
          { quantity: l.quantity, costBasisEur: l.costBasisEur },
          livePrice,
        )
        return {
          ...l,
          valueEur: recomputed.currentValueEur,
          costBasisEur: recomputed.costBasisEur,
          pnlEur: recomputed.pnlEur,
          pnlPercent: recomputed.pnlPercent,
          quoteCurrency: 'EUR',
          priceUpdatedAt: now,
          priceAsOf: null,
          priceStale: false,
        }
      })

      return enriched
    },
    staleTime: QUERY_STALE_TIMES.accountDetail,
    // Keep live prices actually live in an open tab, including while it stays in the
    // foreground. PriceFreshnessDot's 3 min "live" threshold deliberately sits above
    // this 2 min interval (+ latency) so the dot doesn't flicker.
    refetchInterval: QUERY_STALE_TIMES.accountDetail,
    refetchOnWindowFocus: true,
  })

  useEffect(() => {
    if (!query.data) return

    const previous = previousPortfolio.current
    previousPortfolio.current = query.data
    if (!previous) return

    const affectedAccountIds = portfolioValueChangedAccountIds(previous, query.data)
    if (affectedAccountIds.length === 0) return
    void invalidatePortfolioDependentQueries(queryClient, affectedAccountIds)
  }, [query.data, queryClient])

  return query
}

export function useAccounts() {
  return useQuery({
    queryKey: ['accounts'],
    queryFn: accountsApi.list,
    staleTime: QUERY_STALE_TIMES.accounts,
    refetchOnWindowFocus: true,
  })
}

export interface AccountTree {
  walletGroups: Array<{ wallet: Account; pockets: Account[] }>
  standaloneAccounts: Account[]
  nonPocketAccounts: Account[]
}

/**
 * Groups a flat account list into wallet -> pockets, matching Account.parentAccountId.
 * A pocket whose parent isn't present in `accounts` (e.g. the wallet was soft-deleted)
 * falls back into nonPocketAccounts/standaloneAccounts instead of silently vanishing.
 */
export function useAccountTree(accounts: Account[] | undefined): AccountTree {
  return useMemo(() => {
    const accountIds = new Set((accounts ?? []).map((a) => a.id))

    const pocketsByParent = new Map<number, Account[]>()
    for (const a of (accounts ?? [])) {
      if (a.parentAccountId != null && accountIds.has(a.parentAccountId)) {
        if (!pocketsByParent.has(a.parentAccountId)) pocketsByParent.set(a.parentAccountId, [])
        pocketsByParent.get(a.parentAccountId)!.push(a)
      }
    }

    const nonPocketAccounts = (accounts ?? []).filter(
      (a) => a.parentAccountId == null || !accountIds.has(a.parentAccountId),
    )

    const walletGroups = nonPocketAccounts
      .filter((a) => pocketsByParent.has(a.id))
      .map((wallet) => ({ wallet, pockets: pocketsByParent.get(wallet.id)! }))

    const standaloneAccounts = nonPocketAccounts.filter((a) => !pocketsByParent.has(a.id))

    return { walletGroups, standaloneAccounts, nonPocketAccounts }
  }, [accounts])
}

const isValidAccountId = (id: number): boolean => Number.isFinite(id) && id > 0

export const scpiFundsKey = ['scpi-funds'] as const

const ACCOUNT_VALUE_VIEWS = [
  ['accounts'],
  ['dashboard'],
  ['history'],
  ['pnl'],
  ['net-worth-intraday'],
  ['analysis'],
  ['goals'],
] as const satisfies readonly QueryKey[]

const HOLDING_VIEWS = [
  ...ACCOUNT_VALUE_VIEWS,
  ['dividends'],
] as const satisfies readonly QueryKey[]

const TRANSACTION_VIEWS = [
  ...HOLDING_VIEWS,
  ['budget'],
] as const satisfies readonly QueryKey[]

const ACCOUNT_LIFECYCLE_VIEWS = [
  ...TRANSACTION_VIEWS,
  ['real-estate'],
  scpiFundsKey,
  ['peer-loans', 'open'],
  ['peer-loans', 'overview'],
  ['sync'],
] as const satisfies readonly QueryKey[]

export function useAccount(id: number) {
  return useQuery({
    queryKey: ['accounts', id],
    queryFn: () => accountsApi.get(id),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: isValidAccountId(id),
    refetchOnWindowFocus: true,
  })
}

// (useAccountHoldings was removed: it was unused and shared the query key
// ['accounts', id, 'holdings'] with useHoldingsWithLivePrices while running a
// different queryFn — a cache-collision trap.)

/**
 * Builds the opt-in logo URL of the bank behind an aggregator account, or `null` when the member
 * has not enabled logos (the same switch as merchant logos) or the account has no logo to ask for.
 * Returning `null` up front spares a 404 per card; the URL is same-origin, so the auth cookie rides along.
 */
export function useInstitutionLogoUrl(): (account: Pick<Account, 'id' | 'institution'>) => string | null {
  const { data: settings } = useBudgetSettings()
  const enabled = settings?.logoFetchEnabled ?? false
  return useCallback(
    (account) => (enabled && account.institution?.hasLogo ? `/api/accounts/${account.id}/institution-logo` : null),
    [enabled],
  )
}

/** The gold products a PRECIOUS_METALS account can hold; fetched only when the form needs them. */
export function usePreciousMetals(enabled: boolean) {
  return useQuery({
    queryKey: ['prices', 'precious-metals'],
    queryFn: accountsApi.preciousMetals,
    staleTime: QUERY_STALE_TIMES.preciousMetals,
    enabled,
  })
}

export function useAccountPositions(id: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', id, 'positions'],
    queryFn: () => accountsApi.positions(id),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(id),
    refetchOnWindowFocus: true,
  })
}

export function useHoldingsWithLivePrices(id: number, enabled = true) {
  const queryClient = useQueryClient()
  const previousHoldings = useRef<{ accountId: number; holdings: HoldingResponse[] } | undefined>(undefined)
  const query = useQuery({
    queryKey: ['accounts', id, 'holdings'],
    queryFn: async (): Promise<HoldingResponse[]> => {
      const [holdings, account] = await Promise.all([
        accountsApi.holdings(id),
        queryClient.ensureQueryData({ queryKey: ['accounts', id], queryFn: () => accountsApi.get(id) }),
      ])
      const pricedByTicker = (h: HoldingResponse) => isPricedByTicker({ accountType: account.type, ...h })
      const tickers = [...new Set(holdings.filter(pricedByTicker).map(h => h.ticker))]
      if (tickers.length === 0) return holdings

      try {
        const livePrices = await accountsApi.prices(tickers)
        const now = new Date().toISOString()
        return holdings.map(h => {
          const livePrice = pricedByTicker(h) ? livePrices[h.ticker] : undefined
          if (livePrice == null) return h // keep backend priceUpdatedAt
          const recomputed = recomputeWithLivePrice(
            { quantity: h.quantity, costBasisEur: h.costBasisEur },
            livePrice,
          )
          return {
            ...h,
            currentPrice: livePrice,
            quoteCurrency: 'EUR',
            ...recomputed,
            priceUpdatedAt: now,
            priceAsOf: null,
            priceStale: false,
          }
        })
      } catch {
        return holdings // keep backend priceUpdatedAt
      }
    },
    staleTime: QUERY_STALE_TIMES.accountDetail,
    // Same rationale as usePortfolio: the "live" dot must not outlive the data.
    refetchInterval: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(id),
    refetchOnWindowFocus: true,
  })

  useEffect(() => {
    const current = query.data
    if (!current) return

    const previous = previousHoldings.current
    previousHoldings.current = { accountId: id, holdings: current }
    if (
      !previous
      || previous.accountId !== id
      || !holdingsValueChanged(previous.holdings, current)
    ) return

    void Promise.all([
      queryClient.invalidateQueries({ queryKey: ['accounts', id], exact: true }),
      queryClient.invalidateQueries({ queryKey: ['accounts'], exact: true }),
      queryClient.invalidateQueries({ queryKey: ['accounts', 'portfolio'], exact: true }),
      invalidatePortfolioDependentQueries(queryClient, [id]),
    ])
  }, [id, query.data, queryClient])

  return query
}

export function useAccountTransactions(id: number) {
  return useQuery({
    queryKey: ['accounts', id, 'transactions'],
    queryFn: () => accountsApi.transactions(id),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: isValidAccountId(id),
  })
}

export function useAccountHistory(id: number, from?: string) {
  return useQuery({
    queryKey: ['accounts', id, 'history', from],
    queryFn: () => accountsApi.history(id, from),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: isValidAccountId(id),
  })
}

export function useCreateAccount() {
  return useInvalidatingMutation({
    mutationFn: (data: AccountRequest) => accountsApi.create(data),
    invalidates: [
      ...ACCOUNT_VALUE_VIEWS,
      ['real-estate'],
      ['peer-loans', 'open'],
      ['peer-loans', 'overview'],
    ],
  })
}

export function useUpdateAccount() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: AccountRequest }) => accountsApi.update(id, data),
    invalidates: (_data, variables) => [
      ...ACCOUNT_VALUE_VIEWS,
      ['real-estate'],
      // Both payloads carry the account name, so a rename must refresh them too.
      ['peer-loan', variables.id],
      ['peer-loans', 'open'],
      ['peer-loans', 'overview'],
    ],
  })
}

/**
 * What the confirmation dialog needs to warn about before a deletion: whether the connection
 * feeding this account goes with it, and its name. Fetched on demand (when a dialog opens with
 * an id) rather than folded into the account list, which would cost one query per account for
 * a value only ever read at that moment.
 */
export function useAccountDeletionImpact(accountId: number | null) {
  return useQuery({
    queryKey: ['accounts', accountId, 'deletion-impact'],
    queryFn: () => accountsApi.deletionImpact(accountId!),
    enabled: accountId !== null && isValidAccountId(accountId),
  })
}

export const deletedAccountsKey = ['accounts', 'deleted'] as const

export function useDeletedAccounts() {
  return useQuery({
    queryKey: deletedAccountsKey,
    queryFn: accountsApi.listDeleted,
    staleTime: QUERY_STALE_TIMES.accounts,
  })
}

export function useRestoreAccount() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => accountsApi.restore(id),
    invalidates: ACCOUNT_LIFECYCLE_VIEWS,
  })
}

export function useDeleteAccount() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => accountsApi.delete(id),
    invalidates: ACCOUNT_LIFECYCLE_VIEWS,
  })
}

export function useSetListCollapsed() {
  return useInvalidatingMutation({
    mutationFn: ({ id, collapsed }: { id: number; collapsed: boolean }) =>
      accountsApi.setListCollapsed(id, collapsed),
    invalidates: (_data, variables) => [['accounts'], ['accounts', variables.id]],
    awaitRefresh: true,
  })
}

export function useSetDashboardPinned() {
  return useInvalidatingMutation({
    mutationFn: ({ id, pinned }: { id: number; pinned: boolean }) =>
      accountsApi.setDashboardPinned(id, pinned),
    invalidates: (_data, variables) => [['accounts'], ['accounts', variables.id]],
    awaitRefresh: true,
  })
}

// awaitRefresh keeps isPending true until the list has refetched: the arrows stay
// disabled until the next move can start from the order the server saved.
export function useSetDisplayOrder() {
  return useInvalidatingMutation({
    mutationFn: (accountIds: number[]) => accountsApi.setDisplayOrder(accountIds),
    invalidates: [['accounts']],
    awaitRefresh: true,
  })
}

export function useAddSnapshot() {
  return useInvalidatingMutation({
    mutationFn: ({ id, balance, date }: { id: number; balance: number; date: string }) =>
      accountsApi.addSnapshot(id, balance, date),
    invalidates: ACCOUNT_VALUE_VIEWS,
  })
}

export function useUpdateRealEstateMetadata() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: RealEstateMetadataRequest }) =>
      accountsApi.updateRealEstateMetadata(id, data),
    invalidates: [...ACCOUNT_VALUE_VIEWS, ['real-estate']],
  })
}

/** The funds CORUM and Sofidy syncs have seen, with the latest per-fund outcome. */
export function useScpiFunds(enabled = true) {
  return useQuery({ queryKey: scpiFundsKey, queryFn: accountsApi.scpiFunds, enabled })
}

/** Unlinks the fund from its account (which stays) and keeps later syncs away from it. */
export function useIgnoreScpiFund() {
  return useInvalidatingMutation({
    mutationFn: ({ provider, fundCode }: { provider: ScpiProvider; fundCode: string }) =>
      accountsApi.ignoreScpiFund(provider, fundCode),
    invalidates: [scpiFundsKey, ['accounts']],
  })
}

export function useUpdateScpiPosition() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, data }: { id: number; data: ScpiPositionRequest }) =>
      accountsApi.updateScpiPosition(id, data),
    onSuccess: (_data, variables) => {
      queryClient.invalidateQueries({ queryKey: ['accounts'] })
      queryClient.invalidateQueries({ queryKey: ['accounts', variables.id] })
      queryClient.invalidateQueries({ queryKey: scpiFundsKey })
      queryClient.invalidateQueries({ queryKey: ['real-estate'] })
      void invalidatePortfolioDependentQueries(queryClient, [variables.id])
      queryClient.invalidateQueries({ queryKey: ['analysis'] })
      queryClient.invalidateQueries({ queryKey: ['goals'] })
      // The declared distribution and its frequency drive the SCPI dividend forecast.
      queryClient.invalidateQueries({ queryKey: ['dividends'] })
    },
  })
}

export function useUpdateDebtMetadata() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: DebtRequest }) =>
      accountsApi.updateDebtMetadata(id, data),
    invalidates: (_data, variables) => [
      ...ACCOUNT_VALUE_VIEWS,
      ['real-estate'],
      ['loan-summary', variables.id],
    ],
  })
}

/** Whole-portfolio property roll-up: gross value, mortgage debt and net equity. */
export function useRealEstateSummary(enabled: boolean = true) {
  return useQuery({
    queryKey: ['real-estate', 'summary'],
    queryFn: () => realEstateApi.summary(),
    staleTime: QUERY_STALE_TIMES.realEstate,
    enabled,
  })
}

/**
 * Triggers a fresh estimate.
 *
 * <p>Invalidates the dashboard too: in ESTIMATED mode this writes the account balance, so
 * net worth moves with it.
 */
export function useRefreshValuation() {
  return useInvalidatingMutation({
    mutationFn: (id: number) => accountsApi.refreshValuation(id),
    invalidates: [...ACCOUNT_VALUE_VIEWS, ['real-estate']],
  })
}

export function useOwnership(id: number, enabled: boolean = true) {
  return useQuery({
    queryKey: ['accounts', id, 'ownership'],
    queryFn: () => accountsApi.ownership(id),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(id),
  })
}

/** Changing a split changes every total the member sees, so this invalidates broadly. */
export function useUpdateOwnership() {
  return useInvalidatingMutation({
    mutationFn: ({ id, data }: { id: number; data: OwnershipRequest }) =>
      accountsApi.updateOwnership(id, data),
    invalidates: (_data, variables) => [
      ...ACCOUNT_VALUE_VIEWS,
      ['loan-summary', variables.id],
      ['real-estate'],
    ],
  })
}

export function useLoanSummary(id: number, enabled: boolean = true) {
  return useQuery({
    queryKey: ['loan-summary', id],
    queryFn: () => accountsApi.loanSummary(id),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(id),
  })
}

export function useImportTRTransactions(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: (file: File) => accountsApi.importTRTransactions(accountId, file),
    // The CSV import creates transactions on multiple TR accounts (Cash, PEA, Titres),
    // so we need to invalidate all account-level and derived queries — not just the triggering account.
    invalidates: TRANSACTION_VIEWS,
  })
}

export function useAddTransaction(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: (data: TransactionRequest) => accountsApi.addTransaction(accountId, data),
    invalidates: TRANSACTION_VIEWS,
  })
}

export function useDeleteTransaction(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: (txId: number) => accountsApi.deleteTransaction(accountId, txId),
    invalidates: TRANSACTION_VIEWS,
  })
}

export function useUpdateTransaction(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: ({ txId, data }: { txId: number; data: TransactionRequest }) =>
      accountsApi.updateTransaction(accountId, txId, data),
    invalidates: TRANSACTION_VIEWS,
  })
}

export function useUpdateHolding(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: ({ ticker, data }: { ticker: string; data: { quantity: number; averageBuyIn?: number } }) =>
      accountsApi.updateHolding(accountId, ticker, data),
    invalidates: HOLDING_VIEWS,
  })
}

export function useDeleteHolding(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: (ticker: string) => accountsApi.deleteHolding(accountId, ticker),
    invalidates: HOLDING_VIEWS,
  })
}

// ---------------------------------------------------------------------------
// CSV transaction import + realized P&L
// ---------------------------------------------------------------------------

export function usePreviewImport(accountId: number) {
  return useMutation({
    mutationFn: (file: File) => accountsApi.importPreview(accountId, file),
  })
}

export function useExecuteImport(accountId: number) {
  return useInvalidatingMutation({
    mutationFn: (data: TransactionImportRequest) => accountsApi.importExecute(accountId, data),
    invalidates: TRANSACTION_VIEWS,
  })
}

/** The loans of a crowdfunding account, running and finished; empty for an account with none. */
export function useCrowdfundingLoans(accountId: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', accountId, 'loans'],
    queryFn: () => accountsApi.crowdfundingLoans(accountId),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    // A failed read falls back to the generic lines at once rather than after three retries.
    retry: false,
    enabled: enabled && isValidAccountId(accountId),
  })
}

/** One loan of a crowdfunding account with its whole schedule; idle until a loan is chosen. */
export function useCrowdfundingLoan(accountId: number, loanId: number | null) {
  return useQuery({
    queryKey: ['accounts', accountId, 'loans', loanId],
    queryFn: () => accountsApi.crowdfundingLoan(accountId, loanId as number),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    // As the loans list: a failed read says so at once rather than after three retries.
    retry: false,
    enabled: isValidAccountId(accountId) && loanId != null,
  })
}

/**
 * The writes on a crowdfunding account's loans entered by hand. Each refreshes the account's loans,
 * their coming instalments and repayments, all under `['accounts', accountId]`.
 */
export function useManualLoanMutations(accountId: number) {
  const queryClient = useQueryClient()
  const invalidates = [['accounts', accountId]]
  // The answer is the loan as saved: the sheet shows it at once, before the refetch (which may
  // fail). Kept only for the member it was sent for, as `writesTo` does: a profile switched
  // meanwhile reads its own loans.
  const adopting = async (loanId: number, save: () => Promise<CrowdfundingLoanDetail>) => {
    const sentFor = managedMemberId()
    const detail = await save()
    if (managedMemberId() === sentFor) queryClient.setQueryData(['accounts', accountId, 'loans', loanId], detail)
    return detail
  }
  return {
    create: useInvalidatingMutation({
      mutationFn: (data: ManualLoanRequest) => accountsApi.createManualLoan(accountId, data),
      invalidates,
    }),
    update: useInvalidatingMutation({
      mutationFn: ({ loanId, data }: { loanId: number; data: ManualLoanRequest }) =>
        adopting(loanId, () => accountsApi.updateManualLoan(accountId, loanId, data)),
      invalidates,
      awaitRefresh: true,
    }),
    remove: useInvalidatingMutation({
      mutationFn: (loanId: number) => accountsApi.deleteManualLoan(accountId, loanId),
      invalidates,
    }),
    // Pending until the loan has refetched: a second press never toggles what is already toggled.
    setPaid: useInvalidatingMutation({
      mutationFn: ({ loanId, number, paid }: { loanId: number; number: number; paid: boolean }) =>
        adopting(loanId, () => accountsApi.setInstalmentPaid(accountId, loanId, number, paid)),
      invalidates,
      awaitRefresh: true,
    }),
  }
}

/** The instalments of a crowdfunding account due within `months`, the late loans' overdue ones included. */
export function useUpcomingInstalments(accountId: number, months: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', accountId, 'instalments', 'upcoming', months],
    queryFn: () => accountsApi.upcomingInstalments(accountId, months),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(accountId),
  })
}

/** What a crowdfunding account's loans paid back, month by month: the months with a payment only. */
export function useLoanRepayments(accountId: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', accountId, 'loans', 'repayments'],
    queryFn: () => accountsApi.loanRepayments(accountId),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    retry: false,
    enabled: enabled && isValidAccountId(accountId),
  })
}

/**
 * The loans of several crowdfunding accounts, one request per account on the same cache as
 * `useCrowdfundingLoans`, by account id. An account still loading or that failed is absent.
 */
export function useCrowdfundingLoansByAccount(accountIds: number[]): Map<number, CrowdfundingLoan[]> {
  const data = useQueries({
    queries: accountIds.map(id => ({
      queryKey: ['accounts', id, 'loans'],
      queryFn: () => accountsApi.crowdfundingLoans(id),
      staleTime: QUERY_STALE_TIMES.accountDetail,
      retry: false,
    })),
    combine: loansData,
  })
  // A stable map while nothing changed, so the rows that read it keep their memo.
  return useMemo(() => new Map(data.flatMap((loans, i) =>
    Array.isArray(loans) ? [[accountIds[i], loans] as const] : [])), [data, accountIds])
}

/** Module scope: a stable `combine` keeps its result's identity while the data stays the same. */
function loansData(results: { data?: CrowdfundingLoan[] }[]): (CrowdfundingLoan[] | undefined)[] {
  return results.map(result => result.data)
}

/** Read apart from the page: the replay behind it never delays the account's own figures. */
export function useAccountHistoryGaps(accountId: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', accountId, 'history-gaps'],
    queryFn: () => accountsApi.historyGaps(accountId),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(accountId),
  })
}

export function useRealizedPnl(accountId: number, enabled = true) {
  return useQuery({
    queryKey: ['accounts', accountId, 'realized-pnl'],
    queryFn: () => accountsApi.realizedPnl(accountId),
    staleTime: QUERY_STALE_TIMES.accountDetail,
    enabled: enabled && isValidAccountId(accountId),
  })
}

// ---------------------------------------------------------------------------
// Price history
// ---------------------------------------------------------------------------

/** One reading; `followed` names the instrument whose price it is when the line follows one (#1034). */
export type PricePoint = { date: string; priceEur: number; followed?: string }

/**
 * Asset type + ETF composition for a ticker. Cached aggressively — composition
 * changes at most daily and the backend caches it for days too.
 */
export function useSecurityInsight(
  ticker: string | null,
  name: string | null,
  enabled = true,
  line: PriceLine | null = null,
) {
  return useQuery({
    queryKey: ['security-insight', ticker, line?.accountId ?? null, line?.ticker ?? null],
    queryFn: () => accountsApi.securityInsight(ticker!, name, line),
    enabled: enabled && !!ticker,
    staleTime: 24 * 60 * 60 * 1000,
  })
}

/** A line's prices; with the line, the price it follows fills the days it has none of its own. */
export function usePriceHistory(ticker: string | null, months: number, range: string, line: PriceLine | null = null) {
  const is24H = range === '24H'
  return useQuery({
    queryKey: ['price-history', ticker, line?.accountId ?? null, line?.ticker ?? null, is24H ? 'intraday' : months],
    queryFn: async (): Promise<PricePoint[]> => {
      if (is24H) {
        const data = await accountsApi.priceIntraday(ticker!, line)
        return data.map(p => ({ date: p.timestamp, priceEur: p.priceEur, ...(p.followed ? { followed: p.followed } : {}) }))
      }
      return accountsApi.priceHistory(ticker!, months, line)
    },
    enabled: !!ticker,
    staleTime: 2 * 60 * 1000,
  })
}

/**
 * Every account, the hidden ones included. `refetchInterval` lets a screen poll while it waits
 * for accounts a connection is still importing; the query is shared, so the poll refreshes every
 * reader of the list.
 */
export function useAllAccounts({ refetchInterval }: { refetchInterval?: number | false } = {}) {
  return useQuery({
    queryKey: ['accounts', 'all'],
    queryFn: accountsApi.listAll,
    staleTime: QUERY_STALE_TIMES.accounts,
    refetchInterval,
    refetchOnWindowFocus: true,
  })
}

export function useToggleAccountVisibility() {
  return useInvalidatingMutation({
    mutationFn: ({ id, hidden }: { id: number; hidden: boolean }) => accountsApi.setVisibility(id, hidden),
    // Hiding or showing an account affects budget, portfolio, real-estate, SCPI, peer-loan, and sync views.
    invalidates: ACCOUNT_LIFECYCLE_VIEWS,
  })
}
