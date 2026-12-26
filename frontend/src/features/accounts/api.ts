import { api } from '@/lib/api-client'
import type { Account, AccountDeletionImpact, CrowdfundingLoan, ManualLoanRequest, LoanRepaymentMonth, CrowdfundingLoanDetail, UpcomingCrowdfundingInstalment, AccountRequest, BalanceSnapshot, DebtRequest, DebtInfo, DeletedAccount, HistoryGap, HoldingResponse, LoanScheduleResponse, Ownership, OwnershipRequest, PropertyValuation, RealEstateMetadataRequest, RealEstateMetadata, RealEstateSummary, RealizedPnlResponse, ScpiFund, ScpiPosition, ScpiPositionRequest, ScpiProvider, SecurityInsight, Transaction, TransactionImportPreviewResponse, TransactionImportRequest, TransactionImportResultResponse, TransactionRequest, ExchangePositionResponse, PreciousMetalProduct } from '@/types/api'

/** The line a price chart draws: its account and ticker. */
export type PriceLine = { accountId: number; ticker: string | null }

function lineParams(line: PriceLine | null | undefined) {
  if (!line) return {}
  return line.ticker ? { accountId: line.accountId, line: line.ticker } : { accountId: line.accountId }
}

export const accountsApi = {
  list: () => api.get<Account[]>('/accounts').then(r => r.data),
  get: (id: number) => api.get<Account>(`/accounts/${id}`).then(r => r.data),
  create: (data: AccountRequest) => api.post<Account>('/accounts', data).then(r => r.data),
  update: (id: number, data: AccountRequest) => api.put<Account>(`/accounts/${id}`, data).then(r => r.data),
  delete: (id: number) => api.delete(`/accounts/${id}`),
  listDeleted: () => api.get<DeletedAccount[]>('/accounts/deleted').then(r => r.data),
  restore: (id: number) => api.post<Account>(`/accounts/${id}/restore`).then(r => r.data),
  deletionImpact: (id: number) =>
    api.get<AccountDeletionImpact>(`/accounts/${id}/deletion-impact`).then(r => r.data),
  history: (id: number, from?: string, to?: string) =>
    api.get<BalanceSnapshot[]>(`/accounts/${id}/history`, { params: { from, to } }).then(r => r.data),
  holdings: (id: number) =>
    api.get<HoldingResponse[]>(`/accounts/${id}/holdings`).then(r => r.data),
  holdingsBatch: (accountIds: number[]) =>
    api.get<Record<string, HoldingResponse[]>>('/accounts/holdings', {
      params: { accountIds: accountIds.join(',') },
    }).then(r => r.data),

  // Empty for every account without a per-product breakdown (i.e. everything but a crypto
  // exchange), in which case the caller keeps the flat holdings table.
  positions: (id: number) =>
    api.get<ExchangePositionResponse[]>(`/accounts/${id}/positions`).then(r => r.data),
  transactions: (id: number) =>
    api.get<Transaction[]>(`/accounts/${id}/transactions`).then(r => r.data),
  prices: (tickers: string[]) =>
    api.get<Record<string, number>>('/prices', { params: { tickers: tickers.join(',') } }).then(r => r.data),
  preciousMetals: () =>
    api.get<PreciousMetalProduct[]>('/prices/precious-metals').then(r => r.data),
  // `line` names the line drawn, its account and ticker: the owner's price alias (#1034) of that
  // line fills the days it has no price of its own, those points carrying `followed`, the
  // instrument followed. Without it, only the instrument's own prices.
  priceHistory: (ticker: string, months: number = 12, line?: PriceLine | null) =>
    api.get<Array<{ date: string; priceEur: number; followed?: string }>>(`/prices/${ticker}/history`, {
      params: { months, ...lineParams(line) },
    }).then(r => r.data),
  priceIntraday: (ticker: string, line?: PriceLine | null) =>
    api.get<Array<{ timestamp: string; priceEur: number; followed?: string }>>(`/prices/${ticker}/intraday`, {
      params: line ? lineParams(line) : undefined,
    }).then(r => r.data),
  // With `line`, the instrument the line's price follows stands in when its own insight is empty.
  securityInsight: (ticker: string, name?: string | null, line?: PriceLine | null) =>
    api.get<SecurityInsight>(`/securities/${encodeURIComponent(ticker)}/insight`, {
      params: name || line ? { ...(name ? { name } : {}), ...lineParams(line) } : undefined,
    }).then(r => r.data),
  addSnapshot: (id: number, balance: number, date: string) =>
    api.post<BalanceSnapshot>(`/accounts/${id}/history`, { balance, date }).then(r => r.data),
  updateRealEstateMetadata: (id: number, data: RealEstateMetadataRequest) =>
    api.put<RealEstateMetadata>(`/accounts/${id}/real-estate`, data).then(r => r.data),
  updateScpiPosition: (id: number, data: ScpiPositionRequest) =>
    api.put<ScpiPosition>(`/accounts/${id}/scpi`, data).then(r => r.data),
  scpiFunds: () => api.get<ScpiFund[]>('/scpi/funds').then(r => r.data),
  ignoreScpiFund: (provider: ScpiProvider, fundCode: string) =>
    api.post(`/scpi/funds/${provider}/${encodeURIComponent(fundCode)}/ignore`),
  updateDebtMetadata: (id: number, data: DebtRequest) =>
    api.put<DebtInfo>(`/accounts/${id}/debt`, data).then(r => r.data),
  loanSummary: (id: number) =>
    api.get<LoanScheduleResponse>(`/accounts/${id}/loan-summary`).then(r => r.data),
  addTransaction: (id: number, data: TransactionRequest) =>
    api.post<Transaction>(`/accounts/${id}/transactions`, data).then(r => r.data),
  deleteTransaction: (accountId: number, txId: number) =>
    api.delete<void>(`/accounts/${accountId}/transactions/${txId}`).then(r => r.data),
  updateTransaction: (accountId: number, txId: number, data: TransactionRequest) =>
    api.put<Transaction>(`/accounts/${accountId}/transactions/${txId}`, data).then(r => r.data),
  /** Imports the full TR transaction history CSV. Returns a count of rows inserted and skipped (already present). */
  importTRTransactions: (id: number, file: File) => {
    const formData = new FormData()
    formData.append('file', file)
    return api.post<{ inserted: number; skipped: number }>(`/tr/accounts/${id}/transactions/import-csv`, formData, {
      headers: { 'Content-Type': 'multipart/form-data' },
    }).then(r => r.data)
  },
  updateHolding: (accountId: number, ticker: string, data: { quantity: number; averageBuyIn?: number }) =>
    api.put<HoldingResponse>(`/accounts/${accountId}/holdings/${ticker}`, data).then(r => r.data),
  deleteHolding: (accountId: number, ticker: string) =>
    api.delete(`/accounts/${accountId}/holdings/${ticker}`),
  importPreview: (id: number, file: File) => {
    const form = new FormData()
    form.append('file', file)
    return api.post<TransactionImportPreviewResponse>(
      `/accounts/${id}/transactions/import/preview`, form,
      { headers: { 'Content-Type': 'multipart/form-data' } },
    ).then(r => r.data)
  },
  importExecute: (id: number, data: TransactionImportRequest) =>
    api.post<TransactionImportResultResponse>(`/accounts/${id}/transactions/import`, data).then(r => r.data),
  /** The lines whose missing prices keep the account's past days undrawn (#1513). */
  historyGaps: (id: number) =>
    api.get<HistoryGap[]>(`/accounts/${id}/history-gaps`).then(r => r.data),
  realizedPnl: (id: number) =>
    api.get<RealizedPnlResponse>(`/accounts/${id}/realized-pnl`).then(r => r.data),
  crowdfundingLoans: (id: number) =>
    api.get<CrowdfundingLoan[]>(`/accounts/${id}/loans`).then(r => r.data),
  loanRepayments: (id: number) =>
    api.get<LoanRepaymentMonth[]>(`/accounts/${id}/loans/repayments`).then(r => r.data),
  crowdfundingLoan: (id: number, loanId: number) =>
    api.get<CrowdfundingLoanDetail>(`/accounts/${id}/loans/${loanId}`).then(r => r.data),
  createManualLoan: (id: number, data: ManualLoanRequest) =>
    api.post<CrowdfundingLoanDetail>(`/accounts/${id}/loans`, data).then(r => r.data),
  updateManualLoan: (id: number, loanId: number, data: ManualLoanRequest) =>
    api.put<CrowdfundingLoanDetail>(`/accounts/${id}/loans/${loanId}`, data).then(r => r.data),
  deleteManualLoan: (id: number, loanId: number) => api.delete(`/accounts/${id}/loans/${loanId}`),
  setInstalmentPaid: (id: number, loanId: number, number: number, paid: boolean) =>
    api.put<CrowdfundingLoanDetail>(`/accounts/${id}/loans/${loanId}/instalments/${number}`, { paid }).then(r => r.data),
  upcomingInstalments: (id: number, months: number) =>
    api.get<UpcomingCrowdfundingInstalment[]>(`/accounts/${id}/instalments/upcoming`, { params: { months } }).then(r => r.data),
  listAll: () => api.get<Account[]>('/accounts', { params: { includeHidden: true } }).then(r => r.data),
  setVisibility: (id: number, hidden: boolean) =>
    api.put<Account>(`/accounts/${id}/visibility`, { hidden }).then(r => r.data),
  /** Display-only collapse; the account stays in every total, budget and chart. */
  setListCollapsed: (id: number, collapsed: boolean) =>
    api.put<Account>(`/accounts/${id}/display`, { collapsed }).then(r => r.data),
  /** Display-only favourite: a pinned account gets its own card on the viewer's dashboard. */
  setDashboardPinned: (id: number, pinned: boolean) =>
    api.put<Account>(`/accounts/${id}/pinned`, { pinned }).then(r => r.data),
  /** Replace the member's whole manual order; an empty list clears all positions. */
  setDisplayOrder: (accountIds: number[]) =>
    api.put<Account[]>(`/accounts/display-order`, { accountIds }).then(r => r.data),
  /**
   * Always resolves: a non-OK `status` in the body explains why no figure could be produced
   * (uncovered area, missing living area) and is information to render, not an error.
   */
  refreshValuation: (id: number) =>
    api.post<PropertyValuation>(`/accounts/${id}/valuation/refresh`).then(r => r.data),
  ownership: (id: number) =>
    api.get<Ownership>(`/accounts/${id}/ownership`).then(r => r.data),
  updateOwnership: (id: number, data: OwnershipRequest) =>
    api.put<Ownership>(`/accounts/${id}/ownership`, data).then(r => r.data),
}

export const realEstateApi = {
  summary: () => api.get<RealEstateSummary>('/real-estate/summary').then(r => r.data),
}
