//! The OAuth2 authorization server end to end: the iOS public client with PKCE, dynamic client
//! registration, consent and MCP tokens, refresh and revocation, and rows the Java backend wrote.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use picsou::testing::{Client, Response, TestApp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const VERIFIER: &str = "a-deterministic-pkce-verifier-with-at-least-43-characters";
const MCP_REDIRECT: &str = "https://claude.ai/api/mcp/auth_callback";

fn challenge() -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()))
}

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

fn query(location: &str) -> HashMap<String, String> {
    let q = location.split_once('?').map(|(_, q)| q).unwrap_or_default();
    url::form_urlencoded::parse(q.as_bytes())
        .into_owned()
        .collect()
}

fn location(r: &Response) -> String {
    r.header("location").expect("a redirect").to_owned()
}

async fn authorize(client: &Client, client_id: &str, redirect: &str, scope: &str) -> Response {
    let q = form(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("scope", scope),
        ("state", "xyz"),
        ("code_challenge", &challenge()),
        ("code_challenge_method", "S256"),
    ]);
    client.get(&format!("/oauth2/authorize?{q}")).send().await
}

async fn token(app: &TestApp, pairs: &[(&str, &str)]) -> Response {
    app.client()
        .post("/oauth2/token")
        .body("application/x-www-form-urlencoded", form(pairs))
        .send()
        .await
}

async fn exchange(app: &TestApp, code: &str, client_id: &str, redirect: &str) -> Response {
    token(
        app,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client_id),
            ("redirect_uri", redirect),
            ("code_verifier", VERIFIER),
        ],
    )
    .await
}

fn claims(jwt: &str) -> Value {
    let payload = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

#[tokio::test]
async fn the_ios_app_signs_in_with_pkce_and_calls_the_api() {
    let app = TestApp::with_admin().await;
    let anonymous = authorize(&app.client(), "picsou-ios", "picsou://callback", "read").await;
    assert_eq!(anonymous.status, StatusCode::FOUND);
    assert!(location(&anonymous).starts_with(&format!(
        "{}/login?redirect=%2Foauth2%2Fauthorize%3F",
        app.base_url
    )));
    let admin = app.login_admin().await;
    let granted = authorize(&admin, "picsou-ios", "picsou://callback", "read").await;
    let redirect = location(&granted);
    assert!(
        redirect.starts_with("picsou://callback?code="),
        "{redirect}"
    );
    let params = query(&redirect);
    assert_eq!(params["state"], "xyz");
    let issued = exchange(&app, &params["code"], "picsou-ios", "picsou://callback").await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    assert_eq!(
        issued.header("content-type"),
        Some("application/json;charset=UTF-8")
    );
    let body = issued.json();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["scope"], "read");
    assert_eq!(body["expires_in"], 900);
    assert!(
        body.get("refresh_token").is_none(),
        "no refresh token for a public client"
    );
    let access = body["access_token"].as_str().unwrap().to_owned();
    let c = claims(&access);
    assert_eq!(c["type"], "access");
    assert_eq!(c["aud"], "picsou-ios");
    assert_eq!(c["role"], "ADMIN");
    assert_eq!(c["scope"], json!(["read"]));
    assert_eq!(c["iss"], app.base_url);
    let header: Value = serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(access.split('.').next().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(header, json!({"alg": "HS256", "kid": "picsou-hs256"}));
    let api = app
        .client()
        .get("/api/auth/sign-in-methods")
        .bearer(&access)
        .send()
        .await;
    assert_eq!(api.status, StatusCode::OK, "the access token works on /api");
    let replay = exchange(&app, &params["code"], "picsou-ios", "picsou://callback").await;
    assert_eq!(replay.status, StatusCode::BAD_REQUEST);
    assert_eq!(replay.json(), json!({"error": "invalid_grant"}));
    let after_replay = app
        .client()
        .get("/api/auth/sign-in-methods")
        .bearer(&access)
        .send()
        .await;
    assert_eq!(
        after_replay.status,
        StatusCode::UNAUTHORIZED,
        "replaying an authorization code must immediately invalidate the minted access token"
    );
    let apps = admin.get("/api/connected-apps").send().await.json();
    assert_eq!(apps[0]["scopes"], json!(["read"]));
    assert_eq!(apps[0]["issuedAt"], "2026-01-15T10:00:00Z");
}

#[tokio::test]
async fn a_code_redeemed_twice_at_the_same_instant_yields_one_token() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let granted = authorize(&admin, "picsou-ios", "picsou://callback", "read").await;
    let code = query(&location(&granted))["code"].clone();

    let (first, second) = tokio::join!(
        exchange(&app, &code, "picsou-ios", "picsou://callback"),
        exchange(&app, &code, "picsou-ios", "picsou://callback"),
    );

    let mut statuses = [first.status, second.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::BAD_REQUEST]);
}

#[tokio::test]
async fn request_and_token_errors_follow_spring_authorization_server() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let unknown = authorize(&admin, "nope", "picsou://callback", "read").await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST);
    assert_eq!(unknown.json()["path"], "/oauth2/authorize");
    let mismatch = authorize(&admin, "picsou-ios", "picsou://elsewhere", "read").await;
    assert_eq!(mismatch.status, StatusCode::BAD_REQUEST);
    let scope = authorize(&admin, "picsou-ios", "picsou://callback", "admin").await;
    assert!(location(&scope).starts_with(
        "picsou://callback?error=invalid_scope&error_description=OAuth%202.0%20Parameter%3A%20scope"
    ));
    let no_pkce = admin
        .get(&format!(
            "/oauth2/authorize?{}",
            form(&[
                ("response_type", "code"),
                ("client_id", "picsou-ios"),
                ("scope", "read")
            ])
        ))
        .send()
        .await;
    assert!(location(&no_pkce).starts_with("picsou://callback?error=invalid_request&error_description=OAuth%202.0%20Parameter%3A%20code_challenge&"));
    let code = query(&location(
        &authorize(&admin, "picsou-ios", "picsou://callback", "read").await,
    ))["code"]
        .clone();
    let wrong_verifier = token(
        &app,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", "picsou-ios"),
            ("code_verifier", "x".repeat(43).as_str()),
        ],
    )
    .await;
    assert_eq!(wrong_verifier.json(), json!({"error": "invalid_grant"}));
    let wrong_redirect = exchange(&app, &code, "picsou-ios", "picsou://wrong").await;
    assert_eq!(wrong_redirect.status, StatusCode::BAD_REQUEST);
    let unknown_client = exchange(&app, &code, "who", "picsou://callback").await;
    assert_eq!(unknown_client.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown_client.json(), json!({"error": "invalid_client"}));
    assert_eq!(
        exchange(&app, &code, "picsou-ios", "picsou://callback")
            .await
            .status,
        StatusCode::OK,
        "errors left the code usable"
    );
    app.clock.advance(std::time::Duration::from_secs(301));
    let late = query(&location(
        &authorize(
            &app.login_admin().await,
            "picsou-ios",
            "picsou://callback",
            "read",
        )
        .await,
    ))["code"]
        .clone();
    app.clock.advance(std::time::Duration::from_secs(301));
    assert_eq!(
        exchange(&app, &late, "picsou-ios", "picsou://callback")
            .await
            .status,
        StatusCode::BAD_REQUEST,
        "codes live five minutes"
    );
}

#[tokio::test]
async fn refresh_and_revoke_never_authenticate_a_public_client() {
    let app = TestApp::with_admin().await;
    let refresh = token(
        &app,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", "x"),
            ("client_id", "picsou-ios"),
        ],
    )
    .await;
    assert_eq!(refresh.status, StatusCode::FOUND);
    assert_eq!(
        location(&refresh),
        format!("{}/login?redirect=%2Foauth2%2Ftoken", app.base_url)
    );
    let revoke = app
        .client()
        .post("/oauth2/revoke")
        .body(
            "application/x-www-form-urlencoded",
            form(&[("token", "x"), ("client_id", "picsou-ios")]),
        )
        .send()
        .await;
    assert_eq!(
        location(&revoke),
        format!("{}/login?redirect=%2Foauth2%2Frevoke", app.base_url)
    );
    let basic = app
        .client()
        .post("/oauth2/introspect")
        .header("authorization", "Basic cGljc291LWlvczp4")
        .body("application/x-www-form-urlencoded", "token=x")
        .send()
        .await;
    assert_eq!(basic.status, StatusCode::UNAUTHORIZED);
    assert_eq!(basic.json(), json!({"error": "invalid_client"}));
}

async fn register(app: &TestApp, scope: &str) -> String {
    let response = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"client_name": "Claude", "redirect_uris": [MCP_REDIRECT], "scope": scope}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::CREATED, "{}", response.text());
    let body = response.json();
    assert_eq!(body["token_endpoint_auth_method"], "none");
    assert_eq!(
        body["grant_types"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(body["client_id_issued_at"], 1_768_471_200);
    body["client_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_mcp_client_registers_gets_consent_and_calls_mcp() {
    let app = TestApp::with_admin().await;
    let client_id = register(&app, "accounts:read transactions:read").await;
    let admin = app.login_admin().await;
    let parked = authorize(&admin, &client_id, MCP_REDIRECT, "accounts:read").await;
    let consent = location(&parked);
    assert!(
        consent.starts_with(&format!(
            "{}/consent?scope=accounts:read&client_id={client_id}&state=",
            app.base_url
        )),
        "{consent}"
    );
    let state = query(&consent)["state"].clone();
    let info = admin
        .get(&format!(
            "/api/oauth2/consent-info?{}",
            form(&[
                ("client_id", &client_id),
                ("scope", "accounts:read goals:read"),
                ("state", &state)
            ])
        ))
        .send()
        .await
        .json();
    assert_eq!(
        info,
        json!({"client_name": "Claude", "requested_scopes": ["accounts:read"], "state": state})
    );
    let approved = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", &client_id),
                ("state", &state),
                ("scope", "accounts:read"),
            ]),
        )
        .send()
        .await;
    let back = location(&approved);
    assert!(back.starts_with(&format!("{MCP_REDIRECT}?code=")), "{back}");
    assert_eq!(query(&back)["state"], "xyz");
    let issued = exchange(&app, &query(&back)["code"], &client_id, MCP_REDIRECT)
        .await
        .json();
    let access = issued["access_token"].as_str().unwrap().to_owned();
    let c = claims(&access);
    assert_eq!(c["type"], "mcp");
    assert_eq!(c["aud"], "picsou-mcp");
    assert_eq!(c["scope"], "accounts:read");
    assert!(c.get("role").is_none());
    let mcp = app
        .client()
        .get("/mcp/anything")
        .bearer(&access)
        .send()
        .await;
    assert_ne!(
        mcp.status,
        StatusCode::UNAUTHORIZED,
        "the MCP token authenticates /mcp"
    );
    let api = app
        .client()
        .get("/api/auth/sign-in-methods")
        .bearer(&access)
        .send()
        .await;
    assert_eq!(api.status, StatusCode::UNAUTHORIZED, "never /api");
    let again = authorize(&admin, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&again).starts_with(&format!("{MCP_REDIRECT}?code=")),
        "consent is remembered"
    );
    let apps = admin.get("/api/connected-apps").send().await.json();
    let id = apps[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(apps[0]["clientName"], "Claude");
    let member = {
        app.create_member("bob", "bob-password-1").await;
        app.login("bob", "bob-password-1").await
    };
    assert_eq!(
        member
            .delete(&format!("/api/connected-apps/{id}"))
            .send()
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        admin
            .delete(&format!("/api/connected-apps/{id}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let after_revoke = app
        .client()
        .get("/mcp/anything")
        .bearer(&access)
        .send()
        .await;
    assert_eq!(
        after_revoke.status,
        StatusCode::UNAUTHORIZED,
        "revoking a connected app must immediately reject its MCP access token"
    );
    let remaining: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM oauth2_authorization WHERE id = $1")
            .bind(&id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(remaining, 0);
}

/// claude.ai sends no `scope` (#980): the consent page must offer the registered scopes, or the
/// member has nothing to approve and the client gets access_denied.
#[tokio::test]
async fn an_authorize_request_without_scope_offers_the_registered_scopes() {
    let app = TestApp::with_admin().await;
    let client_id = register(&app, "accounts:read transactions:read").await;
    let admin = app.login_admin().await;
    let q = form(&[
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", MCP_REDIRECT),
        ("state", "xyz"),
        ("code_challenge", &challenge()),
        ("code_challenge_method", "S256"),
    ]);
    let parked = admin.get(&format!("/oauth2/authorize?{q}")).send().await;
    let consent = location(&parked);
    assert!(
        consent.starts_with(&format!("{}/consent?", app.base_url)),
        "{consent}"
    );
    let offered = query(&consent);
    assert_eq!(offered["scope"], "accounts:read transactions:read");

    // The member keeps one of them: the code carries only that one.
    let approved = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", &client_id),
                ("state", &offered["state"]),
                ("scope", "accounts:read"),
            ]),
        )
        .send()
        .await;
    let back = location(&approved);
    assert!(back.starts_with(&format!("{MCP_REDIRECT}?code=")), "{back}");
    let issued = exchange(&app, &query(&back)["code"], &client_id, MCP_REDIRECT).await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    assert_eq!(issued.json()["scope"], "accounts:read");
}

#[tokio::test]
async fn denying_consent_returns_access_denied_to_the_client() {
    let app = TestApp::with_admin().await;
    let client_id = register(&app, "accounts:read").await;
    let admin = app.login_admin().await;
    let parked = authorize(&admin, &client_id, MCP_REDIRECT, "accounts:read").await;
    let state = query(&location(&parked))["state"].clone();
    let anonymous = app
        .client()
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[("client_id", &client_id), ("state", &state)]),
        )
        .send()
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let denied = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[("client_id", &client_id), ("state", &state)]),
        )
        .send()
        .await;
    assert_eq!(
        location(&denied),
        format!(
            "{MCP_REDIRECT}?error=access_denied&error_description=OAuth%202.0%20Parameter%3A%20client_id&error_uri=https%3A%2F%2Fdatatracker.ietf.org%2Fdoc%2Fhtml%2Frfc6749%23section-4.1.2.1&state=xyz"
        )
    );
    let reused = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", &client_id),
                ("state", &state),
                ("scope", "accounts:read"),
            ]),
        )
        .send()
        .await;
    assert_eq!(
        reused.status,
        StatusCode::UNAUTHORIZED,
        "a denied request is gone"
    );
}

#[tokio::test]
async fn dynamic_registration_validates_and_is_rate_limited() {
    let app = TestApp::with_admin().await;
    let cases = [
        (
            json!({"redirect_uris": []}),
            "redirect_uris must contain at least one URI",
        ),
        (
            json!({"redirect_uris": ["http://evil.example/cb"]}),
            "redirect_uris entry must be https:// or a loopback http://127.0.0.1 / http://localhost URI: http://evil.example/cb",
        ),
        (
            json!({"redirect_uris": ["https://ok.example/cb#frag"]}),
            "Malformed redirect_uris entry: https://ok.example/cb#frag",
        ),
        (
            json!({"redirect_uris": ["https://ok.example/cb"], "scope": "accounts:read nope"}),
            "Unknown scope: nope",
        ),
    ];
    for (body, detail) in cases {
        let response = app
            .client()
            .post("/oauth2/register")
            .json(&body)
            .send()
            .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert_eq!(response.json()["detail"], detail);
    }
    let defaulted = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": ["http://127.0.0.1:9000/cb"]}))
        .send()
        .await
        .json();
    let scopes: Vec<&str> = defaulted["scope"].as_str().unwrap().split(' ').collect();
    assert_eq!(scopes.len(), 14);
    assert!(
        scopes
            .iter()
            .all(|s| s.ends_with(":read") || s.ends_with("-read"))
    );
    for _ in 0..5 {
        app.client()
            .post("/oauth2/register")
            .json(&json!({}))
            .send()
            .await;
    }
    let limited = app
        .client()
        .post("/oauth2/register")
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn dynamic_registration_rejects_comma_whitespace_and_control_char_redirect_uris() {
    let app = TestApp::with_admin().await;
    let rejected = [
        "https://valid.example/cb,http://attacker.example/steal",
        "https://valid.example/cb,evil-scheme://steal",
        " https://valid.example/cb",
        "https://valid.example/cb ",
        "https://valid.example/a b",
        "https://valid.example/cb\r\n",
        "https://valid.example/cb\t",
        "https://valid.example/cb\x00",
    ];
    for uri in rejected {
        let response = app
            .client()
            .post("/oauth2/register")
            .json(&json!({"redirect_uris": [uri]}))
            .send()
            .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "for {uri:?}");
        assert_eq!(
            response.json()["detail"],
            "redirect_uris must not contain commas, whitespace, or control characters",
            "for {uri:?}"
        );
    }
    let encoded_comma = "https://valid.example/cb?a=1%2C2";
    let registered = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": [encoded_comma], "scope": "accounts:read"}))
        .send()
        .await;
    assert_eq!(registered.status, StatusCode::CREATED);
    let client_id = registered.json()["client_id"].as_str().unwrap().to_owned();
    let admin = app.login_admin().await;
    let authz = authorize(&admin, &client_id, encoded_comma, "accounts:read").await;
    assert_eq!(authz.status, StatusCode::FOUND);
    assert!(location(&authz).contains("/consent?"));
}

#[tokio::test]
async fn dynamic_registration_caps_redirect_uri_count_and_length() {
    let app = TestApp::with_admin().await;
    let eleven: Vec<String> = (0..11)
        .map(|i| format!("https://client-{i}.example/cb"))
        .collect();
    let too_many = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": eleven}))
        .send()
        .await;
    assert_eq!(too_many.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        too_many.json()["detail"],
        "redirect_uris exceeds the maximum count of 10"
    );

    let ten: Vec<String> = (0..10)
        .map(|i| format!("https://client-{i}.example/cb"))
        .collect();
    let ok_ten = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": ten}))
        .send()
        .await;
    assert_eq!(ok_ten.status, StatusCode::CREATED);

    let prefix = "https://ok.example/";
    let too_long_uri = format!("{prefix}{}", "a".repeat(513 - prefix.len()));
    let too_long = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": [too_long_uri]}))
        .send()
        .await;
    assert_eq!(too_long.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        too_long.json()["detail"],
        "redirect_uris entry exceeds the maximum length of 512"
    );

    let max_uri = format!("{prefix}{}", "a".repeat(512 - prefix.len()));
    let ok_max = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": [max_uri]}))
        .send()
        .await;
    assert_eq!(ok_max.status, StatusCode::CREATED);

    let first = format!("{prefix}{}", "a".repeat(500 - prefix.len()));
    let second = format!("{prefix}{}", "b".repeat(500 - prefix.len()));
    let combined_over = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": [first, second]}))
        .send()
        .await;
    assert_eq!(combined_over.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        combined_over.json()["detail"],
        "redirect_uris exceeds the maximum combined length of 1000"
    );
}

#[tokio::test]
async fn a_loopback_redirect_may_change_port_including_localhost() {
    let app = TestApp::with_admin().await;
    let response = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"redirect_uris": ["http://127.0.0.1:8080/cb", "http://localhost:8080/cb"], "scope": "accounts:read"}))
        .send()
        .await
        .json();
    let client_id = response["client_id"].as_str().unwrap().to_owned();
    let admin = app.login_admin().await;
    let other_port = authorize(
        &admin,
        &client_id,
        "http://127.0.0.1:9999/cb",
        "accounts:read",
    )
    .await;
    assert_eq!(other_port.status, StatusCode::FOUND);
    assert!(location(&other_port).contains("/consent?"));
    for redirect in ["http://localhost:8080/cb", "http://localhost:52486/cb"] {
        let localhost = authorize(&admin, &client_id, redirect, "accounts:read").await;
        assert_eq!(localhost.status, StatusCode::FOUND, "{redirect}");
        assert!(location(&localhost).contains("/consent?"), "{redirect}");
    }
    let other_path = authorize(
        &admin,
        &client_id,
        "http://localhost:8080/other",
        "accounts:read",
    )
    .await;
    assert_eq!(other_path.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn metadata_documents_follow_the_request_origin() {
    let app = TestApp::spawn().await;
    let meta = app
        .client()
        .get("/.well-known/oauth-authorization-server")
        .header("host", "picsou.example")
        .send()
        .await;
    assert_eq!(
        meta.status,
        StatusCode::OK,
        "served before setup, like the AS chain"
    );
    let meta = meta.json();
    assert_eq!(meta["issuer"], "http://picsou.example");
    assert_eq!(
        meta["registration_endpoint"],
        "http://picsou.example/oauth2/register"
    );
    assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));
    let jwks = app.client().get("/oauth2/jwks").send().await;
    assert_eq!(jwks.text(), "{\"keys\":[]}");
    let app = TestApp::with_admin().await;
    let resource = app
        .client()
        .get("/.well-known/oauth-protected-resource")
        .header("host", "picsou.example")
        .send()
        .await
        .json();
    assert_eq!(resource["resource"], "http://picsou.example/mcp");
    assert_eq!(
        resource["authorization_servers"],
        json!(["http://picsou.example"])
    );
    assert_eq!(resource["bearer_methods_supported"], json!(["header"]));
    assert_eq!(resource["scopes_supported"].as_array().unwrap().len(), 26);
}

/// A row in the exact format Java's JdbcOAuth2AuthorizationService writes, code still unused.
const JAVA_ATTRIBUTES: &str = r#"{"@class":"java.util.Collections$UnmodifiableMap","java.security.Principal":{"@class":"org.springframework.security.authentication.UsernamePasswordAuthenticationToken","authorities":["java.util.Collections$UnmodifiableRandomAccessList",[{"@class":"org.springframework.security.core.authority.SimpleGrantedAuthority","authority":"ROLE_ADMIN"}]],"details":null,"authenticated":true,"principal":{"@class":"com.picsou.model.AppUser","id":1,"username":"admin","role":"ADMIN","tokenVersion":0},"credentials":null},"org.springframework.security.oauth2.core.endpoint.OAuth2AuthorizationRequest":{"@class":"org.springframework.security.oauth2.core.endpoint.OAuth2AuthorizationRequest","authorizationUri":"http://127.0.0.1:62629/oauth2/authorize","authorizationGrantType":{"value":"authorization_code"},"responseType":{"value":"code"},"clientId":"picsou-ios","redirectUri":"picsou://callback","scopes":["java.util.Collections$UnmodifiableSet",["read","write"]],"state":"st","additionalParameters":{"@class":"java.util.Collections$UnmodifiableMap","code_challenge":"CHALLENGE","code_challenge_method":"S256"},"authorizationRequestUri":"http://127.0.0.1:62629/oauth2/authorize?response_type=code","attributes":{"@class":"java.util.Collections$UnmodifiableMap"}}}"#;

#[tokio::test]
async fn a_code_the_java_backend_issued_is_exchanged() {
    let app = TestApp::with_admin().await;
    let client: String = picsou::db::query_scalar(
        "SELECT id FROM oauth2_registered_client WHERE client_id = 'picsou-ios'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO oauth2_authorization (id, registered_client_id, principal_name, authorization_grant_type, authorized_scopes, \
         attributes, authorization_code_value, authorization_code_issued_at, authorization_code_expires_at, authorization_code_metadata) \
         VALUES ('java-row', $1, 'admin', 'authorization_code', 'read,write', $2, 'java-code', $3, $4, \
         '{\"@class\":\"java.util.Collections$UnmodifiableMap\",\"metadata.token.invalidated\":false}')",
    )
    .bind(&client)
    .bind(JAVA_ATTRIBUTES.replace("CHALLENGE", &challenge()))
    .bind(chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap().and_hms_opt(11, 0, 0).unwrap())
    .bind(chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap().and_hms_opt(11, 5, 0).unwrap())
    .execute(&app.state.db)
    .await
    .unwrap();
    let issued = exchange(&app, "java-code", "picsou-ios", "picsou://callback").await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    assert_eq!(issued.json()["scope"], "read write");
    let (metadata, scopes): (String, String) = picsou::db::query_as(
        "SELECT access_token_metadata, access_token_scopes FROM oauth2_authorization WHERE id = 'java-row'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(scopes, "read,write");
    let metadata: Value = serde_json::from_str(&metadata).unwrap();
    assert_eq!(
        metadata["metadata.token.claims"]["uid"],
        json!(["java.lang.Long", 1])
    );
    assert_eq!(
        metadata["metadata.token.claims"]["aud"],
        json!(["java.util.Collections$SingletonList", ["picsou-ios"]])
    );
}

async fn register_named(app: &TestApp, name: &str, scope: &str) -> String {
    let response = app
        .client()
        .post("/oauth2/register")
        .json(&json!({"client_name": name, "redirect_uris": [MCP_REDIRECT], "scope": scope}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::CREATED, "{}", response.text());
    response.json()["client_id"].as_str().unwrap().to_owned()
}

async fn connect_mcp_app(
    app: &TestApp,
    user: &Client,
    client_id: &str,
    client_name: &str,
    scope: &str,
) -> String {
    let parked = authorize(user, client_id, MCP_REDIRECT, scope).await;
    let consent = location(&parked);
    assert!(
        consent.starts_with(&format!("{}/consent?", app.base_url)),
        "{consent}"
    );
    let state = query(&consent)["state"].clone();
    let approved = user
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", client_id),
                ("state", &state),
                ("scope", scope),
            ]),
        )
        .send()
        .await;
    let back = location(&approved);
    assert!(back.starts_with(&format!("{MCP_REDIRECT}?code=")), "{back}");
    let issued = exchange(app, &query(&back)["code"], client_id, MCP_REDIRECT).await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    let apps = user.get("/api/connected-apps").send().await.json();
    apps.as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["clientName"] == client_name)
        .expect("connected app listed")
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

async fn count_oauth(app: &TestApp, principal: &str) -> (i64, i64) {
    let auths: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM oauth2_authorization WHERE principal_name = $1",
    )
    .bind(principal)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let consents: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM oauth2_authorization_consent WHERE principal_name = $1",
    )
    .bind(principal)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    (auths, consents)
}

#[tokio::test]
async fn revoking_a_connected_app_drops_its_consent_and_requires_reconsent() {
    let app = TestApp::with_admin().await;
    let client_a = register_named(&app, "Client A", "accounts:read").await;
    let client_b = register_named(&app, "Client B", "accounts:read").await;
    let admin = app.login_admin().await;
    app.create_member("bob", "bob-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;

    let admin_app_a = connect_mcp_app(&app, &admin, &client_a, "Client A", "accounts:read").await;
    connect_mcp_app(&app, &admin, &client_b, "Client B", "accounts:read").await;
    connect_mcp_app(&app, &bob, &client_a, "Client A", "accounts:read").await;

    // Consent is remembered before revocation; this also leaves an unredeemed code row to prove
    // revocation drops consent even when another authorization row exists for the client.
    let before = authorize(&admin, &client_a, MCP_REDIRECT, "accounts:read").await;
    assert!(location(&before).starts_with(&format!("{MCP_REDIRECT}?code=")));

    assert_eq!(
        admin
            .delete(&format!("/api/connected-apps/{admin_app_a}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    let registered_a: String =
        picsou::db::query_scalar("SELECT id FROM oauth2_registered_client WHERE client_id = $1")
            .bind(&client_a)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let admin_consents: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM oauth2_authorization_consent \
         WHERE registered_client_id = $1 AND principal_name = 'admin'",
    )
    .bind(&registered_a)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(admin_consents, 0);

    let after = authorize(&admin, &client_a, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&after).starts_with(&format!("{}/consent?", app.base_url)),
        "revoked client must prompt for consent again: {}",
        location(&after)
    );

    let other_client = authorize(&admin, &client_b, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&other_client).starts_with(&format!("{MCP_REDIRECT}?code=")),
        "other clients keep their consent"
    );

    let other_user = authorize(&bob, &client_a, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&other_user).starts_with(&format!("{MCP_REDIRECT}?code=")),
        "other members keep their consent"
    );
    let bob_apps = bob.get("/api/connected-apps").send().await.json();
    assert_eq!(bob_apps.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn renaming_a_user_moves_oauth2_authorizations_and_consents_to_the_new_username() {
    let app = TestApp::with_admin().await;
    let client_id = register_named(&app, "Claude", "accounts:read").await;
    app.create_member("alice", "alice-password-1").await;
    app.create_member("bob", "bob-password-1").await;
    let alice = app.login("alice", "alice-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;

    let alice_app_id = connect_mcp_app(&app, &alice, &client_id, "Claude", "accounts:read").await;
    connect_mcp_app(&app, &bob, &client_id, "Claude", "accounts:read").await;

    let renamed = alice
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "alice_new"}))
        .send()
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());

    let apps = alice.get("/api/connected-apps").send().await.json();
    assert_eq!(apps.as_array().unwrap().len(), 1);
    assert_eq!(apps[0]["id"], alice_app_id);

    let silent = authorize(&alice, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&silent).starts_with(&format!("{MCP_REDIRECT}?code=")),
        "consent follows the renamed user"
    );

    assert_eq!(count_oauth(&app, "alice").await, (0, 0));
    assert_eq!(count_oauth(&app, "bob").await, (1, 1));

    assert_eq!(
        alice
            .delete(&format!("/api/connected-apps/{alice_app_id}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let after_revoke = authorize(&alice, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(location(&after_revoke).starts_with(&format!("{}/consent?", app.base_url)));

    app.create_member("alice", "new-alice-password-1").await;
    let newcomer = app.login("alice", "new-alice-password-1").await;
    assert_eq!(
        newcomer.get("/api/connected-apps").send().await.json(),
        json!([])
    );
    let newcomer_auth = authorize(&newcomer, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(location(&newcomer_auth).starts_with(&format!("{}/consent?", app.base_url)));
}

#[tokio::test]
async fn renaming_into_a_username_with_orphaned_oauth2_rows_replaces_them() {
    let app = TestApp::with_admin().await;
    let client_id = register_named(&app, "Claude", "accounts:read").await;
    app.create_member("alice", "alice-password-1").await;
    let alice = app.login("alice", "alice-password-1").await;

    let alice_app_id = connect_mcp_app(&app, &alice, &client_id, "Claude", "accounts:read").await;
    let registered_id: String =
        picsou::db::query_scalar("SELECT id FROM oauth2_registered_client WHERE client_id = $1")
            .bind(&client_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();

    picsou::db::query(
        "INSERT INTO oauth2_authorization \
         (id, registered_client_id, principal_name, authorization_grant_type, authorized_scopes, access_token_value) \
         VALUES ('stale-auth', $1, 'freed_name', 'authorization_code', 'goals:read', 'stale-token')",
    )
    .bind(&registered_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO oauth2_authorization_consent (registered_client_id, principal_name, authorities) \
         VALUES ($1, 'freed_name', 'SCOPE_goals:read')",
    )
    .bind(&registered_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    let renamed = alice
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "freed_name"}))
        .send()
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());

    let apps = alice.get("/api/connected-apps").send().await.json();
    assert_eq!(apps.as_array().unwrap().len(), 1);
    assert_eq!(apps[0]["id"], alice_app_id);

    let authorities: String = picsou::db::query_scalar(
        "SELECT authorities FROM oauth2_authorization_consent \
         WHERE registered_client_id = $1 AND principal_name = 'freed_name'",
    )
    .bind(&registered_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(authorities, "SCOPE_accounts:read");
}

#[tokio::test]
async fn deleting_a_member_removes_their_oauth2_authorizations_and_consents() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let client_id = register_named(&app, "Claude", "accounts:read").await;
    let (_, alice_member_id) = app.create_member("alice", "alice-password-1").await;
    app.create_member("bob", "bob-password-1").await;
    let alice = app.login("alice", "alice-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;

    connect_mcp_app(&app, &alice, &client_id, "Claude", "accounts:read").await;
    connect_mcp_app(&app, &bob, &client_id, "Claude", "accounts:read").await;

    assert_eq!(
        admin
            .delete(&format!("/api/family/members/{alice_member_id}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    assert_eq!(count_oauth(&app, "alice").await, (0, 0));
    assert_eq!(count_oauth(&app, "bob").await, (1, 1));

    let bob_apps = bob.get("/api/connected-apps").send().await.json();
    assert_eq!(bob_apps.as_array().unwrap().len(), 1);
    let bob_silent = authorize(&bob, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(location(&bob_silent).starts_with(&format!("{MCP_REDIRECT}?code=")));

    app.create_member("alice", "reused-alice-password-1").await;
    let reused = app.login("alice", "reused-alice-password-1").await;
    assert_eq!(
        reused.get("/api/connected-apps").send().await.json(),
        json!([])
    );
    let reused_auth = authorize(&reused, &client_id, MCP_REDIRECT, "accounts:read").await;
    assert!(
        location(&reused_auth).starts_with(&format!("{}/consent?", app.base_url)),
        "a new member reusing the deleted username must not inherit consent: {}",
        location(&reused_auth)
    );
}

#[tokio::test]
async fn a_new_login_never_inherits_oauth2_rows_orphaned_under_its_username() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let client_id = register_named(&app, "Claude", "accounts:read").await;
    let registered_id: String =
        picsou::db::query_scalar("SELECT id FROM oauth2_registered_client WHERE client_id = $1")
            .bind(&client_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    // Rows left behind by a login deleted or renamed before the cleanup existed.
    picsou::db::query(
        "INSERT INTO oauth2_authorization \
         (id, registered_client_id, principal_name, authorization_grant_type, authorized_scopes, access_token_value) \
         VALUES ('orphan-auth', $1, 'jean.dupont', 'authorization_code', 'accounts:read', 'orphan-token')",
    )
    .bind(&registered_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO oauth2_authorization_consent (registered_client_id, principal_name, authorities) \
         VALUES ($1, 'jean.dupont', 'SCOPE_accounts:read')",
    )
    .bind(&registered_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    let id = app.create_managed_member("Jean Dupont").await;
    let activated = admin
        .post(&format!("/api/family/members/{id}/activate"))
        .send()
        .await;
    assert_eq!(activated.status, StatusCode::OK, "{}", activated.text());

    let leftovers: i64 = picsou::db::query_scalar(
        "SELECT (SELECT COUNT(*) FROM oauth2_authorization WHERE principal_name = 'jean.dupont') \
              + (SELECT COUNT(*) FROM oauth2_authorization_consent WHERE principal_name = 'jean.dupont')",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        leftovers, 0,
        "the new login must not inherit another login's grants"
    );
}

#[tokio::test]
async fn oauth_mcp_bearer_tokens_are_rate_limited_like_access_keys() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let client_id = register(&app, "accounts:read").await;
    let parked = authorize(&admin, &client_id, MCP_REDIRECT, "accounts:read").await;
    let state = query(&location(&parked))["state"].clone();
    let approved = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", &client_id),
                ("state", &state),
                ("scope", "accounts:read"),
            ]),
        )
        .send()
        .await;
    let code = query(&location(&approved))["code"].clone();
    let issued = exchange(&app, &code, &client_id, MCP_REDIRECT).await;
    assert_eq!(issued.status, StatusCode::OK, "{}", issued.text());
    let mcp_token = issued.json()["access_token"].as_str().unwrap().to_owned();

    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    for _ in 0..120 {
        let res = app
            .client()
            .post("/mcp")
            .allow_decimal_strings()
            .bearer(&mcp_token)
            .header("accept", "application/json, text/event-stream")
            .json(&ping)
            .send()
            .await;
        assert_ne!(
            res.status,
            StatusCode::TOO_MANY_REQUESTS,
            "first 120 requests must stay within the MCP_KEY budget"
        );
    }
    let limited = app
        .client()
        .post("/mcp")
        .allow_decimal_strings()
        .bearer(&mcp_token)
        .header("accept", "application/json, text/event-stream")
        .json(&ping)
        .send()
        .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn revoking_connected_app_immediately_rejects_ios_access_token_and_mcp_code_replay_invalidates_token()
 {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    // 1. Connected-app revocation immediately invalidates a picsou-ios access token on /api.
    let granted = authorize(&admin, "picsou-ios", "picsou://callback", "read").await;
    let ios_code = query(&location(&granted))["code"].clone();
    let ios_token = exchange(&app, &ios_code, "picsou-ios", "picsou://callback")
        .await
        .json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        app.client()
            .get("/api/auth/sign-in-methods")
            .bearer(&ios_token)
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let apps = admin.get("/api/connected-apps").send().await.json();
    let ios_app_id = apps[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        admin
            .delete(&format!("/api/connected-apps/{ios_app_id}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.client()
            .get("/api/auth/sign-in-methods")
            .bearer(&ios_token)
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "revoking a connected app must immediately reject its picsou-ios access token"
    );

    // 2. Replaying an MCP authorization code immediately invalidates its minted MCP token on /mcp.
    let client_id = register(&app, "accounts:read").await;
    let parked = authorize(&admin, &client_id, MCP_REDIRECT, "accounts:read").await;
    let state = query(&location(&parked))["state"].clone();
    let approved = admin
        .post("/oauth2/authorize")
        .body(
            "application/x-www-form-urlencoded",
            form(&[
                ("client_id", &client_id),
                ("state", &state),
                ("scope", "accounts:read"),
            ]),
        )
        .send()
        .await;
    let mcp_code = query(&location(&approved))["code"].clone();
    let mcp_token = exchange(&app, &mcp_code, &client_id, MCP_REDIRECT)
        .await
        .json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1.0"}
        }
    });
    assert_eq!(
        app.client()
            .post("/mcp")
            .allow_decimal_strings()
            .bearer(&mcp_token)
            .header("accept", "application/json, text/event-stream")
            .json(&init)
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let replayed = exchange(&app, &mcp_code, &client_id, MCP_REDIRECT).await;
    assert_eq!(replayed.status, StatusCode::BAD_REQUEST);
    assert_eq!(replayed.json(), json!({"error": "invalid_grant"}));
    assert_eq!(
        app.client()
            .post("/mcp")
            .allow_decimal_strings()
            .bearer(&mcp_token)
            .header("accept", "application/json, text/event-stream")
            .json(&init)
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "replaying an MCP authorization code must immediately invalidate its minted MCP token"
    );
}
