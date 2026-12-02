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
    let target = request
        .target
        .as_deref()
        .map(|t| java_trim(t).to_uppercase())
        .filter(|t| !t.is_empty());
    let existing = find(&mut tx, auth.member_id, &upper).await?;
    let Some(target) = target else {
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
    let now = state.clock.now();
    match existing {
        Some(row) => {
            db::query("UPDATE price_alias SET target = $2, updated_at = $3 WHERE id = $1")
                .bind(row.id)
                .bind(&target)
                .bind(now)
                .execute(&mut tx)
                .await?;
        }
        None => {
            db::query(
                "INSERT INTO price_alias (member_id, ticker, target, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $4)",
            )
            .bind(auth.member_id)
            .bind(&upper)
            .bind(&target)
            .bind(now)
            .execute(&mut tx)
            .await?;
        }
    }
    tx.commit().await?;
    rebuild(&state, auth.member_id, &upper).await;
    Ok(axum::Json(PriceAliasResponse {
        ticker: upper,
        target: Some(target),
        editable: true,
    }))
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
