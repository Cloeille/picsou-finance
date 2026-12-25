//! Fixtures shared by the connector tests: an app whose sidecar URL points at a wiremock server,
//! the members, and reads of the session row a sync leaves behind.

use picsou::connectors::sidecar::session::{self, SidecarSession};
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{ADMIN_USERNAME, Client, TestApp};
use rust_decimal::Decimal;
use wiremock::MockServer;

pub fn d(value: &str) -> Decimal {
    value.parse().expect("decimal literal")
}

/// A set-up app whose `url_var` sidecar (BOURSE_DIRECT_AUTH_URL, ...) is the wiremock server.
pub async fn app_with_sidecar(url_var: &str, sidecar: &MockServer) -> TestApp {
    TestApp::builder()
        .with_admin()
        .env(url_var, sidecar.uri())
        .spawn()
        .await
}

/// The signed-in admin and their member id.
pub async fn admin(app: &TestApp) -> (Client, i64) {
    let client = app.login_admin().await;
    let member_id = picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = $1")
        .bind(ADMIN_USERNAME)
        .fetch_one(&app.state.db)
        .await
        .expect("admin member");
    (client, member_id)
}

/// A second member with a login, signed in.
pub async fn member(app: &TestApp, username: &str) -> (Client, i64) {
    let (_, member_id) = app.create_member(username, "password-1234").await;
    (app.login(username, "password-1234").await, member_id)
}

/// Waits until every queued sync job has run.
pub async fn settle(app: &TestApp) {
    app.state.connectors.jobs.wait_idle().await;
}

pub async fn session_of(
    app: &TestApp,
    bank: SidecarBank,
    member_id: i64,
) -> Option<SidecarSession> {
    session::find(&app.state.db, bank, member_id)
        .await
        .expect("session read")
}

/// A successful session check followed by a failed financial read must keep
/// the same cookie scope, even when the adapter supplies a malformed renewal.
pub async fn check_cookie_renewal(
    bank: SidecarBank,
    url: &str,
    path: &str,
    brand: Option<&str>,
    domain: &str,
) {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use picsou::sync::member_sync::resync_scheduled;
    use serde_json::json;
    use wiremock::matchers::{body_json, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let jar = |value: &str, host: &str, name: Option<&str>| {
        let cookies = json!([{"name":"S", "domain":host, "path":"/", "value":value}]);
        match name {
            Some(b) => STANDARD.encode(json!({"v":2,"brand":b,"cookies":cookies}).to_string()),
            None => json!({"cookies":cookies}).to_string(),
        }
    };
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(url, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let old = jar("initial", domain, brand);
    let new = jar("renewed", domain, brand);
    store_session(&app, bank, owner, &old).await;
    let status_path = format!("/api/{}/status", bank.source());
    for (replacement, code) in [
        (jar("new", "outside.invalid", brand), "INVALID_DATA"),
        (
            jar(
                "new",
                domain,
                Some(if brand == Some("bnp") {
                    "hellobank"
                } else {
                    "bnp"
                }),
            ),
            "INVALID_DATA",
        ),
        (jar(" ", domain, brand), "INVALID_DATA"),
        (new.clone(), "SESSION_EXPIRED"),
        (new.clone(), "PORTFOLIO_INCOMPLETE"),
    ] {
        sidecar.reset().await;
        answer(
            &sidecar,
            path,
            json!({"sessionState":replacement,"collectionError":code}),
        )
        .await;
        resync_scheduled(&app.state, owner).await;
        settle(&app).await;
        let status = client.get(&status_path).send().await.json();
        let valid = code == "PORTFOLIO_INCOMPLETE";
        assert_eq!(status["syncStatus"], "FAILED");
        assert_eq!(status["isActive"], true);
        assert_eq!(
            status["lastSyncError"],
            if valid { code } else { "UPSTREAM_UNAVAILABLE" }
        );
        let saved = session_of(&app, bank, owner).await.unwrap();
        assert_eq!(
            app.state.crypto.decrypt(&saved.session_state).unwrap(),
            if valid { &new } else { &old }.as_str()
        );
    }

    sidecar.reset().await;
    app.clock.advance(std::time::Duration::from_secs(86_400));
    Mock::given(method("POST"))
        .and(wiremock::matchers::path(path))
        .and(body_json(json!({"sessionState": new})))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"detail":"SESSION_EXPIRED"})))
        .expect(1)
        .mount(&sidecar)
        .await;
    resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    sidecar.verify().await;
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    assert!(!session_of(&app, bank, owner).await.unwrap().active);
}

/// Stores an active, idle session as a completed login leaves it, without calling the sidecar.
pub async fn store_session(
    app: &TestApp,
    bank: SidecarBank,
    member_id: i64,
    plain_state: &str,
) -> i64 {
    let encrypted = app.state.crypto.encrypt(plain_state).expect("encrypt");
    // A CMES session always has its credentials: one without them had its password rejected.
    let credentials = (bank == SidecarBank::Cmes).then(|| {
        let login = r#"{"login":"saver","password":"secret"}"#;
        app.state.crypto.encrypt(login).expect("encrypt")
    });
    picsou::db::query_scalar(
        "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials, last_validated_at, \
         is_active, sync_status, region) VALUES ($1, $2, $3, $4, now(), true, 'IDLE', $5) RETURNING id",
    )
    .bind(bank.as_str())
    .bind(member_id)
    .bind(encrypted)
    .bind(credentials)
    .bind((bank == SidecarBank::BanquePopulaire).then_some("NORD"))
    .fetch_one(&app.state.db)
    .await
    .expect("session")
}

/// A JSON number from its decimal text, so test payloads never go through a float.
pub fn n(number: &str) -> serde_json::Value {
    serde_json::from_str(number).expect("JSON number")
}

/// Mounts a 200 JSON answer on POST `route`.
pub async fn answer(sidecar: &wiremock::MockServer, route: &str, body: serde_json::Value) {
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(route))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(body))
        .mount(sidecar)
        .await;
}

/// Mounts an error answer on POST `route`.
pub async fn fail(
    sidecar: &wiremock::MockServer,
    route: &str,
    status: u16,
    body: serde_json::Value,
) {
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path(route))
        .respond_with(wiremock::ResponseTemplate::new(status).set_body_json(body))
        .mount(sidecar)
        .await;
}

/// Stores a session for the admin, POSTs `sync_path`, waits for the job and returns the status.
pub async fn sync_stored(
    app: &TestApp,
    client: &Client,
    bank: SidecarBank,
    member_id: i64,
    base: &str,
) -> serde_json::Value {
    store_session(app, bank, member_id, "plain-state").await;
    let queued = client.post(&format!("{base}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    client.get(&format!("{base}/status")).send().await.json()
}

/// Rows of one query, decoded as text tuples for compact assertions.
pub async fn count(app: &TestApp, sql: &str) -> i64 {
    picsou::db::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .expect("count")
}

/// Wiremock responder that signals when a request arrives and answers after `delay`.
pub struct DelayedNotify {
    pub in_flight: std::sync::Arc<tokio::sync::Notify>,
    pub delay: std::time::Duration,
    pub body: serde_json::Value,
}

impl wiremock::Respond for DelayedNotify {
    fn respond(&self, _request: &wiremock::Request) -> wiremock::ResponseTemplate {
        self.in_flight.notify_one();
        wiremock::ResponseTemplate::new(200)
            .set_delay(self.delay)
            .set_body_json(self.body.clone())
    }
}

/// Advance through a missed slot, then poll again to catch accidental double imports.
pub async fn next_daily_sync(app: &TestApp) {
    app.clock.advance(std::time::Duration::from_secs(86_400));
    for _ in 0..2 {
        app.state.jobs.catch_up.tick(Some(&app.state)).await;
        settle(app).await;
    }
}

/// An account of `kind` at 50 EUR an earlier sync wrote. `is_manual` stands for one the member
/// converted to a type kept by hand since.
pub async fn seed_account(
    app: &TestApp,
    member_id: i64,
    external_id: &str,
    name: &str,
    kind: &str,
    provider: &str,
    is_manual: bool,
) {
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, \
         external_account_id, is_manual, color) \
         VALUES ($1, $2, $3::account_type, $4, 'EUR', 50, $5, $6, '#000000')",
    )
    .bind(member_id)
    .bind(name)
    .bind(kind)
    .bind(provider)
    .bind(external_id)
    .bind(is_manual)
    .execute(&app.state.db)
    .await
    .expect("seeded account");
}

/// `seed_account`, its provider edited by the member since.
pub async fn seed_relabelled(
    app: &TestApp,
    member_id: i64,
    external_id: &str,
    name: &str,
    kind: &str,
    is_manual: bool,
) {
    seed_account(
        app,
        member_id,
        external_id,
        name,
        kind,
        "My label",
        is_manual,
    )
    .await;
}

/// The member edits an account's type and provider, as the account form does; the provider it now has.
pub async fn edit_account(
    app: &TestApp,
    client: &Client,
    external_id: &str,
    kind: &str,
    provider: Option<&str>,
) -> serde_json::Value {
    let (id, name): (i64, String) =
        picsou::db::query_as("SELECT id, name FROM account WHERE external_account_id = $1")
            .bind(external_id)
            .fetch_one(&app.state.db)
            .await
            .expect("account to edit");
    let updated = client
        .put(&format!("/api/accounts/{id}"))
        .json(&serde_json::json!({
            "name": name, "type": kind, "provider": provider, "currency": "EUR", "isManual": false
        }))
        .send()
        .await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    updated.json()["provider"].clone()
}

/// Every account's external id and balance, in external id order.
pub async fn balances(app: &TestApp) -> Vec<(String, Decimal)> {
    picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account ORDER BY external_account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .expect("balances")
}

/// After a sync wrote `external_id`, the member converts it to an account they keep by hand: a
/// peer loan worth 7 EUR. What that sync wrote on it is cleared, so anything a later one writes shows.
pub async fn keep_by_hand(app: &TestApp, client: &Client, external_id: &str) {
    edit_account(app, client, external_id, "PEER_LOAN", Some("Jane Doe")).await;
    for table in ["\"transaction\"", "account_holding", "balance_snapshot"] {
        picsou::db::query(&format!(
            "DELETE FROM {table} WHERE account_id = \
             (SELECT id FROM account WHERE external_account_id = $1)"
        ))
        .bind(external_id)
        .execute(&app.state.db)
        .await
        .expect("cleared");
    }
    picsou::db::query("UPDATE account SET current_balance = 7 WHERE external_account_id = $1")
        .bind(external_id)
        .execute(&app.state.db)
        .await
        .expect("valued by hand");
}

/// A sync wrote nothing on the account `keep_by_hand` converted, though its bank still lists it.
pub async fn assert_left_alone(app: &TestApp, external_id: &str) {
    let account: (String, bool, Decimal) = picsou::db::query_as(
        "SELECT type::text, is_manual, current_balance FROM account WHERE external_account_id = $1",
    )
    .bind(external_id)
    .fetch_one(&app.state.db)
    .await
    .expect("the one account of this external id");
    assert_eq!(
        account,
        ("PEER_LOAN".to_owned(), true, d("7")),
        "{external_id}"
    );
    for table in ["\"transaction\"", "account_holding", "balance_snapshot"] {
        let written: i64 = picsou::db::query_scalar(&format!(
            "SELECT count(*) FROM {table} WHERE account_id = \
             (SELECT id FROM account WHERE external_account_id = $1)"
        ))
        .bind(external_id)
        .fetch_one(&app.state.db)
        .await
        .expect("rows");
        assert_eq!(written, 0, "{table} of {external_id}");
    }
}

/// Two imports of the same answer around a conversion: the second succeeds and leaves the
/// converted account alone.
pub async fn check_kept_by_hand(
    bank: SidecarBank,
    url: &str,
    base: &str,
    sidecar: &MockServer,
    external_id: &str,
) {
    let app = app_with_sidecar(url, sidecar).await;
    let (client, member_id) = admin(&app).await;
    let first = sync_stored(&app, &client, bank, member_id, base).await;
    assert_eq!(first["syncStatus"], "SUCCESS", "{first}");
    keep_by_hand(&app, &client, external_id).await;

    let queued = client.post(&format!("{base}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(&app).await;

    let second = client.get(&format!("{base}/status")).send().await.json();
    assert_eq!(second["syncStatus"], "SUCCESS", "{second}");
    assert_left_alone(&app, external_id).await;
}
