//! What the sidecar controllers share: the session status body, the initiate answer, the
//! per-IP authentication budget and the request validation helpers.

use chrono::{DateTime, Utc};
use http::StatusCode;
use serde::Serialize;

use super::session::{SidecarSession, SidecarSyncStatus};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::rate_limit::Policy;
use crate::ledger::sidecar::SidecarErrorCode;

/// SessionStatusResponse of most sidecar banks.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusResponse {
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub sync_status: SidecarSyncStatus,
    pub last_sync_started_at: Option<DateTime<Utc>>,
    pub last_sync_completed_at: Option<DateTime<Utc>>,
    pub last_successful_sync_at: Option<DateTime<Utc>>,
    pub last_sync_error: Option<SidecarErrorCode>,
    /// Present and `true` only on Picsou Desktop for connectors with native OS WebView login.
    pub webview_login_supported: Option<bool>,
    /// AMEX on server and Docker installs only: whether the member stored a login that lets the
    /// sync log in again by itself. Never the login or the password.
    pub auto_reconnect: Option<bool>,
}

impl SessionStatusResponse {
    pub fn inactive() -> Self {
        Self {
            is_active: false,
            expires_at: None,
            sync_status: SidecarSyncStatus::Idle,
            last_sync_started_at: None,
            last_sync_completed_at: None,
            last_successful_sync_at: None,
            last_sync_error: None,
            webview_login_supported: None,
            auto_reconnect: None,
        }
    }

    pub fn of(session: &SidecarSession) -> Self {
        Self {
            is_active: session.active,
            expires_at: None,
            sync_status: session.sync_status,
            last_sync_started_at: session.last_sync_started_at,
            last_sync_completed_at: session.last_sync_completed_at,
            last_successful_sync_at: session.last_successful_sync_at,
            last_sync_error: session.last_sync_error,
            webview_login_supported: None,
            auto_reconnect: None,
        }
    }

    /// `Some(stored)` where the feature exists, `None` (the field is left out) where it does not.
    pub fn with_auto_reconnect(mut self, stored: Option<bool>) -> Self {
        self.auto_reconnect = stored;
        self
    }

    pub fn with_webview_supported(mut self, supported: bool) -> Self {
        self.webview_login_supported = supported.then_some(true);
        self
    }
}

/// AuthInitResponse: the pending challenge, if the login needs a second factor.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthInitResponse {
    pub process_id: Option<String>,
    pub mfa_required: bool,
    pub mfa_type: Option<String>,
}

/// SidecarInitiate: the sidecar's answer to /initiate.
#[derive(Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SidecarInitiate {
    pub process_id: Option<String>,
    pub mfa_required: bool,
    pub mfa_type: Option<String>,
    pub session_state: Option<String>,
}

/// SidecarSessionState: the sidecar's answer to /complete.
#[derive(Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SidecarSessionState {
    pub session_state: Option<String>,
}

// Without the session nor the attempt's id: either lets its reader in.
impl std::fmt::Debug for SidecarInitiate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SidecarInitiate")
            .field("mfa_required", &self.mfa_required)
            .field("mfa_type", &self.mfa_type)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for SidecarSessionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SidecarSessionState")
            .finish_non_exhaustive()
    }
}

/// Takes one token of the client IP's authentication budget, or the 429 the controllers answer
/// with `detail`.
pub fn consume(state: &AppState, policy: &Policy, ip: &ClientIp, detail: &str) -> AppResult<()> {
    if state.limits.try_consume(policy, &ip.as_java_string()) {
        Ok(())
    } else {
        Err(AppError::Status {
            status: StatusCode::TOO_MANY_REQUESTS,
            detail: detail.to_owned(),
        })
    }
}
