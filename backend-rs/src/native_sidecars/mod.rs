//! Native in-process Rust bank connectors. DEGIRO, CMES, Natixis Interépargne
//! and BoursoBank still ship with a Python fallback.
//!
//! Each sidecar implements [`NativeSidecar`], matching the exact HTTP routes, JSON payloads,
//! status codes, and `{"detail": "..."}` error contract of its Python FastAPI counterpart.
//! When `<BANK>_AUTH_URL` is configured as `"native"` or `"native://<service>"`,
//! [`crate::connectors::sidecar::SidecarHttp`] dispatches directly in-process with zero
//! network hop.
//!
//! CIC and Crédit Mutuel (`cic-auth`), Sofidy (`sofidy-auth`) and Linxea (`linxea-auth`)
//! run in-process by default even when the other connectors use Python.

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
        let urls = &config.native_sidecar_urls;
        registry.register(
            "degiro-auth",
            Arc::new(degiro::NativeDegiro::with_base_url(urls.degiro.clone())),
        );
        registry.register(
            "cmes-auth",
            Arc::new(cmes::NativeCmes::with_base_urls(
                urls.cmes.clone(),
                urls.cic_ere.clone(),
            )),
        );
        registry.register(
            "sofidy-auth",
            Arc::new(sofidy::NativeSofidy::with_base_url(urls.sofidy.clone())),
        );
        registry.register(
            "cic-auth",
            Arc::new(cic::NativeCic::with_base_urls(
                urls.cic.clone(),
                urls.credit_mutuel.clone(),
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
        let service = service.to_ascii_lowercase();
        let canonical = canonical_service_name(&service);
        self.handlers.get(canonical).cloned()
    }

    /// Resolves a `"native"` or `"native://<target>"` sidecar URL to its registered handler.
    pub fn resolve(&self, service: &str, configured_url: &str) -> Option<Arc<dyn NativeSidecar>> {
        let target = native_target(service, configured_url)?;
        self.resolve_target(service, target)
    }

    /// Two adapters may accept the same login payload. A typo must never dispatch it
    /// to another bank, even when both handlers are installed and healthy.
    pub(crate) fn resolve_target(
        &self,
        service: &str,
        target: &str,
    ) -> Option<Arc<dyn NativeSidecar>> {
        let target = target.to_ascii_lowercase();
        let requested = canonical_service_name(&target);
        if requested != canonical_service_name(&service.to_ascii_lowercase()) {
            return None;
        }
        self.handlers.get(requested).cloned()
    }
}

/// Returns `true` if `url` asks for in-process native dispatch (`"native"` or `"native://..."`).
pub fn is_native_url(url: &str) -> bool {
    native_target("", url).is_some()
}

/// Extracts the target service name from `"native"` or `"native://<target>"`.
pub fn native_target<'a>(default_service: &'a str, url: &'a str) -> Option<&'a str> {
    let trimmed = url.trim();
    if trimmed.eq_ignore_ascii_case("native") {
        return Some(default_service);
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("native") {
        return None;
    }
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
