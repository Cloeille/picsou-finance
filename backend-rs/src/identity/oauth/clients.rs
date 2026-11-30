//! The oauth2_registered_client rows: the seeded picsou-ios client, RFC 7591 dynamic registration
//! for MCP clients (DynamicClientRegistrationController) and the consent screen's client lookup
//! (OAuthConsentController).

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use uuid::Uuid;

use super::{MCP_CLIENT_SETTING, jackson, to_local};
use crate::AppState;
use crate::error::{AppError, AppResult, Problem};
use crate::http::client_ip::ClientIp;
use crate::http::json::read_json;
use crate::http::rate_limit::policies;
use crate::identity::scopes;

const CLIENT_NAME_MAX_LENGTH: usize = 200;
const DELIMITED_COLUMN_MAX_LENGTH: usize = 1000;
const REDIRECT_URI_MAX_COUNT: usize = 10;
const REDIRECT_URI_MAX_LENGTH: usize = 512;

#[derive(Debug, Clone)]
pub struct RegisteredClient {
    pub id: String,
    pub client_id: String,
    pub client_name: String,
    pub authentication_methods: Vec<String>,
    pub grant_types: Vec<String>,
    pub redirect_uris: Vec<String>,
    pub scopes: Vec<String>,
    pub require_proof_key: bool,
    pub require_consent: bool,
    pub mcp: bool,
    pub access_token_ttl: i64,
}

#[derive(crate::db::DbFromRow)]
struct ClientRow {
    id: String,
    client_id: String,
    client_name: String,
    client_authentication_methods: String,
    authorization_grant_types: String,
    redirect_uris: Option<String>,
    scopes: String,
    client_settings: String,
    token_settings: String,
}

fn split(csv: &str) -> Vec<String> {
    csv.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl From<ClientRow> for RegisteredClient {
    fn from(r: ClientRow) -> Self {
        Self {
            require_proof_key: jackson::setting_bool(
                &r.client_settings,
                "settings.client.require-proof-key",
            ),
            require_consent: jackson::setting_bool(
                &r.client_settings,
                "settings.client.require-authorization-consent",
            ),
            mcp: jackson::setting_bool(&r.client_settings, MCP_CLIENT_SETTING),
            access_token_ttl: jackson::setting_seconds(
                &r.token_settings,
                "settings.token.access-token-time-to-live",
            )
            .unwrap_or(300),
            id: r.id,
            client_id: r.client_id,
            client_name: r.client_name,
            authentication_methods: split(&r.client_authentication_methods),
            grant_types: split(&r.authorization_grant_types),
            redirect_uris: split(r.redirect_uris.as_deref().unwrap_or_default()),
            scopes: split(&r.scopes),
        }
    }
}

const COLUMNS: &str = "id, client_id, client_name, client_authentication_methods, authorization_grant_types, \
    redirect_uris, scopes, client_settings, token_settings";

pub async fn find_by_client_id(
    state: &AppState,
    client_id: &str,
) -> Result<Option<RegisteredClient>, sqlx::Error> {
    let row: Option<ClientRow> = crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM oauth2_registered_client WHERE client_id = $1"
    ))
    .bind(client_id)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(Into::into))
}

pub async fn find_by_id(
    state: &AppState,
    id: &str,
) -> Result<Option<RegisteredClient>, sqlx::Error> {
    let row: Option<ClientRow> = crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM oauth2_registered_client WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(Into::into))
}

struct NewClient<'a> {
    client_id: &'a str,
    issued_at: NaiveDateTime,
    client_name: &'a str,
    redirect_uris: &'a [String],
    scopes: &'a [String],
    require_consent: bool,
    mcp: bool,
}

async fn insert(state: &AppState, client: NewClient<'_>) -> Result<String, sqlx::Error> {
    let id = Uuid::new_v4().to_string();
    let oauth = &state.config.oauth;
    crate::db::query(
        "INSERT INTO oauth2_registered_client (id, client_id, client_id_issued_at, client_secret, \
         client_secret_expires_at, client_name, client_authentication_methods, authorization_grant_types, \
         redirect_uris, post_logout_redirect_uris, scopes, client_settings, token_settings) \
         VALUES ($1, $2, $3, NULL, NULL, $4, 'none', 'refresh_token,authorization_code', $5, '', $6, $7, $8)",
    )
    .bind(&id)
    .bind(client.client_id)
    .bind(client.issued_at)
    .bind(client.client_name)
    .bind(client.redirect_uris.join(","))
    .bind(client.scopes.join(","))
    .bind(jackson::client_settings(client.require_consent, client.mcp))
    .bind(jackson::token_settings(
        oauth.access_token_ttl.as_secs(),
        oauth.refresh_token_ttl.as_secs(),
    ))
    .execute(&state.db)
    .await?;
    Ok(id)
}

/// seedIosClientRunner: the first-party public client, inserted once, never reset.
pub async fn seed_ios_client(state: &AppState) -> Result<(), sqlx::Error> {
    let client_id = state.config.oauth.client_id.clone();
    if find_by_client_id(state, &client_id).await?.is_some() {
        return Ok(());
    }
    let id = Uuid::new_v4().to_string();
    let issued_at = to_local(state, state.clock.now());
    insert(
        state,
        NewClient {
            client_id: &client_id,
            issued_at,
            client_name: &id,
            redirect_uris: std::slice::from_ref(&state.config.oauth.redirect_uri),
            scopes: &["read".to_owned(), "write".to_owned()],
            require_consent: false,
            mcp: false,
        },
    )
    .await?;
    // Spring's builder names an unnamed client after its id.
    crate::db::query("UPDATE oauth2_registered_client SET client_name = id WHERE client_id = $1")
        .bind(&client_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct RegistrationRequest {
    client_name: Option<String>,
    redirect_uris: Option<Vec<String>>,
    scope: Option<String>,
}

#[derive(Serialize)]
struct RegistrationResponse {
    client_id: String,
    client_id_issued_at: i64,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: &'static str,
    grant_types: [&'static str; 2],
    scope: String,
}

fn has_forbidden_redirect_uri_char(uri: &str) -> bool {
    uri.chars()
        .any(|c| c == ',' || c.is_whitespace() || c.is_control())
}

/// RFC 8252: https, or loopback http on 127.0.0.1 or localhost; never a custom scheme.
/// Rejects entries that would split or trim differently once stored as comma-delimited text,
/// and caps both entry count and per-entry / combined length.
fn validate_redirect_uris(uris: Option<Vec<String>>) -> AppResult<Vec<String>> {
    let uris = uris.unwrap_or_default();
    if uris.is_empty() {
        return Err(AppError::BadRequest(
            "redirect_uris must contain at least one URI".into(),
        ));
    }
    if uris.len() > REDIRECT_URI_MAX_COUNT {
        return Err(AppError::BadRequest(format!(
            "redirect_uris exceeds the maximum count of {REDIRECT_URI_MAX_COUNT}"
        )));
    }
    for uri in &uris {
        if uri.len() > REDIRECT_URI_MAX_LENGTH {
            return Err(AppError::BadRequest(format!(
                "redirect_uris entry exceeds the maximum length of {REDIRECT_URI_MAX_LENGTH}"
            )));
        }
        if has_forbidden_redirect_uri_char(uri) {
            return Err(AppError::BadRequest(
                "redirect_uris must not contain commas, whitespace, or control characters".into(),
            ));
        }
        let parsed = url::Url::parse(uri).ok().filter(|u| u.fragment().is_none());
        let Some(parsed) = parsed else {
            return Err(AppError::BadRequest(format!(
                "Malformed redirect_uris entry: {uri}"
            )));
        };
        let allowed = match parsed.scheme() {
            "https" => true,
            "http" => parsed
                .host_str()
                .is_some_and(|h| h == "127.0.0.1" || h.eq_ignore_ascii_case("localhost")),
            _ => false,
        };
        if !allowed {
            return Err(AppError::BadRequest(format!(
                "redirect_uris entry must be https:// or a loopback http://127.0.0.1 / http://localhost URI: {uri}"
            )));
        }
    }
    if uris.join(",").encode_utf16().count() > DELIMITED_COLUMN_MAX_LENGTH {
        return Err(AppError::BadRequest(format!(
            "redirect_uris exceeds the maximum combined length of {DELIMITED_COLUMN_MAX_LENGTH}"
        )));
    }
    Ok(uris)
}

fn resolve_scopes(requested: Option<&str>) -> AppResult<Vec<String>> {
    let Some(raw) = requested.filter(|s| !s.trim().is_empty()) else {
        return Ok(scopes::default_read()
            .into_iter()
            .map(str::to_owned)
            .collect());
    };
    let mut out: Vec<String> = Vec::new();
    for scope in raw.split_whitespace() {
        if !out.iter().any(|s| s == scope) {
            out.push(scope.to_owned());
        }
    }
    if let Some(unknown) = out.iter().find(|s| !scopes::is_known(s)) {
        return Err(AppError::BadRequest(format!("Unknown scope: {unknown}")));
    }
    Ok(out)
}

pub async fn register(
    State(state): State<AppState>,
    ip: ClientIp,
    request: axum::extract::Request,
) -> AppResult<Response> {
    if !state
        .limits
        .try_consume(&policies::OAUTH_REGISTER, &ip.as_java_string())
    {
        return Ok(Problem::with_detail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many client registrations. Try again later.",
        )
        .into_response());
    }
    let body: RegistrationRequest = read_json(request, &()).await?;
    let redirect_uris = validate_redirect_uris(body.redirect_uris)?;
    let scopes = resolve_scopes(body.scope.as_deref())?;
    let client_name = body
        .client_name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Remote MCP client".to_owned());
    if client_name.encode_utf16().count() > CLIENT_NAME_MAX_LENGTH {
        return Err(AppError::BadRequest(format!(
            "client_name exceeds the maximum length of {CLIENT_NAME_MAX_LENGTH}"
        )));
    }
    if scopes.join(",").encode_utf16().count() > DELIMITED_COLUMN_MAX_LENGTH {
        return Err(AppError::BadRequest(format!(
            "scope exceeds the maximum combined length of {DELIMITED_COLUMN_MAX_LENGTH}"
        )));
    }
    let client_id = Uuid::new_v4().to_string();
    let issued_at = state.clock.now();
    insert(
        &state,
        NewClient {
            client_id: &client_id,
            issued_at: to_local(&state, issued_at),
            client_name: &client_name,
            redirect_uris: &redirect_uris,
            scopes: &scopes,
            require_consent: true,
            mcp: true,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(RegistrationResponse {
            client_id,
            client_id_issued_at: issued_at.timestamp(),
            redirect_uris,
            token_endpoint_auth_method: "none",
            grant_types: ["authorization_code", "refresh_token"],
            scope: scopes.join(" "),
        }),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct ConsentInfoQuery {
    client_id: Option<String>,
    scope: Option<String>,
    state: Option<String>,
}

#[skip_serializing_none]
#[derive(Serialize)]
pub struct ConsentInfoResponse {
    client_name: String,
    requested_scopes: Vec<String>,
    state: Option<String>,
}

/// The consent screen's pending request: the client's name and the requested scopes it was
/// registered for (the scope parameter is browser state, not trusted).
pub async fn consent_info(
    State(state): State<AppState>,
    Query(query): Query<ConsentInfoQuery>,
) -> AppResult<axum::Json<ConsentInfoResponse>> {
    let Some(client_id) = query.client_id else {
        return Err(AppError::BadRequest(
            "Required parameter 'client_id' is not present.".into(),
        ));
    };
    let client = find_by_client_id(&state, &client_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Unknown OAuth client".into()))?;
    let mut requested: Vec<String> = Vec::new();
    for scope in query
        .scope
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
    {
        if client.scopes.iter().any(|s| s == scope) && !requested.iter().any(|s| s == scope) {
            requested.push(scope.to_owned());
        }
    }
    Ok(axum::Json(ConsentInfoResponse {
        client_name: client.client_name,
        requested_scopes: requested,
        state: query.state,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad_request_detail(uris: &[&str]) -> String {
        let input = uris.iter().copied().map(str::to_owned).collect();
        match validate_redirect_uris(Some(input)) {
            Err(AppError::BadRequest(detail)) => detail,
            other => panic!("expected BadRequest, got {other:?}"),
        }
    }

    #[test]
    fn redirect_uris_rejects_commas_whitespace_and_control_characters() {
        let bad = [
            "https://valid.example/cb,http://attacker.example/steal",
            "https://valid.example/cb,evil-scheme://steal",
            "https://valid.example/cb,javascript:alert(1)",
            "https://valid.example/cb?a=1,2",
            "https://valid.example/cb,",
            " https://valid.example/cb",
            "https://valid.example/cb ",
            "https://valid.example/a b",
            "https://valid.example/cb\t",
            "https://valid.example/cb\r\nX-Injected: 1",
            "https://valid.example/cb\x00",
            "https://valid.example/cb\x7f",
            "https://valid.example/cb\u{0085}",
            "https://valid.example/cb\u{00A0}",
        ];
        for uri in bad {
            let detail = bad_request_detail(&[uri]);
            assert_eq!(
                detail,
                "redirect_uris must not contain commas, whitespace, or control characters",
                "for {uri:?}"
            );
        }
        let empty_detail = bad_request_detail(&[""]);
        assert_eq!(empty_detail, "Malformed redirect_uris entry: ");
    }

    #[test]
    fn redirect_uris_allows_percent_encoded_comma_and_round_trips_through_csv() {
        let input = vec![
            "https://valid.example/cb?a=1%2C2".to_owned(),
            "http://127.0.0.1:8080/cb".to_owned(),
        ];
        let validated = validate_redirect_uris(Some(input.clone())).unwrap();
        assert_eq!(validated, input);
        assert_eq!(split(&validated.join(",")), validated);
    }

    #[test]
    fn redirect_uris_caps_count_per_entry_length_and_combined_length() {
        let max_uris: Vec<String> = (0..REDIRECT_URI_MAX_COUNT)
            .map(|i| format!("https://client-{i}.example/cb"))
            .collect();
        let validated = validate_redirect_uris(Some(max_uris.clone())).unwrap();
        assert_eq!(validated, max_uris);

        let mut too_many = max_uris;
        too_many.push("https://client-extra.example/cb".to_owned());
        let Err(AppError::BadRequest(detail)) = validate_redirect_uris(Some(too_many)) else {
            panic!("expected BadRequest for too many redirect_uris");
        };
        assert_eq!(
            detail,
            format!("redirect_uris exceeds the maximum count of {REDIRECT_URI_MAX_COUNT}")
        );

        let prefix = "https://ok.example/";
        let exact_pad = "a".repeat(REDIRECT_URI_MAX_LENGTH - prefix.len());
        let exact = format!("{prefix}{exact_pad}");
        assert_eq!(exact.len(), REDIRECT_URI_MAX_LENGTH);
        let ok = validate_redirect_uris(Some(vec![exact]));
        assert!(ok.is_ok());

        let over_pad = "a".repeat(REDIRECT_URI_MAX_LENGTH + 1 - prefix.len());
        let too_long = format!("{prefix}{over_pad}");
        let detail = bad_request_detail(&[&too_long]);
        assert_eq!(
            detail,
            format!("redirect_uris entry exceeds the maximum length of {REDIRECT_URI_MAX_LENGTH}")
        );

        let half = DELIMITED_COLUMN_MAX_LENGTH / 2;
        let first = format!("{prefix}{}", "a".repeat(half - prefix.len()));
        let second_fit = format!("{prefix}{}", "b".repeat(half - 1 - prefix.len()));
        let fit_len = first.len() + 1 + second_fit.len();
        assert_eq!(fit_len, DELIMITED_COLUMN_MAX_LENGTH);
        let ok = validate_redirect_uris(Some(vec![first.clone(), second_fit]));
        assert!(ok.is_ok());

        let second_over = format!("{prefix}{}", "b".repeat(half - prefix.len()));
        let over_len = first.len() + 1 + second_over.len();
        assert_eq!(over_len, DELIMITED_COLUMN_MAX_LENGTH + 1);
        let detail = bad_request_detail(&[&first, &second_over]);
        assert_eq!(
            detail,
            format!(
                "redirect_uris exceeds the maximum combined length of {DELIMITED_COLUMN_MAX_LENGTH}"
            )
        );
    }
}
