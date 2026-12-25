//! Real estate summary and valuation history (RealEstateController), address search
//! (GeocodingController), and property valuation / adjustments (PropertyValuationService).

pub mod valuation;

use std::collections::HashMap;

use crate::db::DbHandle;
use axum::extract::State as AxumState;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::AppState;
use crate::auth::Auth;
use crate::clock::AppClock;
use crate::config::Config;
use crate::db::DbFromRow;
use crate::error::AppResult;
use crate::http::json::Path;
use crate::http::rate_limit::policies;
use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::model::{Account, AccountType, Debt};
use crate::ledger::prices::PriceRead;
use crate::ledger::{access, liabilities, loans, valuation as ledger_valuation};
use crate::market::geocoding;
use crate::routes::Routes;
use crate::wealth::params::{self, Query};

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/real-estate/summary", summary)
        .get("/api/real-estate/{accountId}/valuations", valuations)
        .get("/api/geocode", geocode);
}

pub struct State {}

impl State {
    pub fn new(_config: &Config, _http: &reqwest::Client, _clock: &AppClock) -> Self {
        Self {}
    }
}

fn scale(value: Decimal) -> Decimal {
    set_scale(value, 2, HALF_UP)
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedLoan {
    pub account_id: i64,
    pub name: String,
    pub lender_name: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub outstanding_balance: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub share_percent: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub monthly_payment: Option<Decimal>,
    pub end_date: Option<NaiveDate>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyLine {
    pub account_id: i64,
    pub name: String,
    pub color: String,
    pub property_type: Option<String>,
    pub category: Option<String>,
    pub city: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub share_percent: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub gross_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub outstanding_debt: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub net_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub cost_basis: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub unrealized_gain: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub surface_area: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub rental_income: Decimal,
    pub valuation_mode: String,
    pub last_valued_at: Option<NaiveDate>,
    pub last_confidence: Option<String>,
    pub loans: Vec<LinkedLoan>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperLine {
    pub account_id: i64,
    pub name: String,
    pub color: String,
    pub management_company: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub share_count: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub share_percent: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub withdrawal_price_eur: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub subscription_price_eur: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub gross_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub outstanding_debt: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub net_value: Decimal,
    pub valuation_status: Option<String>,
    pub loans: Vec<LinkedLoan>,
}

/// RealEstateSummaryResponse.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RealEstateSummaryResponse {
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub gross_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub outstanding_debt: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub net_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub cost_basis: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub unrealized_gain: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub unrealized_gain_percent: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub loan_to_value: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub monthly_rental_income: Decimal,
    pub properties: Vec<PropertyLine>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub paper_gross: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub paper_debt: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub paper_net: Decimal,
    pub paper: Vec<PaperLine>,
}

#[derive(DbFromRow)]
struct Metadata {
    account_id: i64,
    purchase_price: Option<Decimal>,
    agency_fees: Option<Decimal>,
    notary_fees: Option<Decimal>,
    works_cost: Option<Decimal>,
    property_type: Option<String>,
    category: Option<String>,
    city: Option<String>,
    surface_area: Option<Decimal>,
    rental_income: Option<Decimal>,
    valuation_mode: Option<String>,
    valued_at: Option<NaiveDate>,
    confidence: Option<String>,
}

impl Metadata {
    /// RealEstateMetadata.costBasis: price plus agency and notary fees and works.
    fn cost_basis(&self) -> Decimal {
        [
            self.purchase_price,
            self.agency_fees,
            self.notary_fees,
            self.works_cost,
        ]
        .into_iter()
        .flatten()
        .sum()
    }
}

#[derive(DbFromRow)]
struct ScpiPosition {
    account_id: i64,
    management_company: Option<String>,
    share_count: Decimal,
    withdrawal_price_eur: Option<Decimal>,
    subscription_price_eur: Option<Decimal>,
    valuation_status: String,
}

#[derive(Default)]
struct PropertyDetails {
    positions: HashMap<i64, ScpiPosition>,
    metadata: HashMap<i64, Metadata>,
    debts: HashMap<i64, Vec<Debt>>,
}

impl PropertyDetails {
    async fn load(
        conn: &mut DbHandle<'_>,
        properties: &[Account],
        readable: &[Account],
    ) -> sqlx::Result<Self> {
        let mut details = Self::default();
        if properties.is_empty() {
            return Ok(details);
        }
        let ids_for = |kind| {
            properties
                .iter()
                .filter(|a| a.account_type == kind)
                .map(|a| a.id)
                .collect::<Vec<_>>()
        };
        let paper = ids_for(AccountType::Scpi);
        if !paper.is_empty() {
            for row in crate::db::query_as::<ScpiPosition>(
                "SELECT s.account_id, s.management_company, s.share_count, s.withdrawal_price_eur, \
                 s.subscription_price_eur, s.valuation_status FROM scpi_position s \
                 JOIN account a ON a.id = s.account_id AND a.member_id = s.member_id WHERE s.account_id = ANY($1)",
            ).bind(&paper).fetch_all(&mut *conn).await? {
                details.positions.insert(row.account_id, row);
            }
        }
        let direct = ids_for(AccountType::RealEstate);
        if !direct.is_empty() {
            // Start from account so a valuation without metadata (and vice versa)
            // survives. One round trip also covers a portfolio with just one home.
            for row in crate::db::query_as::<Metadata>(
                "SELECT a.id AS account_id, m.purchase_price, m.agency_fees, m.notary_fees, \
                 m.works_cost, m.property_type, m.category, m.city, m.surface_area, m.rental_income, \
                 m.valuation_mode, v.valued_at, v.confidence FROM account a \
                 LEFT JOIN real_estate_metadata m ON m.account_id = a.id \
                 LEFT JOIN property_valuation v ON v.id = (SELECT p.id FROM property_valuation p \
                 WHERE p.account_id = a.id ORDER BY p.valued_at DESC LIMIT 1) WHERE a.id = ANY($1)",
            ).bind(&direct).fetch_all(&mut *conn).await? {
                details.metadata.insert(row.account_id, row);
            }
        }
        // Ownership and visibility apply independently to the property and its loans.
        let ids: Vec<_> = readable.iter().map(|a| a.id).collect();
        for debt in liabilities::debts_of_accounts(&mut *conn, &ids).await? {
            if let Some(id) = debt.linked_account_id {
                details.debts.entry(id).or_default().push(debt);
            }
        }
        Ok(details)
    }
}

/// Weight each visible property and linked loan by the member's own share.
pub async fn summarize(
    state: &AppState,
    member_id: i64,
    include_hidden: bool,
) -> AppResult<RealEstateSummaryResponse> {
    let mut conn = state.db.pool_handle();
    let mut readable = access::readable_accounts(&mut conn, member_id).await?;
    if !include_hidden {
        readable.retain(|a| !a.hidden);
    }
    let shares = access::shares_for(&mut conn, &readable, member_id).await?;
    let today = state.clock.today();
    let prices = &*state.ledger.prices;

    let (mut gross_total, mut debt_total, mut cost_total, mut rent_total) =
        (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    let (mut paper_gross, mut paper_debt) = (Decimal::ZERO, Decimal::ZERO);
    let mut properties = Vec::new();
    let mut paper = Vec::new();

    let eligible: Vec<_> = readable
        .iter()
        .filter(|a| {
            matches!(a.account_type, AccountType::RealEstate | AccountType::Scpi)
                && shares.get(&a.id).is_some_and(|s| *s > Decimal::ZERO)
        })
        .cloned()
        .collect();
    let batch = ledger_valuation::ValuationBatch::load(&mut conn, &eligible).await?;
    let mut details = PropertyDetails::load(&mut conn, &eligible, &readable).await?;
    let by_id: HashMap<i64, &Account> = readable.iter().map(|a| (a.id, a)).collect();
    let mut needs = ledger_valuation::read_needs_for_batch(&eligible, &batch);
    for account in &eligible {
        needs.currency(&account.currency);
        for debt in details.debts.get(&account.id).into_iter().flatten() {
            if let Some(loan) = by_id.get(&debt.account_id) {
                needs.currency(&loan.currency);
            }
        }
    }
    prices.prefetch(&needs, today).await;
    for account in &eligible {
        let share = shares[&account.id];
        let value = ledger_valuation::valuation_from_batch(prices, account, &batch, today).await;
        let gross = access::weigh(value.live_eur, share);
        let debts = details
            .debts
            .get(&account.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let (debt, loans) = loans_for(prices, debts, &by_id, &shares, today).await;
        if account.account_type == AccountType::Scpi {
            let position = details.positions.remove(&account.id);
            paper.push(PaperLine {
                account_id: account.id,
                name: account.name.clone(),
                color: account.color.clone(),
                management_company: position.as_ref().and_then(|p| p.management_company.clone()),
                share_count: position.as_ref().map(|p| p.share_count),
                share_percent: share,
                withdrawal_price_eur: position.as_ref().and_then(|p| p.withdrawal_price_eur),
                subscription_price_eur: position.as_ref().and_then(|p| p.subscription_price_eur),
                gross_value: scale(gross),
                outstanding_debt: scale(debt),
                net_value: scale(gross - debt),
                valuation_status: position.map(|p| p.valuation_status),
                loans,
            });
            paper_gross += gross;
            paper_debt += debt;
            continue;
        }
        let metadata = details.metadata.remove(&account.id);
        let cost_basis = match metadata.as_ref().filter(|m| m.valuation_mode.is_some()) {
            Some(m) => {
                let raw = m.cost_basis();
                let eur = prices
                    .to_eur(Some(raw), &account.currency, None, today)
                    .await;
                access::weigh(eur, share)
            }
            None => Decimal::ZERO,
        };
        let rent = match metadata.as_ref().and_then(|m| m.rental_income) {
            Some(r) => {
                let eur = prices.to_eur(Some(r), &account.currency, None, today).await;
                access::weigh(eur, share)
            }
            None => Decimal::ZERO,
        };
        properties.push(PropertyLine {
            account_id: account.id,
            name: account.name.clone(),
            color: account.color.clone(),
            property_type: metadata.as_ref().and_then(|m| m.property_type.clone()),
            category: metadata.as_ref().and_then(|m| m.category.clone()),
            city: metadata.as_ref().and_then(|m| m.city.clone()),
            share_percent: share,
            gross_value: scale(gross),
            outstanding_debt: scale(debt),
            net_value: scale(gross - debt),
            cost_basis: scale(cost_basis),
            unrealized_gain: scale(gross - cost_basis),
            surface_area: metadata.as_ref().and_then(|m| m.surface_area),
            rental_income: scale(rent),
            valuation_mode: metadata
                .as_ref()
                .and_then(|m| m.valuation_mode.clone())
                .unwrap_or_else(|| "ESTIMATED".to_owned()),
            last_valued_at: metadata.as_ref().and_then(|m| m.valued_at),
            last_confidence: metadata.and_then(|m| m.confidence),
            loans,
        });
        gross_total += gross;
        debt_total += debt;
        cost_total += cost_basis;
        rent_total += rent;
    }

    let gain = gross_total - cost_total;
    let hundred = Decimal::ONE_HUNDRED;
    Ok(RealEstateSummaryResponse {
        gross_value: scale(gross_total),
        outstanding_debt: scale(debt_total),
        net_value: scale(gross_total - debt_total),
        cost_basis: scale(cost_total),
        unrealized_gain: scale(gain),
        unrealized_gain_percent: (cost_total > Decimal::ZERO)
            .then(|| divide(gain * hundred, cost_total, 2, HALF_UP)),
        loan_to_value: (gross_total > Decimal::ZERO)
            .then(|| divide(debt_total * hundred, gross_total, 2, HALF_UP)),
        monthly_rental_income: scale(rent_total),
        properties,
        paper_gross: scale(paper_gross),
        paper_debt: scale(paper_debt),
        paper_net: scale(paper_gross - paper_debt),
        paper,
    })
}

/// The loans financing the property, each at the member's share of the loan account, converted
/// into EUR so mixed-currency mortgages match the property's EUR valuation.
async fn loans_for(
    prices: &dyn PriceRead,
    debts: &[Debt],
    loan_accounts: &HashMap<i64, &Account>,
    loan_shares: &HashMap<i64, Decimal>,
    today: NaiveDate,
) -> (Decimal, Vec<LinkedLoan>) {
    let mut total = Decimal::ZERO;
    let mut lines = Vec::new();
    for debt in debts {
        let Some(loan) = loan_accounts.get(&debt.account_id) else {
            continue;
        };
        let share = loan_shares.get(&loan.id).copied().unwrap_or_default();
        if share <= Decimal::ZERO {
            continue;
        }
        let remaining = if loans::has_schedule(debt) {
            loans::compute_remaining_balance(debt, today)
        } else {
            loan.current_balance
        };
        let remaining_eur = prices
            .to_eur(Some(remaining), &loan.currency, None, today)
            .await;
        let outstanding = access::weigh(remaining_eur, share);
        total += outstanding;
        let monthly_payment = match debt.monthly_payment {
            Some(m) => {
                let m_eur = prices.to_eur(Some(m), &loan.currency, None, today).await;
                Some(scale(access::weigh(m_eur, share)))
            }
            None => None,
        };
        lines.push(LinkedLoan {
            account_id: loan.id,
            name: loan.name.clone(),
            lender_name: debt.lender_name.clone(),
            outstanding_balance: scale(outstanding),
            share_percent: share,
            monthly_payment,
            end_date: debt.end_date,
        });
    }
    (total, lines)
}

async fn summary(
    AxumState(state): AxumState<AppState>,
    auth: Auth,
) -> AppResult<axum::Json<RealEstateSummaryResponse>> {
    summarize(&state, auth.member_id, true)
        .await
        .map(axum::Json)
}

/// RealEstateController.ValuationHistoryEntry.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, DbFromRow)]
#[serde(rename_all = "camelCase")]
pub struct ValuationHistoryEntry {
    pub valued_at: NaiveDate,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub estimated_value: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub low_value: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub high_value: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub price_per_sqm: Option<Decimal>,
    pub provider: String,
    pub confidence: Option<String>,
    pub sample_size: Option<i32>,
    pub source_year: Option<i16>,
}

/// PropertyValuationService.history: the readable property's valuations, newest first.
pub async fn valuations(
    AxumState(state): AxumState<AppState>,
    auth: Auth,
    Path(account_id): Path<i64>,
) -> AppResult<axum::Json<Vec<ValuationHistoryEntry>>> {
    let mut conn = state.db.pool_handle();
    access::require_readable(&mut conn, account_id, auth.member_id).await?;
    let rows = crate::db::query_as::<ValuationHistoryEntry>(
        "SELECT valued_at, estimated_value, low_value, high_value, price_per_sqm, provider, confidence, \
         sample_size, source_year FROM property_valuation WHERE account_id = $1 ORDER BY valued_at DESC",
    )
    .bind(account_id)
    .fetch_all(&mut conn)
    .await?;
    Ok(axum::Json(rows))
}

/// GeocodingController.GeocodeSuggestion.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeocodeSuggestion {
    pub label: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub score: Option<Decimal>,
    pub postcode: Option<String>,
    pub city: Option<String>,
    pub insee_code: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub latitude: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub longitude: Option<Decimal>,
}

/// Address suggestions; a query under three characters is answered empty without a call, and
/// each member may ask 60 times a minute (then a bare 429).
async fn geocode(
    AxumState(state): AxumState<AppState>,
    auth: Auth,
    query: Query,
) -> AppResult<Response> {
    let q = params::required(&query, "q")?;
    let limit: Option<i64> = params::optional(&query, "limit")?;
    if q.trim().chars().count() < 3 {
        return Ok(axum::Json(Vec::<GeocodeSuggestion>::new()).into_response());
    }
    if !state
        .limits
        .try_consume(&policies::GEOCODE, &auth.user.member_id.to_string())
    {
        tracing::warn!("geocode.rate_limited memberId={}", auth.user.member_id);
        return Ok(StatusCode::TOO_MANY_REQUESTS.into_response());
    }
    let results = geocoding::autocomplete(
        &state.http,
        &state.config.geocoding_api_url,
        q.trim(),
        limit.unwrap_or(5),
    )
    .await;
    let suggestions: Vec<GeocodeSuggestion> = results
        .into_iter()
        .map(|r| GeocodeSuggestion {
            label: r.label,
            score: r.score,
            postcode: r.postcode,
            city: r.city,
            insee_code: r.insee_code,
            latitude: r.latitude,
            longitude: r.longitude,
        })
        .collect();
    Ok(axum::Json(suggestions).into_response())
}
