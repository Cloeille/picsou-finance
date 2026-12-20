//! The app_setting keys the admin page writes, with the typed accessors other modules read, and
//! AdminController's settings endpoints.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::Auth;
use crate::crypto::CryptoEncryption;
use crate::error::{AppError, AppResult, Problem};
use crate::http::json::{Errors, Json, Path, Validate, null_as_false};
use crate::jobs::catch_up;
use crate::setup_auth::enable_banking::{self, EnableBankingSettings};
use crate::setup_auth::settings;
use crate::setup_auth::setup::INTEGRATIONS;

pub const AI_PROVIDER: &str = "ai.provider";
pub const AI_MODEL: &str = "ai.model";
pub const AI_BASE_URL: &str = "ai.base-url";
pub const AI_API_KEY: &str = "ai.api-key";
pub const AI_MAX_CONCURRENCY: &str = "ai.max-concurrency";
/// The outbound HTTP proxy the BoursoBank connector goes through, read by the sync side.
pub const BOURSO_PROXY_URL: &str = "bourso.proxy-url";

/// Wire protocol shared by one or more AI providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProtocol {
    OpenAiChat,
    AnthropicMessages,
    Ollama,
}

/// Static description of one AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiProviderSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub protocol: AiProtocol,
    pub default_base_url: Option<&'static str>,
    pub default_model: Option<&'static str>,
    pub key_required: bool,
    pub api_root_suffix: &'static str,
}

/// The configurable AI providers (AiProvider): default base URL, default model, key required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    OpenAi,
    OpenRouter,
    Anthropic,
    Ollama,
    Mistral,
    Gemini,
    Custom,
}

impl AiProvider {
    pub const ALL: [Self; 7] = [
        Self::OpenAi,
        Self::OpenRouter,
        Self::Anthropic,
        Self::Ollama,
        Self::Mistral,
        Self::Gemini,
        Self::Custom,
    ];

    pub const fn spec(self) -> &'static AiProviderSpec {
        match self {
            Self::OpenAi => &AiProviderSpec {
                key: "openai",
                name: "OPENAI",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://api.openai.com"),
                default_model: Some("gpt-4o-mini"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::OpenRouter => &AiProviderSpec {
                key: "openrouter",
                name: "OPENROUTER",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://openrouter.ai/api"),
                default_model: Some("anthropic/claude-3.5-haiku"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Anthropic => &AiProviderSpec {
                key: "anthropic",
                name: "ANTHROPIC",
                protocol: AiProtocol::AnthropicMessages,
                default_base_url: Some("https://api.anthropic.com"),
                default_model: Some("claude-haiku-4-5"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Ollama => &AiProviderSpec {
                key: "ollama",
                name: "OLLAMA",
                protocol: AiProtocol::Ollama,
                default_base_url: Some("http://ollama:11434"),
                default_model: Some("qwen3:0.6b"),
                key_required: false,
                api_root_suffix: "/api",
            },
            Self::Mistral => &AiProviderSpec {
                key: "mistral",
                name: "MISTRAL",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://api.mistral.ai"),
                default_model: Some("mistral-small-latest"),
                key_required: true,
                api_root_suffix: "/v1",
            },
            Self::Gemini => &AiProviderSpec {
                key: "gemini",
                name: "GEMINI",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
                default_model: Some("gemini-flash-latest"),
                key_required: true,
                api_root_suffix: "",
            },
            Self::Custom => &AiProviderSpec {
                key: "custom",
                name: "CUSTOM",
                protocol: AiProtocol::OpenAiChat,
                default_base_url: None,
                default_model: None,
                key_required: false,
                api_root_suffix: "/v1",
            },
        }
    }

    /// fromKey: blank or "none" is no provider; matching ignores case.
    pub fn from_key(key: Option<&str>) -> Option<Self> {
        let key = key?.trim();
        Self::ALL
            .into_iter()
            .find(|p| p.spec().key.eq_ignore_ascii_case(key))
    }

    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    pub const fn protocol(self) -> AiProtocol {
        self.spec().protocol
    }

    pub const fn default_base_url(self) -> Option<&'static str> {
        self.spec().default_base_url
    }

    pub const fn default_model(self) -> Option<&'static str> {
        self.spec().default_model
    }

    pub const fn key_required(self) -> bool {
        self.spec().key_required
    }

    pub fn api_root(self, base_url: &str) -> String {
        let base = base_url.trim().trim_end_matches('/');
        let suffix = self.spec().api_root_suffix;
        // "http://api" ends with "/api" only through the "//" of the scheme: that is a host.
        let has_suffix = base
            .strip_suffix(suffix)
            .is_some_and(|rest| !rest.ends_with(":/"));
        if suffix.is_empty() || has_suffix {
            base.to_owned()
        } else {
            format!("{base}{suffix}")
        }
    }
}

/// AiProviderConfig: the stored provider with its decrypted key.
#[derive(Clone)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub api_key: Option<String>,
    pub model: String,
    pub base_url: String,
}

impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("provider", &self.provider)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl AiConfig {
    pub fn effective_base_url(&self) -> String {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            self.provider
                .default_base_url()
                .unwrap_or_default()
                .to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    pub fn api_root(&self) -> String {
        self.provider.api_root(&self.effective_base_url())
    }

    pub fn effective_model(&self) -> String {
        let trimmed = self.model.trim();
        if trimmed.is_empty() {
            self.provider.default_model().unwrap_or_default().to_owned()
        } else {
            trimmed.to_owned()
        }
    }
}

async fn read_or_empty(state: &AppState, key: &str) -> Result<String, sqlx::Error> {
    Ok(settings::read(state, key).await?.unwrap_or_default())
}

/// AiConfigProvider.current: the stored AI configuration, None while AI is off.
pub async fn ai_config(state: &AppState) -> AppResult<Option<AiConfig>> {
    let Some(provider) = AiProvider::from_key(settings::read(state, AI_PROVIDER).await?.as_deref())
    else {
        return Ok(None);
    };
    let api_key = match settings::read(state, AI_API_KEY)
        .await?
        .filter(|k| !k.trim().is_empty())
    {
        Some(enc) => Some(state.crypto.decrypt(&enc)?),
        None => None,
    };
    Ok(Some(AiConfig {
        provider,
        api_key,
        model: read_or_empty(state, AI_MODEL).await?,
        base_url: read_or_empty(state, AI_BASE_URL).await?,
    }))
}

/// The AI job concurrency: 4 by default, clamped to 1..16.
pub async fn ai_max_concurrency(state: &AppState) -> Result<i32, sqlx::Error> {
    let value = settings::read(state, AI_MAX_CONCURRENCY)
        .await?
        .map_or(4, |v| v.trim().parse::<i32>().unwrap_or(4));
    Ok(value.clamp(1, 16))
}

fn integration_key(name: &str) -> String {
    format!("integration.{name}.enabled")
}

/// IntegrationsService.isEnabled: the stored wizard flag.
pub async fn integration_enabled(state: &AppState, key: &str) -> Result<bool, sqlx::Error> {
    Ok(settings::read(state, &integration_key(key))
        .await?
        .is_some_and(|v| settings::parse_bool(&v)))
}

async fn count(
    state: &AppState,
    sql: &str,
    bind: Option<&str>,
    member: Option<i64>,
) -> Result<i64, sqlx::Error> {
    let mut query = crate::db::query_scalar::<i64>(sql);
    if let Some(b) = bind {
        query = query.bind(b.to_owned());
    }
    if let Some(m) = member {
        query = query.bind(m);
    }
    query.fetch_one(&state.db).await
}

/// IntegrationsService.isEffectivelyEnabled: the stored flag, or a live configuration found
/// without any network call (env credentials, a login session).
pub async fn integration_effectively_enabled(
    state: &AppState,
    key: &str,
    member_id: i64,
) -> AppResult<bool> {
    if integration_enabled(state, key).await? {
        return Ok(true);
    }
    let sidecar_active = "SELECT count(*) FROM sidecar_session WHERE bank = $1 AND is_active";
    Ok(match key {
        "enablebanking" => {
            let eb = EnableBankingSettings::new(state);
            eb.application_id().await?.is_some()
                && eb.key_id().await?.is_some()
                && eb.redirect_uri().await?.is_some()
                && eb.private_key_present()
        }
        "traderepublic" => {
            count(
                state,
                "SELECT count(*) FROM sidecar_session WHERE bank = $1",
                Some("TRADE_REPUBLIC"),
                None,
            )
            .await?
                > 0
        }
        "finary" => count(state, "SELECT count(*) FROM finary_session", None, None).await? > 0,
        "boursedirect" => count(state, sidecar_active, Some("BOURSE_DIRECT"), None).await? > 0,
        "boursobank" => count(state, sidecar_active, Some("BOURSO"), None).await? > 0,
        "fortuneo" => count(
            state,
            "SELECT count(*) FROM sidecar_session WHERE bank = $1 AND member_id = $2 AND is_active",
            Some("FORTUNEO"),
            Some(member_id),
        )
        .await?
            > 0,
        "lbp" => {
            count(
                state,
                "SELECT count(*) FROM lbp_session WHERE member_id = $1 AND is_active",
                None,
                Some(member_id),
            )
            .await?
                > 0
        }
        _ => false,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SecuritySettings {
    allowed_origins: Vec<String>,
    secure_cookies: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnableBankingView {
    application_id: String,
    redirect_uri: String,
    private_key_present: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AiSettings {
    provider: String,
    model: String,
    base_url: String,
    api_key_present: bool,
    max_concurrency: i32,
}

/// The BoursoBank proxy as the admin page shows it: never the full URL nor its credentials.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BoursoNetworkSettings {
    proxy_configured: bool,
    proxy_host: Option<String>,
}

#[derive(Serialize)]
struct TelemetrySettings {
    available: bool,
    consent: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncScheduleSettings {
    times: Vec<String>,
    timezone: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResponse {
    security: SecuritySettings,
    enable_banking: EnableBankingView,
    integrations: serde_json::Map<String, serde_json::Value>,
    ai: AiSettings,
    bourso_network: BoursoNetworkSettings,
    telemetry: TelemetrySettings,
    sync_schedule: SyncScheduleSettings,
}

/// host[:port] of a stored proxy URL, for the admin page: never the full URL or its credentials.
/// None when the stored value is not a readable http(s) URL; callers keep "configured" true.
pub fn proxy_host(value: &str) -> Option<String> {
    let url = url::Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = match url.host()? {
        url::Host::Domain(host) => host.to_owned(),
        url::Host::Ipv4(host) => host.to_string(),
        // Keep brackets so an IPv6 host cannot be mistaken for host:port.
        url::Host::Ipv6(host) => format!("[{host}]"),
    };
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// The URL accepted by the admin endpoint: an explicit http(s) prefix, a host and no path beyond
/// `/`, query or fragment. Parsing normalises dot segments (WHATWG), so the returned string is the
/// canonical form the sidecar receives; a stored value cannot make a later sync fail on a
/// technicality.
pub fn canonical_proxy_url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.encode_utf16().count() > 512 {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none())
    .then(|| url.to_string())
}

pub fn valid_proxy_url(value: &str) -> bool {
    canonical_proxy_url(value).is_some()
}

pub async fn get_settings(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<axum::Json<SettingsResponse>> {
    let origins = settings::read(&state, settings::CORS_ALLOWED_ORIGINS)
        .await?
        .map(|s| s.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    let secure_cookies = settings::read(&state, settings::SECURE_COOKIES)
        .await?
        .is_some_and(|v| settings::parse_bool(&v));
    let eb = EnableBankingSettings::new(&state);
    let mut integrations = serde_json::Map::new();
    for name in INTEGRATIONS {
        integrations.insert(
            (*name).to_owned(),
            integration_effectively_enabled(&state, name, auth.user.member_id)
                .await?
                .into(),
        );
    }
    let provider = settings::read(&state, AI_PROVIDER)
        .await?
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "none".to_owned());
    let sync_times = catch_up::sync_times_or_default(
        settings::read(&state, catch_up::DAILY_SYNC_TIMES_KEY)
            .await?
            .as_deref(),
    )
    .iter()
    .map(|t| t.format("%H:%M").to_string())
    .collect();
    let stored_proxy = settings::read(&state, BOURSO_PROXY_URL)
        .await?
        .filter(|v| !v.trim().is_empty());
    let proxy_value = stored_proxy
        .as_deref()
        .and_then(|encrypted| state.crypto.decrypt(encrypted).ok());
    if stored_proxy.is_some() && proxy_value.is_none() {
        tracing::warn!("The stored BoursoBank proxy cannot be decrypted");
    }
    Ok(axum::Json(SettingsResponse {
        security: SecuritySettings {
            allowed_origins: origins,
            secure_cookies,
        },
        enable_banking: EnableBankingView {
            application_id: eb.application_id().await?.unwrap_or_default(),
            redirect_uri: eb.redirect_uri().await?.unwrap_or_default(),
            private_key_present: eb.private_key_present(),
        },
        integrations,
        ai: AiSettings {
            provider,
            model: read_or_empty(&state, AI_MODEL).await?,
            base_url: read_or_empty(&state, AI_BASE_URL).await?,
            api_key_present: settings::read(&state, AI_API_KEY)
                .await?
                .is_some_and(|k| !k.trim().is_empty()),
            max_concurrency: ai_max_concurrency(&state).await?,
        },
        bourso_network: BoursoNetworkSettings {
            proxy_configured: stored_proxy.is_some(),
            proxy_host: proxy_value.as_deref().and_then(proxy_host),
        },
        telemetry: TelemetrySettings {
            available: super::telemetry::is_available(&state),
            consent: super::telemetry::consent(&state).await?.as_str(),
        },
        sync_schedule: SyncScheduleSettings {
            times: sync_times,
            timezone: state.clock.zone().name().to_owned(),
        },
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityRequest {
    allowed_origins: Option<Vec<Option<String>>>,
    #[serde(default, deserialize_with = "null_as_false")]
    secure_cookies: bool,
}

impl Validate for SecurityRequest {
    fn validate(&self, e: &mut Errors) {
        match &self.allowed_origins {
            None => {
                e.not_null::<Vec<Option<String>>>("allowedOrigins", None);
            }
            Some(list) if list.is_empty() => {
                let message = e.default_message(
                    "size must be between 1 and 2147483647",
                    "la taille doit être comprise entre 1 et 2147483647",
                );
                e.add("allowedOrigins", message);
            }
            Some(_) => {}
        }
    }
}

/// SetupService.writeSecurity.
pub async fn update_security(
    State(state): State<AppState>,
    Json(req): Json<SecurityRequest>,
) -> AppResult<StatusCode> {
    let origins = req.allowed_origins.unwrap_or_default();
    if origins.is_empty() {
        return Err(AppError::BadRequest(
            "At least one allowed origin is required.".into(),
        ));
    }
    let Some(origins) = origins
        .into_iter()
        .collect::<Option<Vec<String>>>()
        .filter(|l| !l.iter().any(|o| o.contains('*')))
    else {
        return Err(AppError::BadRequest(
            "Wildcard origins are not allowed with credentialed CORS; list explicit origins."
                .into(),
        ));
    };
    settings::upsert_security(&state, settings::CORS_ALLOWED_ORIGINS, &origins.join(",")).await?;
    settings::upsert_security(
        &state,
        settings::SECURE_COOKIES,
        if req.secure_cookies { "true" } else { "false" },
    )
    .await?;
    tracing::info!(
        "setup.security.updated origins={} secure={}",
        origins.len(),
        req.secure_cookies
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct SyncScheduleRequest {
    times: Option<Vec<Option<String>>>,
}

impl SyncScheduleRequest {
    fn parsed(&self) -> Option<Vec<chrono::NaiveTime>> {
        let list: Vec<&str> = self
            .times
            .as_ref()?
            .iter()
            .map(Option::as_deref)
            .collect::<Option<_>>()?;
        catch_up::parse_sync_times(&list)
    }
}

impl Validate for SyncScheduleRequest {
    fn validate(&self, e: &mut Errors) {
        if self.parsed().is_none() {
            let message = e.default_message(
                "must hold 1 to 4 distinct times in the HH:MM format (00:00 to 23:59)",
                "doit contenir 1 à 4 horaires distincts au format HH:MM (de 00:00 à 23:59)",
            );
            e.add("times", message);
        }
    }
}

pub async fn update_sync_schedule(
    State(state): State<AppState>,
    Json(req): Json<SyncScheduleRequest>,
) -> AppResult<StatusCode> {
    let times = req.parsed().unwrap_or_default();
    let value = catch_up::format_sync_times(&times);
    settings::upsert(
        &state.db,
        catch_up::DAILY_SYNC_TIMES_KEY,
        &value,
        state.clock.now(),
    )
    .await?;
    tracing::info!("admin.sync_schedule.updated times={value}");
    Ok(StatusCode::NO_CONTENT)
}

// No Debug: the URL may carry proxy credentials.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoursoProxyRequest {
    proxy_url: Option<String>,
}

impl Validate for BoursoProxyRequest {
    fn validate(&self, e: &mut Errors) {
        let Some(raw) = self
            .proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        if raw.encode_utf16().count() > 512 {
            e.size("proxyUrl", Some(raw), 0, 512);
            return;
        }
        if !valid_proxy_url(raw) {
            let message = e.default_message(
                "must be an absolute http or https URL with a host and no path, query or fragment",
                "doit être une URL absolue http ou https avec un hôte, sans chemin, requête ni fragment",
            );
            e.add("proxyUrl", message);
        }
    }
}

/// SetupService.writeBoursoProxy: a null, empty or blank URL clears the stored proxy.
pub async fn update_bourso_proxy(
    State(state): State<AppState>,
    body: crate::identity::common::JsonBody<BoursoProxyRequest>,
) -> AppResult<StatusCode> {
    let mut errors = body.errors();
    let req = body.value;
    req.validate(&mut errors);
    errors.into_result()?;

    let value = req.proxy_url.as_deref().map(str::trim).unwrap_or_default();
    let stored = if value.is_empty() {
        String::new()
    } else {
        let canonical = canonical_proxy_url(value)
            .ok_or_else(|| AppError::BadRequest("Invalid proxy URL".to_owned()))?;
        encrypt(&state.crypto, &canonical)?
    };
    settings::upsert(&state.db, BOURSO_PROXY_URL, &stored, state.clock.now()).await?;
    // The URL may carry credentials: only whether one is set is logged.
    tracing::info!(
        "admin.bourso.proxy.updated configured={}",
        !value.is_empty()
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct TelemetryRequest {
    enabled: Option<bool>,
}

impl Validate for TelemetryRequest {
    fn validate(&self, e: &mut Errors) {
        e.not_null("enabled", self.enabled.as_ref());
    }
}

pub async fn update_telemetry(
    State(state): State<AppState>,
    Json(req): Json<TelemetryRequest>,
) -> AppResult<Response> {
    if !super::telemetry::set_enabled(&state, req.enabled.unwrap_or(false)).await? {
        return Ok(Problem::with_detail(
            StatusCode::CONFLICT,
            "Telemetry is not configured on this instance",
        )
        .into_response());
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorsReloaded {
    allowed_origins: Vec<String>,
}

/// SetupService.reloadCorsFromEnv: ALLOWED_ORIGINS wins once over the stored origins.
pub async fn reload_cors_from_env(
    State(state): State<AppState>,
) -> AppResult<axum::Json<CorsReloaded>> {
    let env = state.config.cors_allowed_origins.clone();
    if env.trim().is_empty() {
        return Err(AppError::BadRequest(
            "ALLOWED_ORIGINS env var is empty — set it before reloading.".into(),
        ));
    }
    let parsed: Vec<String> = env
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if parsed.is_empty() {
        return Err(AppError::BadRequest(
            "ALLOWED_ORIGINS env var contains no usable origins.".into(),
        ));
    }
    if parsed.iter().any(|o| o.contains('*')) {
        return Err(AppError::BadRequest(
            "Wildcard origins are not allowed with credentialed CORS.".into(),
        ));
    }
    settings::upsert_security(&state, settings::CORS_ALLOWED_ORIGINS, &parsed.join(",")).await?;
    tracing::info!(
        "setup.security.cors-reloaded-from-env origins={}",
        parsed.len()
    );
    Ok(axum::Json(CorsReloaded {
        allowed_origins: parsed,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnableBankingRequest {
    application_id: Option<String>,
    redirect_uri: Option<String>,
}

impl Validate for EnableBankingRequest {
    fn validate(&self, e: &mut Errors) {
        e.not_blank("applicationId", self.application_id.as_deref())
            .not_blank("redirectUri", self.redirect_uri.as_deref());
    }
}

pub async fn update_enable_banking(
    State(state): State<AppState>,
    Json(req): Json<EnableBankingRequest>,
) -> AppResult<StatusCode> {
    let app_id = req.application_id.unwrap_or_default();
    settings::upsert(
        &state.db,
        settings::ENABLEBANKING_APP_ID,
        &app_id,
        state.clock.now(),
    )
    .await?;
    settings::upsert(
        &state.db,
        settings::ENABLEBANKING_KEY_ID,
        &app_id,
        state.clock.now(),
    )
    .await?;
    settings::upsert(
        &state.db,
        settings::ENABLEBANKING_REDIRECT_URI,
        &req.redirect_uri.unwrap_or_default(),
        state.clock.now(),
    )
    .await?;
    tracing::info!("setup.integration.enablebanking.configured");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeypairResponse {
    public_key_pem: String,
    regenerated: bool,
}

/// The public PEM of the stored pair, generated only when none exists (no setup guard here).
pub async fn generate_keypair(
    State(state): State<AppState>,
) -> AppResult<axum::Json<KeypairResponse>> {
    let (public_key_pem, regenerated) = enable_banking::get_or_generate_public_pem(&state).await?;
    Ok(axum::Json(KeypairResponse {
        public_key_pem,
        regenerated,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest {
    private_pem: Option<String>,
}

impl Validate for ImportRequest {
    fn validate(&self, e: &mut Errors) {
        e.not_blank("privatePem", self.private_pem.as_deref());
    }
}

pub async fn import_private_key(
    State(state): State<AppState>,
    Json(req): Json<ImportRequest>,
) -> AppResult<Response> {
    match enable_banking::import_private_key(&state, &req.private_pem.unwrap_or_default())? {
        Ok(public_key_pem) => Ok(axum::Json(KeypairResponse {
            public_key_pem,
            regenerated: false,
        })
        .into_response()),
        Err(detail) => {
            Ok(Problem::with_detail(StatusCode::UNPROCESSABLE_ENTITY, detail).into_response())
        }
    }
}

/// Spring's boolean conversion of a request parameter.
pub fn parse_spring_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

pub async fn toggle_integration(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> AppResult<StatusCode> {
    let Some(raw) = query.get("enabled") else {
        return Err(AppError::BadRequest(
            "Required parameter 'enabled' is not present.".into(),
        ));
    };
    let Some(enabled) = parse_spring_bool(raw) else {
        return Err(AppError::BadRequest(format!(
            "Failed to convert 'enabled' with value: '{raw}'"
        )));
    };
    if !INTEGRATIONS.contains(&key.as_str()) {
        return Err(AppError::BadRequest(format!("Unknown integration: {key}")));
    }
    settings::upsert(
        &state.db,
        &integration_key(&key),
        if enabled { "true" } else { "false" },
        state.clock.now(),
    )
    .await?;
    tracing::info!(
        "setup.integration.{} key={key}",
        if enabled { "enabled" } else { "disabled" }
    );
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRequest {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub max_concurrency: Option<i32>,
}

impl Validate for AiRequest {
    fn validate(&self, e: &mut Errors) {
        e.not_blank("provider", self.provider.as_deref());
        if let Some(n) = self.max_concurrency {
            if n < 1 {
                let message = e.default_message(
                    "must be greater than or equal to 1",
                    "doit être supérieur ou égal à 1",
                );
                e.add("maxConcurrency", message);
            } else if n > 16 {
                let message = e.default_message(
                    "must be less than or equal to 16",
                    "doit être inférieur ou égal à 16",
                );
                e.add("maxConcurrency", message);
            }
        }
    }
}

fn encrypt(crypto: &CryptoEncryption, raw: &str) -> AppResult<String> {
    Ok(crypto.encrypt(raw)?)
}

/// AiConfigProvider.save: a blank key keeps the stored one only for the same provider;
/// turning AI off or switching providers clears it.
pub async fn update_ai(
    State(state): State<AppState>,
    body: crate::identity::common::JsonBody<AiRequest>,
) -> AppResult<StatusCode> {
    let mut errors = body.errors();
    let req = body.value;
    req.validate(&mut errors);
    if let Some(provider) = AiProvider::from_key(req.provider.as_deref()) {
        if provider.default_base_url().is_none() {
            errors.not_blank("baseUrl", req.base_url.as_deref());
        }
        if provider.default_model().is_none() {
            errors.not_blank("model", req.model.as_deref());
        }
    }
    errors.into_result()?;

    let provider = req.provider.unwrap_or_default();
    let next_provider = AiProvider::from_key(Some(&provider));
    // Serialize concurrent AI config saves and apply provider, base URL, and key atomically in
    // one transaction so overlapping writes can never pair an API key with a different origin.
    let _write_guard = state.admin.ai_config_write.lock().await;
    let mut tx = state.db.begin().await?;
    let saved_provider =
        AiProvider::from_key(settings::read_with(&mut tx, AI_PROVIDER).await?.as_deref());
    let saved_base_url = settings::read_with(&mut tx, AI_BASE_URL)
        .await?
        .unwrap_or_default();
    let saved_effective_base = {
        let trimmed = saved_base_url.trim();
        if !trimmed.is_empty() {
            trimmed
        } else {
            saved_provider
                .and_then(|p| p.default_base_url())
                .unwrap_or_default()
        }
    };
    let next_effective_base = req
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .or_else(|| next_provider.and_then(|p| p.default_base_url()))
        .unwrap_or_default();
    let host_changed = saved_provider != next_provider
        || !super::ai::same_origin(saved_effective_base, next_effective_base);
    let key = if next_provider.is_none() {
        Some(String::new())
    } else {
        match req.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            Some(raw) => Some(encrypt(&state.crypto, raw)?),
            None if host_changed => Some(String::new()),
            None => None,
        }
    };
    if host_changed {
        settings::upsert(&mut tx, AI_API_KEY, "", state.clock.now()).await?;
    }
    settings::upsert(&mut tx, AI_PROVIDER, &provider, state.clock.now()).await?;
    settings::upsert(
        &mut tx,
        AI_MODEL,
        req.model.as_deref().unwrap_or_default(),
        state.clock.now(),
    )
    .await?;
    settings::upsert(
        &mut tx,
        AI_BASE_URL,
        req.base_url.as_deref().unwrap_or_default(),
        state.clock.now(),
    )
    .await?;
    if let Some(key) = key {
        settings::upsert(&mut tx, AI_API_KEY, &key, state.clock.now()).await?;
    }
    if let Some(n) = req.max_concurrency {
        settings::upsert(
            &mut tx,
            AI_MAX_CONCURRENCY,
            &n.to_string(),
            state.clock.now(),
        )
        .await?;
    }
    tx.commit().await?;
    tracing::info!(
        "setup.ai.configured provider={}",
        crate::identity::common::log_safe(&provider)
    );
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_config_debug_redacts_api_key() {
        let with_key = AiConfig {
            provider: AiProvider::OpenAi,
            api_key: Some("sk-super-secret-value".to_owned()),
            model: "gpt-4o-mini".to_owned(),
            base_url: "https://api.openai.com".to_owned(),
        };
        let rendered = format!("{with_key:?}");
        assert!(!rendered.contains("sk-super-secret-value"));
        assert!(rendered.contains("Some(\"[REDACTED]\")"));

        let without_key = AiConfig {
            api_key: None,
            ..with_key
        };
        let rendered_none = format!("{without_key:?}");
        assert!(rendered_none.contains("api_key: None"));
    }

    #[test]
    fn ai_provider_from_key_matches_every_provider_case_insensitively() {
        assert_eq!(
            AiProvider::from_key(Some("openai")),
            Some(AiProvider::OpenAi)
        );
        assert_eq!(
            AiProvider::from_key(Some("openrouter")),
            Some(AiProvider::OpenRouter)
        );
        assert_eq!(
            AiProvider::from_key(Some("anthropic")),
            Some(AiProvider::Anthropic)
        );
        assert_eq!(
            AiProvider::from_key(Some("ollama")),
            Some(AiProvider::Ollama)
        );
        assert_eq!(
            AiProvider::from_key(Some("mistral")),
            Some(AiProvider::Mistral)
        );
        assert_eq!(
            AiProvider::from_key(Some(" MISTRAL ")),
            Some(AiProvider::Mistral)
        );
        assert_eq!(
            AiProvider::from_key(Some("gemini")),
            Some(AiProvider::Gemini)
        );
        assert_eq!(
            AiProvider::from_key(Some("GeMiNi")),
            Some(AiProvider::Gemini)
        );
        assert_eq!(
            AiProvider::from_key(Some("custom")),
            Some(AiProvider::Custom)
        );
        assert_eq!(
            AiProvider::from_key(Some("CUSTOM")),
            Some(AiProvider::Custom)
        );
        assert_eq!(AiProvider::from_key(Some("none")), None);
        assert_eq!(AiProvider::from_key(Some("unknown")), None);
        assert_eq!(AiProvider::from_key(Some("   ")), None);
        assert_eq!(AiProvider::from_key(None), None);
    }

    #[test]
    fn ai_provider_table_describes_defaults_keys_and_api_roots() {
        let cases = [
            (
                AiProvider::OpenAi,
                "OPENAI",
                AiProtocol::OpenAiChat,
                Some("https://api.openai.com"),
                Some("gpt-4o-mini"),
                true,
                "https://api.openai.com/v1",
            ),
            (
                AiProvider::OpenRouter,
                "OPENROUTER",
                AiProtocol::OpenAiChat,
                Some("https://openrouter.ai/api"),
                Some("anthropic/claude-3.5-haiku"),
                true,
                "https://openrouter.ai/api/v1",
            ),
            (
                AiProvider::Anthropic,
                "ANTHROPIC",
                AiProtocol::AnthropicMessages,
                Some("https://api.anthropic.com"),
                Some("claude-haiku-4-5"),
                true,
                "https://api.anthropic.com/v1",
            ),
            (
                AiProvider::Ollama,
                "OLLAMA",
                AiProtocol::Ollama,
                Some("http://ollama:11434"),
                Some("qwen3:0.6b"),
                false,
                "http://ollama:11434/api",
            ),
            (
                AiProvider::Mistral,
                "MISTRAL",
                AiProtocol::OpenAiChat,
                Some("https://api.mistral.ai"),
                Some("mistral-small-latest"),
                true,
                "https://api.mistral.ai/v1",
            ),
            (
                AiProvider::Gemini,
                "GEMINI",
                AiProtocol::OpenAiChat,
                Some("https://generativelanguage.googleapis.com/v1beta/openai"),
                Some("gemini-flash-latest"),
                true,
                "https://generativelanguage.googleapis.com/v1beta/openai",
            ),
            (
                AiProvider::Custom,
                "CUSTOM",
                AiProtocol::OpenAiChat,
                None,
                None,
                false,
                "https://llm.example/v1",
            ),
        ];

        assert_eq!(cases.len(), AiProvider::ALL.len());
        for (provider, name, protocol, base_url, model, key_required, expected_root) in cases {
            assert_eq!(provider.name(), name, "{provider:?}");
            assert_eq!(provider.protocol(), protocol, "{provider:?}");
            assert_eq!(provider.default_base_url(), base_url, "{provider:?}");
            assert_eq!(provider.default_model(), model, "{provider:?}");
            assert_eq!(provider.key_required(), key_required, "{provider:?}");
            let base = base_url.unwrap_or("https://llm.example/");
            assert_eq!(provider.api_root(base), expected_root, "{provider:?}");
        }
        assert_eq!(
            AiProvider::Gemini.api_root("https://generativelanguage.googleapis.com/v1beta/openai/"),
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
    }

    #[test]
    fn proxy_host_keeps_only_the_host_and_port() {
        assert_eq!(
            proxy_host("http://proxy.example:8080"),
            Some("proxy.example:8080".to_owned())
        );
        assert_eq!(
            proxy_host("https://alice:secret@proxy.example"),
            Some("proxy.example".to_owned())
        );
        assert_eq!(
            proxy_host("http://[::1]:8080"),
            Some("[::1]:8080".to_owned())
        );
        assert_eq!(proxy_host("not a url"), None);
        assert_eq!(proxy_host("ftp://proxy.example"), None);
        assert_eq!(proxy_host("https://"), None);
    }

    #[test]
    fn proxy_url_validation_is_strict_about_the_wire_form() {
        assert!(valid_proxy_url("http://proxy.example:8080"));
        assert!(valid_proxy_url("HTTPS://proxy.example"));
        assert!(valid_proxy_url("http://proxy.example/a/.."));
        assert_eq!(
            canonical_proxy_url("http://proxy.example/a/..").as_deref(),
            Some("http://proxy.example/")
        );
        assert!(!valid_proxy_url("http:proxy.example"));
        assert!(!valid_proxy_url("http://proxy.example/path"));
        assert!(!valid_proxy_url("http://proxy.example/?a=1"));
        assert!(!valid_proxy_url("http://proxy.example/#frag"));
        assert!(!valid_proxy_url("proxy.example:8080"));
    }

    #[test]
    fn api_root_does_not_duplicate_existing_suffix() {
        assert_eq!(AiProvider::Ollama.api_root("http://api"), "http://api/api");
        assert_eq!(
            AiProvider::OpenAi.api_root("http://localhost:1234/v1"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            AiProvider::OpenAi.api_root("http://localhost:1234/v1/"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            AiProvider::OpenAi.api_root("http://localhost:1234"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            AiProvider::Custom.api_root("http://localhost:1234/v1/"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            AiProvider::Gemini.api_root("https://generativelanguage.googleapis.com/v1beta/openai"),
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
        assert_eq!(
            AiProvider::Gemini.api_root("https://generativelanguage.googleapis.com/v1beta/openai/"),
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
        assert_eq!(
            AiProvider::Ollama.api_root("http://ollama:11434/api"),
            "http://ollama:11434/api"
        );
        assert_eq!(
            AiProvider::Ollama.api_root("http://ollama:11434/api/"),
            "http://ollama:11434/api"
        );
        assert_eq!(
            AiProvider::Ollama.api_root("http://ollama:11434"),
            "http://ollama:11434/api"
        );
    }
}
