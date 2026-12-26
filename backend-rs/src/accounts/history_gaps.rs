//! The lines that keep a securities account's history from being drawn (#1513): computed on
//! every read from the synced trades and the stored prices, nothing persisted.

use axum::extract::State;

use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::json::Path;
use crate::ledger::access;
use crate::ledger::reconstruct::{UnpricedLine, unpriced_lines};
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes.get("/api/accounts/{id}/history-gaps", history_gaps);
}

/// Readable by whoever sees the account's curve (`/api/history`): its owner and its co-owners,
/// a 404 for anyone else.
async fn history_gaps(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<UnpricedLine>>> {
    let mut conn = state.db.pool_handle();
    let account = access::require_readable(&mut conn, id, auth.member_id).await?;
    let lines =
        unpriced_lines(&mut conn, &account, state.clock.today(), state.clock.zone()).await?;
    Ok(axum::Json(lines))
}
