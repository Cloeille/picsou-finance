//! Native in-process Rust implementations of Picsou's 5 pure-HTTP bank sidecars
//! (DEGIRO, CMES, CIC, Natixis Interépargne, and BoursoBank).
//!
//! Each sidecar implements [`NativeSidecar`], matching the exact HTTP routes, JSON payloads,
//! status codes, and `{"detail": "..."}` error contract of its Python FastAPI counterpart.
//! When `<BANK>_AUTH_URL` is configured as `"native"` or `"native://<service>"`,
//! [`crate::connectors::sidecar::SidecarHttp`] dispatches directly in-process with zero
//! network hop.
//!
//! Sofidy (`sofidy-auth`) and Linxea (`linxea-auth`) are native only: they have no Python
//! counterpart and are always registered.

pub mod bourso;
pub mod cic;
pub mod cmes;
pub mod common;
pub mod degiro;
pub mod euro_info;
pub mod linxea;
pub mod natixis;
pub mod sofidy;

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::config::Config;

/// Successful JSON response from a native sidecar route.
#[derive(Debug, Clone)]
pub struct NativeResponse {
    pub status: StatusCode,
    pub body: Value,
}

impl NativeResponse {
    pub fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }

    pub fn no_content() -> Self {
        Self {
            status: StatusCode::NO_CONTENT,
            body: Value::Null,
        }
    }
}

/// An error returned by a native sidecar, matching FastAPI's HTTPException status + `{"detail": "..."}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSidecarError {
    pub status: StatusCode,
    pub detail: String,
    /// Kept separate from the public detail. A bank's 429 and 503 can both
    /// become the same 502 when converted to the sidecar contract.
    pub(crate) transient: bool,
}

pub type NativeError = NativeSidecarError;

/// Apply the same exclusions at the bank and the sidecar HTTP boundaries.
pub(crate) fn transient_gateway(status: StatusCode, headers: &http::HeaderMap) -> bool {
    matches!(
        status,
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
    ) && !headers.contains_key(http::header::RETRY_AFTER)
}

impl NativeSidecarError {
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
            transient: false,
        }
    }

    fn request_failed(error: &reqwest::Error) -> Self {
        let mut failure = Self::new(StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE");
        failure.transient = error.is_connect() && !error.is_timeout();
        failure
    }

    fn unavailable(status: StatusCode, headers: &http::HeaderMap) -> Self {
        let mut failure = Self::new(StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE");
        failure.transient = transient_gateway(status, headers);
        failure
    }

    pub fn into_tuple(self) -> (StatusCode, String) {
        (self.status, self.detail)
    }

    pub fn to_json_body(&self) -> Value {
        json!({ "detail": self.detail })
    }

    pub fn json_body(&self) -> Value {
        self.to_json_body()
    }
}

impl From<NativeSidecarError> for (StatusCode, String) {
    fn from(value: NativeSidecarError) -> Self {
        value.into_tuple()
    }
}

/// Common dispatch result for native sidecars.
pub type NativeCallResult = Result<Value, (StatusCode, String)>;

/// Standard error when a known path is called with an unsupported HTTP method.
pub fn method_not_allowed(_method: &Method) -> (StatusCode, String) {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        "METHOD_NOT_ALLOWED".to_owned(),
    )
}

/// Standard error when an unknown path is called on a native sidecar.
pub fn not_found() -> (StatusCode, String) {
    (StatusCode::NOT_FOUND, "NOT_FOUND".to_owned())
}

/// Dispatch interface implemented by every native in-process bank sidecar.
#[async_trait]
pub trait NativeSidecar: Send + Sync {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<Value, NativeSidecarError>;
}

#[async_trait]
impl NativeSidecar for natixis::NativeNatixis {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<Value, NativeSidecarError> {
        let opt = if body.is_null() { None } else { Some(body) };
        self.call_raw(method, path, opt).await.map(|r| r.body)
    }
}

#[async_trait]
impl NativeSidecar for linxea::NativeLinxea {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<Value, NativeSidecarError> {
        let opt = if body.is_null() { None } else { Some(body) };
        self.call_raw(method, path, opt).await.map(|r| r.body)
    }
}

#[async_trait]
impl NativeSidecar for bourso::NativeBourso {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<Value, NativeSidecarError> {
        let opt = if body.is_null() { None } else { Some(body) };
        self.call_raw(method, path, opt).await.map(|r| r.body)
    }
}

/// Process-local registry of native sidecar instances (holding each bank's pending MFA store).
#[derive(Clone, Default)]
pub struct NativeSidecars {
    handlers: HashMap<&'static str, Arc<dyn NativeSidecar>>,
}

impl NativeSidecars {
    pub fn from_config(config: &Config) -> Self {
        let mut registry = Self::default();
        registry.register(
            "degiro-auth",
            Arc::new(degiro::NativeDegiro::with_base_url(
                config.native_sidecar_url("degiro"),
            )),
        );
        registry.register(
            "cmes-auth",
            Arc::new(cmes::NativeCmes::with_base_urls(
                config.native_sidecar_url("cmes"),
                config.native_sidecar_url("cic-ere"),
            )),
        );
        registry.register(
            "sofidy-auth",
            Arc::new(sofidy::NativeSofidy::with_base_url(
                config.native_sidecar_url("sofidy"),
            )),
        );
        registry.register(
            "cic-auth",
            Arc::new(cic::NativeCic::with_base_urls(
                config.native_sidecar_url("cic"),
                config.native_sidecar_url("credit-mutuel"),
            )),
        );
        registry.register("natixis-auth", Arc::new(natixis::NativeNatixis::new()));
        // Linxea has no Python sidecar: it is always served in-process.
        registry.register("linxea-auth", Arc::new(linxea::NativeLinxea::default()));
        registry.register(
            "bourso-auth",
            Arc::new(bourso::NativeBourso::with_config(bourso::BoursoConfig {
                zone: config.timezone,
                ..bourso::BoursoConfig::default()
            })),
        );
        registry
    }

    pub fn register(&mut self, service: &'static str, handler: Arc<dyn NativeSidecar>) {
        self.handlers.insert(service, handler);
    }

    pub fn get(&self, service: &str) -> Option<Arc<dyn NativeSidecar>> {
        let canonical = canonical_service_name(service);
        self.handlers.get(canonical).cloned()
    }

    /// Resolves a `"native"` or `"native://<target>"` sidecar URL to its registered handler.
    pub fn resolve(&self, service: &str, configured_url: &str) -> Option<Arc<dyn NativeSidecar>> {
        let target = native_target(service, configured_url)?;
        self.get(target)
    }
}

/// Returns `true` if `url` asks for in-process native dispatch (`"native"` or `"native://..."`).
pub fn is_native_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.eq_ignore_ascii_case("native") || trimmed.to_ascii_lowercase().starts_with("native://")
}

/// Extracts the target service name from `"native"` or `"native://<target>"`.
pub fn native_target<'a>(default_service: &'a str, url: &'a str) -> Option<&'a str> {
    let trimmed = url.trim();
    if trimmed.eq_ignore_ascii_case("native") {
        return Some(default_service);
    }
    let rest = trimmed
        .strip_prefix("native://")
        .or_else(|| trimmed.strip_prefix("NATIVE://"))?;
    let target = rest.trim_end_matches('/');
    if target.is_empty() {
        Some(default_service)
    } else {
        Some(target)
    }
}

fn canonical_service_name(name: &str) -> &str {
    match name {
        "degiro" | "degiro-auth" => "degiro-auth",
        "cmes" | "cmes-auth" => "cmes-auth",
        "sofidy" | "sofidy-auth" => "sofidy-auth",
        "cic" | "cic-auth" => "cic-auth",
        "natixis" | "natixis-auth" => "natixis-auth",
        "bourso" | "bourso-auth" => "bourso-auth",
        "linxea" | "linxea-auth" => "linxea-auth",
        other => other,
    }
}
