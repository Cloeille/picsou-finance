//! The hop to a Python sidecar (SidecarWebClientFactory) and the strict {"detail": "<CODE>"}
//! error contract most sidecars speak (SidecarClient).

use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use http::{HeaderMap, Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::error::SyncError;
use crate::AppState;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode};
use crate::native_sidecars::{NativeSidecar, is_native_url, transient_gateway};

/// Positive evidence from the adapter. Older adapters omit this header.
const TRANSIENT_HEADER: &str = "x-picsou-upstream-transient";

/// Carries the shared secret; named, not Authorization, so no proxy strips or caches on it.
pub const API_KEY_HEADER: &str = "X-Picsou-Sidecar-Key";
/// The challenge a sidecar answers a missing or wrong key with.
pub const AUTH_CHALLENGE: &str = "Picsou-Sidecar-Key";
/// SidecarAuthenticationException.CODE, outside every per-bank error enum.
pub const SIDECAR_UNAUTHORIZED: &str = "SIDECAR_UNAUTHORIZED";
/// Largest sidecar body read in memory: a long account history is well past 256 KB.
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// A sidecar answer of any status.
#[derive(Debug, Clone)]
pub struct RawResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl RawResponse {
    pub fn json<T: DeserializeOwned>(&self) -> serde_json::Result<T> {
        serde_json::from_slice(&self.body)
    }

    pub fn is_success(&self) -> bool {
        self.status.is_success()
    }
}

/// Why no answer came back.
#[derive(Debug)]
pub enum CallError {
    /// The sidecar refused the shared key: always a deployment fault.
    Unauthorized(SyncError),
    Timeout,
    Unreachable,
    /// Anything else on the way (an oversized or truncated body).
    Transport(String),
}

/// SidecarWebClientFactory.create: one sidecar's base URL, the shared key and the capped reader,
/// or an in-process [`NativeSidecar`] handler when configured with `"native"` / `"native://<service>"`.
#[derive(Clone)]
pub struct SidecarHttp {
    http: reqwest::Client,
    base: String,
    key: Option<String>,
    sidecar_name: &'static str,
    native: Option<Arc<dyn NativeSidecar>>,
    native_configured: bool,
    /// Sent with every request, beside the key.
    headers: HeaderMap,
    /// The variable an external connector's key is set in; None for the shared key.
    key_variable: Option<&'static str>,
    max_response: usize,
}

impl SidecarHttp {
    /// `service` is the compose service name the URL is configured under, `sidecar_name` the
    /// label error messages use.
    pub fn new(state: &AppState, service: &'static str, sidecar_name: &'static str) -> Self {
        let base = state.connectors.base_url(service).to_owned();
        let native_configured = is_native_url(&base);
        let native = if native_configured {
            state.connectors.native.resolve(service, &base)
        } else {
            None
        };
        Self {
            http: state.connectors.sidecar_http.clone(),
            base,
            key: state.connectors.api_key().map(str::to_owned),
            sidecar_name,
            native,
            native_configured,
            headers: HeaderMap::new(),
            key_variable: None,
            max_response: MAX_RESPONSE_BYTES,
        }
    }

    /// The hop to a connector declared outside the repository: its own URL, the key it alone
    /// shares with Picsou (set in `key_variable`), and `headers` on every request. An answer over
    /// `max_response` bytes is not read to its end.
    pub fn external(
        http: reqwest::Client,
        base: String,
        key: String,
        key_variable: &'static str,
        sidecar_name: &'static str,
        headers: HeaderMap,
        max_response: usize,
    ) -> Self {
        Self {
            http,
            base,
            key: Some(key),
            sidecar_name,
            native: None,
            native_configured: false,
            headers,
            key_variable: Some(key_variable),
            max_response,
        }
    }

    /// Constructs a `SidecarHttp` backed directly by a specific in-process [`NativeSidecar`].
    pub fn with_native(native: Arc<dyn NativeSidecar>, sidecar_name: &'static str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: "native".to_owned(),
            key: None,
            sidecar_name,
            native: Some(native),
            native_configured: true,
            headers: HeaderMap::new(),
            key_variable: None,
            max_response: MAX_RESPONSE_BYTES,
        }
    }

    pub async fn send<B: Serialize + ?Sized>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
        timeout: Duration,
    ) -> Result<RawResponse, CallError> {
        if self.native_configured {
            let Some(handler) = &self.native else {
                return Err(CallError::Unreachable);
            };
            let payload = match body {
                Some(b) => {
                    serde_json::to_value(b).map_err(|e| CallError::Transport(e.to_string()))?
                }
                None => serde_json::Value::Null,
            };
            let outcome = tokio::time::timeout(timeout, handler.call(method, path, payload))
                .await
                .map_err(|_| CallError::Timeout)?;
            let mut headers = HeaderMap::new();
            let (status, json_body) = match outcome {
                Ok(value) => (StatusCode::OK, value),
                Err(err) => {
                    if err.transient {
                        headers.insert(TRANSIENT_HEADER, http::HeaderValue::from_static("1"));
                    }
                    (err.status, err.to_json_body())
                }
            };
            let bytes =
                serde_json::to_vec(&json_body).map_err(|e| CallError::Transport(e.to_string()))?;
            if bytes.len() > MAX_RESPONSE_BYTES {
                return Err(CallError::Transport(format!(
                    "response exceeds {MAX_RESPONSE_BYTES} bytes"
                )));
            }
            return Ok(RawResponse {
                status,
                headers,
                body: Bytes::from(bytes),
            });
        }

        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .headers(self.headers.clone())
            .timeout(timeout);
        if let Some(key) = &self.key {
            // Marked so that no Debug of the request prints it.
            request = match http::HeaderValue::from_str(key) {
                Ok(mut key) => {
                    key.set_sensitive(true);
                    request.header(API_KEY_HEADER, key)
                }
                Err(_) => request.header(API_KEY_HEADER, key),
            };
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let mut response = request.send().await.map_err(classify)?;
        let status = response.status();
        // A redirect says nothing about the bank session. Do not let a detail in
        // its body trigger a fresh login or invalidate saved credentials.
        if status.is_redirection() {
            return Err(CallError::Transport(format!(
                "unexpected sidecar redirect ({status})"
            )));
        }
        let headers = response.headers().clone();
        if status == StatusCode::UNAUTHORIZED
            && headers
                .get_all(http::header::WWW_AUTHENTICATE)
                .iter()
                .any(|v| v.to_str().is_ok_and(|v| v.contains(AUTH_CHALLENGE)))
        {
            return Err(CallError::Unauthorized(match self.key_variable {
                None => unauthorized(self.sidecar_name),
                Some(variable) => refused_key(self.sidecar_name, variable),
            }));
        }
        let mut body = BytesMut::new();
        while let Some(chunk) = response.chunk().await.map_err(classify)? {
            if body.len() + chunk.len() > self.max_response {
                return Err(CallError::Transport(format!(
                    "response exceeds {} bytes",
                    self.max_response
                )));
            }
            body.extend_from_slice(&chunk);
        }
        // A connector written outside Picsou may say it with the code alone.
        if let Some(variable) = self.key_variable
            && status == StatusCode::UNAUTHORIZED
            && serde_json::from_slice::<serde_json::Value>(&body)
                .is_ok_and(|answer| answer["detail"] == "UNAUTHORIZED")
        {
            let refused = refused_key(self.sidecar_name, variable);
            return Err(CallError::Unauthorized(refused));
        }
        Ok(RawResponse {
            status,
            headers,
            body: body.freeze(),
        })
    }
}

fn classify(error: reqwest::Error) -> CallError {
    if error.is_timeout() {
        CallError::Timeout
    } else if error.is_connect() || error.is_request() {
        CallError::Unreachable
    } else {
        CallError::Transport(error.without_url().to_string())
    }
}

/// SidecarAuthenticationException.
pub fn unauthorized(sidecar_name: &str) -> SyncError {
    SyncError::with_code(
        SIDECAR_UNAUTHORIZED,
        format!(
            "Picsou could not authenticate to the {sidecar_name} sidecar. The backend and the sidecar must share \
             the same APP_SIDECAR_API_KEY -- check that both containers were started with it."
        ),
    )
}

/// The same fault for a connector declared outside the repository, whose key is its own. Its
/// variable is for the log: the message reaches any member who signs in.
fn refused_key(connector: &str, variable: &str) -> SyncError {
    tracing::error!("The {connector} refused the key Picsou reads from {variable}");
    SyncError::with_code(
        SIDECAR_UNAUTHORIZED,
        format!(
            "Picsou could not authenticate to the {connector}. Its administrator must give both \
             the same key."
        ),
    )
}

/// SidecarClient: posts to one bank's sidecar and maps its failures onto that bank's codes.
#[derive(Clone)]
pub struct SidecarClient {
    http: SidecarHttp,
    bank: SidecarBank,
    /// How logs and messages name the sidecar.
    label: &'static str,
    attempt_expired: SidecarErrorCode,
    /// Whether a log may quote what the sidecar answered. Never for a connector declared outside
    /// the repository: its answers are a third party's text, and may repeat what a member typed.
    quotes_answers: bool,
}

impl SidecarClient {
    /// `attempt_expired` is what a 410 means for this client: AUTH_ATTEMPT_EXPIRED when the
    /// pending login is gone, SESSION_EXPIRED when a stored session died.
    pub fn new(state: &AppState, bank: SidecarBank, attempt_expired: SidecarErrorCode) -> Self {
        Self {
            http: SidecarHttp::new(state, bank.service_name(), bank.label()),
            bank,
            label: bank.label(),
            attempt_expired,
            quotes_answers: true,
        }
    }

    /// The client of a connector declared outside the repository, named `label`: it speaks the
    /// codes of [`SidecarBank::External`], and no log quotes its answers.
    pub fn external(
        http: SidecarHttp,
        label: &'static str,
        attempt_expired: SidecarErrorCode,
    ) -> Self {
        Self {
            http,
            bank: SidecarBank::External,
            label,
            attempt_expired,
            quotes_answers: false,
        }
    }

    pub fn bank(&self) -> SidecarBank {
        self.bank
    }

    /// POSTs `body` and decodes one object. `auth_failure` is what a bare 401 means for this
    /// call (the bank rejected the secret the user typed), None when it means nothing special.
    pub async fn post<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
        message: &str,
        auth_failure: Option<SidecarErrorCode>,
    ) -> Result<T, SyncError> {
        let response = self
            .post_raw(path, body, timeout)
            .await
            .map_err(|e| self.map_call_error(message, e))?;
        if !response.is_success() {
            return Err(self.map_status(message, &response, auth_failure));
        }
        self.decode(message, &response)?
            .ok_or_else(|| self.coded(SidecarErrorCode::UpstreamUnavailable, message))
    }

    /// POSTs `body` and decodes a non-empty array: these endpoints only answer once the sidecar
    /// has a complete snapshot, so an empty one means the scrape fell short.
    #[allow(clippy::too_many_arguments)]
    pub async fn post_for_list<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
        message: &str,
        empty_code: SidecarErrorCode,
        empty_message: &str,
    ) -> Result<Vec<T>, SyncError> {
        let response = self
            .post_raw(path, body, timeout)
            .await
            .map_err(|e| self.map_call_error(message, e))?;
        if !response.is_success() {
            return Err(self.map_status(message, &response, None));
        }
        match self.decode::<Vec<T>>(message, &response)? {
            Some(list) if !list.is_empty() => Ok(list),
            _ => Err(self.coded(empty_code, empty_message)),
        }
    }

    /// The answer whatever its status, for a caller that reads a status itself.
    pub async fn post_raw<B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<RawResponse, CallError> {
        self.http
            .send(Method::POST, path, Some(body), timeout)
            .await
    }

    /// The body as `T`; None for an empty body or a JSON null (Mono.empty()).
    pub fn decode<T: DeserializeOwned>(
        &self,
        message: &str,
        response: &RawResponse,
    ) -> Result<Option<T>, SyncError> {
        let Some(value) = self.decode_json(message, response)? else {
            return Ok(None);
        };
        serde_json::from_value(value).map(Some).map_err(|e| {
            if self.quotes_answers {
                tracing::error!(
                    "{message}: could not decode the {} sidecar answer: {e}",
                    self.label
                );
            } else {
                tracing::error!(
                    "{message}: the {} answer is outside the contract",
                    self.label
                );
            }
            self.coded(SidecarErrorCode::UpstreamUnavailable, message)
        })
    }

    /// A rotating read needs its session before decoding the financial fields.
    pub(super) fn decode_json(
        &self,
        message: &str,
        response: &RawResponse,
    ) -> Result<Option<serde_json::Value>, SyncError> {
        if response.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        let value: serde_json::Value = serde_json::from_slice(&response.body).map_err(|_| {
            tracing::error!(
                "{message}: the {} sidecar answered malformed JSON",
                self.label
            );
            self.coded(SidecarErrorCode::UpstreamUnavailable, message)
        })?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some(value))
    }

    /// mapError for a request that got no answer.
    pub fn map_call_error(&self, message: &str, error: CallError) -> SyncError {
        match error {
            CallError::Unauthorized(error) => error,
            CallError::Timeout => {
                tracing::warn!("{message}: sidecar request timed out");
                self.coded(
                    SidecarErrorCode::UpstreamUnavailable,
                    &format!("{} took too long to respond. Please try again.", self.label),
                )
            }
            CallError::Unreachable => {
                tracing::warn!("{message}: sidecar is unreachable");
                let mut error = self.coded(SidecarErrorCode::UpstreamUnavailable, message);
                // A missing in-process handler is a configuration error.
                error.transient = !self.http.native_configured;
                error
            }
            CallError::Transport(detail) => {
                tracing::error!("{message}: {detail}");
                self.coded(SidecarErrorCode::UpstreamUnavailable, message)
            }
        }
    }

    /// mapError for an error status: the declared detail code first, then what the status means.
    pub fn map_status(
        &self,
        message: &str,
        response: &RawResponse,
        auth_failure: Option<SidecarErrorCode>,
    ) -> SyncError {
        // A 502 also carries permanent errors such as PORTFOLIO_INCOMPLETE.
        // An unknown detail must never become retryable through the generic fallback.
        let gateway_outage = transient_gateway(response.status, &response.headers);
        if let Some(code) = self.response_code(response) {
            let mut error = self.declared(code, message);
            // Some sidecars translate a bank's 429 or refusal to a 502 with
            // this very detail. Only the adapter saw the original response.
            error.transient = gateway_outage
                && code == SidecarErrorCode::UpstreamUnavailable
                && response
                    .headers
                    .get(TRANSIENT_HEADER)
                    .is_some_and(|v| v == "1");
            return error;
        }
        if response.status == StatusCode::UNAUTHORIZED
            && let Some(code) = auth_failure
        {
            return self.declared(code, message);
        }
        if response.status == StatusCode::GONE {
            return self.declared(self.attempt_expired, message);
        }
        if response.status.is_server_error() {
            tracing::warn!(
                "{} sidecar returned status {}",
                self.label,
                response.status.as_u16()
            );
            let mut error = self.declared(SidecarErrorCode::UpstreamUnavailable, message);
            error.transient = gateway_outage && response.body.iter().all(u8::is_ascii_whitespace);
            return error;
        }
        tracing::error!("{message} (status {})", response.status.as_u16());
        self.coded(SidecarErrorCode::UpstreamUnavailable, message)
    }

    /// The code this bank declared in the body's `detail`; None when the body has none, is not
    /// JSON, or names a code the bank does not declare (its session table would refuse it).
    pub fn response_code(&self, response: &RawResponse) -> Option<SidecarErrorCode> {
        let Ok(body) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
            tracing::warn!(
                "Could not parse {} sidecar error response (status={})",
                self.label,
                response.status.as_u16()
            );
            return None;
        };
        let detail = body.get("detail").and_then(serde_json::Value::as_str);
        let Some(detail) = detail.filter(|d| !d.trim().is_empty()) else {
            tracing::debug!(
                "{} error response has no textual detail code (status={})",
                self.label,
                response.status.as_u16()
            );
            return None;
        };
        let declared = self.bank.parse(Some(detail));
        if declared.is_none() && self.quotes_answers {
            tracing::warn!(
                "{} sidecar returned unknown error code '{}'",
                self.label,
                detail.escape_debug()
            );
        } else if declared.is_none() {
            tracing::warn!("{} returned an error code outside the contract", self.label);
        }
        declared
    }

    pub fn coded(&self, code: SidecarErrorCode, message: &str) -> SyncError {
        SyncError::new(code, message)
    }

    /// The code with the bank's own wording for it.
    fn declared(&self, code: SidecarErrorCode, fallback: &str) -> SyncError {
        SyncError::new(code, self.bank.message(code).unwrap_or(fallback))
    }
}
