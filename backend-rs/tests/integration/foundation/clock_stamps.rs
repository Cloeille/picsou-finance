//! `updated_at` columns come from the application clock, never from the database's own clock.

use std::time::Duration;

use chrono::{DateTime, Utc};
use picsou::clock::Clock;
use picsou::testing::{ADMIN_PASSWORD, ADMIN_USERNAME, TestApp};
use reqwest::StatusCode;
use serde_json::json;

const LATER: Duration = Duration::from_secs(60);

async fn updated_at(app: &TestApp, sql: &str) -> DateTime<Utc> {
    picsou::db::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn changing_the_password_stamps_the_app_clock() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    app.clock.advance(LATER);
    let changed = client
        .post("/api/auth/change-password")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(
        updated_at(&app, "SELECT updated_at FROM app_user").await,
        app.clock.now()
    );
}

#[tokio::test]
async fn renaming_the_user_stamps_the_app_clock() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    app.clock.advance(LATER);
    let renamed = client
        .patch("/api/auth/username")
        .json(&json!({"newUsername": format!("{ADMIN_USERNAME}2")}))
        .send()
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    assert_eq!(
        updated_at(&app, "SELECT updated_at FROM app_user").await,
        app.clock.now()
    );
}

#[tokio::test]
async fn mfa_enrollment_and_use_stamp_the_app_clock() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    app.clock.advance(LATER);
    let init = client
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": ADMIN_PASSWORD}))
        .send()
        .await;
    assert_eq!(init.status, StatusCode::OK);
    let started = app.clock.now();
    assert_eq!(
        updated_at(&app, "SELECT updated_at FROM user_mfa").await,
        started
    );
    assert_eq!(
        updated_at(&app, "SELECT created_at FROM user_mfa").await,
        started
    );

    app.clock.advance(LATER);
    let secret = init.json()["secret"].as_str().unwrap().to_owned();
    let code = picsou::setup_auth::mfa::current_code(&app.state, &secret).unwrap();
    let verified = client
        .post("/api/auth/mfa/enroll/verify")
        .json(&json!({"code": code}))
        .send()
        .await;
    assert_eq!(verified.status, StatusCode::OK);
    assert_eq!(
        updated_at(&app, "SELECT updated_at FROM user_mfa").await,
        app.clock.now()
    );

    app.clock.advance(Duration::from_secs(30));
    let user = picsou::auth::users::find_primary_active(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let next = picsou::setup_auth::mfa::current_code(&app.state, &secret).unwrap();
    assert!(
        picsou::setup_auth::mfa::verify_totp(&app.state, &user, &next)
            .await
            .unwrap()
    );
    assert_eq!(
        updated_at(&app, "SELECT updated_at FROM user_mfa").await,
        app.clock.now()
    );
}

#[tokio::test]
async fn an_app_setting_update_stamps_the_app_clock() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    app.clock.advance(LATER);
    let saved = admin
        .put("/api/admin/settings/sync-schedule")
        .json(&json!({"times": ["06:00"]}))
        .send()
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);
    let key = "scheduler.daily-sync-times";
    let stamp =
        |column: &str| format!("SELECT {column} FROM app_setting WHERE setting_key = '{key}'");
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );
    assert_eq!(
        updated_at(&app, &stamp("created_at")).await,
        app.clock.now()
    );

    app.clock.advance(LATER);
    let again = admin
        .put("/api/admin/settings/sync-schedule")
        .json(&json!({"times": ["07:00"]}))
        .send()
        .await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );
}

async fn livret(admin: &picsou::testing::Client) -> i64 {
    let created = admin
        .post("/api/accounts")
        .json(&json!({"name": "Livret A", "type": "LIVRET_A", "currency": "EUR", "currentBalance": 100}))
        .send()
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    created.json()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn display_preferences_stamp_the_app_clock() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = livret(&admin).await;
    app.clock.advance(LATER);
    let pinned = admin
        .put(&format!("/api/accounts/{id}/pinned"))
        .json(&json!({"pinned": true}))
        .send()
        .await;
    assert_eq!(pinned.status, StatusCode::OK, "{}", pinned.text());
    let stamp = |column: &str| format!("SELECT {column} FROM account_display_pref");
    assert_eq!(
        updated_at(&app, &stamp("created_at")).await,
        app.clock.now()
    );
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );

    app.clock.advance(LATER);
    let cleared = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": []}))
        .send()
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text());
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );
}

#[tokio::test]
async fn a_savings_config_upsert_stamps_the_app_clock() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = livret(&admin).await;
    let config = json!({"product": "LIVRET_A", "annualRate": 2.4, "rateBasis": "NET"});
    app.clock.advance(LATER);
    let saved = admin
        .put(&format!("/api/accounts/{id}/savings-config"))
        .json(&config)
        .send()
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let stamp = |column: &str| format!("SELECT {column} FROM savings_interest_config");
    assert_eq!(
        updated_at(&app, &stamp("created_at")).await,
        app.clock.now()
    );
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );

    app.clock.advance(LATER);
    let again = admin
        .put(&format!("/api/accounts/{id}/savings-config"))
        .json(&config)
        .send()
        .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text());
    assert_eq!(
        updated_at(&app, &stamp("updated_at")).await,
        app.clock.now()
    );
}
