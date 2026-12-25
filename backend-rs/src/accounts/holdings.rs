//! The holdings read model (AccountService.getHoldings / toHoldingResponse) and the two edits
//! a member makes on a line: its quantity and buy-in, or its removal.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use crate::db::DbHandle;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::query::Params;
use super::scale::column;
use crate::AppState;
use crate::accounts::instrument_logo::{self, LogoUrls};
use crate::accounts::price_alias;
use crate::auth::Auth;
use crate::db::{self, DbExec};
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Json, Path, Validate};
use crate::ledger::decimal::HALF_UP;
use crate::ledger::model::{
    Account, AccountHolding, AccountType, HOLDING_COLUMNS, HoldingDraft, WealthTier,
};
use crate::ledger::prices::{PriceRead, Quote};
use crate::ledger::sync_values::java_is_blank;
use crate::ledger::{accounts, holdings, providers, valuation};
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/accounts/holdings", list_batch)
        .get("/api/accounts/{id}/holdings", list)
        .put("/api/accounts/{id}/holdings/{ticker}", update)
        .delete("/api/accounts/{id}/holdings/{ticker}", remove);
}

/// HoldingResponse.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingResponse {
    pub ticker: String,
    /// The line's ISIN on a non-crypto account: its price history is recorded under it (#702).
    pub isin: Option<String>,
    pub name: Option<String>,
    pub logo_url: Option<String>,
    pub logo_url_dark: Option<String>,
    #[serde(with = "crate::accounts::jdecimal")]
    pub quantity: Decimal,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub average_buy_in: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_price: Option<Decimal>,
    pub quote_currency: Option<String>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_value_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub cost_basis_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_percent: Option<Decimal>,
    pub price_updated_at: Option<DateTime<Utc>>,
    pub price_as_of: Option<NaiveDate>,
    pub price_stale: bool,
    pub provider_wealth_tier: Option<WealthTier>,
}

/// HoldingRequest.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingRequest {
    quantity: Option<Decimal>,
    average_buy_in: Option<Decimal>,
}

impl Validate for HoldingRequest {
    fn validate(&self, errors: &mut Errors) {
        errors.not_null("quantity", self.quantity.as_ref());
        if let (Some(quantity), Some(buy_in)) = (self.quantity, self.average_buy_in)
            && quantity.checked_mul(buy_in).is_none()
        {
            let message = errors.default_message(
                "numeric value out of bounds",
                "valeur numérique hors limites",
            );
            errors.add("averageBuyIn", message);
        }
    }
}

/// The valued lines of an account the caller has already authorised for reading.
pub async fn holdings_of(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &dyn crate::accounts::positions::CryptoLogoRead,
    account: &Account,
    today: NaiveDate,
) -> sqlx::Result<Vec<HoldingResponse>> {
    let lines = by_price_desc(&mut *conn, account.id).await?;
    let quotes = valuation::quotes_for(prices, account, &lines, today).await;
    let logos = logos_for(&mut *conn, crypto_logos, account, &lines).await?;
    Ok(lines
        .iter()
        .map(|h| to_response(account, h, &quotes, &logos))
        .collect())
}

/// getHoldings: the lines of an account the member owns (a co-owner gets the 404, as in Java).
pub async fn owned_holdings(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &dyn crate::accounts::positions::CryptoLogoRead,
    account_id: i64,
    member_id: i64,
    today: NaiveDate,
) -> AppResult<Vec<HoldingResponse>> {
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    Ok(holdings_of(conn, prices, crypto_logos, &account, today).await?)
}

/// Batched `owned_holdings` across several accounts owned by `member_id`.
/// Returns 404 if any requested account does not exist, is soft-deleted, or is not owned by
/// `member_id` (same owner-only rule as `GET /api/accounts/{id}/holdings`).
pub async fn owned_holdings_batch(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &dyn crate::accounts::positions::CryptoLogoRead,
    account_ids: &[i64],
    member_id: i64,
    today: NaiveDate,
) -> AppResult<HashMap<i64, Vec<HoldingResponse>>> {
    let requested: BTreeSet<i64> = account_ids.iter().copied().collect();
    if requested.is_empty() {
        return Ok(HashMap::new());
    }
    let unique_ids: Vec<i64> = requested.iter().copied().collect();
    let accounts_list =
        accounts::find_by_ids_and_member(&mut *conn, &unique_ids, member_id).await?;
    if accounts_list.len() != requested.len() {
        return Err(accounts::account_not_found());
    }

    let lines_by_account = by_price_desc_for_accounts(&mut *conn, &unique_ids).await?;

    let mut non_crypto_isins = BTreeSet::new();
    let mut non_crypto_tickers = BTreeSet::new();
    let mut crypto_tickers = BTreeSet::new();
    let mut non_crypto_logo_tickers = BTreeSet::new();
    let mut crypto_logo_tickers = BTreeSet::new();

    for account in &accounts_list {
        let Some(lines) = lines_by_account.get(&account.id) else {
            continue;
        };
        let is_crypto = account.account_type == AccountType::Crypto;
        if is_crypto {
            crypto_logo_tickers.extend(valuation::tickers_of(lines));
        } else {
            non_crypto_logo_tickers.extend(valuation::tickers_of(lines));
        }
        if providers::is_never_market_priced(account) {
            continue;
        }
        for h in lines {
            match (is_crypto, &h.isin) {
                (false, Some(isin)) => {
                    non_crypto_isins.insert(isin.clone());
                }
                (true, _) if !java_is_blank(&h.ticker) => {
                    crypto_tickers.insert(h.ticker.to_uppercase());
                }
                (false, None) if !java_is_blank(&h.ticker) => {
                    non_crypto_tickers.insert(h.ticker.to_uppercase());
                }
                _ => {}
            }
        }
    }

    let non_crypto_logos = if non_crypto_logo_tickers.is_empty() {
        HashMap::new()
    } else {
        let followed = price_alias::aliases_of(&mut *conn, member_id).await?;
        instrument_logo::stored_urls_following(&mut *conn, &non_crypto_logo_tickers, &followed)
            .await?
    };

    // A line with an ISIN on a non-crypto account is priced by its ISIN only, never by its
    // ticker (#706): mirrors `valuation::quotes_for`.
    let (isin_quotes, mut non_crypto_quotes, crypto_quotes, crypto_logos_raw) = tokio::join!(
        async {
            if non_crypto_isins.is_empty() {
                HashMap::new()
            } else {
                prices.isin_quotes(&non_crypto_isins, today).await
            }
        },
        async {
            if non_crypto_tickers.is_empty() {
                HashMap::new()
            } else {
                prices.quotes(&non_crypto_tickers, false, today).await
            }
        },
        async {
            if crypto_tickers.is_empty() {
                HashMap::new()
            } else {
                prices.quotes(&crypto_tickers, true, today).await
            }
        },
        async {
            if crypto_logo_tickers.is_empty() {
                HashMap::new()
            } else {
                crypto_logos.logo_urls(&crypto_logo_tickers).await
            }
        },
    );
    non_crypto_quotes.extend(isin_quotes);

    let crypto_logos_map: HashMap<String, LogoUrls> = crypto_logos_raw
        .into_iter()
        .map(|(ticker, url)| {
            (
                ticker,
                LogoUrls {
                    light: Some(url),
                    dark: None,
                },
            )
        })
        .collect();
    let empty_quotes = HashMap::new();

    let mut result = HashMap::with_capacity(accounts_list.len());
    for account in &accounts_list {
        let lines = lines_by_account
            .get(&account.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let quotes = if providers::is_never_market_priced(account) {
            &empty_quotes
        } else if account.account_type == AccountType::Crypto {
            &crypto_quotes
        } else {
            &non_crypto_quotes
        };
        let logos = if account.account_type == AccountType::Crypto {
            &crypto_logos_map
        } else {
            &non_crypto_logos
        };
        result.insert(
            account.id,
            lines
                .iter()
                .map(|h| to_response(account, h, quotes, logos))
                .collect(),
        );
    }
    Ok(result)
}

/// findByAccountIdOrderByCurrentPriceDesc as PostgreSQL answers it for Java:
/// `ORDER BY current_price DESC NULLS FIRST, ticker ASC`, sorted in Rust with exact `Decimal`
/// comparison so SQLite (which stores `NUMERIC` as canonical `TEXT`) produces identical ordering.
async fn by_price_desc(db: impl DbExec<'_>, account_id: i64) -> sqlx::Result<Vec<AccountHolding>> {
    let mut rows: Vec<AccountHolding> = db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE h.account_id = $1 \
         ORDER BY h.ticker"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await?;
    rows.iter_mut().for_each(fix_holding);
    sort_by_price_desc(&mut rows);
    Ok(rows)
}

async fn by_price_desc_for_accounts(
    db: impl DbExec<'_>,
    account_ids: &[i64],
) -> sqlx::Result<HashMap<i64, Vec<AccountHolding>>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut rows: Vec<AccountHolding> = db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE h.account_id = ANY($1) \
         ORDER BY h.account_id, h.ticker"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    rows.iter_mut().for_each(fix_holding);
    let mut grouped: HashMap<i64, Vec<AccountHolding>> = HashMap::new();
    for row in rows {
        grouped.entry(row.account_id).or_default().push(row);
    }
    for lines in grouped.values_mut() {
        sort_by_price_desc(lines);
    }
    Ok(grouped)
}

fn sort_by_price_desc(rows: &mut [AccountHolding]) {
    rows.sort_by(|a, b| match (a.current_price, b.current_price) {
        (None, None) => a.ticker.cmp(&b.ticker),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(pa), Some(pb)) => pb.cmp(&pa).then_with(|| a.ticker.cmp(&b.ticker)),
    });
}

fn fix_holding(h: &mut AccountHolding) {
    h.quantity = column(h.quantity, 8);
    for field in [
        &mut h.average_buy_in,
        &mut h.current_price,
        &mut h.provider_value_eur,
        &mut h.provider_pnl_eur,
    ] {
        *field = field.map(|v| column(v, 8));
    }
}

/// logosFor: a crypto account asks the crypto logo source, any other one reads the stored marks.
async fn logos_for(
    conn: &mut DbHandle<'_>,
    crypto_logos: &dyn crate::accounts::positions::CryptoLogoRead,
    account: &Account,
    lines: &[AccountHolding],
) -> sqlx::Result<HashMap<String, LogoUrls>> {
    let tickers: BTreeSet<String> = valuation::tickers_of(lines);
    if tickers.is_empty() {
        return Ok(HashMap::new());
    }
    if account.account_type != AccountType::Crypto {
        let followed = price_alias::aliases_of(&mut *conn, account.member_id).await?;
        return instrument_logo::stored_urls_following(conn, &tickers, &followed).await;
    }
    Ok(crypto_logos
        .logo_urls(&tickers)
        .await
        .into_iter()
        .map(|(ticker, url)| {
            (
                ticker,
                LogoUrls {
                    light: Some(url),
                    dark: None,
                },
            )
        })
        .collect())
}

/// toHoldingResponse.
fn to_response(
    account: &Account,
    holding: &AccountHolding,
    quotes: &HashMap<String, Quote>,
    logos: &HashMap<String, LogoUrls>,
) -> HoldingResponse {
    let valued = valuation::value_holding(account, holding, quotes);
    let logo = (!java_is_blank(&holding.ticker))
        .then(|| holding.ticker.to_uppercase())
        .and_then(|k| logos.get(&k));
    HoldingResponse {
        ticker: holding.ticker.clone(),
        isin: (account.account_type != AccountType::Crypto)
            .then(|| holding.isin.clone())
            .flatten(),
        name: holding.name.clone(),
        logo_url: logo.and_then(|l| l.light.clone()),
        logo_url_dark: logo.and_then(|l| l.dark.clone()),
        quantity: holding.quantity,
        average_buy_in: holding.average_buy_in,
        current_price: valued.current_price,
        quote_currency: valued.quote_currency,
        current_value_eur: valued.current_value_eur,
        cost_basis_eur: valued.cost_basis_eur,
        pnl_eur: valued.pnl_eur,
        pnl_percent: valued.pnl_percent,
        price_updated_at: valued.price_updated_at,
        price_as_of: valued.price_as_of,
        price_stale: valued.price_stale,
        provider_wealth_tier: holding.provider_wealth_tier,
    }
}

async fn list_batch(
    State(state): State<AppState>,
    auth: Auth,
    RawQuery(query): RawQuery,
) -> AppResult<axum::Json<HashMap<i64, Vec<HoldingResponse>>>> {
    let ids = Params::parse(query.as_deref()).required_longs("accountIds")?;
    let mut conn = state.db.pool_handle();
    let lines = owned_holdings_batch(
        &mut conn,
        &*state.ledger.prices,
        &*state.accounts.crypto_logos,
        &ids,
        auth.member_id,
        state.clock.today(),
    )
    .await?;
    Ok(axum::Json(lines))
}

async fn list(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<HoldingResponse>>> {
    let mut conn = state.db.pool_handle();
    let lines = owned_holdings(
        &mut conn,
        &*state.ledger.prices,
        &*state.accounts.crypto_logos,
        id,
        auth.member_id,
        state.clock.today(),
    )
    .await?;
    Ok(axum::Json(lines))
}

fn manual_groupama_key(account: &Account, ticker: &str) -> Option<String> {
    if !account.is_manual || !providers::is_groupama_plan(account) {
        return None;
    }
    let key = ticker.trim().to_ascii_uppercase();
    providers::is_groupama_fund_code(&key).then_some(key)
}

/// Match only within the locked plan. An exact key wins even if older entries
/// differ only in casing or spaces. A non-exact match must be unambiguous.
pub(crate) async fn ticker_for_upsert<'e>(
    db: impl DbExec<'e>,
    account: &Account,
    ticker: String,
) -> AppResult<String> {
    let Some(key) = manual_groupama_key(account, &ticker) else {
        return Ok(ticker);
    };
    let lines = holdings::find_by_account(db, account.id).await?;
    if lines.iter().any(|line| line.ticker == ticker) {
        return Ok(ticker);
    }
    let mut matches = lines
        .into_iter()
        .map(|line| line.ticker)
        .filter(|stored| stored.trim().eq_ignore_ascii_case(&key));
    let matched = matches.next();
    if matches.next().is_some() {
        return Err(AppError::BadRequest(
            "Use the exact Groupama fund key when several lines match".to_owned(),
        ));
    }
    Ok(matched.unwrap_or(key))
}

/// Zero is the import's marker for unknown units. A manual edit must not turn
/// a new or retained buy-in into a zero cost, even at the column's scale.
pub(crate) fn validate_fund_units(
    account: &Account,
    ticker: &str,
    quantity: Decimal,
) -> AppResult<()> {
    if manual_groupama_key(account, ticker).is_some()
        && quantity.round_dp_with_strategy(8, HALF_UP) <= Decimal::ZERO
    {
        return Err(AppError::BadRequest(
            "Groupama fund edits require a positive unit count".to_owned(),
        ));
    }
    Ok(())
}

/// A member's edit of a line invalidates the broker's value and P&L as a pair, except where the
/// provider's value is the line's only valuation (CORUM Life, an insurer contract, or a
/// never-market-priced account): the P&L is then recomputed from the edited cost basis.
pub(crate) fn invalidate_provider_valuation(account: &Account, draft: &mut HoldingDraft) {
    // A former Groupama plan has no public unit price. Entering the missing units
    // leaves its reported total and gain intact. A new buy-in replaces only the gain.
    if manual_groupama_key(account, &draft.ticker).is_some() && draft.provider_value_eur.is_some() {
        if draft.average_buy_in.is_some() {
            draft.provider_pnl_eur = None;
        }
        return;
    }
    if !account.is_synced_corum_life()
        && !account.is_synced_yomoni_life()
        && !providers::is_insurer_contract(account)
        && !providers::is_never_market_priced(account)
    {
        draft.provider_value_eur = None;
    }
    draft.provider_pnl_eur = None;
}

fn holding_not_found() -> AppError {
    AppError::NotFound("Holding not found".to_owned())
}

/// Groupama reports a total and sometimes a gain, without a unit count or price.
/// Editing units, changing their cost or deleting the fund would corrupt the invested amount.
pub(crate) async fn account_for_unit_edit<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> AppResult<Account> {
    let account = accounts::lock_or_throw(db, id, member_id).await?;
    if providers::is_synced_groupama(&account) {
        return Err(AppError::BadRequest(
            "Synced Groupama funds do not support unit edits".to_owned(),
        ));
    }
    Ok(account)
}

async fn update(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
    Json(request): Json<HoldingRequest>,
) -> AppResult<axum::Json<HoldingResponse>> {
    let mut tx = state.db.begin().await?;
    let account = account_for_unit_edit(&mut tx, id, auth.member_id).await?;
    let holding = holdings::find_by_account_and_ticker(&mut tx, id, &ticker)
        .await?
        .ok_or_else(holding_not_found)?;
    let mut draft = HoldingDraft::from(&holding);
    // A synced account owns its quantity: the chain or the exchange reports it.
    let quantity = request.quantity.filter(|_| account.is_manual);
    if let Some(q) = quantity {
        draft.quantity = q;
    }
    if let Some(buy_in) = request.average_buy_in {
        draft.average_buy_in = Some(buy_in);
    }
    validate_fund_units(&account, &draft.ticker, draft.quantity)?;
    invalidate_provider_valuation(&account, &mut draft);
    let mut saved = holdings::update(&mut tx, holding.id, &draft, state.clock.now()).await?;
    tx.commit().await?;
    fix_holding(&mut saved);
    // Java answers with the entity it set, so the request's scale, not the column's.
    if let Some(q) = quantity {
        saved.quantity = q;
    }
    if let Some(buy_in) = request.average_buy_in {
        saved.average_buy_in = Some(buy_in);
    }
    let lines = std::slice::from_ref(&saved);
    let today = state.clock.today();
    let quotes = valuation::quotes_for(&*state.ledger.prices, &account, lines, today).await;
    let mut conn = state.db.pool_handle();
    let logos = logos_for(&mut conn, &*state.accounts.crypto_logos, &account, lines).await?;
    Ok(axum::Json(to_response(&account, &saved, &quotes, &logos)))
}

async fn remove(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
) -> AppResult<StatusCode> {
    remove_holding(&state, id, auth.member_id, &ticker).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// HTTP and MCP must both keep the fund and its gain until a complete statement replaces it.
pub(crate) async fn remove_holding(
    state: &AppState,
    id: i64,
    member_id: i64,
    ticker: &str,
) -> AppResult<()> {
    let mut tx = state.db.begin().await?;
    account_for_unit_edit(&mut tx, id, member_id).await?;
    let holding = holdings::find_by_account_and_ticker(&mut tx, id, ticker)
        .await?
        .ok_or_else(holding_not_found)?;
    db::query("DELETE FROM account_holding WHERE id = $1")
        .bind(holding.id)
        .execute(&mut tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use rust_decimal::Decimal;

    use super::*;
    use crate::db::Db;
    use crate::db::sqlite::{SqliteDb, migrate};

    fn stub_holding(ticker: &str, price: Option<&str>) -> AccountHolding {
        let epoch = DateTime::from_timestamp(0, 0).unwrap();
        AccountHolding {
            id: 1,
            account_id: 1,
            ticker: ticker.to_owned(),
            name: None,
            quantity: Decimal::ONE,
            average_buy_in: None,
            current_price: price.map(|p| p.parse().unwrap()),
            quote_currency: None,
            provider_value_eur: None,
            provider_pnl_eur: None,
            provider_price_date: None,
            provider_wealth_tier: None,
            last_synced_at: None,
            isin: None,
            created_at: epoch,
            updated_at: epoch,
        }
    }

    #[test]
    fn sort_by_price_desc_matches_pg_nulls_first_and_exact_decimal() {
        let mut rows = vec![
            stub_holding("B_NINE", Some("9.5")),
            stub_holding("Z_NONE", None),
            stub_holding("A_NINE", Some("9.50")),
            stub_holding("HUNDRED", Some("100")),
            stub_holding("TWENTY", Some("20")),
            stub_holding("A_NONE", None),
        ];
        sort_by_price_desc(&mut rows);
        let tickers: Vec<&str> = rows.iter().map(|h| h.ticker.as_str()).collect();
        assert_eq!(
            tickers,
            vec!["A_NONE", "Z_NONE", "HUNDRED", "TWENTY", "A_NINE", "B_NINE"]
        );
    }

    #[tokio::test]
    async fn by_price_desc_on_sqlite_sorts_exact_decimal_with_nulls_first() {
        let sq = SqliteDb::open_in_memory().unwrap();
        sq.with_conn(|c| Ok(migrate::migrate(c).unwrap())).unwrap();
        let db = Db::from(sq);

        let member_id: i64 =
            db::query_scalar("INSERT INTO family_member (display_name) VALUES ($1) RETURNING id")
                .bind("Alice")
                .fetch_one(&db)
                .await
                .unwrap();
        let account_id: i64 = db::query_scalar(
            "INSERT INTO account (name, type, member_id) VALUES ($1, 'PEA', $2) RETURNING id",
        )
        .bind("PEA")
        .bind(member_id)
        .fetch_one(&db)
        .await
        .unwrap();

        for (ticker, price) in [
            ("B_NINE", Some("9.5")),
            ("Z_NONE", None),
            ("A_NINE", Some("9.50")),
            ("HUNDRED", Some("100")),
            ("TWENTY", Some("20")),
            ("A_NONE", None),
        ] {
            db::query(
                "INSERT INTO account_holding (account_id, ticker, quantity, current_price) \
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(account_id)
            .bind(ticker)
            .bind(Decimal::ONE)
            .bind(price.map(|p| p.parse::<Decimal>().unwrap()))
            .execute(&db)
            .await
            .unwrap();
        }

        let rows = by_price_desc(&db, account_id).await.unwrap();
        let tickers: Vec<&str> = rows.iter().map(|h| h.ticker.as_str()).collect();
        assert_eq!(
            tickers,
            vec!["A_NONE", "Z_NONE", "HUNDRED", "TWENTY", "A_NINE", "B_NINE"]
        );
    }
}
