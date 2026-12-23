//! Linxea (assurance vie and PER), served in-process only: there is no Python sidecar.
//!
//! The client space (espaceclient.linxea.com) is a SPA over JSON APIs behind an OpenID Connect
//! server with PKCE. Nothing needs a browser: no captcha, no script challenge.
//! - `GET /health`
//! - `POST /initiate`  (`{identifier, password, sessionState?, allowMfa?}`) →
//!   `{mfaRequired: false, sessionState}` when the device is remembered, else
//!   `{processId, mfaRequired: true, mfaType: "EMAIL"}`; with `allowMfa: false` (the unattended
//!   re-login) no code is sent and the answer is `{mfaRequired: true, mfaType: "EMAIL"}`
//! - `POST /complete`  (`{processId, code}`) → `{sessionState}`
//! - `POST /cancel`    (`{processId}`) → 204
//! - `POST /portfolio` (`{sessionState}`) → `{sessionState, contracts}`
//!
//! Login: the credentials are posted to `connect/authorize`; a new device is sent to the e-mail
//! code page (`mfa_verification_token`), which Picsou asks to send the code, then verifies it with
//! "remember this device" ticked. The 30-day device cookie travels in the session state, so a
//! later login with stored credentials needs no code. The refresh token is rotated on every use
//! and lives about a day; the session state always carries the newest one.
//!
//! Neither a credential, a code, a token, a cookie, an upstream URL nor an amount is ever logged.

pub mod portfolio;

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::header::{ACCEPT, AUTHORIZATION, LOCATION};
use http::{Method, StatusCode};
use rand::RngExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

use self::portfolio::{ContractPayload, ID_RE, PortfolioError, build_contract, listed_contracts};
use crate::clock::{Clock, SystemClock};
use crate::native_sidecars::common::{
    MAX_RESPONSE_BYTES, MemoryCookieJar, PendingStore, ReadBodyError, StoredCookie,
    build_http_client, read_capped_bytes,
};
use crate::native_sidecars::{NativeError, NativeResponse, method_not_allowed, not_found};

pub const CLIENT_ID: &str = "db549155-8418-89be-84f8-0198361c48f7";
pub const SCOPE: &str = "openid profile email api offline_access";
pub const DEFAULT_IDP_BASE: &str = "https://identity-api.linxea.com/api/v1";
pub const DEFAULT_API_BASE: &str = "https://contracts-api.linxea.com/api/v2";
pub const DEFAULT_SPA_ORIGIN: &str = "https://espaceclient.linxea.com";
pub const REDIRECT_PATH: &str = "/authentification/callback";
pub const MFA_PATH: &str = "/authentification/mfa-verification";
/// The device cookie's name ends with a per-user suffix.
pub const DEVICE_COOKIE_PREFIX: &str = ".linxea.remember_device.";

pub const PENDING_TTL_SECONDS: u64 = 600;
pub const MAX_PENDING: usize = 16;
/// Linxea counts wrong codes itself (`remainingAttempts`); this caps what one attempt may try.
pub const MAX_CODE_ATTEMPTS: u32 = 5;
pub const MAX_SESSION_STATE_BYTES: usize = 16_384;
const MAX_DEVICE_COOKIES: usize = 8;
const MAX_HOPS: usize = 6;
pub const MAX_PAGES: u64 = 50;
const PAGE_SIZE: &str = "100";
const SESSION_STATE_VERSION: i64 = 1;
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";
/// OAuth errors that say the client or the request is wrong, not the member's password: blaming
/// the password would wipe every member's remembered credentials after an upstream change.
const PROTOCOL_ERRORS: &[&str] = &[
    "invalid_request",
    "invalid_client",
    "unauthorized_client",
    "unsupported_response_type",
    "invalid_scope",
    "invalid_grant",
];

static OTP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[0-9]{6}\z").expect("valid OTP regex"));
static ERROR_CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_]{1,64}\z").expect("valid error code regex"));
// A cookie name, value or path that can travel in a Cookie header unchanged (RFC 6265 cookie-octet).
static COOKIE_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[!#-+\--:<-\[\]-~]{1,4096}\z").expect("valid cookie regex"));
// Every API path the sidecar reads, whole: the member's token goes to nothing else.
static API_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\A(?:/users/[0-9A-Za-z-]{1,40}/contracts",
        r"|/contracts/[0-9A-Za-z-]{1,40}/(?:allocations|securities/informations|balance-entries|operations))\z",
    ))
    .expect("valid API path regex")
});

/// An outcome with a contract code; the reason is for logs and never holds secrets or upstream
/// text beyond a sanitized error code.
#[derive(Debug, Clone)]
struct LinxeaError {
    status: StatusCode,
    code: &'static str,
    reason: String,
}

impl LinxeaError {
    fn new(status: StatusCode, code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            status,
            code,
            reason: reason.into(),
        }
    }

    fn format(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "UPSTREAM_FORMAT_CHANGED", reason)
    }

    fn unavailable(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE", reason)
    }

    fn expired(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED", reason)
    }

    fn rate_limited(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", reason)
    }

    fn invalid_otp(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "INVALID_OTP", reason)
    }
}

impl From<PortfolioError> for LinxeaError {
    fn from(err: PortfolioError) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, err.code, err.message)
    }
}

// ─── Contract ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InitiateRequest {
    identifier: String,
    password: String,
    #[serde(default)]
    session_state: Option<String>,
    /// False on an unattended re-login: a login that needs the e-mail code then stops without
    /// asking Linxea to send one (nobody is there to type it) and answers `mfaRequired: true`
    /// without a process id.
    #[serde(default = "default_true")]
    allow_mfa: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompleteRequest {
    process_id: String,
    code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProcessRequest {
    process_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PortfolioRequest {
    session_state: String,
}

fn invalid_data() -> NativeError {
    NativeError::new(StatusCode::BAD_REQUEST, "INVALID_DATA")
}

fn parse_body<T: for<'de> Deserialize<'de>>(body: Option<Value>) -> Result<T, NativeError> {
    serde_json::from_value(body.unwrap_or(Value::Null)).map_err(|_| invalid_data())
}

fn bounded(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.chars().count())
}

fn process_id(raw: &str) -> Result<&str, NativeError> {
    if bounded(raw, 1, 100) {
        Ok(raw)
    } else {
        Err(invalid_data())
    }
}

/// The session handed to the backend, which encrypts it and passes it back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionState {
    pub v: i64,
    pub refresh_token: String,
    pub user_id: String,
    #[serde(default)]
    pub device_cookies: Vec<StoredCookie>,
}

impl SessionState {
    /// Refuses a state `parse_session` would refuse for its size, so a login or a refresh never
    /// hands back a session the next `/portfolio` cannot read.
    fn serialize(&self) -> Result<String, LinxeaError> {
        let raw = serde_json::to_string(self).expect("SessionState serializes");
        if raw.len() > MAX_SESSION_STATE_BYTES {
            return Err(LinxeaError::format("session state over its size cap"));
        }
        Ok(raw)
    }
}

fn device_cookie_valid(cookie: &StoredCookie) -> bool {
    cookie
        .name
        .strip_prefix(DEVICE_COOKIE_PREFIX)
        .is_some_and(|suffix| !suffix.is_empty())
        && COOKIE_TOKEN_RE.is_match(&cookie.name)
        && !cookie.name.contains('=')
        && COOKIE_TOKEN_RE.is_match(&cookie.value)
        && cookie.domain.trim_start_matches('.').contains('.')
        && cookie.domain.len() <= 253
        && cookie
            .domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && cookie.path.starts_with('/')
        && COOKIE_TOKEN_RE.is_match(&cookie.path)
}

pub fn parse_session(raw: &str) -> Result<SessionState, NativeError> {
    if raw.len() > MAX_SESSION_STATE_BYTES {
        return Err(invalid_data());
    }
    let state: SessionState = serde_json::from_str(raw).map_err(|_| invalid_data())?;
    let valid = state.v == SESSION_STATE_VERSION
        && !state.refresh_token.is_empty()
        && ID_RE.is_match(&state.user_id)
        && state.device_cookies.len() <= MAX_DEVICE_COOKIES
        && state.device_cookies.iter().all(device_cookie_valid);
    if valid {
        Ok(state)
    } else {
        Err(invalid_data())
    }
}

// ─── Configuration ──────────────────────────────────────────────────────────

/// Production defaults trust only Linxea's hosts over HTTPS on 443; tests point every base at a mock.
#[derive(Debug, Clone)]
pub struct LinxeaConfig {
    pub idp_base: String,
    pub api_base: String,
    pub spa_origin: String,
    pub trusted_hosts: HashSet<String>,
    pub allow_http: bool,
    pub request_timeout: Duration,
    pub route_deadline: Duration,
    pub portfolio_deadline: Duration,
    pub operations_budget: Duration,
    pub clock: Arc<dyn Clock>,
}

impl Default for LinxeaConfig {
    fn default() -> Self {
        Self {
            idp_base: DEFAULT_IDP_BASE.to_owned(),
            api_base: DEFAULT_API_BASE.to_owned(),
            spa_origin: DEFAULT_SPA_ORIGIN.to_owned(),
            trusted_hosts: ["identity-api.linxea.com", "espaceclient.linxea.com"]
                .map(str::to_owned)
                .into(),
            allow_http: false,
            request_timeout: Duration::from_secs(15),
            // Below the backend's 45 s login and 120 s portfolio timeouts, so it gets an answer.
            route_deadline: Duration::from_secs(40),
            portfolio_deadline: Duration::from_secs(100),
            // The optional history gets its own slice; past it, the valuation syncs without it.
            operations_budget: Duration::from_secs(20),
            clock: Arc::new(SystemClock),
        }
    }
}

impl LinxeaConfig {
    /// Every base on one mock server: `/idp`, `/api` and the SPA at its root.
    pub fn for_mock_server(base_url: &str) -> Self {
        let base = base_url.trim_end_matches('/');
        let host = Url::parse(base)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        Self {
            idp_base: format!("{base}/idp"),
            api_base: format!("{base}/api"),
            spa_origin: base.to_owned(),
            trusted_hosts: [host].into(),
            allow_http: true,
            ..Self::default()
        }
    }

    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    pub fn with_operations_budget(mut self, budget: Duration) -> Self {
        self.operations_budget = budget;
        self
    }

    pub fn with_portfolio_deadline(mut self, deadline: Duration) -> Self {
        self.portfolio_deadline = deadline;
        self
    }

    fn redirect_uri(&self) -> String {
        format!("{}{REDIRECT_PATH}", self.spa_origin)
    }
}

// ─── Sidecar ────────────────────────────────────────────────────────────────

/// A login waiting for its e-mail code.
struct PendingLogin {
    client: reqwest::Client,
    jar: Arc<MemoryCookieJar>,
    verifier: String,
    oauth_state: String,
    mfa_token: String,
    code_attempts: u32,
}

/// Where a login redirect leads.
enum Hop {
    /// Another step on the identity server: follow it.
    Fetch(Url),
    /// The SPA's callback, with the authorization code.
    Authorized(String),
    /// The SPA's e-mail code page, with its verification token.
    Mfa(String),
}

/// Releases a parked login unless disarmed; the store is async, so the release is spawned.
struct SlotGuard {
    sidecar: Option<NativeLinxea>,
    process_id: String,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        let (Some(sidecar), Ok(runtime)) =
            (self.sidecar.take(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        let process_id = std::mem::take(&mut self.process_id);
        runtime.spawn(async move {
            sidecar.inner.pending.cancel(&process_id).await;
        });
    }
}

struct Inner {
    config: LinxeaConfig,
    pending: PendingStore<PendingLogin>,
}

/// In-process Linxea connector, registered as `linxea-auth`.
#[derive(Clone)]
pub struct NativeLinxea {
    inner: Arc<Inner>,
}

impl Default for NativeLinxea {
    fn default() -> Self {
        Self::with_config(LinxeaConfig::default())
    }
}

impl NativeLinxea {
    pub fn with_config(config: LinxeaConfig) -> Self {
        let pending = PendingStore::with_clock(
            Duration::from_secs(PENDING_TTL_SECONDS),
            Some(MAX_PENDING),
            config.clock.clone(),
        );
        Self {
            inner: Arc::new(Inner { config, pending }),
        }
    }

    pub async fn call_raw(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<NativeResponse, NativeError> {
        if !matches!(
            path,
            "/health" | "/initiate" | "/complete" | "/cancel" | "/portfolio"
        ) {
            let (status, detail) = not_found();
            return Err(NativeError::new(status, detail));
        }
        let expected = if path == "/health" {
            Method::GET
        } else {
            Method::POST
        };
        if method != expected {
            let (status, detail) = method_not_allowed(&method);
            return Err(NativeError::new(status, detail));
        }
        match path {
            "/health" => Ok(NativeResponse::ok(json!({ "status": "ok" }))),
            "/initiate" => self.initiate(parse_body(body)?).await,
            "/complete" => self.complete(parse_body(body)?).await,
            "/cancel" => {
                let req: ProcessRequest = parse_body(body)?;
                self.inner
                    .pending
                    .cancel(process_id(&req.process_id)?)
                    .await;
                Ok(NativeResponse::no_content())
            }
            _ => self.portfolio(parse_body(body)?).await,
        }
    }

    async fn deadline<T>(
        step: &'static str,
        limit: Duration,
        fut: impl Future<Output = Result<T, LinxeaError>>,
    ) -> Result<T, NativeError> {
        match tokio::time::timeout(limit, fut).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => {
                tracing::warn!("Linxea {step} failed code={}: {}", err.code, err.reason);
                Err(NativeError::new(err.status, err.code))
            }
            Err(_) => {
                tracing::warn!("Linxea {step} took longer than {}s", limit.as_secs());
                Err(NativeError::new(
                    StatusCode::BAD_GATEWAY,
                    "UPSTREAM_UNAVAILABLE",
                ))
            }
        }
    }

    fn client(&self, jar: Arc<MemoryCookieJar>) -> Result<reqwest::Client, NativeError> {
        let origin = self.inner.config.spa_origin.as_str();
        let referer = format!("{origin}/");
        build_http_client(
            jar,
            USER_AGENT,
            self.inner.config.request_timeout,
            &[
                ("Accept-Language", "fr-FR,fr;q=0.9"),
                ("Origin", origin),
                ("Referer", &referer),
            ],
        )
    }

    /// Whether a cookie domain is one of the trusted hosts or a parent domain of one, never a
    /// bare top-level domain.
    fn trusted_domain(&self, domain: &str) -> bool {
        let domain = domain.trim_start_matches('.').to_ascii_lowercase();
        self.inner.config.trusted_hosts.iter().any(|host| {
            *host == domain || (domain.contains('.') && host.ends_with(&format!(".{domain}")))
        })
    }

    // ─── Routes ─────────────────────────────────────────────────────────────

    async fn initiate(&self, req: InitiateRequest) -> Result<NativeResponse, NativeError> {
        if !bounded(&req.identifier, 1, 254) || !bounded(&req.password, 1, 200) {
            return Err(invalid_data());
        }
        let jar = MemoryCookieJar::new();
        // A remembered device spares the e-mail code; a malformed old state only costs one.
        let restored: Vec<StoredCookie> = req
            .session_state
            .as_deref()
            .and_then(|s| parse_session(s).ok())
            .map(|previous| previous.device_cookies)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| self.trusted_domain(&c.domain))
            .collect();
        for cookie in &restored {
            jar.set(&cookie.name, &cookie.value, &cookie.domain, &cookie.path);
        }
        let client = self.client(jar.clone())?;
        let (verifier, challenge) = pkce();
        let oauth_state = random_urlsafe(24);
        let config = &self.inner.config;

        // One deadline for the whole route, which the backend gives 45 s.
        Self::deadline("login", config.route_deadline, async {
            let mut url = Url::parse(&format!("{}/connect/authorize", config.idp_base))
                .map_err(|_| LinxeaError::format("invalid identity base"))?;
            url.query_pairs_mut()
                .append_pair("client_id", CLIENT_ID)
                .append_pair("redirect_uri", &config.redirect_uri())
                .append_pair("response_type", "code")
                .append_pair("scope", SCOPE)
                .append_pair("state", &oauth_state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("nonce", &random_urlsafe(16))
                .append_pair(
                    "referrer",
                    &format!("{}/authentification", config.spa_origin),
                );
            let response = client
                .post(url)
                .form(&[
                    ("identifier", req.identifier.as_str()),
                    ("password", req.password.as_str()),
                ])
                .send()
                .await
                .map_err(|e| transport("credentials", &e))?;
            match self.follow(&client, response, &oauth_state).await? {
                Hop::Authorized(code) => {
                    let state = self
                        .session_from_code(&client, &jar, &code, &verifier)
                        .await?;
                    Ok(NativeResponse::ok(
                        json!({ "mfaRequired": false, "sessionState": state }),
                    ))
                }
                Hop::Mfa(_) if !req.allow_mfa => Ok(NativeResponse::ok(
                    json!({ "mfaRequired": true, "mfaType": "EMAIL" }),
                )),
                Hop::Mfa(mfa_token) => {
                    // The restored device was not recognised: drop it so the fresh one Linxea
                    // sets after the code is the only one the session keeps.
                    for cookie in &restored {
                        jar.remove(&cookie.name, &cookie.domain, &cookie.path);
                    }
                    self.park_and_send_code(
                        &client,
                        &jar,
                        verifier.clone(),
                        &oauth_state,
                        mfa_token,
                    )
                    .await
                }
                Hop::Fetch(_) => Err(LinxeaError::format("login did not land")),
            }
        })
        .await
    }

    /// Takes a pending slot, then asks Linxea for the code: a full store refuses the login up
    /// front, not after the member received a code nothing can use.
    async fn park_and_send_code(
        &self,
        client: &reqwest::Client,
        jar: &Arc<MemoryCookieJar>,
        verifier: String,
        oauth_state: &str,
        mfa_token: String,
    ) -> Result<NativeResponse, LinxeaError> {
        let process_id = Uuid::new_v4().to_string();
        let pending = PendingLogin {
            client: client.clone(),
            jar: jar.clone(),
            verifier,
            oauth_state: oauth_state.to_owned(),
            mfa_token: mfa_token.clone(),
            code_attempts: 0,
        };
        if !self.inner.pending.put(process_id.clone(), pending).await {
            return Err(LinxeaError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "UPSTREAM_UNAVAILABLE",
                "too many logins waiting for a code",
            ));
        }
        // Frees the slot if the route times out or the caller goes away while the code is sent.
        let mut slot = SlotGuard {
            sidecar: Some(self.clone()),
            process_id: process_id.clone(),
        };
        let sent = self.send_code(client, &mfa_token).await;
        if let Err(err) = sent {
            self.inner.pending.cancel(&process_id).await;
            slot.sidecar = None;
            return Err(err);
        }
        slot.sidecar = None;
        Ok(NativeResponse::ok(json!({
            "processId": process_id,
            "mfaRequired": true,
            "mfaType": "EMAIL",
        })))
    }

    async fn complete(&self, req: CompleteRequest) -> Result<NativeResponse, NativeError> {
        let process_id = process_id(&req.process_id)?.to_owned();
        if !OTP_RE.is_match(&req.code) {
            return Err(NativeError::new(StatusCode::BAD_REQUEST, "INVALID_OTP"));
        }
        let Some(mut lease) = self.inner.pending.take_lease(&process_id).await else {
            return Err(NativeError::new(StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED"));
        };
        let login = &lease.value;
        // One deadline for the code check and the token exchange together.
        let outcome = Self::deadline("code check", self.inner.config.route_deadline, async {
            let code = self
                .verify_code(
                    &login.client,
                    &login.mfa_token,
                    &req.code,
                    &login.oauth_state,
                )
                .await?;
            self.session_from_code(&login.client, &login.jar, &code, &login.verifier)
                .await
        })
        .await;
        match outcome {
            Ok(state) => Ok(NativeResponse::ok(json!({ "sessionState": state }))),
            Err(err) if err.detail == "INVALID_OTP" => {
                lease.value.code_attempts += 1;
                if lease.value.code_attempts >= MAX_CODE_ATTEMPTS {
                    return Err(NativeError::new(StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED"));
                }
                // A mistyped code keeps the attempt: the member retries with the same processId.
                self.inner
                    .pending
                    .repark_or_err(process_id, lease, "UPSTREAM_UNAVAILABLE")
                    .await?;
                Err(err)
            }
            Err(err) => Err(err),
        }
    }

    async fn portfolio(&self, req: PortfolioRequest) -> Result<NativeResponse, NativeError> {
        let session = parse_session(&req.session_state)?;
        let client = self.client(MemoryCookieJar::new())?;
        let portfolio_limit = self.inner.config.portfolio_deadline;
        let outer_deadline = tokio::time::Instant::now() + portfolio_limit;
        let body = Self::deadline("portfolio", portfolio_limit, async {
            let tokens = self
                .token(
                    &client,
                    &[
                        ("grant_type", "refresh_token"),
                        ("refresh_token", &session.refresh_token),
                    ],
                    "SESSION_EXPIRED",
                )
                .await?;
            let next = SessionState {
                refresh_token: tokens.refresh_token,
                ..session.clone()
            };
            let contracts = match self
                .read_contracts(
                    &client,
                    &tokens.access_token,
                    &session.user_id,
                    outer_deadline,
                )
                .await
            {
                Ok(contracts) => contracts,
                Err(err) => {
                    // The error contract carries no session: the rotated token is lost here, and
                    // the next sync logs in again (without a code while the device is remembered).
                    tracing::warn!("Linxea rotated the refresh token and the read failed");
                    return Err(err);
                }
            };
            Ok(json!({ "sessionState": next.serialize()?, "contracts": contracts }))
        })
        .await?;
        Ok(NativeResponse::ok(body))
    }

    // ─── Login ──────────────────────────────────────────────────────────────

    /// Resolves a redirect and says where it leads, without ever fetching a SPA page: only the
    /// identity server is followed, over HTTPS on its default port.
    fn hop(&self, base: &Url, location: &str, oauth_state: &str) -> Result<Hop, LinxeaError> {
        let config = &self.inner.config;
        if location.trim().is_empty() {
            return Err(LinxeaError::format("empty login redirect"));
        }
        let url = base
            .join(location)
            .map_err(|_| LinxeaError::format("login sent to an unparseable URL"))?;
        let scheme_ok = url.scheme() == "https" || (config.allow_http && url.scheme() == "http");
        let port_ok = config.allow_http || matches!(url.port(), None | Some(443));
        let host_ok = url
            .host_str()
            .is_some_and(|h| config.trusted_hosts.contains(h));
        if !scheme_ok
            || !port_ok
            || !host_ok
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(LinxeaError::format("login sent to an unexpected host"));
        }
        if url.as_str().starts_with(&format!("{}/", config.idp_base)) {
            return Ok(Hop::Fetch(url));
        }
        let spa = Url::parse(&config.spa_origin)
            .map_err(|_| LinxeaError::format("invalid SPA origin"))?;
        if url.origin() != spa.origin() {
            return Err(LinxeaError::format("login sent to an unexpected host"));
        }
        let query = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        if let Some(error) = query("error") {
            if !ERROR_CODE_RE.is_match(&error) {
                return Err(LinxeaError::format("login error=unreadable"));
            }
            if matches!(error.as_str(), "server_error" | "temporarily_unavailable") {
                return Err(LinxeaError::unavailable(format!("login error={error}")));
            }
            if PROTOCOL_ERRORS.contains(&error.as_str()) {
                return Err(LinxeaError::format(format!("login error={error}")));
            }
            return Err(LinxeaError::new(
                StatusCode::UNAUTHORIZED,
                "INVALID_CREDENTIALS",
                format!("login error={error}"),
            ));
        }
        match url.path() {
            MFA_PATH => {
                // Only the e-mail code is known; another second factor is not guessed at.
                if query("mfa_type").is_some_and(|t| !t.to_ascii_lowercase().contains("mail")) {
                    return Err(LinxeaError::new(
                        StatusCode::NOT_IMPLEMENTED,
                        "MFA_TYPE_UNSUPPORTED",
                        "second factor other than e-mail",
                    ));
                }
                query("mfa_verification_token")
                    .filter(|t| !t.is_empty())
                    .map(Hop::Mfa)
                    .ok_or_else(|| LinxeaError::format("code page without a verification token"))
            }
            REDIRECT_PATH => {
                if query("state").as_deref() != Some(oauth_state) {
                    return Err(LinxeaError::format("authorization state mismatch"));
                }
                query("code")
                    .filter(|c| !c.is_empty())
                    .map(Hop::Authorized)
                    .ok_or_else(|| LinxeaError::format("callback without a code"))
            }
            _ => Err(LinxeaError::format("login sent to an unexpected SPA page")),
        }
    }

    /// Follows the identity server's redirects until the login lands on the SPA; never returns
    /// [`Hop::Fetch`].
    async fn follow(
        &self,
        client: &reqwest::Client,
        mut response: reqwest::Response,
        oauth_state: &str,
    ) -> Result<Hop, LinxeaError> {
        for _ in 0..MAX_HOPS {
            let status = response.status();
            upstream(status, "login")?;
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok());
            let (true, Some(location)) = (status.is_redirection(), location) else {
                return Err(LinxeaError::format(format!(
                    "login answered {}",
                    status.as_u16()
                )));
            };
            match self.hop(response.url(), location, oauth_state)? {
                Hop::Fetch(url) => {
                    response = client
                        .get(url)
                        .send()
                        .await
                        .map_err(|e| transport("login", &e))?;
                }
                landed => return Ok(landed),
            }
        }
        Err(LinxeaError::format("too many login redirects"))
    }

    async fn send_code(
        &self,
        client: &reqwest::Client,
        mfa_token: &str,
    ) -> Result<(), LinxeaError> {
        let response = client
            .post(format!(
                "{}/mfa/email/send-verification-code",
                self.inner.config.idp_base
            ))
            .json(&json!({ "mfaVerificationToken": mfa_token }))
            .send()
            .await
            .map_err(|e| transport("code request", &e))?;
        let status = response.status();
        upstream(status, "code request")?;
        match status {
            s if s.is_success() => Ok(()),
            StatusCode::NOT_FOUND | StatusCode::GONE => Err(LinxeaError::expired(format!(
                "code request answered {}",
                status.as_u16()
            ))),
            StatusCode::LOCKED => Err(LinxeaError::rate_limited("code request locked")),
            s if s.is_client_error() => Err(LinxeaError::new(
                StatusCode::NOT_IMPLEMENTED,
                "MFA_TYPE_UNSUPPORTED",
                format!("e-mail code refused ({})", s.as_u16()),
            )),
            s => Err(LinxeaError::format(format!(
                "code request answered {}",
                s.as_u16()
            ))),
        }
    }

    async fn verify_code(
        &self,
        client: &reqwest::Client,
        mfa_token: &str,
        code: &str,
        oauth_state: &str,
    ) -> Result<String, LinxeaError> {
        let response = client
            .post(format!(
                "{}/mfa/verify/complete",
                self.inner.config.idp_base
            ))
            .json(
                &json!({ "code": code, "mfaVerificationToken": mfa_token, "rememberDevice": true }),
            )
            .send()
            .await
            .map_err(|e| transport("code check", &e))?;
        let status = response.status();
        upstream(status, "code check")?;
        match status {
            StatusCode::NOT_FOUND | StatusCode::GONE => {
                return Err(LinxeaError::expired("code page expired"));
            }
            StatusCode::LOCKED => return Err(LinxeaError::rate_limited("code check locked")),
            StatusCode::OK => {}
            // Only a 400 is a refused code; any other status means the endpoint changed.
            s @ StatusCode::BAD_REQUEST => {
                // A refusal may still say no attempt is left: that ends the attempt, no retry.
                let body = read_json(response, "code check")
                    .await
                    .unwrap_or(Value::Null);
                return Err(refused_code(&body, s));
            }
            s => {
                return Err(LinxeaError::format(format!(
                    "code check answered {}",
                    s.as_u16()
                )));
            }
        }
        let base = response.url().clone();
        let body = read_json(response, "code check").await?;
        match body.get("verified").and_then(Value::as_bool) {
            Some(true) => {}
            Some(false) => return Err(refused_code(&body, status)),
            None => return Err(LinxeaError::format("code check says nothing of the code")),
        }
        let redirect = body
            .get("redirectUri")
            .and_then(Value::as_str)
            .ok_or_else(|| LinxeaError::format("verified code without a redirect"))?;
        let landed = match self.hop(&base, redirect, oauth_state)? {
            Hop::Fetch(url) => {
                let response = client
                    .get(url)
                    .send()
                    .await
                    .map_err(|e| transport("login", &e))?;
                self.follow(client, response, oauth_state).await?
            }
            landed => landed,
        };
        match landed {
            Hop::Authorized(code) => Ok(code),
            _ => Err(LinxeaError::format("a second code was asked")),
        }
    }

    async fn session_from_code(
        &self,
        client: &reqwest::Client,
        jar: &MemoryCookieJar,
        code: &str,
        verifier: &str,
    ) -> Result<String, LinxeaError> {
        let redirect_uri = self.inner.config.redirect_uri();
        let tokens = self
            .token(
                client,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", &redirect_uri),
                    ("code_verifier", verifier),
                ],
                "AUTH_ATTEMPT_EXPIRED",
            )
            .await?;
        let user_id = jwt_subject(&tokens.access_token)?;
        let device_cookies: Vec<StoredCookie> = jar
            .snapshot()
            .into_iter()
            .filter(|c| device_cookie_valid(c) && self.trusted_domain(&c.domain))
            .take(MAX_DEVICE_COOKIES)
            .collect();
        SessionState {
            v: SESSION_STATE_VERSION,
            refresh_token: tokens.refresh_token,
            user_id,
            device_cookies,
        }
        .serialize()
    }

    async fn token(
        &self,
        client: &reqwest::Client,
        grant: &[(&str, &str)],
        refused: &'static str,
    ) -> Result<Tokens, LinxeaError> {
        let mut form = grant.to_vec();
        form.push(("client_id", CLIENT_ID));
        let response = client
            .post(format!("{}/connect/token", self.inner.config.idp_base))
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|e| transport("token", &e))?;
        let status = response.status();
        upstream(status, "token")?;
        if matches!(status, StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED) {
            let as_status = if refused == "SESSION_EXPIRED" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::GONE
            };
            return Err(LinxeaError::new(
                as_status,
                refused,
                format!("token grant refused ({})", status.as_u16()),
            ));
        }
        if status != StatusCode::OK {
            return Err(LinxeaError::format(format!(
                "token answered {}",
                status.as_u16()
            )));
        }
        let body = read_json(response, "token").await?;
        let field = |key: &str| {
            body.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| LinxeaError::format("token answer lacks a token"))
        };
        Ok(Tokens {
            access_token: field("access_token")?,
            refresh_token: field("refresh_token")?,
        })
    }

    // ─── Portfolio ──────────────────────────────────────────────────────────

    async fn read_contracts(
        &self,
        client: &reqwest::Client,
        token: &str,
        user_id: &str,
        outer_deadline: tokio::time::Instant,
    ) -> Result<Vec<ContractPayload>, LinxeaError> {
        let list = self
            .pages(client, token, &format!("/users/{user_id}/contracts"))
            .await?;
        let mut read = Vec::new();
        for listed in listed_contracts(&list)? {
            let base = format!("/contracts/{}", listed.id);
            let allocations = self
                .pages(client, token, &format!("{base}/allocations"))
                .await?;
            let securities = self
                .pages(client, token, &format!("{base}/securities/informations"))
                .await?;
            let entries = self
                .pages(client, token, &format!("{base}/balance-entries"))
                .await?;
            read.push((listed, allocations, securities, entries));
        }
        // The history is optional and shares one time slice across every contract, read after
        // the valuations: a failed or slow read keeps the stored operations, never fails a sync.
        // Cap it short of the outer portfolio deadline so slow optional reads cannot abort the
        // whole route (and drop the rotated refresh token).
        let margin = (self.inner.config.portfolio_deadline / 10).min(Duration::from_secs(1));
        let outer_cap = outer_deadline.checked_sub(margin).unwrap_or(outer_deadline);
        let deadline =
            (tokio::time::Instant::now() + self.inner.config.operations_budget).min(outer_cap);
        let mut contracts = Vec::new();
        for (listed, allocations, securities, entries) in read {
            let path = format!("/contracts/{}/operations", listed.id);
            // Past the budget, no request is even started for the remaining contracts.
            let outcome = if tokio::time::Instant::now() >= deadline {
                None
            } else {
                tokio::time::timeout_at(deadline, self.pages(client, token, &path))
                    .await
                    .ok()
            };
            let operations = match outcome {
                Some(Ok(items)) => Some(items),
                Some(Err(err)) => {
                    tracing::warn!("Linxea operations not read code={}", err.code);
                    None
                }
                None => {
                    tracing::warn!("Linxea operations not read: out of time");
                    None
                }
            };
            contracts.push(build_contract(
                &listed,
                &allocations,
                &securities,
                &entries,
                operations.as_deref(),
            )?);
        }
        Ok(contracts)
    }

    /// Every item of a paged list, or an error: a partial list never passes for the whole one.
    async fn pages(
        &self,
        client: &reqwest::Client,
        token: &str,
        path: &str,
    ) -> Result<Vec<Value>, LinxeaError> {
        if !API_PATH_RE.is_match(path) {
            // Nothing reaches the network: the path came out of a shape Picsou did not expect.
            return Err(LinxeaError::format("API path outside the allowed shapes"));
        }
        let mut items = Vec::new();
        let mut page: u64 = 1;
        let mut expected = None;
        loop {
            let response = client
                .get(format!("{}{path}", self.inner.config.api_base))
                .query(&[
                    ("page", page.to_string().as_str()),
                    ("itemsPerPage", PAGE_SIZE),
                ])
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| transport("API", &e))?;
            let status = response.status();
            upstream(status, "API")?;
            if status == StatusCode::UNAUTHORIZED {
                return Err(LinxeaError::new(
                    StatusCode::UNAUTHORIZED,
                    "SESSION_EXPIRED",
                    "API answered 401",
                ));
            }
            if status != StatusCode::OK {
                return Err(LinxeaError::format(format!(
                    "API answered {}",
                    status.as_u16()
                )));
            }
            let body = read_json(response, "API").await?;
            let number = |key: &str| {
                body.get(key)
                    .and_then(Value::as_u64)
                    .ok_or_else(|| LinxeaError::format(format!("API page has no {key}")))
            };
            let (total_pages, total_items) = (number("totalPageCount")?, number("totalItemCount")?);
            // A later zero page count would skip the page check and end the read early.
            let counts = (total_pages, total_items);
            if *expected.get_or_insert(counts) != counts || (total_pages == 0 && total_items != 0) {
                return Err(LinxeaError::new(
                    StatusCode::BAD_GATEWAY,
                    "PORTFOLIO_INCOMPLETE",
                    "paged list changed while read",
                ));
            }
            if total_pages > MAX_PAGES {
                return Err(LinxeaError::format("paged list longer than expected"));
            }
            if total_pages > 0 && number("page")? != page {
                return Err(LinxeaError::format("API answered another page"));
            }
            let batch = body
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| LinxeaError::format("API page has no items"))?;
            items.extend(batch.iter().cloned());
            if page >= total_pages {
                if total_items != items.len() as u64 {
                    return Err(LinxeaError::new(
                        StatusCode::BAD_GATEWAY,
                        "PORTFOLIO_INCOMPLETE",
                        "paged list lost items",
                    ));
                }
                return Ok(items);
            }
            page += 1;
        }
    }
}

struct Tokens {
    access_token: String,
    refresh_token: String,
}

// ─── Helpers ────────────────────────────────────────────────────────────────

/// A refused code: the attempt ends when Linxea says no try is left, else the member may retry.
fn refused_code(body: &Value, status: StatusCode) -> LinxeaError {
    match body.get("remainingAttempts").and_then(Value::as_i64) {
        Some(left) if left <= 0 => LinxeaError::expired("no code attempt left"),
        _ => LinxeaError::invalid_otp(format!("code refused ({})", status.as_u16())),
    }
}

/// The `sub` of the access token, which names the member in API paths. The token is not
/// verified: it is only ever sent back to the server that issued it.
fn jwt_subject(access_token: &str) -> Result<String, LinxeaError> {
    access_token
        .split('.')
        .nth(1)
        .and_then(|part| URL_SAFE_NO_PAD.decode(part.trim_end_matches('=')).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|claims| claims.get("sub")?.as_str().map(str::to_owned))
        .filter(|sub| ID_RE.is_match(sub))
        .ok_or_else(|| LinxeaError::format("access token names no usable member"))
}

fn upstream(status: StatusCode, what: &str) -> Result<(), LinxeaError> {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(LinxeaError::rate_limited(format!("{what} throttled")));
    }
    if status.is_server_error() {
        return Err(LinxeaError::unavailable(format!(
            "{what} answered {}",
            status.as_u16()
        )));
    }
    Ok(())
}

fn transport(what: &str, err: &reqwest::Error) -> LinxeaError {
    let kind = if err.is_timeout() {
        "timeout"
    } else if err.is_connect() {
        "connect"
    } else {
        "http"
    };
    LinxeaError::unavailable(format!("{what} unreachable ({kind})"))
}

async fn read_json(response: reqwest::Response, what: &str) -> Result<Value, LinxeaError> {
    let bytes = read_capped_bytes(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|err| match err {
            ReadBodyError::Transport(e) => transport(what, &e),
            ReadBodyError::TooLarge { limit } => {
                LinxeaError::format(format!("{what} exceeded {limit} bytes"))
            }
        })?;
    serde_json::from_slice(&bytes).map_err(|_| LinxeaError::format(format!("{what} is not JSON")))
}

fn random_urlsafe(byte_len: usize) -> String {
    let mut bytes = vec![0_u8; byte_len];
    rand::rng().fill(&mut bytes[..]);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce() -> (String, String) {
    let verifier = random_urlsafe(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, domain: &str, path: &str) -> StoredCookie {
        StoredCookie {
            name: name.to_owned(),
            value: value.to_owned(),
            domain: domain.to_owned(),
            path: path.to_owned(),
        }
    }

    #[test]
    fn production_redirects_stay_on_linxea_over_https_and_never_fetch_the_spa() {
        let sidecar = NativeLinxea::default();
        let base = Url::parse("https://identity-api.linxea.com/api/v1/connect/authorize").unwrap();
        let hop = |location: &str| sidecar.hop(&base, location, "st");
        assert!(matches!(
            hop("/api/v1/connect/authorize?x=1"),
            Ok(Hop::Fetch(_))
        ));
        assert!(matches!(
            hop("https://espaceclient.linxea.com/authentification/callback?code=c&state=st"),
            Ok(Hop::Authorized(c)) if c == "c"
        ));
        for refused in [
            "http://identity-api.linxea.com/api/v1/connect/authorize",
            "https://identity-api.linxea.com:8443/api/v1/connect/authorize",
            "https://user@identity-api.linxea.com/api/v1/connect/authorize",
            "https://attacker.example/api/v1/connect/authorize",
            "https://espaceclient.linxea.com/epargne",
            "https://espaceclient.linxea.com/authentification/callback?code=c&state=other",
            " ",
        ] {
            assert_eq!(
                hop(refused).err().map(|e| e.code),
                Some("UPSTREAM_FORMAT_CHANGED"),
                "{refused}"
            );
        }
        let error = |e: &str| {
            hop(&format!(
                "https://espaceclient.linxea.com/authentification?error={e}"
            ))
            .err()
            .map(|e| e.code)
        };
        assert_eq!(error("access_denied"), Some("INVALID_CREDENTIALS"));
        assert_eq!(error("invalid_client"), Some("UPSTREAM_FORMAT_CHANGED"));
        assert_eq!(error("server_error"), Some("UPSTREAM_UNAVAILABLE"));
        let sms = hop(
            "https://espaceclient.linxea.com/authentification/mfa-verification?mfa_verification_token=t&mfa_type=Sms",
        );
        assert_eq!(sms.err().map(|e| e.code), Some("MFA_TYPE_UNSUPPORTED"));
        let email = hop(
            "https://espaceclient.linxea.com/authentification/mfa-verification?mfa_verification_token=t&mfa_type=Email",
        );
        assert!(matches!(email, Ok(Hop::Mfa(t)) if t == "t"));
    }

    #[test]
    fn a_session_state_with_unsafe_or_too_many_cookies_is_refused() {
        let state = |cookies: Vec<StoredCookie>| {
            serde_json::to_string(&SessionState {
                v: 1,
                refresh_token: "r".to_owned(),
                user_id: "00000000-0000-4000-8000-0000000000aa".to_owned(),
                device_cookies: cookies,
            })
            .unwrap()
        };
        let good = cookie(".linxea.remember_device.abc", "v", "linxea.com", "/");
        assert!(parse_session(&state(vec![good.clone()])).is_ok());
        for bad in [
            cookie(".linxea.remember_device.", "v", "linxea.com", "/"),
            cookie("session", "v", "linxea.com", "/"),
            cookie(".linxea.remember_device.abc", "a;b", "linxea.com", "/"),
            cookie(".linxea.remember_device.abc", "v", "", "/"),
            cookie(".linxea.remember_device.abc", "v", "linxea.com", "relative"),
            cookie(".linxea.remember_device.abc", "v", "...", "/"),
            cookie(".linxea.remember_device.abc", "v", ".com", "/"),
            cookie(".linxea.remember_device.a=b", "v", "linxea.com", "/"),
        ] {
            assert!(parse_session(&state(vec![bad])).is_err());
        }
        assert!(parse_session(&state(vec![good; MAX_DEVICE_COOKIES + 1])).is_err());
        assert!(parse_session(&"x".repeat(MAX_SESSION_STATE_BYTES + 1)).is_err());
    }

    #[test]
    fn a_session_state_over_the_cap_is_never_handed_back() {
        let state = |token_len: usize| SessionState {
            v: 1,
            refresh_token: "r".repeat(token_len),
            user_id: "00000000-0000-4000-8000-0000000000aa".to_owned(),
            device_cookies: Vec::new(),
        };
        let fits = state(1_000).serialize().unwrap();
        assert!(parse_session(&fits).is_ok());
        assert!(state(MAX_SESSION_STATE_BYTES).serialize().is_err());
    }

    #[test]
    fn only_linxea_domains_and_known_api_paths_are_trusted() {
        let sidecar = NativeLinxea::default();
        assert!(sidecar.trusted_domain(".linxea.com"));
        assert!(sidecar.trusted_domain("identity-api.linxea.com"));
        for refused in ["com", ".com", "evil-linxea.com", "linxea.com.evil.example"] {
            assert!(!sidecar.trusted_domain(refused), "{refused}");
        }
        assert!(API_PATH_RE.is_match("/contracts/abc-1/allocations"));
        for refused in [
            "/contracts/../users/x/contracts",
            "/contracts/abc/allocations/../documents",
            "/contracts/abc/documents",
            "/users/x/contracts?all=1",
        ] {
            assert!(!API_PATH_RE.is_match(refused), "{refused}");
        }
    }

    #[test]
    fn a_refused_code_ends_the_attempt_only_when_no_try_is_left() {
        let code = |body: Value| refused_code(&body, StatusCode::OK).code;
        assert_eq!(
            code(json!({ "verified": false, "remainingAttempts": 2 })),
            "INVALID_OTP"
        );
        assert_eq!(code(json!({ "verified": false })), "INVALID_OTP");
        assert_eq!(
            code(json!({ "verified": false, "remainingAttempts": 0 })),
            "AUTH_ATTEMPT_EXPIRED"
        );
    }
}
