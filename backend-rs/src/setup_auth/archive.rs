//! `POST /api/setup/import-archive`: restores an encrypted archive (issue #865) from the first
//! screen of a fresh instance.
//!
//! The running server holds its database and its encryption key, so the route does not place
//! anything. It runs every check that needs no access to the target, stages the decrypted
//! archive in `<data dir>/import-pending/` and asks `run` to stop with `Exit::Restart`; the next
//! start applies it (`db::archive::apply_pending`).
//!
//! In Desktop Mode `http::desktop_setup_guard` already requires the loopback peer and the gate of
//! the app's own window for every POST under `/api/setup/`, before the body is read.

use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Request, State};
use axum::handler::Handler;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::AppState;
use crate::auth::users;
use crate::db::archive::{self, ArchiveError, ImportOutcome};
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::rate_limit::policies;
use crate::routes::Routes;
use crate::setup_auth::audit;
use crate::setup_auth::setup::{self, SetupState};

pub const IMPORT_PATH: &str = "/api/setup/import-archive";
const ARCHIVE_PART: &str = "archive";
const PASSPHRASE_PART: &str = "passphrase";
const MAX_PASSPHRASE_BYTES: usize = 1024;
/// The whole upload must arrive within this time. The slot of `AppState::archive_upload` is held
/// while it is read, so a client that stalls would otherwise block every other import. Ten
/// minutes carry the default 192 MiB cap over a 3 Mbit/s uplink.
const UPLOAD_READ_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The archive buffer grows by this much at a time when the request announces no length.
const GROWTH_STEP: usize = 8 << 20;

pub fn register(routes: &mut Routes) {
    // The body is read by the handler, which applies `archive_max_upload_bytes` itself, after its
    // own checks: the 2 MiB default of the extractor and the 1 MiB cap of the anonymous
    // endpoints (http::anonymous_body_limit) both exempt this route.
    routes.post(IMPORT_PATH, import.layer(DefaultBodyLimit::disable()));
}

/// What `GET /api/setup/status` says about an archive import.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ImportStatus {
    /// Staged: this process is about to stop and the next one applies it.
    Pending,
    /// Applied by this process at start.
    Done { tables: usize, rows: u64 },
    /// Not applied, the previous data is kept; `code` is one of `ArchiveError::code`.
    Failed { code: &'static str },
}

/// The import status for `/api/setup/status`: pending once the restart is requested, else the
/// outcome of the import this process applied at start. While setup is not complete it is
/// reported by every read. Once it is complete (the usual case: the archive came from a working
/// instance) the first read takes it, so it is shown once and not to every later visitor.
pub fn status(state: &AppState, setup_complete: bool) -> Option<ImportStatus> {
    if state.restart.is_requested() {
        return Some(ImportStatus::Pending);
    }
    let outcome = if setup_complete {
        state.take_archive_import_outcome()
    } else {
        state.archive_import_outcome()
    };
    outcome.map(|outcome| match outcome {
        ImportOutcome::Done { tables, rows } => ImportStatus::Done { tables, rows },
        ImportOutcome::Failed { code } => ImportStatus::Failed { code },
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Accepted {
    restarting: bool,
    tables: usize,
    rows: u64,
}

fn refused(error: ArchiveError) -> AppError {
    let status = match &error {
        ArchiveError::PassphraseMissing
        | ArchiveError::PassphraseTooShort
        | ArchiveError::Decrypt
        | ArchiveError::NotAnArchive => StatusCode::BAD_REQUEST,
        ArchiveError::Corrupt(_)
        | ArchiveError::NewerFormat(_)
        | ArchiveError::NewerSchema(_)
        | ArchiveError::Verification(_) => StatusCode::UNPROCESSABLE_ENTITY,
        ArchiveError::TooLarge { .. } => return too_large(),
        ArchiveError::KeyOverridden
        | ArchiveError::NoKeyDestination
        | ArchiveError::StagingUnavailable
        | ArchiveError::TargetNotEmpty(_)
        | ArchiveError::DatabaseNotEmpty => StatusCode::CONFLICT,
        other => return AppError::Internal(format!("archive import: {other}")),
    };
    AppError::coded(status, error.code(), error.to_string())
}

fn too_large() -> AppError {
    AppError::coded(
        StatusCode::PAYLOAD_TOO_LARGE,
        "ARCHIVE_TOO_LARGE",
        "The archive is larger than this server accepts.",
    )
}

fn malformed() -> AppError {
    AppError::coded(
        StatusCode::BAD_REQUEST,
        "UPLOAD_MALFORMED",
        "Expected a multipart/form-data body.",
    )
}

/// The first screen only: setup not complete and no account yet. Once an account exists the
/// instance holds data an import would have to overwrite. Checked before the upload is read and
/// again right before the restart is requested: an account can be created while the archive is
/// uploaded and checked.
async fn require_fresh_instance(state: &AppState) -> AppResult<()> {
    setup::require_not_complete(state).await?;
    let fresh = setup::current_state(state).await? == SetupState::PendingAdmin
        && users::count(&state.db).await? == 0;
    if !fresh {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "SETUP_ALREADY_STARTED",
            "An archive can only be imported before the first account is created.",
        ));
    }
    Ok(())
}

fn upload_timed_out() -> AppError {
    AppError::coded(
        StatusCode::REQUEST_TIMEOUT,
        "UPLOAD_TIMEOUT",
        "The archive did not arrive in time.",
    )
}

/// Makes room for `incoming` more bytes in `bytes` without the doubling of `Vec::extend`, which
/// leaves up to twice the data allocated: the capacity grows by [`GROWTH_STEP`] at a time and
/// never past `ceiling` (the caller has already refused data beyond it).
fn grow_within(bytes: &mut Vec<u8>, incoming: usize, ceiling: usize) {
    let needed = bytes.len() + incoming;
    if needed <= bytes.capacity() {
        return;
    }
    let target = needed.div_ceil(GROWTH_STEP) * GROWTH_STEP;
    let target = target.min(ceiling).max(needed);
    bytes.reserve_exact(target - bytes.len());
}

struct Upload {
    archive: Vec<u8>,
    passphrase: String,
}

/// Reads the `archive` file part and the `passphrase` text part, refusing more than `max` bytes
/// in all (every part counts, the ones this route ignores too), whether the request announces its
/// length or not, and failing with `UPLOAD_TIMEOUT` when the body takes longer than `deadline`.
async fn read_upload(max: u64, request: Request, deadline: Duration) -> AppResult<Upload> {
    tokio::time::timeout(deadline, read_parts(max, request))
        .await
        .map_err(|_| upload_timed_out())?
}

async fn read_parts(max: u64, request: Request) -> AppResult<Upload> {
    let announced = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|len| len > max.saturating_add(64 * 1024)) {
        return Err(too_large());
    }
    let mut form = Multipart::from_request(request, &())
        .await
        .map_err(|_| malformed())?;
    let (mut archive, mut passphrase) = (None::<Vec<u8>>, None::<Vec<u8>>);
    let mut total: u64 = 0;
    let ceiling = usize::try_from(max).unwrap_or(usize::MAX);
    while let Some(mut field) = form.next_field().await.map_err(|_| malformed())? {
        let name = field.name().map(str::to_owned);
        let mut bytes = Vec::new();
        if name.as_deref() == Some(ARCHIVE_PART) {
            // The announced length is already capped near `max`: sizing once avoids the copy of
            // a doubling buffer. A chunked request announces nothing and grows in fixed steps
            // as it reads (`grow_within`).
            let reserve = announced.map_or(0, |len| len.min(max));
            bytes.reserve_exact(usize::try_from(reserve).unwrap_or(0));
        }
        while let Some(chunk) = field.chunk().await.map_err(|_| malformed())? {
            total = total.saturating_add(chunk.len() as u64);
            if total > max {
                return Err(too_large());
            }
            match name.as_deref() {
                Some(ARCHIVE_PART) => {
                    grow_within(&mut bytes, chunk.len(), ceiling);
                    bytes.extend_from_slice(&chunk);
                }
                Some(PASSPHRASE_PART) => {
                    if bytes.len() + chunk.len() > MAX_PASSPHRASE_BYTES {
                        return Err(too_large());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                _ => {}
            }
        }
        match name.as_deref() {
            Some(ARCHIVE_PART) => archive = Some(bytes),
            Some(PASSPHRASE_PART) => passphrase = Some(bytes),
            _ => {}
        }
    }
    let passphrase = passphrase
        .map(String::from_utf8)
        .transpose()
        .map_err(|_| {
            AppError::coded(
                StatusCode::BAD_REQUEST,
                "PASSPHRASE_INVALID",
                "The passphrase must be UTF-8 text.",
            )
        })?
        .unwrap_or_default();
    Ok(Upload {
        archive: archive.ok_or_else(|| {
            AppError::coded(
                StatusCode::BAD_REQUEST,
                "ARCHIVE_PART_MISSING",
                format!("Required part '{ARCHIVE_PART}' is not present."),
            )
        })?,
        passphrase,
    })
}

async fn import(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    request: Request,
) -> AppResult<Response> {
    let ip = ip.as_java_string();
    if !state.limits.try_consume(&policies::SETUP, &ip) {
        return Ok(setup::rate_limited());
    }
    require_fresh_instance(&state).await?;
    if state.restart.is_requested() {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "IMPORT_ALREADY_STAGED",
            "An archive is already staged: the server is restarting.",
        ));
    }
    let Some(data_dir) = state.config.data_dir() else {
        return Err(refused(ArchiveError::StagingUnavailable));
    };
    // One upload at a time: the file is held in memory while it is opened.
    let Ok(_one_at_a_time) = state.archive_upload.try_lock() else {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "IMPORT_IN_PROGRESS",
            "Another archive is being checked.",
        ));
    };
    let upload = read_upload(
        state.config.archive_max_upload_bytes,
        request,
        UPLOAD_READ_TIMEOUT,
    )
    .await?;
    let summary = archive::stage_import(
        &data_dir,
        upload.archive,
        upload.passphrase,
        state.config.archive_max_upload_bytes,
        state.config.archive_env.env(),
    )
    .await
    .map_err(refused)?;
    tracing::info!(
        "setup.archive.staged tables={} rows={}",
        summary.tables,
        summary.rows
    );
    audit::record(
        &state,
        "setup.archive.staged",
        None,
        &setup::audit_ctx(&ip, &headers),
        Some(&format!("tables={} rows={}", summary.tables, summary.rows)),
    )
    .await;
    // An account can have been created while the archive was uploaded and checked: staging it
    // now would have the next start refuse it (`TARGET_NOT_EMPTY`) after a pointless restart.
    if let Err(error) = require_fresh_instance(&state).await {
        archive::discard_staging(&data_dir);
        return Err(error);
    }
    state.restart.request();
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(Accepted {
            restarting: true,
            tables: summary.tables,
            rows: summary.rows,
        }),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use futures::StreamExt;

    fn multipart_request(body: Body) -> Request {
        Request::builder()
            .method("POST")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=b")
            .body(body)
            .expect("a request")
    }

    #[test]
    fn the_buffer_grows_in_fixed_steps_and_never_past_the_cap() {
        let max = 20 << 20;
        let mut bytes = Vec::new();
        for _ in 0..(max / (64 << 10)) {
            grow_within(&mut bytes, 64 << 10, max);
            assert!(bytes.capacity() <= max, "capacity {}", bytes.capacity());
            assert!(
                bytes.capacity() < bytes.len() + (64 << 10) + GROWTH_STEP,
                "capacity {} for {} bytes",
                bytes.capacity(),
                bytes.len()
            );
            bytes.extend_from_slice(&[0u8; 64 << 10]);
        }
        assert_eq!(bytes.len(), max);
        assert_eq!(bytes.capacity(), max);
    }

    #[test]
    fn a_chunk_larger_than_the_step_still_fits() {
        let mut bytes = Vec::new();
        grow_within(&mut bytes, 3 * GROWTH_STEP + 1, usize::MAX);
        assert!(bytes.capacity() > 3 * GROWTH_STEP);
    }

    #[tokio::test]
    async fn an_upload_that_stalls_is_refused_after_the_deadline() {
        let head = "--b\r\nContent-Disposition: form-data; name=\"archive\"\r\n\r\nPICSOUA1";
        let stalled = futures::stream::iter([Ok::<_, std::io::Error>(head.as_bytes())])
            .chain(futures::stream::pending());
        let request = multipart_request(Body::from_stream(stalled));

        let result = read_upload(1 << 20, request, Duration::from_millis(50)).await;
        let Err(AppError::Coded { status, code, .. }) = result else {
            panic!("expected a coded error");
        };
        assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
        assert_eq!(code, "UPLOAD_TIMEOUT");
    }
}
