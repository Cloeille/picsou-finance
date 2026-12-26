use std::time::Duration;

use picsou::testing::{ADMIN_PASSWORD, ADMIN_USERNAME, TestApp};
use reqwest::StatusCode;
use serde_json::json;

fn login_body(username: &str, password: &str, remember: bool) -> serde_json::Value {
    json!({"username": username, "password": password, "rememberMe": remember})
}

#[tokio::test]
async fn wrong_password_and_unknown_user_answer_alike() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    let wrong = client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, "wrong-password", false))
        .send()
        .await;
    let unknown = client
        .post("/api/auth/login")
        .json(&login_body("nobody", "wrong-password", false))
        .send()
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.text(), unknown.text());
    assert_eq!(
        wrong.text(),
        r#"{"type":"about:blank","title":"Unauthorized","status":401,"detail":"Invalid credentials","instance":"/api/auth/login"}"#
    );
    assert!(wrong.set_cookies().is_empty());
}

#[tokio::test]
async fn pending_activation_costs_a_bcrypt_round_too() {
    let app = TestApp::with_admin().await;
    app.create_member("pending", "irrelevant-1").await;
    picsou::db::query("UPDATE app_user SET password_hash = '' WHERE username = 'pending'")
        .execute(&app.state.db)
        .await
        .unwrap();
    let client = app.client();
    let before = app.state.login_timing.burns();
    let response = client
        .post("/api/auth/login")
        .json(&login_body("pending", "whatever-pw", false))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        app.state.login_timing.burns(),
        before + 1,
        "a dummy bcrypt comparison ran"
    );
}

#[tokio::test]
async fn session_login_sets_browser_session_cookies() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    let response = client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, false))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.text(),
        r#"{"role":"ADMIN","displayName":"admin","username":"admin","memberId":1}"#
    );
    let cookies = response.set_cookies();
    assert_eq!(cookies.len(), 2);
    assert!(cookies[0].starts_with("access_token=ey"));
    assert!(
        cookies[0].ends_with("; Path=/; HttpOnly; SameSite=Lax"),
        "{}",
        cookies[0]
    );
    assert!(!cookies[0].contains("Max-Age"));
    assert!(cookies[1].starts_with("refresh_token=ey"));
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn remember_me_issues_a_persistent_series() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    let response = client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
        .send()
        .await;
    let cookies = response.set_cookies();
    assert_eq!(cookies.len(), 3);
    assert!(cookies[0].contains("; Max-Age=900; Path=/"));
    assert!(cookies[1].contains("; Max-Age=604800; Path=/"));
    assert!(cookies[2].starts_with("persistent_token="));
    assert!(cookies[2].contains("; Max-Age=7776000; Path=/"));
    let refresh = client.cookie("refresh_token").unwrap();
    let claims = decode_claims(&refresh);
    let series = client
        .cookie("persistent_token")
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        claims["sid"], series,
        "the refresh token is bound to the series"
    );
    assert_eq!(claims["type"], "refresh");
    assert_eq!(claims["tv"], 0);
}

#[tokio::test]
async fn jwt_claims_match_the_java_tokens() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let token = client.cookie("access_token").unwrap();
    let header = decode_segment(token.split('.').next().unwrap());
    assert_eq!(
        header,
        json!({"alg": "HS384"}),
        "a 48-byte secret signs HS384, as jjwt does"
    );
    let claims = decode_claims(&token);
    let now = picsou::testing::epoch().timestamp();
    assert_eq!(
        claims,
        json!({"sub": "admin", "uid": 1, "role": "ADMIN", "type": "access", "tv": 0, "iat": now, "exp": now + 900})
    );
}

#[tokio::test]
async fn refresh_rotates_and_fails_cleanly() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    app.clock.advance(Duration::from_secs(60));
    let refreshed = client.post("/api/auth/refresh").send().await;
    assert_eq!(refreshed.status, StatusCode::OK);
    assert_eq!(refreshed.json()["username"], "admin");
    assert_eq!(refreshed.set_cookies().len(), 2);

    let anonymous = app.client().post("/api/auth/refresh").send().await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.json()["detail"], "No refresh token");
    assert_eq!(
        anonymous.set_cookies(),
        [
            "access_token",
            "refresh_token",
            "mfa_challenge_token",
            "persistent_token",
            "reauth_proof"
        ]
        .map(|n| format!("{n}=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax"))
    );
}

#[tokio::test]
async fn access_tokens_expire_with_the_clock() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    app.clock.advance(Duration::from_secs(15 * 60 + 1));
    let expired = client.get("/api/auth/mfa/status").send().await;
    assert_eq!(expired.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        expired.text(),
        "{\"status\":401,\"title\":\"Unauthorized\",\"detail\":\"Authentication required\"}\n"
    );
    assert_eq!(
        client.post("/api/auth/refresh").send().await.status,
        StatusCode::OK
    );
    assert_eq!(
        client.get("/api/auth/mfa/status").send().await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn changing_the_password_revokes_every_other_token() {
    let app = TestApp::with_admin().await;
    let elsewhere = app.login_admin().await;
    let here = app.login_admin().await;
    let wrong = here
        .post("/api/auth/change-password")
        .json(&json!({"currentPassword": "nope", "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let changed = here
        .post("/api/auth/change-password")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(
        changed.json(),
        json!({"message": "Password updated successfully"})
    );
    assert_eq!(
        here.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
    assert_eq!(
        elsewhere.get("/api/auth/sessions").send().await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        elsewhere.post("/api/auth/refresh").send().await.status,
        StatusCode::UNAUTHORIZED
    );
    app.login(ADMIN_USERNAME, "a-new-password").await;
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
async fn change_password_rolls_back_when_revoking_sessions_fails() {
    let app = TestApp::with_admin().await;
    let remembered = app.client();
    assert_eq!(
        remembered
            .post("/api/auth/login")
            .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let persistent_cookie = remembered.cookie("persistent_token").unwrap();
    let here = app.login_admin().await;

    install_abort_trigger(
        &app.state.db,
        "UPDATE",
        "persistent_session",
        "abort_ps_revoke_on_pw_change",
    )
    .await;

    let failed = here
        .post("/api/auth/change-password")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);

    drop_trigger(
        &app.state.db,
        "persistent_session",
        "abort_ps_revoke_on_pw_change",
    )
    .await;

    // Because revoking persistent sessions failed, the password update must have rolled back.
    let new_login = app
        .client()
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, "a-new-password", false))
        .send()
        .await;
    assert_eq!(
        new_login.status,
        StatusCode::UNAUTHORIZED,
        "new password must not be committed when session revocation fails"
    );

    // Once the fault is gone, retrying succeeds and revokes the remembered device.
    let retried = here
        .post("/api/auth/change-password")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(retried.status, StatusCode::OK);

    let other_device = app.client();
    other_device.set_cookie("persistent_token", &persistent_cookie);
    assert_eq!(
        other_device.get("/api/auth/sessions").send().await.status,
        StatusCode::UNAUTHORIZED,
        "remembered device must be signed out after password change succeeds"
    );
}

#[tokio::test]
async fn concurrent_password_changes_leave_only_one_session_valid() {
    let app = TestApp::with_admin().await;
    let first = app.login_admin().await;
    let second = app.login_admin().await;

    let (r1, r2) = tokio::join!(
        first
            .post("/api/auth/change-password")
            .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "first-new-password"}))
            .send(),
        second
            .post("/api/auth/change-password")
            .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "second-new-password"}))
            .send(),
    );
    assert_eq!(r1.status, StatusCode::OK);
    assert_eq!(r2.status, StatusCode::OK);

    let s1 = first.get("/api/auth/sessions").send().await.status;
    let s2 = second.get("/api/auth/sessions").send().await.status;
    let valid_count = usize::from(s1 == StatusCode::OK) + usize::from(s2 == StatusCode::OK);
    assert_eq!(
        valid_count, 1,
        "only the winning concurrent password change may keep a valid session (s1={s1}, s2={s2})"
    );
}

#[tokio::test]
async fn remember_me_restores_and_detects_replay() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
        .send()
        .await;
    let original = client.cookie("persistent_token").unwrap();
    client.remove_cookie("access_token");
    client.remove_cookie("refresh_token");

    let restored = client.get("/api/auth/sessions").send().await;
    assert_eq!(restored.status, StatusCode::OK);
    let set = restored.set_cookies();
    assert!(
        set[0].starts_with("access_token=")
            && set[1].starts_with("refresh_token=")
            && set[2].starts_with("persistent_token=")
    );
    let rotated = client.cookie("persistent_token").unwrap();
    assert_ne!(rotated, original);

    // Another tab still holding the pre-rotation token within the grace window is accepted.
    let tab = app.client();
    tab.set_cookie("persistent_token", &original);
    assert_eq!(
        tab.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );

    // Past the grace window the old token is a replay: the whole series is revoked.
    app.clock.advance(Duration::from_secs(31));
    let thief = app.client();
    thief.set_cookie("persistent_token", &original);
    let replay = thief.get("/api/auth/sessions").send().await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        replay.set_cookies(),
        ["persistent_token=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax"]
    );
    let owner = app.client();
    owner.set_cookie(
        "persistent_token",
        &client.cookie("persistent_token").unwrap(),
    );
    assert_eq!(
        owner.get("/api/auth/sessions").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// A browser reopened without its access token sends several requests at once, all with the same
/// remember-me cookie. It keeps whichever Set-Cookie it processes last, in no guaranteed order.
#[tokio::test]
async fn every_cookie_of_a_parallel_restore_keeps_working_after_the_grace_window() {
    const BURST: usize = 4;
    let app = TestApp::with_admin().await;
    for kept in 0..BURST {
        let client = app.client();
        client
            .post("/api/auth/login")
            .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
            .send()
            .await;
        let original = client.cookie("persistent_token").unwrap();
        let tabs: Vec<_> = (0..BURST)
            .map(|_| {
                let tab = app.client();
                tab.set_cookie("persistent_token", &original);
                tab
            })
            .collect();
        let (a, b, c, d) = tokio::join!(
            tabs[0].get("/api/auth/sessions").send(),
            tabs[1].get("/api/auth/sessions").send(),
            tabs[2].get("/api/auth/sessions").send(),
            tabs[3].get("/api/auth/sessions").send(),
        );
        for restored in [a, b, c, d] {
            assert_eq!(restored.status, StatusCode::OK);
        }

        app.clock.advance(Duration::from_secs(16 * 60));
        let reopened = app.client();
        reopened.set_cookie(
            "persistent_token",
            &tabs[kept].cookie("persistent_token").unwrap(),
        );
        assert_eq!(
            reopened.get("/api/auth/sessions").send().await.status,
            StatusCode::OK,
            "the cookie received by request {kept} must still restore the session"
        );
    }
}

/// The response carrying the rotated cookie never arrives; the browser retries with the old one.
#[tokio::test]
async fn a_retry_within_the_grace_window_recovers_a_lost_rotation() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
        .send()
        .await;
    let original = client.cookie("persistent_token").unwrap();
    let lost = app.client();
    lost.set_cookie("persistent_token", &original);
    assert_eq!(
        lost.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
    let rotated = lost.cookie("persistent_token").unwrap();
    assert_ne!(rotated, original);

    app.clock.advance(Duration::from_secs(10));
    client.remove_cookie("access_token");
    client.remove_cookie("refresh_token");
    assert_eq!(
        client.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
    assert_eq!(client.cookie("persistent_token").unwrap(), rotated);

    app.clock.advance(Duration::from_secs(16 * 60));
    client.remove_cookie("access_token");
    client.remove_cookie("refresh_token");
    assert_eq!(
        client.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
}

/// The current token is not the one this server would derive: it was drawn by an earlier version,
/// or under another secret. A grace acceptance must not send a cookie the series does not know.
#[tokio::test]
async fn a_grace_restore_sends_no_cookie_when_it_cannot_derive_the_current_one() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
        .send()
        .await;
    let original = client.cookie("persistent_token").unwrap();
    let series = original.split(':').next().unwrap();
    client.remove_cookie("access_token");
    client.remove_cookie("refresh_token");
    client.get("/api/auth/sessions").send().await;
    picsou::db::query("UPDATE persistent_session SET token_hash = $1")
        .bind(picsou::auth::persistent::sha256_hex("drawn-elsewhere"))
        .execute(&app.state.db)
        .await
        .unwrap();

    let tab = app.client();
    tab.set_cookie("persistent_token", &original);
    let restored = tab.get("/api/auth/sessions").send().await;
    assert_eq!(restored.status, StatusCode::OK);
    let set = restored.set_cookies();
    assert_eq!(set.len(), 2);
    assert!(set[0].starts_with("access_token=") && set[1].starts_with("refresh_token="));

    app.clock.advance(Duration::from_secs(16 * 60));
    let holder = app.client();
    holder.set_cookie("persistent_token", &format!("{series}:drawn-elsewhere"));
    assert_eq!(
        holder.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn logout_revokes_the_series() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true))
        .send()
        .await;
    let persistent = client.cookie("persistent_token").unwrap();
    let out = client.post("/api/auth/logout").send().await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert_eq!(out.set_cookies().len(), 5);
    let later = app.client();
    later.set_cookie("persistent_token", &persistent);
    assert_eq!(
        later.post("/api/auth/refresh").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn logout_and_refresh_require_matching_persistent_secret() {
    let app = TestApp::with_admin().await;
    let victim = app.client();
    let login = login_body(ADMIN_USERNAME, ADMIN_PASSWORD, true);
    victim.post("/api/auth/login").json(&login).send().await;
    let series = victim.cookie("persistent_token").unwrap();
    let series = series.split(':').next().unwrap().to_owned();
    let forged = format!("{series}:forged-secret");

    // Forged persistent cookie must not upgrade a session-only refresh to persistent cookies.
    let session = app.login_admin().await;
    session.set_cookie("persistent_token", &forged);
    let refreshed = session.post("/api/auth/refresh").send().await;
    assert_eq!(refreshed.status, StatusCode::OK);
    assert!(
        refreshed
            .set_cookies()
            .iter()
            .all(|c| !c.contains("Max-Age"))
    );
    assert_eq!(
        decode_claims(&session.cookie("refresh_token").unwrap()).get("sid"),
        None
    );

    // Another member's valid access_token bypasses restore_from_persistent; forged logout must not
    // revoke the victim's series.
    app.create_member("other", "other-password").await;
    let other = app.login("other", "other-password").await;
    let attacker = app.client();
    attacker.set_cookie("access_token", &other.cookie("access_token").unwrap());
    attacker.set_cookie("persistent_token", &forged);
    assert_eq!(
        attacker.post("/api/auth/logout").send().await.status,
        StatusCode::NO_CONTENT
    );

    // Victim's real token still restores, and legitimate logout after rotation revokes the series.
    victim.remove_cookie("access_token");
    victim.remove_cookie("refresh_token");
    assert_eq!(
        victim.get("/api/auth/sessions").send().await.status,
        StatusCode::OK
    );
    let rotated = victim.cookie("persistent_token").unwrap();
    victim.remove_cookie("access_token");
    victim.remove_cookie("refresh_token");
    assert_eq!(
        victim.post("/api/auth/logout").send().await.status,
        StatusCode::NO_CONTENT
    );
    let replay = app.client();
    replay.set_cookie("persistent_token", &rotated);
    assert_eq!(
        replay.post("/api/auth/refresh").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn login_is_rate_limited_per_ip() {
    let app = TestApp::with_admin().await;
    let client = app.client();
    for _ in 0..5 {
        client
            .post("/api/auth/login")
            .json(&login_body(ADMIN_USERNAME, "wrong-password", false))
            .send()
            .await;
    }
    let limited = client
        .post("/api/auth/login")
        .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, false))
        .send()
        .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        limited.json()["detail"],
        "Too many login attempts. Try again in 15 minutes."
    );
    app.clock.advance(Duration::from_secs(15 * 60));
    assert_eq!(
        client
            .post("/api/auth/login")
            .json(&login_body(ADMIN_USERNAME, ADMIN_PASSWORD, false))
            .send()
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn deactivated_accounts_get_no_session() {
    let app = TestApp::with_admin().await;
    app.create_member("sleeper", "sleeper-password").await;
    picsou::db::query("UPDATE app_user SET is_activated = false WHERE username = 'sleeper'")
        .execute(&app.state.db)
        .await
        .unwrap();
    let response = app
        .client()
        .post("/api/auth/login")
        .json(&login_body("sleeper", "sleeper-password", false))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(
        response.json()["detail"],
        "Account not activated. Use your activation link to set a password."
    );
}

#[tokio::test]
async fn username_changes() {
    let app = TestApp::with_admin().await;
    app.create_member("taken", "taken-password").await;
    let client = app.login_admin().await;
    let invalid = client
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "x"}))
        .send()
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    let conflict = client
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "taken"}))
        .send()
        .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.json()["detail"], "Username already taken");
    let same = client
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "admin"}))
        .send()
        .await;
    assert_eq!(same.json(), json!({"username": "admin"}));
    assert!(same.set_cookies().is_empty());
    let renamed = client
        .patch("/api/auth/username")
        .json(&json!({"newUsername": "boss"}))
        .send()
        .await;
    assert_eq!(renamed.json(), json!({"username": "boss"}));
    assert_eq!(
        decode_claims(&client.cookie("access_token").unwrap())["sub"],
        "boss"
    );
    assert_eq!(
        client.post("/api/auth/refresh").send().await.json()["username"],
        "boss"
    );
}

#[tokio::test]
async fn invitation_activation() {
    let app = TestApp::with_admin().await;
    let member: i64 = picsou::db::query_scalar(
        "INSERT INTO family_member (display_name, is_managed) VALUES ('Kid', true) RETURNING id",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO app_user (username, password_hash, member_id, role, is_activated, activation_token, activation_token_expires) \
         VALUES ('kid', '', $1, 'MEMBER', false, 'invite-token', $2)",
    )
    .bind(member)
    .bind(picsou::testing::epoch() + chrono::Duration::days(1))
    .execute(&app.state.db)
    .await
    .unwrap();
    let client = app.client();
    let unknown = client
        .post("/api/auth/activate/nope")
        .json(&json!({"password": "kid-password", "acknowledgedWarning": true}))
        .send()
        .await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    let unacknowledged = client
        .post("/api/auth/activate/invite-token")
        .json(&json!({"password": "kid-password", "acknowledgedWarning": false}))
        .send()
        .await;
    assert_eq!(
        unacknowledged.json()["errors"],
        json!({"acknowledgedWarning": "must be true"})
    );

    app.clock.advance(Duration::from_secs(2 * 86_400));
    let expired = client
        .post("/api/auth/activate/invite-token")
        .json(&json!({"password": "kid-password", "acknowledgedWarning": true}))
        .send()
        .await;
    assert_eq!(expired.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        expired.text(),
        r#"{"error":"Activation token has expired"}"#
    );
    app.clock.set(picsou::testing::epoch());

    let activated = client
        .post("/api/auth/activate/invite-token")
        .json(&json!({"password": "kid-password", "acknowledgedWarning": true}))
        .send()
        .await;
    assert_eq!(
        activated.json(),
        json!({"message": "Account activated successfully"})
    );
    app.login("kid", "kid-password").await;
    let reused = client
        .post("/api/auth/activate/invite-token")
        .json(&json!({"password": "kid-password", "acknowledgedWarning": true}))
        .send()
        .await;
    assert_eq!(reused.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn admin_routes_need_the_admin_role() {
    let app = TestApp::with_admin().await;
    app.create_member("member", "member-password").await;
    let member = app.login("member", "member-password").await;
    let denied = member.get("/api/admin/anything").send().await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let admin = app.login_admin().await;
    assert_eq!(
        admin.get("/api/admin/anything").send().await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.client().get("/api/admin/anything").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn access_keys_authenticate_the_mcp_surface_only() {
    let app = TestApp::with_admin().await;
    let key = app.create_access_key(1, &["accounts:read"]).await;
    let client = app.client();
    let anonymous = client.get("/mcp").send().await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        anonymous.header("www-authenticate"),
        Some(
            format!(
                "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
                app.base_url
            )
            .as_str()
        )
    );
    let authed = reqwest::Client::new()
        .get(format!("{}/mcp", app.base_url))
        .bearer_auth(&key)
        .send()
        .await
        .unwrap();
    assert_eq!(
        authed.status(),
        StatusCode::OK,
        "authenticated access key opens the MCP SSE endpoint"
    );
    assert!(
        authed
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("text/event-stream"))
    );
    drop(authed);
    assert_eq!(
        client
            .get("/mcp")
            .bearer("psk_wrongwrongwrongwrongwrongwrongwron")
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get("/api/auth/sessions")
            .bearer(&key)
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let session = app.login_admin().await;
    let cookie_on_mcp = session.get("/mcp").send().await;
    assert_eq!(
        cookie_on_mcp.status,
        StatusCode::UNAUTHORIZED,
        "web session cookies must not authenticate /mcp"
    );
    assert_eq!(
        cookie_on_mcp.header("www-authenticate"),
        Some(
            format!(
                "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
                app.base_url
            )
            .as_str()
        )
    );
}

#[tokio::test]
async fn a_bearer_access_token_works_like_the_cookie() {
    let app = TestApp::with_admin().await;
    let token = app.login_admin().await.cookie("access_token").unwrap();
    assert_eq!(
        app.client()
            .get("/api/auth/sessions")
            .bearer(&token)
            .send()
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn change_password_is_throttled_per_user() {
    let app = TestApp::builder()
        .with_admin()
        .env("PICSOU_PROXY_IP", "127.0.0.1")
        .spawn()
        .await;
    let client = app.login_admin().await;

    for i in 1..=5 {
        let ip = format!("203.0.113.{i}");
        let resp = client
            .post("/api/auth/change-password")
            .header("x-forwarded-for", &ip)
            .json(&json!({"currentPassword": "wrong-password", "newPassword": "a-new-password"}))
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::UNAUTHORIZED, "attempt {i}");
    }

    let limited = client
        .post("/api/auth/change-password")
        .header("x-forwarded-for", "203.0.113.6")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);

    app.clock.advance(Duration::from_secs(15 * 60));
    assert_eq!(
        client.post("/api/auth/refresh").send().await.status,
        StatusCode::OK
    );
    let ok = client
        .post("/api/auth/change-password")
        .header("x-forwarded-for", "203.0.113.7")
        .json(&json!({"currentPassword": ADMIN_PASSWORD, "newPassword": "a-new-password"}))
        .send()
        .await;
    assert_eq!(ok.status, StatusCode::OK);
}

fn decode_segment(segment: &str) -> serde_json::Value {
    use base64::Engine;
    serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(segment)
            .unwrap(),
    )
    .unwrap()
}

fn decode_claims(token: &str) -> serde_json::Value {
    decode_segment(token.split('.').nth(1).unwrap())
}
