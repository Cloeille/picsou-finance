//! ConnectedAppsController: the caller's own oauth2_authorization rows that hold an access token.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Serialize;
use serde_with::skip_serializing_none;

use super::from_local;
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::json::Path;

#[skip_serializing_none]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedApp {
    id: String,
    client_name: String,
    scopes: Vec<String>,
    issued_at: Option<DateTime<Utc>>,
    /// The JDBC schema keeps no last-use time; the field stays for the frontend contract.
    last_used_at: Option<DateTime<Utc>>,
}

#[derive(crate::db::DbFromRow)]
struct Row {
    id: String,
    client_name: String,
    scopes: Option<String>,
    issued_at: Option<NaiveDateTime>,
}

pub async fn list(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<axum::Json<Vec<ConnectedApp>>> {
    let rows: Vec<Row> = crate::db::query_as(
        "SELECT a.id, c.client_name, a.authorized_scopes AS scopes, a.access_token_issued_at AS issued_at \
         FROM oauth2_authorization a JOIN oauth2_registered_client c ON c.id = a.registered_client_id \
         WHERE a.principal_name = $1 AND a.access_token_value IS NOT NULL \
         ORDER BY a.access_token_issued_at DESC",
    )
    .bind(&auth.user.username)
    .fetch_all(&state.db)
    .await?;
    Ok(axum::Json(
        rows.into_iter()
            .map(|r| {
                let mut scopes: Vec<String> = Vec::new();
                for s in r
                    .scopes
                    .as_deref()
                    .unwrap_or_default()
                    .split(',')
                    .map(str::trim)
                {
                    if !s.is_empty() && !scopes.iter().any(|x| x == s) {
                        scopes.push(s.to_owned());
                    }
                }
                ConnectedApp {
                    id: r.id,
                    client_name: r.client_name,
                    scopes,
                    issued_at: r.issued_at.map(|t| from_local(&state, t)),
                    last_used_at: None,
                }
            })
            .collect(),
    ))
}

/// Deletes every OAuth2 authorization and consent recorded under `principal_name`.
///
/// `principal_name` holds a username, which is not a foreign key: a login deleted or renamed
/// before this cleanup existed left its rows behind, and a new login created under the same
/// username would inherit them (an old client could then skip the consent screen). Called when a
/// login is deleted, renamed, or created, inside the same transaction.
pub async fn forget_principal(
    conn: &mut crate::db::DbHandle<'_>,
    principal_name: &str,
) -> Result<(), sqlx::Error> {
    crate::db::query("DELETE FROM oauth2_authorization WHERE principal_name = $1")
        .bind(principal_name)
        .execute(&mut *conn)
        .await?;
    crate::db::query("DELETE FROM oauth2_authorization_consent WHERE principal_name = $1")
        .bind(principal_name)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

pub async fn revoke(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    let client_id: Option<String> = crate::db::query_scalar(
        "DELETE FROM oauth2_authorization WHERE id = $1 AND principal_name = $2 \
         RETURNING registered_client_id",
    )
    .bind(&id)
    .bind(&auth.user.username)
    .fetch_optional(&mut tx)
    .await?;
    let Some(client_id) = client_id else {
        return Err(AppError::NotFound("Connected app not found".into()));
    };
    crate::db::query(
        "DELETE FROM oauth2_authorization_consent \
         WHERE registered_client_id = $1 AND principal_name = $2",
    )
    .bind(&client_id)
    .bind(&auth.user.username)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
