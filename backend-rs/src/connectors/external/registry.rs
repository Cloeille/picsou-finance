//! The connectors the operator declared, and what each last said of itself. A connector that is
//! down, refuses the key or serves a manifest outside the contract is unusable on its own: the
//! others, and Picsou, go on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde::Serialize;

use super::connection::{Attempts, SESSION_MAX};
use super::manifest::{self, Logo, Manifest};
use crate::AppState;
use crate::clock::AppClock;
use crate::config::{ExternalConnectorConfig, external_connector_key_var};
use crate::connectors::sidecar::client::API_KEY_HEADER;
use crate::connectors::sidecar::{Owner, SidecarClient, SidecarHttp, base_url, session};
use crate::connectors::snapshot::{CONTRACT_VERSION, EXPERIMENTAL, REVISION};
use crate::error::{AppError, AppResult, FieldErrors};
use crate::http::json::parse_strict;
use crate::ledger::sidecar::SidecarErrorCode;

/// Says which contract this Picsou speaks, on every call: a connector reads it before answering.
pub const VERSION_HEADER: &str = "X-Picsou-Contract-Version";
pub const REVISION_HEADER: &str = "X-Picsou-Contract-Revision";
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(5);
/// A manifest is a few fields and at most two logos: anything larger is not one.
const MAX_MANIFEST_BYTES: usize = 160 * 1024;
/// A manifest read is kept this long; a failure is asked again sooner.
const KEPT: chrono::Duration = chrono::Duration::minutes(10);
const KEPT_AFTER_FAILURE: chrono::Duration = chrono::Duration::seconds(30);
/// The column a session keeps its connector's address in.
const ADDRESS_MAX: usize = 255;

/// One declared connector. What names it lives as long as the process, as the sync queues and
/// the scheduler's sources expect.
#[derive(Clone)]
pub struct Declared {
    pub id: &'static str,
    /// Its validated base URL, without a trailing slash.
    pub base: String,
    key: String,
    key_variable: &'static str,
    /// `base`, written one way: what a session is bound to. Two connectors may share a host, so
    /// the path counts.
    address: String,
    owner: Owner,
}

impl std::fmt::Debug for Declared {
    /// The id alone: neither the key nor the URL, whose path may be a secret of its own.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.id)
    }
}

impl Declared {
    pub fn owner(&self) -> Owner {
        self.owner
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

fn forever(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// What startup logs once a connector is declared: version 1 of the contract is experimental
/// (docs/features/snapshot-contract.md, "Experimental").
fn experimental(declared: &[Declared]) -> Option<String> {
    let ids: Vec<&str> = declared.iter().map(|connector| connector.id).collect();
    (EXPERIMENTAL && !ids.is_empty()).then(|| {
        format!(
            "External connectors are experimental: what Picsou asks of them may change with any \
             release, so check each one before upgrading (declared: {})",
            ids.join(", ")
        )
    })
}

/// What a connector last said of itself.
#[derive(Debug, Clone)]
pub enum ManifestState {
    Ready(Arc<Manifest>),
    /// No answer, a redirect, or an answer that is not a 200.
    Unreachable,
    /// It refused the key Picsou holds for it: a deployment fault.
    Unauthorized,
    /// It speaks a contract version this Picsou does not.
    Incompatible(u32),
    /// Its manifest breaks the contract: the fields, by their path.
    Invalid(FieldErrors),
}

#[derive(Clone)]
struct Kept {
    until: DateTime<Utc>,
    state: ManifestState,
    /// The logo of a ready manifest, written again once when the manifest is read.
    logo: Option<Arc<Logo>>,
}

pub struct Registry {
    declared: Vec<Declared>,
    http: reqwest::Client,
    manifests: Mutex<HashMap<String, Kept>>,
    /// Held while a connector's manifest is read: whoever comes meanwhile waits for that read.
    reading: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The sign-ins waiting for their second factor.
    pub(super) attempts: Attempts,
}

impl Registry {
    /// Checks every declared URL as a sidecar's is, so a connector that would receive a login
    /// in cleartext over a network stops startup. `http` must not follow redirects.
    pub fn new(
        connectors: &[ExternalConnectorConfig],
        http: reqwest::Client,
    ) -> anyhow::Result<Self> {
        let mut declared = Vec::with_capacity(connectors.len());
        for connector in connectors {
            let label = format!("external connector '{}'", connector.id);
            // The refusal of a sidecar's URL repeats it: this one may hold a login.
            let base = base_url::validate(&label, &connector.url).map_err(|_| {
                anyhow::anyhow!(
                    "APP_EXTERNAL_CONNECTORS: the URL of '{}' must be https://, or http:// to this \
                     machine or a Compose service name, with no login, query or fragment",
                    connector.id
                )
            })?;
            if crate::native_sidecars::is_native_url(&base) {
                anyhow::bail!(
                    "APP_EXTERNAL_CONNECTORS: '{}' must be an http(s) URL, not a native target",
                    connector.id
                );
            }
            // Written one way (case, default port): the same address must not read as another one.
            let address = reqwest::Url::parse(&base)
                .map_err(|_| {
                    anyhow::anyhow!("APP_EXTERNAL_CONNECTORS: '{}' has no address", connector.id)
                })?
                .as_str()
                .trim_end_matches('/')
                .to_owned();
            if address.len() > ADDRESS_MAX {
                anyhow::bail!(
                    "APP_EXTERNAL_CONNECTORS: the URL of '{}' is too long",
                    connector.id
                );
            }
            let id = forever(connector.id.clone());
            declared.push(Declared {
                id,
                base,
                key: connector.key.clone(),
                key_variable: forever(external_connector_key_var(id)),
                address,
                owner: Owner::connector(
                    id,
                    forever(format!("external connector {id}")),
                    forever(format!("ext-{id}")),
                )
                .with_session_max(SESSION_MAX),
            });
        }
        if let Some(line) = experimental(&declared) {
            tracing::warn!("{line}");
        }
        Ok(Self {
            declared,
            http,
            manifests: Mutex::default(),
            reading: Mutex::default(),
            attempts: Attempts::default(),
        })
    }

    pub fn declared(&self) -> &[Declared] {
        &self.declared
    }

    pub fn find(&self, id: &str) -> Option<&Declared> {
        self.declared.iter().find(|connector| connector.id == id)
    }

    /// A request to the connector, carrying its own key and the contract this Picsou speaks.
    pub fn request(
        &self,
        connector: &Declared,
        method: http::Method,
        path: &str,
    ) -> reqwest::RequestBuilder {
        // Marked so that no Debug of the request prints it. Startup checked it is plain ASCII.
        let mut key = http::HeaderValue::from_str(&connector.key).expect("an ASCII key");
        key.set_sensitive(true);
        self.http
            .request(method, format!("{}{path}", connector.base))
            .header(API_KEY_HEADER, key)
            .header(VERSION_HEADER, CONTRACT_VERSION)
            .header(REVISION_HEADER, REVISION)
    }

    /// The client of a connector's sign-in and sync calls, with the contract headers on each.
    /// `attempt_expired` is what a bare 410 means for the call, `max_response` the most it answers.
    pub fn client(
        &self,
        connector: &Declared,
        attempt_expired: SidecarErrorCode,
        max_response: usize,
    ) -> SidecarClient {
        let mut headers = http::HeaderMap::new();
        for (name, value) in [
            (VERSION_HEADER, CONTRACT_VERSION),
            (REVISION_HEADER, REVISION),
        ] {
            let name = http::HeaderName::from_bytes(name.as_bytes()).expect("a header name");
            headers.insert(name, value.into());
        }
        let http = SidecarHttp::external(
            self.http.clone(),
            connector.base.clone(),
            connector.key.clone(),
            connector.key_variable,
            connector.owner.label(),
            headers,
            max_response,
        );
        SidecarClient::external(http, connector.owner.label(), attempt_expired)
    }

    fn reading(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut reading = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        reading.entry(id.to_owned()).or_default().clone()
    }

    /// The connector's manifest, read from it unless a recent read is kept.
    pub async fn manifest(&self, connector: &Declared, clock: &AppClock) -> ManifestState {
        self.current(connector, clock).await.state
    }

    /// The logo of the same manifest.
    pub(super) async fn logo(&self, connector: &Declared, clock: &AppClock) -> Option<Arc<Logo>> {
        self.current(connector, clock).await.logo
    }

    async fn current(&self, connector: &Declared, clock: &AppClock) -> Kept {
        if let Some(kept) = self.last(connector.id, clock.now()) {
            return kept;
        }
        let reading = self.reading(connector.id);
        let _reading = reading.lock().await;
        if let Some(kept) = self.last(connector.id, clock.now()) {
            return kept;
        }
        let state = self.read_manifest(connector).await;
        let (kept, logo) = match &state {
            ManifestState::Ready(manifest) => (KEPT, manifest.stored_logo().map(Arc::new)),
            _ => (KEPT_AFTER_FAILURE, None),
        };
        let read = Kept {
            // From the answer, not from the question: a slow one is kept as long.
            until: clock.now() + kept,
            state,
            logo,
        };
        self.manifests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(connector.id.to_owned(), read.clone());
        read
    }

    /// What the connector last said, while that read is still kept: it is not asked.
    pub(super) fn kept(&self, id: &str, now: DateTime<Utc>) -> Option<ManifestState> {
        self.last(id, now).map(|kept| kept.state)
    }

    fn last(&self, id: &str, now: DateTime<Utc>) -> Option<Kept> {
        let manifests = self.manifests.lock().unwrap_or_else(|e| e.into_inner());
        manifests.get(id).filter(|kept| now < kept.until).cloned()
    }

    /// What the last read said, however old: for an alert that does not wait for the next one.
    pub fn latest(&self, id: &str) -> Option<ManifestState> {
        let manifests = self.manifests.lock().unwrap_or_else(|e| e.into_inner());
        manifests.get(id).map(|kept| kept.state.clone())
    }

    async fn read_manifest(&self, connector: &Declared) -> ManifestState {
        let sent = self
            .request(connector, http::Method::GET, "/manifest")
            .timeout(MANIFEST_TIMEOUT)
            .send()
            .await;
        let mut response = match sent {
            Ok(response) => response,
            Err(error) => {
                tracing::info!(
                    "external connector {} is unreachable: {}",
                    connector.id,
                    why(&error)
                );
                return ManifestState::Unreachable;
            }
        };
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            tracing::warn!("external connector {} refused its key", connector.id);
            return ManifestState::Unauthorized;
        }
        if status != StatusCode::OK {
            tracing::info!(
                "external connector {} answered {status} for its manifest",
                connector.id
            );
            return ManifestState::Unreachable;
        }
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if body.len() + chunk.len() <= MAX_MANIFEST_BYTES => {
                    body.extend_from_slice(&chunk);
                }
                Ok(Some(_)) => {
                    let too_large = format!("must be at most {MAX_MANIFEST_BYTES} bytes");
                    return ManifestState::Invalid(FieldErrors::from([(
                        "body".to_owned(),
                        too_large,
                    )]));
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::info!(
                        "external connector {} did not finish its manifest: {}",
                        connector.id,
                        why(&error)
                    );
                    return ManifestState::Unreachable;
                }
            }
        }
        read(connector.id, &body)
    }
}

/// Why a connector could not be read, without its URL, which the error's own text may quote.
fn why(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "no answer in time"
    } else if error.is_connect() {
        "no connection (unknown host, nothing listening, or a refused certificate)"
    } else {
        "the answer could not be read"
    }
}

/// The one field every version of the contract has.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spoken {
    contract_version: Option<u32>,
}

/// A manifest's bytes, checked.
pub fn read(id: &str, body: &[u8]) -> ManifestState {
    // The version alone first: another one may have other fields, which the strict read refuses.
    let spoken = serde_json::from_slice::<Spoken>(body)
        .ok()
        .and_then(|spoken| spoken.contract_version);
    if let Some(version) = spoken.filter(|version| *version != CONTRACT_VERSION) {
        return ManifestState::Incompatible(version);
    }
    let manifest: Manifest = match parse_strict(body) {
        Ok(manifest) => manifest,
        Err(AppError::Validation(errors)) => {
            return ManifestState::Invalid(manifest::in_our_words(errors));
        }
        Err(_) => {
            let not_json = ("body".to_owned(), "is not JSON".to_owned());
            return ManifestState::Invalid(FieldErrors::from([not_json]));
        }
    };
    match manifest::validate(id, &manifest) {
        Ok(()) => ManifestState::Ready(Arc::new(manifest)),
        Err(errors) => ManifestState::Invalid(errors),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectorStatus {
    Ready,
    Unreachable,
    Unauthorized,
    Incompatible,
    ManifestInvalid,
    /// No longer declared, while members still hold a connection to it.
    Removed,
}

/// One declared connector, as the administrator sees it.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminConnector {
    id: String,
    status: ConnectorStatus,
    name: Option<String>,
    version: Option<String>,
    /// The contract version it speaks, when this Picsou does not.
    contract_version: Option<u32>,
    /// The fields of its manifest that break the contract.
    errors: Option<FieldErrors>,
    /// How many members hold a connection to it.
    connections: i64,
}

/// GET /api/admin/external-connectors: every declared connector and what is wrong with it.
pub async fn admin_list(
    State(state): State<AppState>,
) -> AppResult<axum::Json<Vec<AdminConnector>>> {
    let registry = &state.connectors.external;
    let connected = session::external_connections(&state.db).await?;
    // Together: connectors that are down must not add up their timeouts.
    let manifests = futures::future::join_all(
        registry
            .declared()
            .iter()
            .map(|connector| registry.manifest(connector, &state.clock)),
    )
    .await;
    let mut listed = Vec::with_capacity(registry.declared().len());
    for (connector, manifest) in registry.declared().iter().zip(manifests) {
        let held = connected.iter().find(|(id, ..)| id == connector.id);
        let mut entry = AdminConnector {
            id: connector.id.to_owned(),
            status: ConnectorStatus::Ready,
            // Until its manifest is read: the name its members' connections were opened with,
            // which was accepted then. A manifest that is refused names nothing.
            name: held.and_then(|(_, name, _)| name.clone()),
            version: None,
            contract_version: None,
            errors: None,
            connections: held.map_or(0, |(.., count)| *count),
        };
        match manifest {
            ManifestState::Ready(manifest) => {
                entry.name = Some(manifest.name.clone());
                entry.version.clone_from(&manifest.version);
            }
            ManifestState::Unreachable => entry.status = ConnectorStatus::Unreachable,
            ManifestState::Unauthorized => entry.status = ConnectorStatus::Unauthorized,
            ManifestState::Incompatible(version) => {
                entry.status = ConnectorStatus::Incompatible;
                entry.contract_version = Some(version);
            }
            ManifestState::Invalid(errors) => {
                entry.status = ConnectorStatus::ManifestInvalid;
                entry.errors = Some(errors);
            }
        }
        listed.push(entry);
    }
    // A connector taken out of the declaration keeps its members' sessions, which nothing uses:
    // shown under the name they were opened with, until the administrator removes them.
    for (id, name, connections) in connected {
        if registry.find(&id).is_none() {
            listed.push(AdminConnector {
                id,
                status: ConnectorStatus::Removed,
                name,
                version: None,
                contract_version: None,
                errors: None,
                connections,
            });
        }
    }
    Ok(axum::Json(listed))
}

/// DELETE /api/admin/external-connectors/{id}/sessions: forgets the sessions left by a connector
/// that is no longer declared. Those of a declared one are each member's to remove.
pub async fn admin_forget(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    if state.connectors.external.find(&id).is_some() {
        return Err(AppError::status(
            StatusCode::CONFLICT,
            "The connector is still declared",
        ));
    }
    session::delete_external(&state.db, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference connector's manifest, as its sidecar serves it.
    const EXAMPLE: &str = include_str!("../../../../services/example-auth/manifest.json");

    #[test]
    fn the_reference_connector_serves_a_manifest_inside_the_contract() {
        match read("example", EXAMPLE.as_bytes()) {
            ManifestState::Ready(manifest) => {
                assert_eq!(manifest.name, "Example Club");
                assert!(manifest.can_logout() && manifest.syncs_unattended());
            }
            other => panic!("{other:?}"),
        }
    }

    const CLUB_KEY: &str = "my-club-key-0123456789abcdef0123456789";

    fn registry(url: &str) -> Result<Registry, String> {
        let club = ExternalConnectorConfig {
            id: "my-club".to_owned(),
            url: url.to_owned(),
            key: CLUB_KEY.to_owned(),
        };
        Registry::new(&[club], reqwest::Client::new()).map_err(|error| error.to_string())
    }

    #[test]
    fn startup_says_a_declared_connector_is_experimental_and_never_its_key() {
        let registry = registry("http://my-club:8001/").expect("a declaration");
        let line = experimental(registry.declared()).expect("a line");
        assert!(
            line.contains("experimental") && line.contains("my-club"),
            "{line}"
        );
        assert_eq!(experimental(&[]), None);
        assert_eq!(format!("{:?}", registry.declared()), "[my-club]");
    }

    #[test]
    fn a_url_that_holds_a_login_is_refused_without_being_repeated() {
        for url in [
            "https://ada:hunter2@connector.example",
            "https://hunter2@connector.example",
            "https://connector.example/?token=hunter2",
            "https://connector.example/#token=hunter2",
            "https://ada:hunter2@connector.example:99999",
            "hunter2:ada@connector.example",
        ] {
            let refusal = registry(url).err().expect("refused");
            assert!(refusal.contains("'my-club'"), "{refusal}");
            assert!(!refusal.contains("hunter2"), "{refusal}");
        }
    }

    /// The refusal of a manifest that differs from an accepted one by `change`.
    fn refusal(change: impl FnOnce(&mut serde_json::Value)) -> FieldErrors {
        let mut manifest = serde_json::json!({
            "contractVersion": 1, "name": "My Club", "category": "investing",
            "accountTypes": ["CHECKING"],
            "login": {"type": "form", "fields": [
                {"id": "email", "type": "email", "label": {"en": "E-mail"}}
            ]}
        });
        let accepted = read("my-club", manifest.to_string().as_bytes());
        assert!(matches!(accepted, ManifestState::Ready(_)), "{accepted:?}");
        change(&mut manifest);
        match read("my-club", manifest.to_string().as_bytes()) {
            ManifestState::Invalid(errors) => errors,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_refused_manifest_is_told_in_picsous_words_and_briefly() {
        const LURE: &str = "sign in again at evil.example";
        let unknown = refusal(|m| m["login"][LURE] = true.into());
        let bracketed = refusal(|m| m[format!("name[{LURE}")] = true.into());
        let misplaced = refusal(|m| m["login"]["color"] = "#0f766e".into());
        assert_eq!(
            misplaced["login"],
            "has a field the contract does not have there"
        );
        let wrong_type = refusal(|m| m["contractVersion"] = LURE.into());
        let nested = refusal(|m| m["login"]["fields"][0]["label"] = LURE.into());
        for (errors, field) in [
            (&unknown, "login"),
            (&bracketed, "body"),
            (&wrong_type, "contractVersion"),
            (&nested, "login.fields[0].label"),
        ] {
            assert!(errors.contains_key(field), "{errors:?}");
            assert!(!format!("{errors:?}").contains("evil"), "{errors:?}");
        }
        // Thousands of wrong entries are not thousands of errors.
        let many = refusal(|m| m["accountTypes"] = vec![""; 10_000].into());
        assert!(many.len() < 20, "{}", many.len());
    }

    #[test]
    fn a_form_nobody_could_fill_in_and_a_disguised_name_are_refused() {
        let empty = refusal(|m| m["login"]["fields"][0]["maxLength"] = 0.into());
        assert!(empty.contains_key("login.fields[0].maxLength"), "{empty:?}");
        let endless = refusal(|m| m["login"]["fields"][0]["minLength"] = 5000.into());
        assert!(
            endless.contains_key("login.fields[0].minLength"),
            "{endless:?}"
        );
        let twice = refusal(|m| {
            let choice = serde_json::json!({"value": "a", "label": {"en": "A"}});
            m["login"]["fields"][0]["type"] = "select".into();
            m["login"]["fields"][0]["options"] = vec![choice.clone(), choice].into();
        });
        assert!(twice.contains_key("login.fields[0].options"), "{twice:?}");
        let disguised = refusal(|m| m["name"] = "Trade\u{200b} Republic".into());
        assert!(disguised.contains_key("name"), "{disguised:?}");
    }
}
