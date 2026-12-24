//! Price aliases (issue #1034): a line without a price of its own follows another instrument's
//! price, one to one. A loyalty-bonus share line quoted under its own ISIN follows the ordinary
//! share; an unquoted fund class follows a quoted one. Keyed like the holding classification on
//! (member, the line's ticker), so it outlives resyncs and applies on every account.

use std::collections::HashMap;
use std::sync::LazyLock;

use axum::extract::State;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::Auth;
use crate::db::{self, AsDbHandle, DbExec, DbFromRow};
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Json, Path, Validate};
use crate::ledger::access;
use crate::ledger::sync_values::java_trim;
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/accounts/{id}/holdings/{ticker}/price-alias", view)
        .put("/api/accounts/{id}/holdings/{ticker}/price-alias", set);
}

#[derive(Debug, Clone, PartialEq, DbFromRow)]
struct PriceAlias {
    id: i64,
    ticker: String,
    target: String,
}

const COLUMNS: &str = "id, ticker, target";

/// The member's aliases, line ticker (upper-cased) to the instrument it follows.
pub async fn aliases_of<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<HashMap<String, String>> {
    let rows: Vec<PriceAlias> = db::query_as(&format!(
        "SELECT {COLUMNS} FROM price_alias WHERE member_id = $1 ORDER BY id"
    ))
    .bind(member_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|a| (a.ticker.to_uppercase(), a.target.to_uppercase()))
        .collect())
}

/// The instrument a member's line follows, upper-cased, if any.
pub async fn target_of<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    ticker: &str,
) -> sqlx::Result<Option<String>> {
    Ok(find(db, member_id, &java_trim(ticker).to_uppercase())
        .await?
        .map(|a| a.target.to_uppercase()))
}

/// Every instrument some alias follows, upper-cased and deduplicated, for the price backfill.
pub async fn all_targets<'e>(db: impl DbExec<'e>) -> sqlx::Result<Vec<String>> {
    let targets: Vec<String> =
        db::query_scalar("SELECT DISTINCT target FROM price_alias ORDER BY target")
            .fetch_all(db)
            .await?;
    let mut upper: Vec<String> = targets.into_iter().map(|t| t.to_uppercase()).collect();
    upper.sort();
    upper.dedup();
    Ok(upper)
}

/// Keep the verified ticker with its target. The chart key can be the holding's ISIN,
/// while the provider and the daily store know this line by ticker.
pub(crate) struct ChartAlias {
    pub ticker: String,
    pub target: String,
}

/// A named line must be held under the chart key. Older callers without an account
/// continue to get the requested instrument's own prices only.
pub(crate) async fn followed_for_chart(
    conn: &mut db::DbHandle<'_>,
    member_id: i64,
    key: &str,
    account_id: Option<i64>,
    line: Option<&str>,
) -> AppResult<Option<ChartAlias>> {
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let upper = java_trim(key).to_uppercase();
    let line = line
        .map(|l| java_trim(l).to_uppercase())
        .unwrap_or_default();
    // Read access, the holding and its alias in one statement. A revoked share must never
    // authorize a later lookup. No account row means 404, a readable account with no matching
    // holding or alias returns NULL. An ISIN can match the chart key but never grants access
    // to the alias of a different line whose ticker happens to equal that ISIN.
    let row: Option<(Option<String>, Option<String>)> = db::query_as(
        "SELECT p.ticker, p.target FROM account a \
         LEFT JOIN account_holding h ON h.account_id = a.id \
             AND (upper(h.ticker) = $3 OR upper(h.isin) = $3) \
             AND ($4 = '' OR upper(h.ticker) = $4) \
         LEFT JOIN price_alias p ON p.member_id = a.member_id AND p.ticker = upper(h.ticker) \
         WHERE a.id = $1 AND a.deleted_at IS NULL \
         AND (a.member_id = $2 OR EXISTS (SELECT 1 FROM account_ownership o \
              WHERE o.account_id = a.id AND o.member_id = $2 AND o.share_percent > 0)) \
         ORDER BY (p.target IS NULL), h.id LIMIT 1",
    )
    .bind(account_id)
    .bind(member_id)
    .bind(upper)
    .bind(line)
    .fetch_optional(&mut *conn)
    .await?;
    let (ticker, target) = row.ok_or_else(crate::ledger::accounts::account_not_found)?;
    Ok(ticker
        .zip(target)
        .map(|(ticker, target)| ChartAlias { ticker, target }))
}

async fn find<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    ticker: &str,
) -> sqlx::Result<Option<PriceAlias>> {
    db::query_as(&format!(
        "SELECT {COLUMNS} FROM price_alias WHERE member_id = $1 AND ticker = $2"
    ))
    .bind(member_id)
    .bind(ticker)
    .fetch_optional(db)
    .await
}

/// The alias in force for a line; `target` is absent when the line follows its own price.
/// `editable` says whether the caller may change it (the account's owner).
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceAliasResponse {
    ticker: String,
    target: Option<String>,
    editable: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceAliasRequest {
    /// An ISIN or a ticker; blank or null stops following another price.
    target: Option<String>,
}

/// A ticker or an ISIN: letters, digits and the separators tickers use (`AI.PA`, `BRK-B`).
static INSTRUMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9.\-=^]*$").expect("regex"));

impl Validate for PriceAliasRequest {
    fn validate(&self, errors: &mut Errors) {
        let target = self
            .target
            .as_deref()
            .map(java_trim)
            .filter(|t| !t.is_empty());
        errors.size("target", target, 1, 30).pattern(
            "target",
            target,
            &INSTRUMENT,
            "must be a ticker or an ISIN",
        );
    }
}

/// Whether the account holds a line under `ticker` (upper-cased): what a co-owner may read the
/// owner's alias of.
pub async fn holds<'e>(db: impl DbExec<'e>, account_id: i64, ticker: &str) -> sqlx::Result<bool> {
    db::query_scalar::<bool>(
        "SELECT EXISTS (SELECT 1 FROM account_holding WHERE account_id = $1 AND upper(ticker) = $2)",
    )
    .bind(account_id)
    .bind(ticker)
    .fetch_one(db)
    .await
}

/// Readable, not owner-gated: looking at which price a shared line follows is not a write. The
/// alias read is the owner's, since the owner's aliases are the ones that value the account.
async fn view(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
) -> AppResult<axum::Json<PriceAliasResponse>> {
    let mut conn = state.db.pool_handle();
    let account = access::require_readable(&mut conn, id, auth.member_id).await?;
    let upper = java_trim(&ticker).to_uppercase();
    // Aliases are member-wide: a co-owner may only read the one of a line this account holds,
    // never probe the owner's aliases of lines on accounts that are not shared.
    if account.member_id != auth.member_id && !holds(&mut conn, account.id, &upper).await? {
        return Err(AppError::NotFound("Holding not found".to_owned()));
    }
    let found = find(&mut conn, account.member_id, &upper).await?;
    Ok(axum::Json(PriceAliasResponse {
        ticker: upper,
        target: found.map(|a| a.target),
        editable: account.member_id == auth.member_id,
    }))
}

/// Owner-gated, like the classification: a co-owner must not change how someone else's lines
/// are valued.
async fn set(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
    Json(request): Json<PriceAliasRequest>,
) -> AppResult<axum::Json<PriceAliasResponse>> {
    let mut tx = state.db.begin().await?;
    access::require_owner(&mut tx.as_handle(), id, auth.member_id).await?;
    let upper = java_trim(&ticker).to_uppercase();
    if upper.is_empty() || upper.encode_utf16().count() > MAX_TICKER_LENGTH {
        return Err(AppError::BadRequest(
            "A line ticker must be 1 to 100 characters".to_owned(),
        ));
    }
    let target = request
        .target
        .as_deref()
        .map(|t| java_trim(t).to_uppercase())
        .filter(|t| !t.is_empty());
    let Some(target) = target else {
        let existing = find(&mut tx, auth.member_id, &upper).await?;
        if let Some(row) = existing {
            db::query("DELETE FROM price_alias WHERE id = $1")
                .bind(row.id)
                .execute(&mut tx)
                .await?;
        }
        tx.commit().await?;
        rebuild(&state, auth.member_id, &upper).await;
        return Ok(axum::Json(PriceAliasResponse {
            ticker: upper,
            target: None,
            editable: true,
        }));
    };
    if target == upper {
        return Err(AppError::BadRequest(
            "A line cannot follow its own price".to_owned(),
        ));
    }
    // One hop only: the target's own price is read, never the price it would follow in turn.
    // Refusing chains (and so two-line cycles) keeps that rule visible instead of silent.
    let chained: bool = db::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM price_alias WHERE member_id = $1 \
         AND ((ticker = $2) OR (target = $3 AND ticker <> $3)))",
    )
    .bind(auth.member_id)
    .bind(&target)
    .bind(&upper)
    .fetch_one(&mut tx)
    .await?;
    if chained {
        return Err(AppError::BadRequest(
            "A line can follow an instrument that follows no other price, and only one hop"
                .to_owned(),
        ));
    }
    let now = state.clock.now();
    // An upsert: two first-time saves at once must not fail on the unique key.
    db::query(
        "INSERT INTO price_alias (member_id, ticker, target, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $4) \
         ON CONFLICT (member_id, ticker) DO UPDATE SET target = EXCLUDED.target, \
         updated_at = EXCLUDED.updated_at",
    )
    .bind(auth.member_id)
    .bind(&upper)
    .bind(&target)
    .bind(now)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    // Outside the transaction: the target's history must be there before the rebuild reads it.
    backfill_target(&state, auth.member_id, &upper, &target).await;
    rebuild(&state, auth.member_id, &upper).await;
    Ok(axum::Json(PriceAliasResponse {
        ticker: upper,
        target: Some(target),
        editable: true,
    }))
}

/// account_holding.ticker is VARCHAR(100) (V119); price_alias.ticker matches it.
const MAX_TICKER_LENGTH: usize = 100;

/// The target's daily prices from the line's first ledger row (a year at least), by ISIN for an
/// ISIN (Yahoo refuses them) and by ticker otherwise, as the startup backfill fetches a held
/// line's. A shorter history would drop every replayed day before it. Never fatal: a failure only
/// leaves the rebuild fewer days to draw, which a later sync's backfill fills.
async fn backfill_target(state: &AppState, member_id: i64, line: &str, target: &str) {
    let today = state.clock.today();
    let year_ago = today
        .checked_sub_months(chrono::Months::new(12))
        .unwrap_or(today);
    let first_row: Option<chrono::NaiveDate> = db::query_scalar(
        "SELECT MIN(t.date) FROM \"transaction\" t JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND upper(t.ticker) = $2",
    )
    .bind(member_id)
    .bind(line)
    .fetch_one(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("Price alias: first ledger row of the line not read: {e}");
        None
    });
    let from = first_row.map_or(year_ago, |first| first.min(year_ago));
    let key = std::collections::BTreeSet::from([target.to_owned()]);
    let prices = state.market.prices();
    if crate::ledger::instrument::is_isin(target) {
        prices.backfill_isin_history(&key, from).await;
    } else {
        prices.backfill_historical_prices(&key, from, false).await;
    }
}

/// The days already drawn change with the price the line follows: rebuild them now. Never fatal:
/// the alias is saved, and the next sync's reconstruction still uses it for new days.
async fn rebuild(state: &AppState, member_id: i64, ticker: &str) {
    if let Err(e) =
        crate::ledger::reconstruct::rebuild_securities_history(state, member_id, ticker).await
    {
        tracing::warn!(
            "Price alias saved, but the history rebuild failed (member={member_id}): {e}"
        );
    }
}
