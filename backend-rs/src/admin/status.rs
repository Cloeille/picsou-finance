//! InstanceStatusService and ReleaseCheckService: the admin instance check. The release check,
//! the session counts and the probes of the sidecars in use share one 3 s deadline (2 s per
//! probe); a failed probe is data, never an error response.

use std::sync::Mutex;
use std::time::Duration;

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::AppState;
use crate::connectors::external::ManifestState;
use crate::connectors::sidecar::session;
use crate::error::AppResult;
use crate::setup_auth::settings;
use crate::single_flight::SingleFlight;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const OVERALL_DEADLINE: Duration = Duration::from_secs(3);
const DEADLINE_MARGIN: Duration = Duration::from_millis(200);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);
const CACHE_TTL: chrono::Duration = chrono::Duration::hours(6);
const GITHUB_API: &str = "https://api.github.com";
const REPOSITORY: &str = "Cloeille/picsou-finance";
const BASE_PYTHON: &str = "sidecar-python";
const BASE_CHROMIUM: &str = "sidecar-chromium";
const BASE_CAMOUFOX: &str = "sidecar-camoufox";

/// How a sidecar's sessions are counted: rows of sidecar_session for a bank, or a table.
#[derive(Clone, Copy)]
enum Sessions {
    Bank(&'static str),
    Table(&'static str),
}

/// The sidecar registry: name, expected base image, where its sessions live.
const SIDECARS: &[(&str, &str, Sessions)] = &[
    ("bourso-auth", BASE_PYTHON, Sessions::Bank("BOURSO")),
    (
        "premiere-brique-auth",
        BASE_CAMOUFOX,
        Sessions::Bank("PREMIERE_BRIQUE"),
    ),
    ("cmes-auth", BASE_PYTHON, Sessions::Bank("CMES")),
    ("cic-auth", BASE_PYTHON, Sessions::Bank("CIC")),
    ("natixis-auth", BASE_PYTHON, Sessions::Bank("NATIXIS")),
    (
        "degiro-auth",
        BASE_PYTHON,
        Sessions::Table("degiro_session"),
    ),
    ("tr-auth", BASE_CHROMIUM, Sessions::Bank("TRADE_REPUBLIC")),
    (
        "caisse-epargne-auth",
        BASE_CHROMIUM,
        Sessions::Bank("CAISSE_EPARGNE"),
    ),
    (
        "banque-populaire-auth",
        BASE_CHROMIUM,
        Sessions::Bank("BANQUE_POPULAIRE"),
    ),
    (
        "bourse-direct-auth",
        BASE_CHROMIUM,
        Sessions::Bank("BOURSE_DIRECT"),
    ),
    ("amundi-auth", BASE_CHROMIUM, Sessions::Bank("AMUNDI")),
    ("fortuneo-auth", BASE_CHROMIUM, Sessions::Bank("FORTUNEO")),
    ("corum-auth", BASE_CHROMIUM, Sessions::Bank("CORUM")),
    ("lbp-auth", BASE_CHROMIUM, Sessions::Table("lbp_session")),
    ("amex-auth", BASE_PYTHON, Sessions::Bank("AMEX")),
    ("bnp-auth", BASE_CAMOUFOX, Sessions::Bank("BNP")),
    ("bricks-auth", BASE_CAMOUFOX, Sessions::Bank("BRICKS")),
    ("sg-auth", BASE_CHROMIUM, Sessions::Bank("SOCIETE_GENERALE")),
    (
        "revolut-auth",
        BASE_PYTHON,
        Sessions::Table("revolut_session"),
    ),
];

#[derive(Debug, Clone)]
struct Release {
    tag: String,
    url: String,
}

/// The latest release, cached six hours including failures, and the one-count-at-a-time flag.
#[derive(Default)]
pub struct Cache {
    release: Mutex<Option<(DateTime<Utc>, Option<Release>)>>,
    counting: SingleFlight,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseUpdate {
    latest_version: String,
    release_url: String,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum IssueCode {
    SidecarUnreachable,
    SidecarOutdated,
    /// The four states of a declared connector that is not ready (`connectors::external`):
    /// `sidecar` is then its id. Codes of their own, since what fixes them is not Picsou's
    /// images but a container of the operator's.
    ConnectorUnreachable,
    ConnectorUnauthorized,
    ConnectorIncompatible,
    ConnectorManifestInvalid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SidecarIssue {
    code: IssueCode,
    sidecar: &'static str,
    /// Always present, null when no base is declared.
    expected_base: Option<&'static str>,
    /// A declared connector's name, as its members' connections kept it: what they know it by.
    /// Absent for a built-in service, whose `sidecar` already names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceStatusResponse {
    current_version: String,
    /// Always present, null when there is nothing to show.
    update: Option<ReleaseUpdate>,
    issues: Vec<SidecarIssue>,
}

fn semver(version: &str) -> Option<[u64; 3]> {
    let v = version.trim();
    let v = v.strip_prefix('v').unwrap_or(v);
    let mut parts = v.split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (semver(latest), semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// The release in GitHub's answer. The link is built from the tag, never copied from the answer:
/// once the repository is renamed or transferred, `html_url` names its new home, and an install
/// from before the move would refuse it and never hear of a release again. The old address keeps
/// redirecting. The tag must be a plain version, since it goes into a link.
fn parse_release(node: &Value) -> Option<Release> {
    let tag = node.get("tag_name")?.as_str()?.trim();
    semver(tag)?;
    Some(Release {
        tag: tag.to_owned(),
        url: format!("https://github.com/{REPOSITORY}/releases/tag/{tag}"),
    })
}

/// `http` must follow redirects: GitHub answers 301 at the old address of a moved repository.
async fn fetch_release(http: &reqwest::Client, api: &str) -> Result<Release, String> {
    let response = http
        .get(format!("{api}/repos/{REPOSITORY}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "picsou-finance")
        .timeout(RELEASE_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "github release status {}",
            response.status().as_u16()
        ));
    }
    let node: Value = response.json().await.map_err(|e| e.to_string())?;
    parse_release(&node).ok_or_else(|| "github release without a plain version tag".into())
}

async fn release_update(state: &AppState, current: &str) -> Option<ReleaseUpdate> {
    if !state.config.update_check_enabled || semver(current).is_none() {
        return None;
    }
    let now = state.clock.now();
    let cached = state
        .admin
        .status
        .release
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|(at, _)| now - *at < CACHE_TTL);
    let release = match cached {
        Some((_, release)) => release,
        None => {
            let fetched = fetch_release(&state.http, GITHUB_API)
                .await
                .inspect_err(|e| tracing::info!("instance-status.release.fetch_failed err={e}"))
                .ok();
            *state
                .admin
                .status
                .release
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((state.clock.now(), fetched.clone()));
            fetched
        }
    };
    release
        .filter(|r| is_newer(&r.tag, current))
        .map(|r| ReleaseUpdate {
            latest_version: r.tag,
            release_url: r.url,
        })
}

async fn session_count(state: &AppState, sessions: Sessions) -> i64 {
    let result = match sessions {
        Sessions::Bank(bank) => {
            crate::db::query_scalar::<i64>("SELECT count(*) FROM sidecar_session WHERE bank = $1")
                .bind(bank)
                .fetch_one(&state.db)
                .await
        }
        Sessions::Table(table) => {
            crate::db::query_scalar::<i64>(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(&state.db)
                .await
        }
    };
    result.unwrap_or_else(|e| {
        tracing::warn!("instance-status.sidecar.count_failed err={e}");
        0
    })
}

async fn sidecar_url(state: &AppState, name: &str) -> String {
    let configured = state.config.sidecars.get(name).cloned().unwrap_or_default();
    if name == "bourso-auth" {
        return settings::read(state, settings::BOURSO_AUTH_URL)
            .await
            .ok()
            .flatten()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(configured);
    }
    configured
}

fn is_desktop_runtime(config: &crate::config::Config) -> bool {
    config.desktop_mode || config.desktop.trim().eq_ignore_ascii_case("true")
}

/// Evaluates a sidecar `/health` JSON body against the expected shared Docker base image.
/// Native Desktop WebView bridges answer `{"status": "ok", "webview": true}` instead of a
/// Docker base image and are never flagged as `SIDECAR_OUTDATED`.
fn health_issue(
    body: Option<&Value>,
    name: &'static str,
    expected: &'static str,
) -> Option<SidecarIssue> {
    if body.and_then(|v| v.get("webview")).and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let base = body
        .and_then(|v| {
            v.get("base")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_owned())
        })
        .filter(|s| !s.is_empty());
    (base.as_deref() != Some(expected)).then_some(SidecarIssue {
        code: IssueCode::SidecarOutdated,
        sidecar: name,
        expected_base: Some(expected),
        name: None,
    })
}

/// One in-use sidecar's health: unreachable, a non-2xx, or a base image other than expected.
async fn probe(
    state: &AppState,
    name: &'static str,
    expected: &'static str,
) -> Option<SidecarIssue> {
    let issue = |code| SidecarIssue {
        code,
        sidecar: name,
        expected_base: Some(expected),
        name: None,
    };
    let url = sidecar_url(state, name).await;
    if url.trim().is_empty() {
        return Some(issue(IssueCode::SidecarUnreachable));
    }
    if crate::native_sidecars::is_native_url(&url) {
        return state
            .connectors
            .native
            .resolve(name, &url)
            .is_none()
            .then(|| issue(IssueCode::SidecarUnreachable));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(PROBE_TIMEOUT)
        .timeout(PROBE_TIMEOUT)
        .build()
        .ok()?;
    let health = format!("{}/health", url.trim().trim_end_matches('/'));
    match client.get(&health).send().await {
        Ok(response) if response.status().is_success() => {
            let body = response.json::<Value>().await.ok();
            health_issue(body.as_ref(), name, expected)
        }
        Ok(response) => {
            tracing::info!(
                "instance-status.sidecar.unreachable name={name} status={}",
                response.status().as_u16()
            );
            Some(issue(IssueCode::SidecarUnreachable))
        }
        Err(e) => {
            tracing::info!(
                "instance-status.sidecar.unreachable name={name} err={}",
                e.without_url()
            );
            Some(issue(IssueCode::SidecarUnreachable))
        }
    }
}

async fn probe_in_use(state: &AppState) -> Vec<SidecarIssue> {
    let started = tokio::time::Instant::now();
    let cache = &state.admin.status;
    let Some(counting) = cache.counting.try_enter() else {
        tracing::info!("instance-status.counts.busy");
        return Vec::new();
    };
    let mut in_use = Vec::new();
    for (name, base, sessions) in SIDECARS {
        if session_count(state, *sessions).await > 0 {
            in_use.push((*name, *base));
        }
    }
    drop(counting);
    let probes = in_use
        .into_iter()
        .map(|(name, base)| probe(state, name, base));
    // Side by side: what is wrong with one hides nothing of the other. The connectors have what
    // the counts left of the deadline, short of its end, past which nothing at all is told.
    let until = started + OVERALL_DEADLINE - DEADLINE_MARGIN;
    let (probed, connectors) = tokio::join!(
        futures::future::join_all(probes),
        connectors_in_use(state, until),
    );
    let mut issues: Vec<SidecarIssue> = probed.into_iter().flatten().collect();
    issues.sort_by(|a, b| a.sidecar.cmp(b.sidecar));
    issues.extend(connectors);
    issues
}

/// The declared connectors a member is connected to and that are not ready, in the order of
/// the declaration. One nobody uses raises nothing, and a failed count raises nothing either.
/// Answers by `until`.
async fn connectors_in_use(state: &AppState, until: tokio::time::Instant) -> Vec<SidecarIssue> {
    let registry = &state.connectors.external;
    if registry.declared().is_empty() {
        return Vec::new();
    }
    let counted = tokio::time::timeout_at(until, session::external_connections(&state.db)).await;
    let Ok(Ok(connected)) = counted else {
        tracing::warn!("instance-status.connectors.count-failed");
        return Vec::new();
    };
    let read_by = until.min(tokio::time::Instant::now() + PROBE_TIMEOUT);
    let in_use = registry.declared().iter().filter_map(|connector| {
        let (_, name, _) = connected.iter().find(|(id, ..)| id == connector.id)?;
        Some(async move {
            // A slow one is read to its end beside this answer, which the next one then knows.
            let (own, asked) = (state.clone(), connector.clone());
            let read = tokio::spawn(async move {
                let registry = &own.connectors.external;
                registry.manifest(&asked, &own.clock).await
            });
            let read = tokio::time::timeout_at(read_by, read).await;
            // Not done in time says nothing by itself: what the last read said still holds.
            let read = read.ok().and_then(Result::ok);
            let read = read.or_else(|| registry.latest(connector.id));
            (connector, name, read)
        })
    });
    let mut issues = Vec::new();
    for (connector, name, manifest) in futures::future::join_all(in_use).await {
        let code = match manifest {
            Some(ManifestState::Ready(_)) | None => continue,
            Some(ManifestState::Unreachable) => IssueCode::ConnectorUnreachable,
            Some(ManifestState::Unauthorized) => IssueCode::ConnectorUnauthorized,
            Some(ManifestState::Incompatible(_)) => IssueCode::ConnectorIncompatible,
            Some(ManifestState::Invalid(_)) => IssueCode::ConnectorManifestInvalid,
        };
        issues.push(SidecarIssue {
            code,
            sidecar: connector.id,
            expected_base: None,
            name: name.clone(),
        });
    }
    issues
}

pub async fn instance_status(
    State(state): State<AppState>,
) -> AppResult<axum::Json<InstanceStatusResponse>> {
    let current = if state.config.app_version.trim().is_empty() {
        "dev".to_owned()
    } else {
        state.config.app_version.trim().to_owned()
    };
    if is_desktop_runtime(&state.config) {
        return Ok(axum::Json(InstanceStatusResponse {
            current_version: current,
            update: None,
            issues: Vec::new(),
        }));
    }
    let (update, issues) = tokio::join!(
        tokio::time::timeout(OVERALL_DEADLINE, release_update(&state, &current)),
        tokio::time::timeout(OVERALL_DEADLINE, probe_in_use(&state)),
    );
    Ok(axum::Json(InstanceStatusResponse {
        current_version: current,
        update: update.ok().flatten(),
        issues: issues.unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_plain_semver_only() {
        assert!(is_newer("v1.3.0", "1.2.9"));
        assert!(!is_newer("1.2.0", "1.2.0"));
        assert!(!is_newer("1.10.0-rc1", "1.2.0"));
        assert!(!is_newer("1.3.0", "dev"));
        assert!(is_newer("1.10.0", "1.9.9"));
    }

    #[tokio::test]
    async fn a_moved_repository_still_announces_its_releases() {
        // What GitHub does after a transfer: the old address redirects to the repository's id,
        // and the answer names the new owner.
        let app = axum::Router::new()
            .route(
                &format!("/repos/{REPOSITORY}/releases/latest"),
                axum::routing::get(|| async {
                    axum::response::Redirect::permanent("/repositories/1/releases/latest")
                }),
            )
            .route(
                "/repositories/1/releases/latest",
                axum::routing::get(|| async {
                    axum::Json(json!({
                        "tag_name": "9.9.9",
                        "html_url": "https://github.com/new-owner/new-name/releases/tag/9.9.9",
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let http = crate::http_client_builder().build().unwrap();
        let release = fetch_release(&http, &api).await.unwrap();
        assert_eq!(release.tag, "9.9.9");
        assert_eq!(
            release.url,
            format!("https://github.com/{REPOSITORY}/releases/tag/9.9.9")
        );
    }

    #[test]
    fn only_a_plain_version_reaches_the_release_link() {
        assert!(parse_release(&json!({ "tag_name": "v1.3.0" })).is_some());
        for tag in ["", "nightly-1", "1.2.3/../../evil", "1.2.3?x=1"] {
            assert!(
                parse_release(&json!({ "tag_name": tag })).is_none(),
                "{tag}"
            );
        }
        assert!(parse_release(&json!({})).is_none());
    }

    #[test]
    fn native_webview_health_is_never_flagged_as_outdated() {
        let webview_ok = json!({ "status": "ok", "webview": true });
        assert!(health_issue(Some(&webview_ok), "bnp-auth", BASE_CAMOUFOX).is_none());
        assert!(health_issue(Some(&webview_ok), "amex-auth", BASE_PYTHON).is_none());
        assert!(health_issue(Some(&webview_ok), "revolut-auth", BASE_PYTHON).is_none());

        let docker_ok = json!({ "status": "ok", "base": "sidecar-camoufox" });
        assert!(health_issue(Some(&docker_ok), "bnp-auth", BASE_CAMOUFOX).is_none());

        let docker_old = json!({ "status": "ok" });
        let issue = health_issue(Some(&docker_old), "bnp-auth", BASE_CAMOUFOX).unwrap();
        assert_eq!(issue.sidecar, "bnp-auth");
        assert!(matches!(issue.code, IssueCode::SidecarOutdated));
        assert_eq!(issue.expected_base, Some(BASE_CAMOUFOX));
    }
}
