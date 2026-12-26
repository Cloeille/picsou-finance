//! The external connectors as a member sees them: the list, each one's logo, and what is stored
//! of the member's own connection.
//!
//! A session remembers the connector it was opened with (its URL, its name): once
//! either changes, the session is set aside and never sent to what took its place.

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::registry::{Declared, ManifestState};
use crate::AppState;
use crate::auth::Auth;
use crate::connectors::sidecar::{SessionStatusResponse, SidecarSession, session};
use crate::error::{AppError, AppResult};
use crate::ledger::members;
use crate::routes::Routes;

/// An opaque session is a few cookies or tokens: anything larger is not one.
pub(super) const SESSION_MAX: usize = 256 * 1024;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/external-connectors", list)
        .get("/api/external-connectors/{id}/status", status)
        .get("/api/external-connectors/{id}/logo", logo);
}

/// What the app reads of a member's connection.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// A connection is stored, usable or not.
    connected: bool,
    #[serde(flatten)]
    session: SessionStatusResponse,
}

impl Status {
    fn of(session: Option<&SidecarSession>) -> Self {
        Self {
            connected: session.is_some(),
            session: session.map_or_else(SessionStatusResponse::inactive, |stored| {
                SessionStatusResponse::of(stored)
            }),
        }
    }
}

fn declared<'a>(state: &'a AppState, id: &str) -> AppResult<&'a Declared> {
    let found = state.connectors.external.find(id);
    found.ok_or_else(|| AppError::NotFound("No such connector".to_owned()))
}

/// Whether the session was opened with the connector declared today. `name` is its manifest's,
/// when one is read: an unreachable connector is not asked, and gets no session either.
fn bound(session: &SidecarSession, connector: &Declared, name: Option<&str>) -> bool {
    session.connector_url.as_deref() == Some(connector.address())
        && name.is_none_or(|name| session.connector_name.as_deref() == Some(name))
}

/// The member's session with this connector. One opened with another connector under the same
/// id is set aside before anything reads it: kept, inactive, until the member connects again.
async fn stored(
    state: &AppState,
    connector: &Declared,
    name: Option<&str>,
    member_id: i64,
) -> AppResult<Option<SidecarSession>> {
    let key = connector.owner().key();
    let found = session::find(&state.db, key, member_id).await?;
    if found
        .as_ref()
        .is_none_or(|session| !session.active || bound(session, connector, name))
    {
        return Ok(found);
    }
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let mut current = session::find_for_update(&mut tx, key, member_id).await?;
    // The manifest may have been read again since the caller's: a session opened under its new
    // name must not be judged by the old one.
    let latest = state
        .connectors
        .external
        .kept(connector.id, state.clock.now());
    let name = match &latest {
        Some(ManifestState::Ready(manifest)) => Some(manifest.name.as_str()),
        _ => name,
    };
    if let Some(stale) = current
        .as_mut()
        .filter(|stale| stale.active && !bound(stale, connector, name))
    {
        let now = state.clock.now();
        stale.expire(now)?;
        session::save(&mut tx, stale, now).await?;
        tracing::warn!(
            "The {} is not the one a session was opened with: set aside (member={member_id})",
            connector.owner().label()
        );
    }
    tx.commit().await?;
    Ok(current)
}

/// GET /api/external-connectors: the declared connectors, what the app shows of each, and the
/// member's own connection.
async fn list(State(state): State<AppState>, auth: Auth) -> AppResult<axum::Json<Vec<Value>>> {
    let registry = &state.connectors.external;
    let manifests = futures::future::join_all(
        registry
            .declared()
            .iter()
            .map(|connector| registry.manifest(connector, &state.clock)),
    )
    .await;
    let mut listed = Vec::with_capacity(manifests.len());
    for (connector, manifest) in registry.declared().iter().zip(manifests) {
        let manifest = match manifest {
            ManifestState::Ready(manifest) => Some(manifest),
            _ => None,
        };
        let name = manifest.as_deref().map(|manifest| manifest.name.as_str());
        let session = stored(&state, connector, name, auth.member_id).await?;
        let mut entry = match &manifest {
            Some(manifest) => serde_json::to_value(manifest.shown()).map_err(AppError::internal)?,
            // Not told why: only the name the connection was opened under, when there is one.
            None => match session.as_ref().and_then(|s| s.connector_name.as_deref()) {
                Some(name) => json!({ "name": name }),
                None => json!({}),
            },
        };
        entry["id"] = json!(connector.id);
        entry["status"] = json!(if manifest.is_some() {
            "READY"
        } else {
            "UNAVAILABLE"
        });
        entry["session"] =
            serde_json::to_value(Status::of(session.as_ref())).map_err(AppError::internal)?;
        listed.push(entry);
    }
    Ok(axum::Json(listed))
}

#[derive(Debug, Deserialize)]
struct LogoQuery {
    variant: Option<String>,
}

/// GET …/logo: the connector's logo, as Picsou wrote it again when it read the manifest
/// (`snapshot::logo`), for any signed-in member. Always a PNG, whatever the connector sent it
/// as. The address never changes, so a browser asks each time and the tag of the bytes
/// answers 304 until the connector changes its mark.
async fn logo(
    State(state): State<AppState>,
    _auth: Auth,
    Path(id): Path<String>,
    Query(query): Query<LogoQuery>,
    request_headers: HeaderMap,
) -> AppResult<Response> {
    let registry = &state.connectors.external;
    let Some(connector) = registry.find(&id) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Some(stored) = registry.logo(connector, &state.clock).await else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let bytes = match (&stored.dark, query.variant.as_deref()) {
        (Some(dark), Some("dark")) => dark,
        _ => &stored.light,
    };
    let etag = format!("\"{}\"", &hex::encode(Sha256::digest(bytes))[..32]);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("ascii header"),
    );
    let known = request_headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|candidate| candidate.trim().trim_start_matches("W/") == etag);
    if known {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(crate::connectors::snapshot::logo::CONTENT_TYPE),
    );
    Ok((StatusCode::OK, headers, bytes.clone()).into_response())
}

/// GET …/status: what is stored, for any declared connector. It never calls the connector: the
/// name is compared with the manifest last read, when one is kept.
async fn status(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<String>,
) -> AppResult<axum::Json<Status>> {
    let connector = declared(&state, &id)?;
    let kept = state
        .connectors
        .external
        .kept(connector.id, state.clock.now());
    let name = match &kept {
        Some(ManifestState::Ready(manifest)) => Some(manifest.name.as_str()),
        _ => None,
    };
    let session = stored(&state, connector, name, auth.member_id).await?;
    Ok(axum::Json(Status::of(session.as_ref())))
}
