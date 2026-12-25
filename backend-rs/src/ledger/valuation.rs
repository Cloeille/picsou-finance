//! AccountService.valuation and everything built on it: the live balance, the invested amount
//! and the snapshot writes that derive one of them.
//!
//! Value and cost basis are computed together from one set of prices, so whatever is excluded
//! from one side is excluded from the other: an asset that cannot be priced leaves both.

use std::collections::{BTreeSet, HashMap};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;

use super::bank_import::fits_ledger_amount;
use super::decimal::{HALF_UP, divide, jmul, set_scale};
use super::liabilities;
use super::model::{
    Account, AccountHolding, AccountType, BalanceSnapshot, Debt, PeerLoanRepayment, PeerLoanTerms,
    SnapshotSource,
};
use super::prices::{MAX_FALLBACK_AGE_DAYS, PriceNeeds, PriceRead, Quote, log_unconverted};
use super::sync_values::java_is_blank;
use super::{
    accounts, holdings, loans, peer_loans, providers, reconstruct, snapshots, transactions,
};

/// How far a quoted line value may stray from the provider's own before the quote is taken for
/// another instrument's. Two, not the 20 % a day's move would suggest: the provider value dates
/// from the last sync, which can be days old on a volatile line, while a wrong listing (a US
/// grey-market line, a currency mismatch, a GBp scale slip) misses by far more.
const PROVIDER_VALUE_TOLERANCE: Decimal = Decimal::TWO;

/// What an account is worth and what it cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Valuation {
    /// Current value; assets that could not be priced at all are left out.
    pub live_eur: Decimal,
    /// Cost basis over exactly the same assets.
    pub invested_eur: Decimal,
    /// False when at least one held asset had no price of any age.
    pub all_priced: bool,
    /// False when the account holds assets and none could be valued, or when its balance has no
    /// EUR rate and stands here unconverted, or when we show the last complete balance instead
    /// of using a partial set of prices. Callers must never persist these display fallbacks.
    pub any_priced: bool,
    /// True when at least one price or line value is a recorded fallback.
    pub any_stale: bool,
}

impl Valuation {
    fn plain(live: Decimal, invested: Decimal) -> Self {
        Self {
            live_eur: live,
            invested_eur: invested,
            all_priced: true,
            any_priced: true,
            any_stale: false,
        }
    }

    /// The account's own balance as value and cost, converted to EUR; see `any_priced` without a
    /// rate.
    async fn of_balance(prices: &dyn PriceRead, account: &Account, today: NaiveDate) -> Self {
        let currency = account.currency.as_str();
        let ticker = account.ticker.as_deref();
        let balance = account.current_balance;
        match prices
            .to_eur_if_known(balance, currency, ticker, today)
            .await
        {
            Some(eur) => Self::plain(eur, eur),
            None => {
                log_unconverted(currency, ticker);
                Self {
                    any_priced: false,
                    ..Self::plain(balance, balance)
                }
            }
        }
    }
}

/// Batched database inputs for valuing a set of accounts without per-account queries.
#[derive(Default)]
pub struct ValuationBatch {
    pub holdings: HashMap<i64, Vec<AccountHolding>>,
    pub debts: HashMap<i64, Debt>,
    pub peer_terms: HashMap<i64, PeerLoanTerms>,
    pub peer_repayments: HashMap<i64, Vec<PeerLoanRepayment>>,
}

impl ValuationBatch {
    pub async fn load(conn: &mut DbHandle<'_>, accounts: &[Account]) -> sqlx::Result<Self> {
        if accounts.is_empty() {
            return Ok(Self::default());
        }
        let mut all_ids = Vec::with_capacity(accounts.len());
        let mut liability_ids = Vec::new();
        let mut peer_loan_ids = Vec::new();
        for a in accounts {
            all_ids.push(a.id);
            if a.account_type.is_liability() {
                liability_ids.push(a.id);
            } else if a.account_type == AccountType::PeerLoan {
                peer_loan_ids.push(a.id);
            }
        }
        let holdings = holdings::find_by_accounts(&mut *conn, &all_ids).await?;
        let debts = liabilities::debts_of_accounts(&mut *conn, &liability_ids)
            .await?
            .into_iter()
            .map(|d| (d.account_id, d))
            .collect();
        let peer_terms = liabilities::peer_loan_terms_of_accounts(&mut *conn, &peer_loan_ids)
            .await?
            .into_iter()
            .map(|t| (t.account_id, t))
            .collect();
        let mut peer_repayments: HashMap<i64, Vec<PeerLoanRepayment>> = HashMap::new();
        for r in liabilities::peer_loan_repayments_of_accounts(&mut *conn, &peer_loan_ids).await? {
            peer_repayments.entry(r.account_id).or_default().push(r);
        }
        Ok(Self {
            holdings,
            debts,
            peer_terms,
            peer_repayments,
        })
    }
}

/// Values a `Loan` account in its native currency first, then converts once to EUR.
/// A `Debt` without dates has no schedule, and its remaining balance is the whole borrowed
/// amount; the balance the user typed is the better figure.
async fn loan_valuation(
    prices: &dyn PriceRead,
    account: &Account,
    debt: Option<&Debt>,
    today: NaiveDate,
) -> Valuation {
    let mut valuation = Valuation::of_balance(prices, account, today).await;
    if let Some(debt) = debt.filter(|d| loans::has_schedule(d)) {
        let remaining = loans::compute_remaining_balance(debt, today);
        valuation.live_eur = prices
            .to_eur(
                Some(remaining),
                &account.currency,
                account.ticker.as_deref(),
                today,
            )
            .await;
    }
    valuation
}

/// Collects the read-path price needs across a preloaded [`ValuationBatch`] and warms `prices`
/// in one batched pass before per-account valuation loops run.
///
/// Unlike [`PriceNeeds::of`] (which is for SQLite write transactions and eagerly warms Yahoo
/// fallback tickers alongside ISINs), this mirrors [`quotes_for`]: it skips
/// `is_never_market_priced` accounts and only requests ISINs for ISIN-carrying non-crypto lines.
pub fn read_needs_for_batch(accounts: &[Account], batch: &ValuationBatch) -> PriceNeeds {
    let mut needs = PriceNeeds::default();
    for account in accounts {
        match account.account_type {
            AccountType::Loan => {
                if let Some(ticker) = account.ticker.as_deref().filter(|t| !java_is_blank(t)) {
                    needs.ticker(ticker);
                } else {
                    needs.currency(&account.currency);
                }
                continue;
            }
            AccountType::PeerLoan => {
                if !batch.peer_terms.contains_key(&account.id) {
                    if let Some(ticker) = account.ticker.as_deref().filter(|t| !java_is_blank(t)) {
                        needs.ticker(ticker);
                    } else {
                        needs.currency(&account.currency);
                    }
                }
                continue;
            }
            _ => {}
        }

        let lines = batch
            .holdings
            .get(&account.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if lines.is_empty() {
            if account.provider_invested_eur.is_some()
                && account.is_synced_insurer_contract_with_cost_basis()
            {
                continue;
            }
            if let Some(ticker) = account.ticker.as_deref().filter(|t| !java_is_blank(t)) {
                needs.ticker(ticker);
            } else {
                needs.currency(&account.currency);
            }
            continue;
        }

        if !providers::is_insurer_contract(account) {
            needs.currency(&account.currency);
        }
        if providers::is_never_market_priced(account) {
            continue;
        }
        let crypto = account.uses_crypto_prices();
        for h in lines {
            match (crypto, h.isin.as_deref()) {
                (false, Some(isin)) => {
                    needs.isin(Some(isin));
                }
                (true, _) => {
                    needs.crypto_ticker(&h.ticker);
                }
                (false, None) => {
                    needs.ticker(&h.ticker);
                }
            }
        }
    }
    needs
}

/// Warms `prices` for every account in `batch` in one concurrent pass so subsequent
/// [`valuation_from_batch`] calls hit memory caches instead of issuing serial provider requests.
pub async fn prefetch_batch(
    prices: &dyn PriceRead,
    accounts: &[Account],
    batch: &ValuationBatch,
    today: NaiveDate,
) {
    let needs = read_needs_for_batch(accounts, batch);
    if !needs.is_empty() {
        prices.prefetch(&needs, today).await;
    }
}

/// Values one account from preloaded [`ValuationBatch`] data without touching the database.
pub async fn valuation_from_batch(
    prices: &dyn PriceRead,
    account: &Account,
    batch: &ValuationBatch,
    today: NaiveDate,
) -> Valuation {
    match account.account_type {
        AccountType::Loan => {
            return loan_valuation(prices, account, batch.debts.get(&account.id), today).await;
        }
        AccountType::PeerLoan => {
            let remaining = batch.peer_terms.get(&account.id).map(|terms| {
                let repayments = batch
                    .peer_repayments
                    .get(&account.id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                peer_loans::principal_remaining(terms, repayments)
            });
            return match remaining {
                Some(remaining) => Valuation::plain(remaining, remaining),
                None => Valuation::of_balance(prices, account, today).await,
            };
        }
        _ => {}
    }

    let lines = batch
        .holdings
        .get(&account.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    valuation_with_holdings(prices, account, lines, today).await
}

/// AccountService.valuation.
pub async fn valuation(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<Valuation> {
    match account.account_type {
        AccountType::Loan => {
            let debt = liabilities::debt_of_account(&mut *conn, account.id).await?;
            return Ok(loan_valuation(prices, account, debt.as_ref(), today).await);
        }
        AccountType::PeerLoan => {
            let remaining =
                match liabilities::peer_loan_terms_of_account(&mut *conn, account.id).await? {
                    Some(terms) => {
                        let repayments =
                            liabilities::peer_loan_repayments_of_account(&mut *conn, account.id)
                                .await?;
                        Some(peer_loans::principal_remaining(&terms, &repayments))
                    }
                    None => None,
                };
            // Invested equals live so the receivable contributes nothing to the P&L series.
            return Ok(match remaining {
                Some(remaining) => Valuation::plain(remaining, remaining),
                None => Valuation::of_balance(prices, account, today).await,
            });
        }
        _ => {}
    }

    let holdings = holdings::find_by_account(&mut *conn, account.id).await?;
    Ok(valuation_with_holdings(prices, account, &holdings, today).await)
}

async fn valuation_with_holdings(
    prices: &dyn PriceRead,
    account: &Account,
    holdings: &[AccountHolding],
    today: NaiveDate,
) -> Valuation {
    if holdings.is_empty() {
        // A CORUM Life, Yomoni or Linxea contract keeps its own cost basis without lines too; both
        // figures are the EUR amounts the insurer reported, so an edited account currency must not
        // convert one.
        if let Some(invested) = account.provider_invested_eur
            && account.is_synced_insurer_contract_with_cost_basis()
        {
            return Valuation::plain(account.current_balance, invested);
        }
        // Cash costs what it is worth, in the same currency on both sides.
        return Valuation::of_balance(prices, account, today).await;
    }

    let quotes = quotes_for(prices, account, holdings, today).await;
    valuation_with_quotes(prices, account, holdings, &quotes, today).await
}

/// Computes an account's valuation from already-fetched quotes for its non-empty `holdings`,
/// avoiding a second `quotes_for` pass when callers also value each individual line.
pub(crate) async fn valuation_with_quotes(
    prices: &dyn PriceRead,
    account: &Account,
    holdings: &[AccountHolding],
    quotes: &HashMap<String, Quote>,
    today: NaiveDate,
) -> Valuation {
    debug_assert!(!holdings.is_empty());
    // If a price used in the last import disappeared, show that import in full.
    // No new valuation was possible, so neither the daily job nor a cost edit may
    // persist a partial sum (e.g. only the euros left in the wallet).
    if uses_saved_import(account, holdings, quotes, today) {
        return Valuation {
            live_eur: account.current_balance,
            invested_eur: holdings
                .iter()
                .filter(|h| h.current_price.is_some())
                .map(cost_basis_of)
                .sum(),
            all_priced: false,
            any_priced: false,
            any_stale: true,
        };
    }
    let currency = account.currency.as_str();
    let mut value = value_holdings(account, holdings, quotes);
    if value.any_cost_basis_unknown {
        // The PER purchase basis is not reported: pair its current valuation with itself.
        let insurer = providers::is_insurer_contract(account);
        let mut baseline = if insurer {
            value.valuation.live_eur
        } else {
            account.current_balance
        };
        if !insurer && !currency.eq_ignore_ascii_case("EUR") {
            // The baseline is in EUR, while an import may store the balance in its own
            // currency; with no rate, the live value stands in.
            baseline = match prices.fx_rate_eur(&currency.to_uppercase()).await {
                Some(rate) => baseline * rate,
                None => value.valuation.live_eur,
            };
        }
        value.valuation.invested_eur = baseline;
    }
    value.valuation
}

struct HoldingsValue {
    valuation: Valuation,
    any_cost_basis_unknown: bool,
}

/// The per-line pass of valuation, with the provider-valued overrides; pure.
fn value_holdings(
    account: &Account,
    holdings: &[AccountHolding],
    quotes: &std::collections::HashMap<String, Quote>,
) -> HoldingsValue {
    let cash_balance = account.cash_balance.unwrap_or(Decimal::ZERO);
    let mut live = cash_balance;
    let mut invested = cash_balance;
    // Cost basis over every holding, priced or not: only the provider-valued override uses it,
    // because that override replaces the value with a total covering every holding too.
    let mut invested_over_all = cash_balance;
    // The provider's own line values over every holding: tells how much of its total is cash.
    let mut provider_valued_holdings = Decimal::ZERO;
    let mut all_provider_valued = true;
    let mut all_priced = true;
    let mut any_priced = false;
    let mut any_stale = false;
    let mut any_cost_basis_unknown = false;
    // How far the quotes have moved the held lines the provider valued, from that value.
    let mut quoted_move = Decimal::ZERO;
    let insurer = providers::is_insurer_contract(account);

    for h in holdings {
        let (lookup_key, quote) = quote_for(account, h, quotes);
        // A line with an ISIN or a ticker had a price to look up; it is not "no identifier".
        let has_lookup_key = lookup_key.is_some();

        invested_over_all += cost_basis_of(h);
        match h.provider_value_eur {
            Some(v) => provider_valued_holdings += v,
            None => all_provider_valued = false,
        }

        let usable_quote = quote
            .filter(|q| !insurer || q.price > Decimal::ZERO)
            .filter(|q| {
                !provider_overrules_quote(account, h.quantity, q.price, h.provider_value_eur)
            });
        let usable_provider_value = h
            .provider_value_eur
            .filter(|v| !insurer || *v > Decimal::ZERO);
        if insurer
            && usable_quote.is_none()
            && (quote.is_some()
                || (h.provider_value_eur.is_some() && usable_provider_value.is_none()))
        {
            any_stale = true;
        }
        if let Some(q) = usable_quote {
            any_priced = true;
            if !q.live {
                any_stale = true;
            }
            live += h.quantity * q.price;
            // A line of quantity 0 the provider still values is held all the same (plan syncs
            // keep one only while it has a value): no quote moves it. Nor one the provider
            // values at nothing (a suspended share): a quote would add what the bank says it
            // is not worth.
            if let Some(v) = h.provider_value_eur
                && !h.quantity.is_zero()
                && !v.is_zero()
            {
                quoted_move += h.quantity * q.price - v;
            }
        } else if has_lookup_key && let Some(v) = usable_provider_value {
            // Unpriceable at any age, or its quote overruled by the provider (another listing's
            // price, #683), but the connector reported the line's own EUR value: the lookup
            // failed (so not all priced) yet the line is valued, cost basis included.
            all_priced = false;
            live += v;
            any_priced = true;
            if insurer {
                any_stale = true;
            }
        } else if let Some(key) = lookup_key {
            all_priced = false;
            if !h.quantity.is_zero() {
                tracing::warn!(
                    "No EUR price for holding {} (account {}) -- excluding it from both the live balance \
                     and the cost basis",
                    key,
                    account.id
                );
            }
            continue;
        } else if let Some(v) = usable_provider_value {
            // No ticker to price, but a reported line value: valued, and no lookup failed.
            live += v;
            any_priced = true;
            if insurer {
                any_stale = true;
            }
        } else {
            all_priced = false;
            continue;
        }

        let cost_basis = provider_cost_basis_eur(h).or(h.average_buy_in.map(|b| b * h.quantity));
        match cost_basis {
            Some(c) => invested += c,
            None => any_cost_basis_unknown = true,
        }
    }

    // A provider that values the account and states the contract's own cost basis (CORUM Life)
    // is taken at its word on both sides.
    if let Some(provider_invested) = account.provider_invested_eur
        && providers::is_provider_valued(account)
    {
        return HoldingsValue {
            valuation: Valuation {
                live_eur: account.current_balance,
                invested_eur: provider_invested,
                all_priced,
                any_priced: true,
                any_stale,
            },
            any_cost_basis_unknown: false,
        };
    }

    // A provider's authoritative EUR total beats a partial one (cash plus whatever resolved),
    // moved by the quotes of the lines it valued: with no quote, it is the total to the cent
    // (rounding gap and a typed statement included); with some, it follows the market between
    // syncs instead of freezing at the last one. A manual account's imported line values are not
    // refreshed with the position, so its total stays. A fully quoted account follows its quotes.
    // The cost side then covers every position too.
    if !all_priced && providers::is_provider_valued(account) {
        if account.cash_balance.is_none() && all_provider_valued && !any_cost_basis_unknown {
            // The total folds in an idle cash pocket; with every line provider-valued, the
            // residual is that cash, so it goes on the cost side too and cancels out (#106).
            let cash_pocket = account.current_balance - provider_valued_holdings;
            if cash_pocket > Decimal::ZERO {
                invested_over_all += cash_pocket;
            }
        }
        live = if account.is_manual {
            account.current_balance
        } else {
            account.current_balance + quoted_move
        };
        invested = invested_over_all;
        any_priced = true;
    }

    HoldingsValue {
        valuation: Valuation {
            live_eur: live,
            invested_eur: invested,
            all_priced,
            any_priced,
            any_stale,
        },
        any_cost_basis_unknown,
    }
}

/// The computed figures of a single holding row, shared by the holdings API and the account
/// workbook export so both apply the exact same quote, insurer and provider-override rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValuedHolding {
    pub current_price: Option<Decimal>,
    pub quote_currency: Option<String>,
    pub current_value_eur: Option<Decimal>,
    pub cost_basis_eur: Option<Decimal>,
    pub pnl_eur: Option<Decimal>,
    pub pnl_percent: Option<Decimal>,
    pub price_updated_at: Option<DateTime<Utc>>,
    pub price_as_of: Option<NaiveDate>,
    pub price_stale: bool,
}

/// Decide once per wallet so an expired price doesn't mix two valuation dates
/// across its balance, holdings, product breakdown and export.
fn uses_saved_import<'h>(
    account: &Account,
    holdings: impl IntoIterator<Item = &'h AccountHolding>,
    quotes: &HashMap<String, Quote>,
    today: NaiveDate,
) -> bool {
    account.is_synced_bitvavo()
        && holdings.into_iter().any(|h| {
            h.current_price.is_some()
                && !quotes.contains_key(&h.ticker)
                && recent_exchange_quote(account, h, today).is_none()
        })
}

/// An undated registry price saved on a holding is useful for display only.
/// Never manufacture a quote or a date that a snapshot writer could reuse.
pub(crate) struct DisplayPrices<'a> {
    account: &'a Account,
    quotes: Option<&'a HashMap<String, Quote>>,
}

impl<'a> DisplayPrices<'a> {
    pub(crate) fn new<'h>(
        account: &'a Account,
        holdings: impl IntoIterator<Item = &'h AccountHolding>,
        quotes: &'a HashMap<String, Quote>,
        today: NaiveDate,
    ) -> Self {
        let saved = uses_saved_import(account, holdings, quotes, today);
        Self {
            account,
            quotes: (!saved).then_some(quotes),
        }
    }

    pub(crate) fn holding(&self, h: &AccountHolding) -> ValuedHolding {
        if let Some(quotes) = self.quotes {
            return value_holding(self.account, h, quotes);
        }
        let v = position_valuation(
            self.account.id,
            h.quantity,
            h.current_price,
            h.average_buy_in,
        );
        ValuedHolding {
            current_price: h.current_price,
            quote_currency: h.quote_currency.clone(),
            current_value_eur: v.value,
            cost_basis_eur: v.cost_basis,
            pnl_eur: v.pnl,
            pnl_percent: v.pnl_percent,
            price_updated_at: h.last_synced_at,
            price_as_of: h.provider_price_date,
            price_stale: h.current_price.is_some(),
        }
    }

    pub(crate) fn position(
        &self,
        key: &str,
        holding: Option<&AccountHolding>,
    ) -> (Option<Decimal>, Option<NaiveDate>, bool) {
        if let Some(q) = self.quotes.and_then(|m| m.get(key)) {
            return (Some(q.price), Some(q.as_of), !q.live);
        }
        if self.account.is_synced_bitvavo()
            && let Some(h) = holding
        {
            return (
                h.current_price,
                h.provider_price_date,
                h.current_price.is_some(),
            );
        }
        (None, None, false)
    }
}

/// Values one holding line against `quotes`, matching `AccountService.toHoldingResponse`.
pub fn value_holding(
    account: &Account,
    holding: &AccountHolding,
    quotes: &HashMap<String, Quote>,
) -> ValuedHolding {
    let mut current_price = holding.current_price;
    let quantity = holding.quantity;
    let mut quote_currency = holding.quote_currency.clone();
    let mut current_price_eur = None;
    let mut price_updated_at = None;
    let mut price_as_of = None;
    let mut price_stale = false;

    let insurer = providers::is_insurer_contract(account);
    let has_provider_value = holding.provider_value_eur.is_some();
    let provider_value = holding
        .provider_value_eur
        .filter(|v| !(insurer && *v <= Decimal::ZERO));
    let (lookup_key, quote) = quote_for(account, holding, quotes);
    if lookup_key.is_some() {
        let usable = quote.filter(|q| !insurer || q.price > Decimal::ZERO);
        let overruled = usable.is_some_and(|q| {
            provider_overrules_quote(account, quantity, q.price, holding.provider_value_eur)
        });
        if overruled {
            // The line falls back to the provider value below. Unlike a missing quote it is
            // flagged stale and dated by the provider: the figure shown is the bank's last
            // valuation, not a market price.
            price_as_of = holding.provider_price_date;
            price_stale = true;
        } else if let Some(q) = usable {
            current_price_eur = Some(q.price);
            if insurer || account.is_synced_bitvavo() {
                current_price = Some(q.price);
                quote_currency = Some("EUR".to_owned());
            }
            price_as_of = Some(q.as_of);
            price_stale = !q.live;
        } else if insurer && (quote.is_some() || has_provider_value) {
            price_stale = true;
        }
        price_updated_at = holding.last_synced_at;
    } else if insurer && has_provider_value {
        price_stale = true;
    }

    if insurer
        && current_price_eur.is_none()
        && let Some(value) = provider_value
    {
        // The bank's line valuation is the fallback; the unit price stays aligned with it.
        current_price = (!quantity.is_zero()).then(|| divide(value, quantity, 8, HALF_UP));
        quote_currency = Some("EUR".to_owned());
        price_as_of = holding.provider_price_date;
        price_stale = true;
    }

    let average_buy_in = holding.average_buy_in;
    let cost_basis_eur = provider_value
        .and_then(|_| provider_cost_basis_eur(holding))
        .or(average_buy_in.map(|b| jmul(b, quantity)));
    let current_value_eur = current_price_eur
        .map(|p| jmul(p, quantity))
        .or(provider_value);
    let pnl_eur = match (current_value_eur, cost_basis_eur) {
        (Some(value), Some(cost)) => Some(value - cost),
        _ => holding.provider_pnl_eur,
    };
    // abs(): a short's cost basis is negative, and the percentage keeps the P&L's own sign.
    let pnl_percent = match (pnl_eur, cost_basis_eur) {
        // A cost next to nothing gives a percentage no Decimal holds: it is left unknown.
        (Some(pnl), Some(cost)) if !cost.is_zero() => pnl
            .checked_div(cost.abs())
            .map(|ratio| set_scale(ratio, 4, HALF_UP))
            .filter(|ratio| ratio.checked_mul(Decimal::ONE_HUNDRED).is_some())
            .map(|ratio| jmul(ratio, Decimal::ONE_HUNDRED)),
        _ => None,
    };

    ValuedHolding {
        current_price,
        quote_currency,
        current_value_eur,
        cost_basis_eur,
        pnl_eur,
        pnl_percent,
        price_updated_at,
        price_as_of,
        price_stale,
    }
}

/// Whether a synced provider-valued account's own figure for this line overrules `price_eur`.
/// OpenFIGI can resolve an ISIN to a listing Yahoo quotes at another instrument's price
/// (LU1829219390 to MULYF, 376 EUR for a 4.41 EUR ETF, #683); the bank values the position it
/// holds, so a quote it contradicts is dropped and the line keeps the provider value, as it does
/// with no quote. Manual accounts (such as Finary imports carrying a bank name and a frozen
/// `provider_value_eur`) stay outside the guard and keep their live quote.
pub fn provider_overrules_quote(
    account: &Account,
    quantity: Decimal,
    price_eur: Decimal,
    provider_value_eur: Option<Decimal>,
) -> bool {
    !account.is_manual
        && providers::is_provider_valued(account)
        && quote_contradicts_provider_value(quantity, price_eur, provider_value_eur)
}

/// `quantity x price_eur` more than [`PROVIDER_VALUE_TOLERANCE`] times off the provider value,
/// either way, or overflowing `Decimal`. Magnitudes are compared, so a short line judges like a
/// long one.
pub fn quote_contradicts_provider_value(
    quantity: Decimal,
    price_eur: Decimal,
    provider_value_eur: Option<Decimal>,
) -> bool {
    let Some(provider_value) = provider_value_eur else {
        return false;
    };
    let provider = provider_value.abs();
    if provider.is_zero() {
        return false;
    }
    let Some(quoted) = quantity.checked_mul(price_eur) else {
        return true;
    };
    let quoted = quoted.abs();
    if quoted.is_zero() {
        return false;
    }
    let beyond = |a: Decimal, b: Decimal| {
        b.checked_mul(PROVIDER_VALUE_TOLERANCE)
            .is_some_and(|m| a > m)
    };
    beyond(quoted, provider) || beyond(provider, quoted)
}

pub(crate) struct PositionValuation {
    pub value: Option<Decimal>,
    pub cost_basis: Option<Decimal>,
    pub pnl: Option<Decimal>,
    pub pnl_percent: Option<Decimal>,
}

pub(crate) fn position_valuation(
    account_id: i64,
    quantity: Decimal,
    price: Option<Decimal>,
    average_buy_in: Option<Decimal>,
) -> PositionValuation {
    let checked = |result: Option<Decimal>, field| {
        if result.is_none() {
            tracing::warn!(account_id, field, "Exchange position valuation overflow");
        }
        result
    };
    let value = price.and_then(|p| checked(p.checked_mul(quantity), "current value"));
    let cost_basis = average_buy_in.and_then(|a| checked(a.checked_mul(quantity), "cost basis"));
    let pnl = value
        .zip(cost_basis)
        .and_then(|(v, c)| checked(v.checked_sub(c), "profit and loss"));
    let pnl_percent = pnl
        .zip(cost_basis)
        .filter(|(_, c)| !c.is_zero())
        .and_then(|(p, c)| {
            // The absolute cost basis keeps the sign of the P&L itself.
            let result = p
                .checked_div(c.abs())
                .and_then(|ratio| set_scale(ratio, 4, HALF_UP).checked_mul(Decimal::ONE_HUNDRED));
            checked(result, "profit and loss percentage")
        });
    PositionValuation {
        value,
        cost_basis,
        pnl,
        pnl_percent,
    }
}
/// A holding's EUR cost basis: the provider's figure, else averageBuyIn x quantity, else zero.
pub fn cost_basis_of(holding: &AccountHolding) -> Decimal {
    provider_cost_basis_eur(holding)
        .or(holding.average_buy_in.map(|b| b * holding.quantity))
        .unwrap_or(Decimal::ZERO)
}

/// The provider's cost basis of a line: its value minus its unrealized P&L, when it reports both.
pub fn provider_cost_basis_eur(holding: &AccountHolding) -> Option<Decimal> {
    Some(holding.provider_value_eur? - holding.provider_pnl_eur?)
}

/// The holdings' non-blank tickers, upper-cased and deduplicated.
pub fn tickers_of(holdings: &[AccountHolding]) -> BTreeSet<String> {
    holdings
        .iter()
        .filter(|h| !java_is_blank(&h.ticker))
        .map(|h| h.ticker.to_uppercase())
        .collect()
}

/// The primary key a line's quote is read under in [`quotes_for`]: its ISIN when it has one,
/// else its upper-cased ticker. None for a line with neither. A crypto account keeps its tickers.
pub fn price_key(account: &Account, holding: &AccountHolding) -> Option<String> {
    if !account.uses_crypto_prices()
        && let Some(isin) = &holding.isin
    {
        return Some(isin.clone());
    }
    (!java_is_blank(&holding.ticker)).then(|| holding.ticker.to_uppercase())
}

/// The line as imported, for display only. A registry price saved on a Bitvavo
/// holding has no provider date and must never qualify as a new fallback quote.
pub(crate) fn saved_value_eur(account: &Account, holding: &AccountHolding) -> Option<Decimal> {
    match holding.provider_value_eur {
        None if account.is_synced_bitvavo() => holding.quantity.checked_mul(holding.current_price?),
        value => value,
    }
}

/// A synced exchange price stays local to the holding. Never put it in the ticker-wide cache.
fn exchange_quote(account: &Account, holding: &AccountHolding) -> Option<Quote> {
    if !account.is_synced_bitvavo() {
        return None;
    }
    Some(Quote {
        price: holding.current_price?,
        as_of: holding.provider_price_date?,
        live: false,
    })
}

/// A stale price can stay visible on a line long after it stops qualifying for a new snapshot.
pub(crate) fn recent_exchange_quote(
    account: &Account,
    holding: &AccountHolding,
    today: NaiveDate,
) -> Option<Quote> {
    let oldest = today
        .checked_sub_days(chrono::Days::new(MAX_FALLBACK_AGE_DAYS))
        .unwrap_or(today);
    exchange_quote(account, holding)
        .filter(|q| q.price > Decimal::ZERO && (oldest..=today).contains(&q.as_of))
}

/// Resolves a holding's quote from `quotes`, returning `(key_used, quote)`. A line with an ISIN
/// on a non-crypto account is read under its ISIN only: its ticker is never a price source
/// (#706), so a miss leaves it to the bank's value, else unpriced.
fn quote_for(
    account: &Account,
    holding: &AccountHolding,
    quotes: &HashMap<String, Quote>,
) -> (Option<String>, Option<Quote>) {
    let key = price_key(account, holding);
    let quote = key
        .as_ref()
        .and_then(|k| quotes.get(k))
        .copied()
        .or_else(|| exchange_quote(account, holding));
    (key, quote)
}

/// Quotes for the account's holdings: a line with an ISIN on a non-crypto account is priced by
/// its ISIN, never by its ticker (#706). Lines without an ISIN, and every line of a CRYPTO
/// account, are priced by ticker; a CRYPTO account is resolved crypto-only so an unmapped coin is
/// never valued at a listed equity's price.
pub async fn quotes_for(
    prices: &dyn PriceRead,
    account: &Account,
    holdings: &[AccountHolding],
    today: NaiveDate,
) -> std::collections::HashMap<String, Quote> {
    if providers::is_never_market_priced(account) {
        return Default::default();
    }
    let crypto = account.uses_crypto_prices();
    let mut tickers = BTreeSet::new();
    let mut isins = BTreeSet::new();
    for h in holdings {
        match (crypto, &h.isin) {
            (false, Some(isin)) => isins.insert(isin.clone()),
            _ if !java_is_blank(&h.ticker) => tickers.insert(h.ticker.to_uppercase()),
            _ => false,
        };
    }
    let isin_quotes = if isins.is_empty() {
        Default::default()
    } else {
        prices.isin_quotes(&isins, today).await
    };
    let mut quotes = if tickers.is_empty() {
        Default::default()
    } else {
        prices.quotes(&tickers, crypto, today).await
    };
    quotes.extend(isin_quotes);
    quotes
}

/// What valuing the account and rebuilding its manual ledger read, as the database has them
/// now: the rate of its currency and of each currency its rows were entered in, its own ticker
/// and the quotes of its holdings. For PriceRead::prefetch, before a write on it opens.
pub async fn needs_of(conn: &mut DbHandle<'_>, account: &Account) -> sqlx::Result<PriceNeeds> {
    let holdings = holdings::find_by_account(&mut *conn, account.id).await?;
    let mut needs = PriceNeeds::of(account, &holdings);
    for currency in transactions::native_currencies(&mut *conn, account.id).await? {
        needs.currency(&currency);
    }
    Ok(needs)
}

/// needs_of for the member's account with this external id, nothing when there is none yet.
/// A sync values the account as stored: with a currency or a ticker the member may have
/// edited, and with holdings it may leave alone. It announces that together with what its
/// payload brings.
pub async fn needs_of_external(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    external_id: &str,
) -> sqlx::Result<PriceNeeds> {
    match accounts::find_by_external_id_and_member(&mut *conn, external_id, member_id).await? {
        Some(account) => needs_of(conn, &account).await,
        None => Ok(PriceNeeds::default()),
    }
}

/// The rate of the currency and the quote of the own ticker of each synced account of the
/// member, as stored. A connector that finds its accounts by itself (the bank connectors built on
/// SyncTemplate) announces these with what its payload brings: the member may have edited either
/// on a synced account.
pub async fn account_needs_of_member(
    conn: &mut DbHandle<'_>,
    member_id: i64,
) -> sqlx::Result<PriceNeeds> {
    let stored: Vec<(String, Option<String>)> = crate::db::query_as(
        "SELECT DISTINCT a.currency, a.ticker FROM account a \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.external_account_id IS NOT NULL",
    )
    .bind(member_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut needs = PriceNeeds::default();
    for (currency, ticker) in &stored {
        needs.currency(currency);
        if let Some(ticker) = ticker {
            needs.ticker(ticker);
        }
    }
    Ok(needs)
}

/// The rates rebuilding one manual ledger can read: the account's currency and those of the
/// rows already entered on it. For PriceRead::prefetch, before an import that rebuilds it; add
/// the currencies of the new rows.
pub async fn currency_needs_of_account(
    conn: &mut DbHandle<'_>,
    account: &Account,
) -> sqlx::Result<PriceNeeds> {
    let currencies: Vec<String> = crate::db::query_scalar(
        "SELECT DISTINCT native_currency FROM \"transaction\" \
         WHERE account_id = $1 AND native_currency IS NOT NULL",
    )
    .bind(account.id)
    .fetch_all(&mut *conn)
    .await?;
    let mut needs = PriceNeeds::default();
    needs.currency(&account.currency);
    for currency in &currencies {
        needs.currency(currency);
    }
    Ok(needs)
}

/// The rates rebuilding the manual ledgers of a member can read: the currencies of their
/// accounts and of the rows entered on them. For PriceRead::prefetch, before an import that
/// rebuilds whichever of them it writes into.
pub async fn currency_needs_of_member(
    conn: &mut DbHandle<'_>,
    member_id: i64,
) -> sqlx::Result<PriceNeeds> {
    let currencies: Vec<String> = crate::db::query_scalar(
        "SELECT DISTINCT a.currency FROM account a WHERE a.member_id = $1 \
         UNION SELECT DISTINCT t.native_currency FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND t.native_currency IS NOT NULL",
    )
    .bind(member_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut needs = PriceNeeds::default();
    for currency in &currencies {
        needs.currency(currency);
    }
    Ok(needs)
}

/// AccountService.liveBalanceEur.
pub async fn live_balance_eur(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<Decimal> {
    Ok(valuation(conn, prices, account, today).await?.live_eur)
}

/// The live balance with the liability sign: a LOAN is negative, for net-worth sums.
pub async fn signed_live_balance_eur(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<Decimal> {
    let value = live_balance_eur(conn, prices, account, today).await?;
    Ok(if account.account_type == AccountType::Loan {
        -value
    } else {
        value
    })
}

/// What a balance cost, from its lines alone: a source that just stored them awaits no price inside
/// its transaction. Cash costs what it is worth, and so does the whole when a line does not say what
/// was paid.
pub async fn cost_from_lines(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    balance_eur: Decimal,
) -> sqlx::Result<Decimal> {
    let lines = holdings::find_by_account(conn, account_id).await?;
    let paid = |h: &AccountHolding| {
        provider_cost_basis_eur(h).or(h.average_buy_in.map(|price| price * h.quantity))
    };
    let cost: Option<Decimal> = lines.iter().map(paid).sum();
    let worth: Option<Decimal> = lines.iter().map(|h| h.provider_value_eur).sum();
    let cash = worth.map_or(Decimal::ZERO, |v| (balance_eur - v).max(Decimal::ZERO));
    Ok(cost.map_or(balance_eur, |cost| cost + cash))
}

/// AccountService.calculateInvestedAmount.
pub async fn invested_amount(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<Decimal> {
    Ok(valuation(conn, prices, account, today).await?.invested_eur)
}

/// Where a snapshot write gets its prices, date and instant.
pub struct SnapshotContext<'a> {
    pub prices: &'a dyn PriceRead,
    pub today: NaiveDate,
    pub now: DateTime<Utc>,
}

/// AccountService.upsertSnapshot(account, balance, date): the invested amount is the account's
/// current cost basis.
pub async fn upsert_snapshot(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    account: &Account,
    balance_eur: Decimal,
    date: NaiveDate,
) -> sqlx::Result<BalanceSnapshot> {
    let invested = invested_amount(&mut *conn, ctx.prices, account, ctx.today).await?;
    snapshots::upsert(conn, account.id, balance_eur, invested, date, ctx.now).await
}

/// Warms the prices [`refresh_today_point`] reads, before the transaction it runs in opens.
pub async fn prefetch_for(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<()> {
    let needs = needs_of(conn, account).await?;
    prices.prefetch(&needs, today).await;
    Ok(())
}

/// Brings today's DERIVED point, written before the account's value changed, to what the daily job
/// would record now; it would stay on the curve as a one-day spike. A day without a point is left
/// to that job, a MANUAL one to the member. Without a EUR rate the point stays too: `to_eur` would
/// put an unconverted amount over a converted one.
pub async fn refresh_today_point(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<()> {
    let ticker = account.ticker.as_deref();
    let rate = prices.to_eur_if_known(Decimal::ONE, &account.currency, ticker, today);
    if rate.await.is_none() {
        return Ok(());
    }
    let v = valuation(&mut *conn, prices, account, today).await?;
    if !v.any_priced {
        return Ok(());
    }
    // Loan terms that never repay can grow past the column: the form still saves, the point stays.
    if !fits_ledger_amount(v.live_eur) || !fits_ledger_amount(v.invested_eur) {
        tracing::warn!(
            "Account {} is worth more than a balance can hold -- today's point is left as it was",
            account.id
        );
        return Ok(());
    }
    snapshots::update_derived_amounts(conn, account.id, today, v.live_eur, v.invested_eur).await
}

/// Whether an account's cost basis is the balance it holds, so a balance the member enters on
/// any day is also its invested amount: an account without lines.
fn invests_its_balance(has_lines: bool) -> bool {
    !has_lines
}

/// The invested amount of a balance the member enters, or `None` for today's cost basis
/// ([`upsert_snapshot`]). Today's cost basis would claim, on a past day, a gain or a loss that
/// day never had; and on a manual ledger, whose balance is computed after the write, it is the
/// balance before this one even today.
/// - An account that [`invests_its_balance`] invests the balance entered, even over a point
///   already there: entering the same balance again repairs a point stored with today's basis.
/// - One with lines, or a synced insurer contract that reports its cost basis, on a past day keeps
///   the invested amount of the point already there that day while it is known: an invested
///   amount equal to its balance means "unknown, no gain claimed" (a real cost basis equal to the
///   balance to the cent reads the same, so the gain stays 0, never wrong). Without one, it keeps
///   the amount its neighbours share: when the points just before and just after, both written
///   by a sync or the daily job, know the same amount, nothing was paid in or out between them.
///   A day a history rebuild drew after the fact serves as neither: it leaves the cash out.
///   Otherwise it invests the balance entered and claims no gain: an older point's amount would
///   miss the deposits made since, and today's cost basis the purchases made after that day. So
///   does one with a line without a cost basis, whose stored amounts are stand-ins. Today, it
///   keeps today's cost basis.
/// - A loan and a peer loan keep their own (the history counts neither's gain).
///
/// Known limits: lines are those held today, so an account that has sold them all invests the
/// balance entered over a known amount; the balance is converted at today's rate while a kept
/// amount was converted at its day's; a point written before this rule with today's cost basis
/// reads as known and stays; and a manual ledger holding lines still takes today's cost basis
/// for today's entry, computed before its balance is.
async fn statement_invested(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    zone: Tz,
    account: &Account,
    balance_eur: Decimal,
    date: NaiveDate,
) -> sqlx::Result<Option<Decimal>> {
    if matches!(
        account.account_type,
        AccountType::Loan | AccountType::PeerLoan
    ) {
        return Ok(None);
    }
    let insurer_basis = account.provider_invested_eur.is_some()
        && account.is_synced_insurer_contract_with_cost_basis();
    let lines = holdings::find_by_account(&mut *conn, account.id).await?;
    if !insurer_basis && invests_its_balance(!lines.is_empty()) {
        return Ok(Some(balance_eur));
    }
    if date >= ctx.today {
        return Ok(None);
    }
    // A line without a cost basis makes every stored invested amount a stand-in (the balance of
    // the day it was written), not a cost: keeping one would claim the correction as a gain. An
    // insurer's reported amount is a cost whatever its lines carry.
    let basis_unknown = !insurer_basis
        && lines
            .iter()
            .any(|h| provider_cost_basis_eur(h).is_none() && h.average_buy_in.is_none());
    if basis_unknown {
        return Ok(Some(balance_eur));
    }
    let rows = snapshots::find_by_account(&mut *conn, account.id).await?;
    let known = |s: &BalanceSnapshot| {
        ((s.invested_amount - s.balance).abs() >= Decimal::new(1, 2)).then_some(s.invested_amount)
    };
    // A day a history rebuild drew after the fact leaves the cash out of its value and its invested
    // amount (IBKR aside), while the balance entered counts it: keeping that amount would claim the
    // cash as a gain.
    // The past days of a pushed account are written after the fact too, but stated by its source.
    let pushed = super::providers::is_pushed(account);
    let drawn = |s: &BalanceSnapshot| !pushed && reconstruct::is_drawn(s, zone);
    let at = rows.partition_point(|s| s.date < date);
    let same_day = rows.get(at).filter(|s| s.date == date);
    let after = rows.get(at + usize::from(same_day.is_some()));
    // Only points a sync or the daily job wrote on their day: statements typed in one sitting
    // before this rule all share that day's cost basis, which says nothing about what was paid in
    // between them.
    let written = |s: &&BalanceSnapshot| s.source != SnapshotSource::Manual && !drawn(s);
    let shared = || {
        let before = known(rows.get(at.checked_sub(1)?).filter(written)?)?;
        (known(after.filter(written)?)? == before).then_some(before)
    };
    let kept = same_day
        .filter(|s| !drawn(s))
        .and_then(known)
        .or_else(shared);
    Ok(Some(kept.unwrap_or(balance_eur)))
}

/// [`upsert_snapshot_from_native`] for a balance a sync read, or one typed on an account that keeps
/// no statement (a property, a securities account). Without a EUR rate no point is stored: the
/// amount would stand unconverted on the curve, and no history rebuild would agree with it, so the
/// past would never be drawn. The next sync, or the daily job, writes the point.
pub async fn upsert_synced_snapshot(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    account: &Account,
    native_balance: Decimal,
    date: NaiveDate,
) -> sqlx::Result<()> {
    let ticker = account.ticker.as_deref();
    let eur = ctx
        .prices
        .to_eur_if_known(native_balance, &account.currency, ticker, ctx.today)
        .await;
    match eur {
        Some(eur) => {
            store_from_native(conn, ctx, account, native_balance, eur, date, None).await?;
        }
        None => tracing::warn!(
            "No EUR rate for account {} -- its balance is saved, without a point on its history",
            account.id
        ),
    }
    Ok(())
}

/// AccountService.upsertSnapshotFromNative: converts a balance in the account's currency to EUR
/// (at today's rate, even back-dated) before storing it; a MANUAL row keeps its native figure
/// and entry instant current.
pub async fn upsert_snapshot_from_native(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    account: &Account,
    native_balance: Decimal,
    date: NaiveDate,
) -> sqlx::Result<BalanceSnapshot> {
    write_from_native(conn, ctx, account, native_balance, date, None).await
}

/// [`upsert_snapshot_from_native`] for a balance the member entered, stored with
/// [`statement_invested`].
/// `zone` tells the days a history rebuild drew after the fact.
pub async fn upsert_statement_from_native(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    zone: Tz,
    account: &Account,
    native_balance: Decimal,
    date: NaiveDate,
) -> sqlx::Result<BalanceSnapshot> {
    write_from_native(conn, ctx, account, native_balance, date, Some(zone)).await
}

async fn write_from_native(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    account: &Account,
    native_balance: Decimal,
    date: NaiveDate,
    statement_zone: Option<Tz>,
) -> sqlx::Result<BalanceSnapshot> {
    let eur = ctx
        .prices
        .to_eur(
            Some(native_balance),
            &account.currency,
            account.ticker.as_deref(),
            ctx.today,
        )
        .await;
    store_from_native(
        conn,
        ctx,
        account,
        native_balance,
        eur,
        date,
        statement_zone,
    )
    .await
}

async fn store_from_native(
    conn: &mut DbHandle<'_>,
    ctx: &SnapshotContext<'_>,
    account: &Account,
    native_balance: Decimal,
    eur: Decimal,
    date: NaiveDate,
    statement_zone: Option<Tz>,
) -> sqlx::Result<BalanceSnapshot> {
    let invested = match statement_zone {
        Some(zone) => statement_invested(&mut *conn, ctx, zone, account, eur, date).await?,
        None => None,
    };
    let snapshot = match invested {
        Some(invested) => {
            snapshots::upsert(&mut *conn, account.id, eur, invested, date, ctx.now).await?
        }
        None => upsert_snapshot(&mut *conn, ctx, account, eur, date).await?,
    };
    if snapshot.source == SnapshotSource::Manual {
        return snapshots::set_native_balance(conn, snapshot.id, native_balance, ctx.now).await;
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().expect("decimal literal")
    }

    #[test]
    fn quote_contradicts_provider_value_only_beyond_a_factor_of_two() {
        let qty = d("80");
        let bank = Some(d("353.08"));
        assert!(quote_contradicts_provider_value(qty, d("376.28"), bank));
        assert!(quote_contradicts_provider_value(qty, d("2.20"), bank));
        assert!(!quote_contradicts_provider_value(qty, d("8.82"), bank));
        assert!(!quote_contradicts_provider_value(qty, d("2.21"), bank));
        // Exactly twice the bank value is still the market's.
        assert!(!quote_contradicts_provider_value(
            Decimal::ONE,
            d("200"),
            Some(d("100"))
        ));
        // A short line compares magnitudes.
        assert!(quote_contradicts_provider_value(
            d("-80"),
            d("376.28"),
            Some(d("-353.08"))
        ));
        // Nothing to compare against: the quote stands.
        assert!(!quote_contradicts_provider_value(qty, d("376.28"), None));
        assert!(!quote_contradicts_provider_value(
            qty,
            d("376.28"),
            Some(Decimal::ZERO)
        ));
        assert!(!quote_contradicts_provider_value(
            Decimal::ZERO,
            d("376.28"),
            bank
        ));
    }

    #[test]
    fn quote_contradicts_provider_value_treats_overflow_as_contradiction() {
        assert!(quote_contradicts_provider_value(
            Decimal::MAX,
            d("2"),
            Some(d("353.08"))
        ));
        assert!(quote_contradicts_provider_value(
            d("-1000000000000000"),
            d("1000000000000000"),
            Some(d("-353.08"))
        ));
        // Still no contradiction when there is no non-zero provider value to compare against.
        assert!(!quote_contradicts_provider_value(
            Decimal::MAX,
            d("2"),
            None
        ));
        assert!(!quote_contradicts_provider_value(
            Decimal::MAX,
            d("2"),
            Some(Decimal::ZERO)
        ));
        // Equal extreme values do not contradict each other.
        assert!(!quote_contradicts_provider_value(
            Decimal::ONE,
            Decimal::MAX,
            Some(Decimal::MAX)
        ));
    }

    #[tokio::test]
    async fn read_needs_and_prefetch_batch_mirror_read_path_quotes_for() {
        use std::sync::Mutex;

        struct RecordingPrices {
            currencies: Mutex<Vec<String>>,
            tickers: Mutex<Vec<(BTreeSet<String>, bool)>>,
            isins: Mutex<Vec<BTreeSet<String>>>,
        }

        #[async_trait::async_trait]
        impl PriceRead for RecordingPrices {
            async fn quotes(
                &self,
                tickers: &BTreeSet<String>,
                crypto_only: bool,
                _today: NaiveDate,
            ) -> HashMap<String, Quote> {
                self.tickers
                    .lock()
                    .unwrap()
                    .push((tickers.clone(), crypto_only));
                HashMap::new()
            }

            async fn isin_quotes(
                &self,
                isins: &BTreeSet<String>,
                _today: NaiveDate,
            ) -> HashMap<String, Quote> {
                self.isins.lock().unwrap().push(isins.clone());
                HashMap::new()
            }

            async fn fx_rate_eur(&self, currency: &str) -> Option<Decimal> {
                self.currencies.lock().unwrap().push(currency.to_owned());
                None
            }
        }

        let now = DateTime::<Utc>::UNIX_EPOCH;
        let mk_account = |id, account_type, provider: Option<&str>, currency: &str| Account {
            id,
            member_id: 1,
            name: format!("acct-{id}"),
            account_type,
            provider: provider.map(str::to_owned),
            currency: currency.to_owned(),
            current_balance: Decimal::from(100),
            cash_balance: None,
            last_synced_at: None,
            payment_due_amount: None,
            payment_due_date: None,
            card_nature: None,
            reward_points: None,
            external_account_id: None,
            is_manual: false,
            color: "#000".into(),
            iban: None,
            ticker: None,
            logo_url: None,
            logo_key: None,
            institution_name: None,
            institution_domain: None,
            requisition_id: None,
            opened_at: None,
            provider_invested_eur: None,
            provider_paid_in_eur: None,
            scheduled_payment_eur: None,
            scheduled_payment_cadence: None,
            deleted_at: None,
            parent_account_id: None,
            hidden: false,
            tracked_isin: None,
            created_at: now,
            updated_at: now,
        };
        let mk_holding = |id, account_id, ticker: &str, isin: Option<&str>| AccountHolding {
            id,
            account_id,
            ticker: ticker.to_owned(),
            name: None,
            quantity: Decimal::ONE,
            average_buy_in: None,
            current_price: None,
            quote_currency: None,
            provider_value_eur: None,
            provider_price_date: None,
            provider_pnl_eur: None,
            last_synced_at: None,
            provider_wealth_tier: None,
            isin: isin.map(str::to_owned),
            created_at: now,
            updated_at: now,
        };

        let pea = mk_account(1, AccountType::Pea, Some("BoursoBank"), "EUR");
        let crypto = mk_account(2, AccountType::Crypto, Some("Binance"), "EUR");
        let natixis = mk_account(
            3,
            AccountType::EmployeeSavings,
            Some(providers::NATIXIS),
            "EUR",
        );
        let usd_cash = mk_account(4, AccountType::Checking, None, "USD");

        let mut batch = ValuationBatch::default();
        batch.holdings.insert(
            1,
            vec![
                mk_holding(10, 1, "CW8.PA", Some("LU1681043599")),
                mk_holding(11, 1, "AIR.PA", None),
            ],
        );
        batch
            .holdings
            .insert(2, vec![mk_holding(12, 2, "BTC", None)]);
        batch.holdings.insert(
            3,
            vec![mk_holding(13, 3, "AMUNDI_FUND", Some("FR0000000001"))],
        );

        let prices = RecordingPrices {
            currencies: Mutex::new(Vec::new()),
            tickers: Mutex::new(Vec::new()),
            isins: Mutex::new(Vec::new()),
        };
        let today = NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
        prefetch_batch(&prices, &[pea, crypto, natixis, usd_cash], &batch, today).await;

        assert_eq!(*prices.currencies.lock().unwrap(), vec!["USD"]);
        // ISIN-carrying PEA line warms ONLY the ISIN (no Yahoo CW8.PA); Amundi is skipped completely.
        assert_eq!(
            *prices.isins.lock().unwrap(),
            vec![BTreeSet::from(["LU1681043599".to_owned()])]
        );
        let ticker_calls = prices.tickers.lock().unwrap().clone();
        assert!(ticker_calls.contains(&(BTreeSet::from(["AIR.PA".to_owned()]), false)));
        assert!(ticker_calls.contains(&(BTreeSet::from(["BTC".to_owned()]), true)));
        assert!(
            !ticker_calls
                .iter()
                .any(|(set, _)| set.contains("CW8.PA") || set.contains("AMUNDI_FUND"))
        );
    }
}
