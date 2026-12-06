//! Native Yomoni assurance-vie connector. Fetch the complete portfolio before opening a write transaction.
mod client;
#[cfg(all(test, feature = "testing"))]
mod storage_tests;

pub const SOURCE: &str = "yomoni";

use axum::{extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::{
    client_ip::ClientIp,
    json::{Errors, Json, Validate},
    rate_limit::policies,
};
use crate::ledger::{
    accounts::{self, NewAccount},
    holdings, members,
    model::{AccountType, HoldingDraft},
    snapshots,
};
use crate::{
    AppState,
    auth::Auth,
    db::{self, AsDbHandle, DbFromRow, DbHandle},
    error::{AppError, AppResult},
    routes::Routes,
};

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/yomoni/connect", connect)
        .post("/api/yomoni/sync", sync)
        .get("/api/yomoni/status", status)
        .delete("/api/yomoni/connection", disconnect);
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

impl Validate for Credentials {
    fn validate(&self, errors: &mut Errors) {
        errors.not_blank("username", Some(&self.username)).size(
            "username",
            Some(&self.username),
            1,
            320,
        );
        errors.not_blank("password", Some(&self.password)).size(
            "password",
            Some(&self.password),
            1,
            1024,
        );
    }
}

#[derive(DbFromRow)]
struct Session {
    refresh_token: String,
    revision: String,
}

async fn session(db: &db::Db, member: i64) -> AppResult<Option<Session>> {
    Ok(
        db::query_as("SELECT refresh_token, revision FROM yomoni_connection WHERE member_id = $1")
            .bind(member)
            .fetch_optional(db)
            .await?,
    )
}

fn limit(state: &AppState, ip: &ClientIp) -> AppResult<()> {
    if state
        .limits
        .try_consume(&policies::YOMONI_REQUEST, &ip.as_java_string())
    {
        Ok(())
    } else {
        Err(AppError::status(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many Yomoni requests.",
        ))
    }
}

async fn status(State(state): State<AppState>, auth: Auth) -> AppResult<axum::Json<Value>> {
    let status: Option<String> =
        db::query_scalar("SELECT status FROM yomoni_connection WHERE member_id = $1")
            .bind(auth.member_id)
            .fetch_optional(&state.db)
            .await?;
    Ok(axum::Json(
        json!({"connected":status.is_some(), "status":status}),
    ))
}

async fn connect(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(body): Json<Credentials>,
) -> AppResult<axum::Json<Value>> {
    limit(&state, &ip)?;
    let previous = session(&state.db, auth.member_id).await?;
    let http = client::http()?;
    let tokens = client::authenticate(
        &http,
        "USER_PASSWORD_AUTH",
        json!({"USERNAME":body.username.trim(), "PASSWORD":body.password}),
    )
    .await?;
    let refresh = tokens
        .refresh_token
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::status(
                StatusCode::BAD_GATEWAY,
                "Yomoni did not issue a refresh token.",
            )
        })?;
    let portfolio = client::fetch(&http, &tokens.id_token).await?;
    commit(
        &state,
        auth.member_id,
        previous.as_ref(),
        &state.crypto.encrypt(&refresh)?,
        &portfolio,
    )
    .await
}

async fn sync(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
) -> AppResult<axum::Json<Value>> {
    limit(&state, &ip)?;
    resync(&state, auth.member_id).await
}

pub(super) async fn resync(state: &AppState, member_id: i64) -> AppResult<axum::Json<Value>> {
    let current = session(&state.db, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Yomoni connection not found.".into()))?;
    let http = client::http()?;
    let refresh = state.crypto.decrypt(&current.refresh_token)?;
    let tokens = match client::authenticate(
        &http,
        "REFRESH_TOKEN_AUTH",
        json!({"REFRESH_TOKEN":refresh}),
    )
    .await
    {
        Err(err @ AppError::Coded { .. }) => {
            if matches!(&err, AppError::Coded {code, ..} if code == "REAUTH_REQUIRED") {
                db::query("UPDATE yomoni_connection SET status = 'REAUTH_REQUIRED' WHERE member_id = $1 AND revision = $2")
                    .bind(member_id).bind(&current.revision).execute(&state.db).await?;
            }
            return Err(err);
        }
        other => other?,
    };
    let portfolio = client::fetch(&http, &tokens.id_token).await?;
    let encrypted = match tokens.refresh_token {
        Some(token) if !token.is_empty() => state.crypto.encrypt(&token)?,
        _ => current.refresh_token.clone(),
    };
    commit(state, member_id, Some(&current), &encrypted, &portfolio).await
}

async fn commit(
    state: &AppState,
    member: i64,
    previous: Option<&Session>,
    encrypted: &str,
    portfolio: &[client::Snapshot],
) -> AppResult<axum::Json<Value>> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member).await?;
    let revision: Option<String> =
        db::query_scalar("SELECT revision FROM yomoni_connection WHERE member_id = $1")
            .bind(member)
            .fetch_optional(&mut tx)
            .await?;
    if revision.as_deref() != previous.map(|s| s.revision.as_str()) {
        return Err(AppError::status(
            StatusCode::CONFLICT,
            "The Yomoni connection changed. Retry the sync.",
        ));
    }
    let mut imported = 0;
    for contract in portfolio {
        if write_contract(state, &mut tx.as_handle(), member, contract).await? {
            imported += 1;
        }
    }
    db::query("INSERT INTO yomoni_connection (member_id, refresh_token, revision, status) VALUES ($1,$2,$3,'CONNECTED') ON CONFLICT (member_id) DO UPDATE SET refresh_token = EXCLUDED.refresh_token, revision = EXCLUDED.revision, status = 'CONNECTED'")
        .bind(member).bind(encrypted).bind(uuid::Uuid::new_v4().to_string()).execute(&mut tx).await?;
    tx.commit().await?;
    Ok(axum::Json(json!({"contracts": imported})))
}

async fn write_contract(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member: i64,
    c: &client::Snapshot,
) -> AppResult<bool> {
    let now = state.clock.now();
    let external = format!("yomoni_life_{}", c.id);
    let mut account = match accounts::find_by_external_id_and_member(&mut *conn, &external, member)
        .await?
    {
        Some(existing) => existing,
        None => {
            if accounts::exists_soft_deleted_by_external_id(&mut *conn, &external, member).await? {
                return Ok(false);
            }
            accounts::insert(
                &mut *conn,
                &NewAccount::new(member, "Yomoni assurance-vie", AccountType::AssuranceVie),
                now,
            )
            .await?
        }
    };
    account.external_account_id = Some(external);
    account.provider = Some("Yomoni".into());
    account.is_manual = false;
    account.currency = "EUR".into();
    account.current_balance = c.total;
    account.cash_balance = Some(rust_decimal::Decimal::ZERO);
    account.provider_invested_eur = Some(c.invested);
    account.last_synced_at = Some(now);
    accounts::update(&mut *conn, &account, now).await?;
    let lines: Vec<_> = c
        .supports
        .iter()
        .map(|s| HoldingDraft {
            ticker: s.isin.clone(),
            isin: Some(s.isin.clone()),
            name: Some(s.label.clone()),
            quantity: s.number_of_shares,
            current_price: Some(s.share_price),
            quote_currency: Some("EUR".into()),
            provider_value_eur: Some(s.outstanding),
            provider_price_date: Some(s.date),
            last_synced_at: Some(now),
            ..Default::default()
        })
        .collect();
    holdings::replace_all(&mut *conn, account.id, &lines, now).await?;
    snapshots::upsert(
        conn,
        account.id,
        c.total,
        c.invested,
        state.clock.today(),
        now,
    )
    .await?;
    Ok(true)
}

pub async fn delete_connection<'e>(db: impl db::DbExec<'e>, member: i64) -> sqlx::Result<bool> {
    Ok(
        db::query("DELETE FROM yomoni_connection WHERE member_id = $1")
            .bind(member)
            .execute(db)
            .await?
            .rows_affected()
            > 0,
    )
}

async fn disconnect(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, auth.member_id).await?;
    delete_connection(&mut tx, auth.member_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
