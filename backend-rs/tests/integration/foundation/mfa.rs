use std::time::Duration;

use picsou::testing::{ADMIN_PASSWORD, ADMIN_USERNAME, Client, TestApp};
use reqwest::StatusCode;
use serde_json::json;

async fn enroll_with_password(
    app: &TestApp,
    client: &Client,
    password: &str,
) -> (String, Vec<String>) {
    let init = client
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": password}))
        .send()
        .await;
    assert_eq!(init.status, StatusCode::OK);
    let init = init.json();
    let secret = init["secret"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 32);
    assert!(
        init["qrCodeDataUri"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,iVBOR")
    );
    let verified = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": code(app, &secret)}))
        .send()
        .await;
    assert_eq!(verified.status, StatusCode::OK);
    let codes = verified.json()["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect();
    (secret, codes)
}

/// Enrolls the admin and returns (secret, recovery codes).
async fn enroll(app: &TestApp, client: &Client) -> (String, Vec<String>) {
    enroll_with_password(app, client, ADMIN_PASSWORD).await
}

fn code(app: &TestApp, secret: &str) -> String {
    picsou::setup_auth::mfa::current_code(&app.state, secret).unwrap()
}

#[tokio::test]
async fn enrollment() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.text(),
        r#"{"enabled":false,"remainingRecoveryCodes":0}"#
    );
    let wrong = client
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": "nope"}))
        .send()
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert_eq!(wrong.json()["detail"], "Current password is incorrect");
    let not_started = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": "123456"}))
        .send()
        .await;
    assert_eq!(not_started.json()["detail"], "MFA enrollment not started");
    let malformed = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": "12"}))
        .send()
        .await;
    assert_eq!(
        malformed.json()["errors"],
        json!({"code": "TOTP code must be 6 digits"})
    );

    let (_, codes) = enroll(&app, &client).await;
    assert_eq!(codes.len(), 10);
    assert!(
        codes
            .iter()
            .all(|c| c.len() == 8 && c.chars().all(|ch| ch.is_ascii_digit()))
    );
    let status = client.get("/api/auth/mfa/status").send().await.json();
    assert_eq!(
        status,
        json!({"enabled": true, "enrolledAt": "2026-01-15T10:00:00Z", "remainingRecoveryCodes": 10})
    );
    let again = client
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": ADMIN_PASSWORD}))
        .send()
        .await;
    assert_eq!(again.json()["detail"], "MFA is already enabled");
}

#[tokio::test]
async fn the_secret_is_stored_encrypted() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let (secret, _) = enroll(&app, &client).await;
    let stored: String = picsou::db::query_scalar("SELECT totp_secret_enc FROM user_mfa")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_ne!(stored, secret);
    assert_eq!(app.state.crypto.decrypt(&stored).unwrap(), secret);
}

#[tokio::test]
async fn login_challenge() {
    let app = TestApp::with_admin().await;
    let (secret, codes) = enroll(&app, &app.login_admin().await).await;
    app.clock.advance(Duration::from_secs(30));

    let client = app.client();
    let login = client
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD, "rememberMe": true}))
        .send()
        .await;
    assert_eq!(login.status, StatusCode::OK);
    assert_eq!(
        login.json(),
        json!({"mfaRequired": true, "username": "admin"})
    );
    let cookies = login.set_cookies();
    assert_eq!(cookies.len(), 4);
    assert!(cookies[0].starts_with("access_token=; Max-Age=0"));
    assert!(cookies[3].starts_with("mfa_challenge_token=") && cookies[3].contains("Max-Age=300"));
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.status,
        StatusCode::UNAUTHORIZED
    );

    let none = app
        .client()
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": "123456"}))
        .send()
        .await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert_eq!(none.json()["detail"], "No MFA challenge in progress");

    let wrong = client
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": "000000"}))
        .send()
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert_eq!(wrong.json()["detail"], "Invalid verification code");
    assert!(
        client.cookie("mfa_challenge_token").is_some(),
        "a wrong code keeps the challenge"
    );

    let current = code(&app, &secret);
    let verified = client
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": current}))
        .send()
        .await;
    assert_eq!(verified.status, StatusCode::OK);
    assert_eq!(verified.json()["username"], "admin");
    assert!(
        client.cookie("persistent_token").is_some(),
        "the remember-me choice survives the challenge"
    );
    assert!(client.cookie("mfa_challenge_token").is_none());
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.status,
        StatusCode::OK
    );

    // The same code cannot be used twice.
    let other = app.client();
    other
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD}))
        .send()
        .await;
    let replay = other
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": current}))
        .send()
        .await;
    assert_eq!(replay.status, StatusCode::BAD_REQUEST);

    // A recovery code works once.
    let recovery = other
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": codes[0], "isRecoveryCode": true}))
        .send()
        .await;
    assert_eq!(recovery.status, StatusCode::OK);
    // Five verifications per user per 15 minutes.
    app.clock.advance(Duration::from_secs(15 * 60));
    let third = app.client();
    third
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD}))
        .send()
        .await;
    let reused = third
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": codes[0], "isRecoveryCode": true}))
        .send()
        .await;
    assert_eq!(reused.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        third.get("/api/auth/mfa/status").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_second_factor_presented_twice_at_the_same_instant_is_accepted_once() {
    use picsou::setup_auth::mfa::{verify_recovery_code, verify_totp};

    let app = TestApp::with_admin().await;
    let (secret, codes) = enroll(&app, &app.login_admin().await).await;
    app.clock.advance(Duration::from_secs(30));
    let user = picsou::auth::users::find_primary_active(&app.state.db)
        .await
        .expect("read the admin")
        .expect("the admin exists");
    let accepted = |a: bool, b: bool| usize::from(a) + usize::from(b);

    let totp = code(&app, &secret);
    let (first, second) = tokio::join!(
        verify_totp(&app.state, &user, &totp),
        verify_totp(&app.state, &user, &totp),
    );
    assert_eq!(accepted(first.unwrap(), second.unwrap()), 1, "TOTP code");

    let (first, second) = tokio::join!(
        verify_recovery_code(&app.state, &user, &codes[0]),
        verify_recovery_code(&app.state, &user, &codes[0]),
    );
    assert_eq!(
        accepted(first.unwrap(), second.unwrap()),
        1,
        "recovery code"
    );
}

#[tokio::test]
async fn a_trusted_device_skips_the_challenge() {
    let app = TestApp::with_admin().await;
    let (secret, _) = enroll(&app, &app.login_admin().await).await;
    app.clock.advance(Duration::from_secs(30));
    let device = app.client();
    device
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD}))
        .send()
        .await;
    let trusted = device
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": code(&app, &secret), "trustDevice": true}))
        .send()
        .await;
    assert_eq!(trusted.status, StatusCode::OK);
    device.remove_cookie("access_token");
    device.remove_cookie("refresh_token");
    let again = device
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD}))
        .send()
        .await;
    assert_eq!(
        again.json()["role"],
        "ADMIN",
        "no second challenge on a trusted device"
    );
}

async fn trusted_device(app: &TestApp) -> Client {
    let (secret, _) = enroll(app, &app.login_admin().await).await;
    app.clock.advance(Duration::from_secs(30));
    let device = app.client();
    let creds = json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD});
    device.post("/api/auth/login").json(&creds).send().await;
    let verify = json!({"code": code(app, &secret), "trustDevice": true});
    let trusted = device
        .post("/api/auth/mfa/verify")
        .json(&verify)
        .send()
        .await;
    assert_eq!(trusted.status, StatusCode::OK);
    device
}

#[tokio::test]
async fn a_forged_persistent_token_with_a_valid_series_does_not_bypass_mfa() {
    let app = TestApp::with_admin().await;
    let victim = trusted_device(&app).await;
    let persistent = victim.cookie("persistent_token").unwrap();
    let series = persistent.split(':').next().unwrap();

    // Another member's valid access_token bypasses restore_from_persistent in the auth layer.
    app.create_member("other", "other-password").await;
    let other = app.login("other", "other-password").await;
    let creds = json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD});

    let attacker = app.client();
    attacker.set_cookie("access_token", &other.cookie("access_token").unwrap());
    attacker.set_cookie("persistent_token", &format!("{series}:forged-secret"));
    let login = attacker.post("/api/auth/login").json(&creds).send().await;
    assert_eq!(login.status, StatusCode::OK);
    assert_eq!(
        login.json(),
        json!({"mfaRequired": true, "username": ADMIN_USERNAME})
    );
    assert!(attacker.cookie("mfa_challenge_token").is_some());
    assert_eq!(
        attacker.get("/api/auth/mfa/status").send().await.status,
        StatusCode::UNAUTHORIZED
    );

    // The forged attempt must not revoke the victim's real trusted-device session.
    victim.remove_cookie("access_token");
    victim.remove_cookie("refresh_token");
    let victim_login = victim.post("/api/auth/login").json(&creds).send().await;
    assert_eq!(victim_login.status, StatusCode::OK);
    assert_eq!(victim_login.json()["role"], "ADMIN");
}

#[tokio::test]
async fn a_trusted_device_with_valid_access_and_current_persistent_token_skips_mfa() {
    let app = TestApp::with_admin().await;
    let device = trusted_device(&app).await;
    assert!(device.cookie("access_token").is_some());

    // Keeps access_token so restore_from_persistent is skipped and current token_hash is checked.
    let creds = json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD});
    let again = device.post("/api/auth/login").json(&creds).send().await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json()["role"], "ADMIN");
}

#[tokio::test]
async fn a_rotated_trusted_device_token_skips_mfa_only_within_the_grace_window() {
    let app = TestApp::with_admin().await;
    let device = trusted_device(&app).await;
    let original = device.cookie("persistent_token").unwrap();
    let creds = json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD});

    // Rotate the persistent token once via restore_from_persistent.
    device.remove_cookie("access_token");
    device.remove_cookie("refresh_token");
    assert_eq!(
        device.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
    let rotated = device.cookie("persistent_token").unwrap();
    let valid_access = device.cookie("access_token").unwrap();
    assert_ne!(rotated, original);

    // At the end of the 30s rotation grace window, the previous token is still accepted.
    app.clock.advance(Duration::from_secs(30));
    let in_grace = app.client();
    in_grace.set_cookie("access_token", &valid_access);
    in_grace.set_cookie("persistent_token", &original);
    let within = in_grace.post("/api/auth/login").json(&creds).send().await;
    assert_eq!(within.status, StatusCode::OK);
    assert_eq!(within.json()["role"], "ADMIN");

    // One second past the grace window, the previous token must no longer skip MFA.
    app.clock.advance(Duration::from_secs(1));
    let expired_grace = app.client();
    expired_grace.set_cookie("access_token", &valid_access);
    expired_grace.set_cookie("persistent_token", &original);
    let outside = expired_grace
        .post("/api/auth/login")
        .json(&creds)
        .send()
        .await;
    assert_eq!(outside.status, StatusCode::OK);
    assert_eq!(
        outside.json(),
        json!({"mfaRequired": true, "username": ADMIN_USERNAME})
    );
    assert_eq!(
        expired_grace
            .get("/api/auth/mfa/status")
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    // The rotated current token remains trusted past the grace window.
    let current = app.client();
    current.set_cookie("access_token", &valid_access);
    current.set_cookie("persistent_token", &rotated);
    let still_trusted = current.post("/api/auth/login").json(&creds).send().await;
    assert_eq!(still_trusted.status, StatusCode::OK);
    assert_eq!(still_trusted.json()["role"], "ADMIN");
}

#[tokio::test]
async fn an_untrusted_remember_me_cookie_does_not_bypass_mfa() {
    let app = TestApp::with_admin().await;
    let remembered = app.client();
    remembered
        .post("/api/auth/login")
        .json(&json!({"username": ADMIN_USERNAME, "password": ADMIN_PASSWORD, "rememberMe": true}))
        .send()
        .await;
    let other = app.login_admin().await;
    let init = other
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": ADMIN_PASSWORD}))
        .send()
        .await
        .json();
    let secret = init["secret"].as_str().unwrap().to_owned();
    other
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    let persistent = remembered.cookie("persistent_token").unwrap();
    let fresh = app.client();
    fresh.set_cookie("persistent_token", &persistent);
    assert_eq!(
        fresh.get("/api/auth/sessions").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn regenerate_and_disable() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let (secret, codes) = enroll(&app, &client).await;
    app.clock.advance(Duration::from_secs(30));
    let by_recovery = client
        .post("/api/auth/mfa/recovery-codes/regenerate")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": codes[0]}))
        .send()
        .await;
    assert_eq!(
        by_recovery.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an 8-digit code fails the 6-digit pattern"
    );
    let regenerated = client
        .post("/api/auth/mfa/recovery-codes/regenerate")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(regenerated.status, StatusCode::OK);
    let fresh: Vec<String> = regenerated.json()["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect();
    let wrong = client
        .post("/api/auth/mfa/disable")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": codes[0], "isRecoveryCode": true}))
        .send()
        .await;
    assert_eq!(
        wrong.status,
        StatusCode::BAD_REQUEST,
        "the old codes are gone"
    );
    let disabled = client
        .post("/api/auth/mfa/disable")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": fresh[0], "isRecoveryCode": true}))
        .send()
        .await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT);
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.json()["enabled"],
        false
    );
}

async fn install_abort_trigger(db: &picsou::db::Db, event: &str, table: &str, name: &str) {
    match db {
        picsou::db::Db::Postgres(pool) => {
            let fn_name = format!("{name}_fn");
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE OR REPLACE FUNCTION {fn_name}() RETURNS trigger AS $$ \
                 BEGIN RAISE EXCEPTION 'injected failure'; END; \
                 $$ LANGUAGE plpgsql; \
                 CREATE TRIGGER {name} BEFORE {event} ON {table} \
                 FOR EACH ROW EXECUTE FUNCTION {fn_name}();"
            )))
            .execute(pool)
            .await
            .expect("install pg trigger");
        }
        picsou::db::Db::Sqlite(sq) => {
            let sql = format!(
                "CREATE TRIGGER {name} BEFORE {event} ON {table} \
                 BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
            );
            sq.with_conn(move |conn| {
                conn.execute_batch(&sql)?;
                Ok(())
            })
            .expect("install sqlite trigger");
        }
    }
}

async fn drop_trigger(db: &picsou::db::Db, table: &str, name: &str) {
    match db {
        picsou::db::Db::Postgres(pool) => {
            let fn_name = format!("{name}_fn");
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "DROP TRIGGER IF EXISTS {name} ON {table}; \
                 DROP FUNCTION IF EXISTS {fn_name}();"
            )))
            .execute(pool)
            .await
            .expect("drop pg trigger");
        }
        picsou::db::Db::Sqlite(sq) => {
            let sql = format!("DROP TRIGGER IF EXISTS {name};");
            sq.with_conn(move |conn| {
                conn.execute_batch(&sql)?;
                Ok(())
            })
            .expect("drop sqlite trigger");
        }
    }
}

#[tokio::test]
async fn enroll_verify_rolls_back_when_storing_recovery_codes_fails() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let init = client
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": ADMIN_PASSWORD}))
        .send()
        .await;
    assert_eq!(init.status, StatusCode::OK);
    let secret = init.json()["secret"].as_str().unwrap().to_owned();

    install_abort_trigger(
        &app.state.db,
        "INSERT",
        "user_mfa_recovery_code",
        "abort_rc_insert",
    )
    .await;

    let failed = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);

    drop_trigger(&app.state.db, "user_mfa_recovery_code", "abort_rc_insert").await;

    let status = client.get("/api/auth/mfa/status").send().await.json();
    assert_eq!(
        status["enabled"], false,
        "2FA must not stay enabled with zero recovery codes"
    );
    assert_eq!(status["remainingRecoveryCodes"], 0);

    let retried = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(retried.status, StatusCode::OK);
    assert_eq!(
        retried.json()["recoveryCodes"].as_array().unwrap().len(),
        10
    );
}

#[tokio::test]
async fn regenerate_rolls_back_when_inserting_new_recovery_codes_fails() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let (secret, original_codes) = enroll(&app, &client).await;
    app.clock.advance(Duration::from_secs(30));

    install_abort_trigger(
        &app.state.db,
        "INSERT",
        "user_mfa_recovery_code",
        "abort_rc_regen",
    )
    .await;

    let failed = client
        .post("/api/auth/mfa/recovery-codes/regenerate")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);

    drop_trigger(&app.state.db, "user_mfa_recovery_code", "abort_rc_regen").await;

    let status = client.get("/api/auth/mfa/status").send().await.json();
    assert_eq!(status["enabled"], true);
    assert_eq!(
        status["remainingRecoveryCodes"], 10,
        "existing recovery codes must survive a failed regenerate"
    );

    let disabled = client
        .post("/api/auth/mfa/disable")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": original_codes[0], "isRecoveryCode": true}))
        .send()
        .await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn disable_rolls_back_when_deleting_mfa_fails() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let (secret, _) = enroll(&app, &client).await;
    app.clock.advance(Duration::from_secs(30));

    install_abort_trigger(&app.state.db, "DELETE", "user_mfa", "abort_mfa_delete").await;

    let failed = client
        .post("/api/auth/mfa/disable")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);

    drop_trigger(&app.state.db, "user_mfa", "abort_mfa_delete").await;

    let status = client.get("/api/auth/mfa/status").send().await.json();
    assert_eq!(status["enabled"], true);
    assert_eq!(
        status["remainingRecoveryCodes"], 10,
        "recovery codes must not be deleted when disabling 2FA rolls back"
    );
}

async fn app_with_proxy() -> TestApp {
    TestApp::builder()
        .with_admin()
        .env("PICSOU_PROXY_IP", "127.0.0.1")
        .spawn()
        .await
}

async fn post_from(
    client: &Client,
    path: &str,
    ip: &str,
    body: &serde_json::Value,
) -> picsou::testing::Response {
    client
        .post(path)
        .header("x-forwarded-for", ip)
        .json(body)
        .send()
        .await
}

async fn start_mfa_login(app: &TestApp, username: &str, password: &str, ip: &str) -> Client {
    let client = app.client();
    let resp = post_from(
        &client,
        "/api/auth/login",
        ip,
        &json!({"username": username, "password": password}),
    )
    .await;
    assert_eq!(resp.status, StatusCode::OK);
    assert_eq!(resp.json()["mfaRequired"], true);
    assert!(client.cookie("mfa_challenge_token").is_some());
    client
}

fn wrong_code(app: &TestApp, secret: &str) -> &'static str {
    let valid =
        [-1, 0, 1].map(|d| picsou::setup_auth::mfa::code_at_offset(&app.state, secret, d).unwrap());
    ["000000", "111111", "222222", "333333"]
        .into_iter()
        .find(|c| valid.iter().all(|v| v.as_str() != *c))
        .unwrap()
}

#[tokio::test]
async fn mfa_challenge_is_rejected_after_password_change_or_deactivation() {
    let app = TestApp::with_admin().await;
    let active = app.login_admin().await;
    let (secret, _) = enroll(&app, &active).await;
    app.clock.advance(Duration::from_secs(30));

    // Password change bumps token_version -> outstanding challenge fails.
    let stale_after_pw = start_mfa_login(&app, ADMIN_USERNAME, ADMIN_PASSWORD, "127.0.0.1").await;
    assert_eq!(
        active
            .post("/api/auth/change-password")
            .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let rejected = stale_after_pw
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(rejected.status, StatusCode::UNAUTHORIZED);
    assert_eq!(rejected.json()["detail"], "Invalid MFA challenge");
    assert!(stale_after_pw.cookie("mfa_challenge_token").is_none());
    assert!(stale_after_pw.cookie("access_token").is_none());

    // A fresh challenge issued after the password change carries the bumped token_version and works.
    let fresh_after_pw = start_mfa_login(&app, ADMIN_USERNAME, "a-new-password", "127.0.0.1").await;
    let accepted = fresh_after_pw
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(accepted.status, StatusCode::OK);
    assert!(fresh_after_pw.cookie("mfa_challenge_token").is_none());
    assert!(fresh_after_pw.cookie("access_token").is_some());
    app.clock.advance(Duration::from_secs(30));

    // Deactivation without bumping token_version -> outstanding challenge fails.
    let stale_after_disable =
        start_mfa_login(&app, ADMIN_USERNAME, "a-new-password", "127.0.0.1").await;
    picsou::db::query("UPDATE app_user SET is_activated = false WHERE username = $1")
        .bind(ADMIN_USERNAME)
        .execute(&app.state.db)
        .await
        .unwrap();
    let deactivated = stale_after_disable
        .post("/api/auth/mfa/verify")
        .json(&json!({"code": code(&app, &secret)}))
        .send()
        .await;
    assert_eq!(deactivated.status, StatusCode::UNAUTHORIZED);
    assert_eq!(deactivated.json()["detail"], "Invalid MFA challenge");
    assert!(stale_after_disable.cookie("mfa_challenge_token").is_none());
    assert!(stale_after_disable.cookie("access_token").is_none());
}

#[tokio::test]
async fn mfa_verify_is_throttled_per_user_across_ips_and_capped_per_ip() {
    let app = app_with_proxy().await;
    let (admin_secret, _) = enroll(&app, &app.login_admin().await).await;
    app.create_member("bob", "bob-password-1").await;
    let (bob_secret, _) = enroll_with_password(
        &app,
        &app.login("bob", "bob-password-1").await,
        "bob-password-1",
    )
    .await;
    app.clock.advance(Duration::from_secs(30));

    let admin = start_mfa_login(&app, ADMIN_USERNAME, ADMIN_PASSWORD, "203.0.113.1").await;
    let bad = json!({"code": wrong_code(&app, &admin_secret)});
    for i in 1..=5 {
        let ip = format!("203.0.113.{i}");
        assert_eq!(
            post_from(&admin, "/api/auth/mfa/verify", &ip, &bad)
                .await
                .status,
            StatusCode::BAD_REQUEST,
            "attempt {i}"
        );
    }
    let valid = json!({"code": code(&app, &admin_secret)});
    assert_eq!(
        post_from(&admin, "/api/auth/mfa/verify", "203.0.113.6", &valid)
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert!(admin.cookie("mfa_challenge_token").is_none());

    // Another user sharing an IP admin already used is unaffected.
    let bob = start_mfa_login(&app, "bob", "bob-password-1", "203.0.113.1").await;
    assert_eq!(
        post_from(
            &bob,
            "/api/auth/mfa/verify",
            "203.0.113.1",
            &json!({"code": code(&app, &bob_secret)}),
        )
        .await
        .status,
        StatusCode::OK
    );

    // Cookie-less spam from a single IP still hits the coarse per-IP cap (20/15m).
    let spammer = app.client();
    for i in 1..=20 {
        assert_eq!(
            post_from(
                &spammer,
                "/api/auth/mfa/verify",
                "198.51.100.1",
                &json!({"code": "123456"}),
            )
            .await
            .status,
            StatusCode::UNAUTHORIZED,
            "ip attempt {i}"
        );
    }
    assert_eq!(
        post_from(
            &spammer,
            "/api/auth/mfa/verify",
            "198.51.100.1",
            &json!({"code": "123456"}),
        )
        .await
        .status,
        StatusCode::TOO_MANY_REQUESTS
    );

    app.clock.advance(Duration::from_secs(15 * 60));
    let retry = start_mfa_login(&app, ADMIN_USERNAME, ADMIN_PASSWORD, "203.0.113.7").await;
    assert_eq!(
        post_from(
            &retry,
            "/api/auth/mfa/verify",
            "203.0.113.7",
            &json!({"code": code(&app, &admin_secret)}),
        )
        .await
        .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn mfa_enroll_endpoints_are_throttled_per_user_across_ips() {
    let app = app_with_proxy().await;
    let client = app.login_admin().await;

    let wrong_pw = json!({"currentPassword": "wrong-password"});
    let right_pw = json!({"currentPassword": ADMIN_PASSWORD});
    for i in 1..=10 {
        let ip = format!("203.0.113.{i}");
        assert_eq!(
            post_from(&client, "/api/auth/mfa/enroll/init", &ip, &wrong_pw)
                .await
                .status,
            StatusCode::BAD_REQUEST,
            "init attempt {i}"
        );
    }
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/enroll/init",
            "203.0.113.11",
            &right_pw
        )
        .await
        .status,
        StatusCode::TOO_MANY_REQUESTS
    );

    app.clock.advance(Duration::from_secs(60 * 60));
    assert_eq!(
        client.post("/api/auth/refresh").send().await.status,
        StatusCode::OK
    );
    let init = post_from(
        &client,
        "/api/auth/mfa/enroll/init",
        "203.0.113.12",
        &right_pw,
    )
    .await;
    assert_eq!(init.status, StatusCode::OK);
    let secret = init.json()["secret"].as_str().unwrap().to_owned();

    let bad = json!({"code": wrong_code(&app, &secret)});
    for i in 1..=5 {
        let ip = format!("203.0.113.{i}");
        assert_eq!(
            post_from(&client, "/api/auth/mfa/enroll/verify", &ip, &bad)
                .await
                .status,
            StatusCode::BAD_REQUEST,
            "verify attempt {i}"
        );
    }
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/enroll/verify",
            "203.0.113.6",
            &json!({"code": code(&app, &secret)}),
        )
        .await
        .status,
        StatusCode::TOO_MANY_REQUESTS
    );

    app.clock.advance(Duration::from_secs(15 * 60));
    assert_eq!(
        client.post("/api/auth/refresh").send().await.status,
        StatusCode::OK
    );
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/enroll/verify",
            "203.0.113.7",
            &json!({"code": code(&app, &secret)}),
        )
        .await
        .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn mfa_disable_and_regenerate_are_throttled_per_user() {
    let app = app_with_proxy().await;
    let client = app.login_admin().await;
    let (secret, _) = enroll(&app, &client).await;
    app.clock.advance(Duration::from_secs(30));

    let bad = json!({"currentPassword": ADMIN_PASSWORD, "code": wrong_code(&app, &secret)});
    for i in 1..=3 {
        let ip = format!("203.0.113.{i}");
        assert_eq!(
            post_from(&client, "/api/auth/mfa/disable", &ip, &bad)
                .await
                .status,
            StatusCode::BAD_REQUEST,
            "disable {i}"
        );
    }
    for i in 4..=5 {
        let ip = format!("203.0.113.{i}");
        assert_eq!(
            post_from(
                &client,
                "/api/auth/mfa/recovery-codes/regenerate",
                &ip,
                &bad
            )
            .await
            .status,
            StatusCode::BAD_REQUEST,
            "regenerate {i}"
        );
    }

    let valid = json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)});
    assert_eq!(
        post_from(&client, "/api/auth/mfa/disable", "203.0.113.6", &valid)
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/recovery-codes/regenerate",
            "203.0.113.7",
            &valid,
        )
        .await
        .status,
        StatusCode::TOO_MANY_REQUESTS
    );

    app.clock.advance(Duration::from_secs(15 * 60));
    assert_eq!(
        client.post("/api/auth/refresh").send().await.status,
        StatusCode::OK
    );
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/recovery-codes/regenerate",
            "203.0.113.8",
            &json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)}),
        )
        .await
        .status,
        StatusCode::OK
    );

    app.clock.advance(Duration::from_secs(30));
    assert_eq!(
        post_from(
            &client,
            "/api/auth/mfa/disable",
            "203.0.113.9",
            &json!({"currentPassword": ADMIN_PASSWORD, "code": code(&app, &secret)}),
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
}
