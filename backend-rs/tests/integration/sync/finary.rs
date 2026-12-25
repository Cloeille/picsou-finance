//! Finary API sync tests: Clerk and Finary stubbed with wiremock, synthetic data only.

use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType};
use picsou::testing::{Client, TestApp, UNREACHABLE, epoch};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::native_sidecars_a::euro_info_login::capture_logs;

type TxRow = (String, String, Decimal, Option<String>, Option<String>);
type HoldingRow = (
    String,
    Option<String>,
    Decimal,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
    Option<String>,
);

const PORTFOLIO: &str = "/organizations/org-1/memberships/mem-1/portfolio";

fn d(value: &str) -> Decimal {
    value.parse().expect("decimal literal")
}

struct Finary {
    server: MockServer,
    app: TestApp,
    admin: Client,
    member_id: i64,
}

async fn ok(server: &MockServer, verb: &str, route: &str, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .with_priority(1)
        .mount(server)
        .await;
}

impl Finary {
    /// An app whose Clerk and Finary point at one stub, with the admin signed in.
    async fn start() -> Self {
        let server = MockServer::start().await;
        let app = TestApp::builder()
            .with_admin()
            .env("FINARY_CLERK_URL", server.uri())
            .env("FINARY_API_URL", server.uri())
            .spawn()
            .await;
        let admin = app.login_admin().await;
        let member_id =
            picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
                .fetch_one(&app.state.db)
                .await
                .expect("admin member");
        Self {
            server,
            app,
            admin,
            member_id,
        }
    }

    /// Stores the credentials. Login signs in first, so this mounts a fallback Clerk sign-in
    /// that accepts them; a test's own mocks (priority 1) still win over it.
    async fn connect(&self) {
        for (verb, route, body) in [
            ("GET", "/v1/environment", json!({})),
            ("GET", "/v1/client", json!({})),
            (
                "POST",
                "/v1/client/sign_ins",
                json!({"response": {"id": "sia_0", "status": "complete", "createdSessionId": "sess_0"}}),
            ),
        ] {
            Mock::given(method(verb))
                .and(path(route))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .with_priority(10)
                .mount(&self.server)
                .await;
        }
        let r = self
            .admin
            .post("/api/finary/login")
            .json(&json!({"email": "user@example.com", "password": "synthetic pass&1"}))
            .send()
            .await;
        assert_eq!(r.status, 200, "{}", r.text());
    }

    /// Clerk up to the JWT without a second factor, and an organization.
    async fn clerk(&self, sign_in_status: &str) {
        ok(&self.server, "GET", "/v1/environment", json!({})).await;
        ok(&self.server, "GET", "/v1/client", json!({})).await;
        ok(
            &self.server,
            "POST",
            "/v1/client/sign_ins",
            json!({"response": {"id": "sia_1", "status": sign_in_status, "createdSessionId": "sess_1"}}),
        )
        .await;
        ok(
            &self.server,
            "POST",
            "/v1/client/sessions/sess_1/touch",
            json!({}),
        )
        .await;
        ok(
            &self.server,
            "POST",
            "/v1/client/sessions/sess_1/tokens",
            json!({"jwt": "jwt-1"}),
        )
        .await;
        ok(
            &self.server,
            "GET",
            "/users/me/organizations",
            json!({"result": [{"id": "org-1", "members": [
                {"id": "mem-0", "memberType": "viewer", "user": null},
                {"id": "mem-1", "memberType": "owner", "user": {"fullname": "Synthetic User"}}
            ]}]}),
        )
        .await;
    }

    /// Every category, the loans and the transactions answer empty unless a test mounted more.
    async fn empty_portfolio(&self) {
        for route in [
            r"/portfolio/[a-z_]+/accounts$",
            r"/portfolio/[a-z_]+/transactions$",
            r"^/users/me/loans$",
        ] {
            Mock::given(method("GET"))
                .and(path_regex(route))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": []})))
                .with_priority(5)
                .mount(&self.server)
                .await;
        }
    }

    async fn accounts(&self, category: &str, accounts: Value) {
        ok(
            &self.server,
            "GET",
            &format!("{PORTFOLIO}/{category}/accounts"),
            json!({"result": accounts}),
        )
        .await;
    }

    async fn transactions(&self, category: &str, txs: Value) {
        Mock::given(method("GET"))
            .and(path(format!("{PORTFOLIO}/{category}/transactions")))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": txs})))
            .with_priority(1)
            .mount(&self.server)
            .await;
    }

    async fn ready(&self) {
        self.connect().await;
        self.clerk("complete").await;
        self.empty_portfolio().await;
    }

    async fn preview(&self) -> Value {
        let r = self.admin.post("/api/finary/api-sync/preview").send().await;
        assert_eq!(r.status, 200, "{}", r.text());
        r.json()
    }

    async fn execute(&self, token: &str, mappings: Value) -> (u16, Value) {
        let r = self
            .admin
            .post("/api/finary/api-sync/execute")
            .json(&json!({"syncToken": token, "mappings": mappings}))
            .send()
            .await;
        (r.status.as_u16(), r.json())
    }

    async fn account(
        &self,
        name: &str,
        account_type: AccountType,
        f: impl FnOnce(&mut NewAccount),
    ) -> Account {
        let mut draft = NewAccount::new(self.member_id, name, account_type);
        f(&mut draft);
        accounts::insert(&self.app.state.db, &draft, epoch())
            .await
            .expect("account")
    }

    async fn reload(&self, id: i64) -> Account {
        accounts::find_by_id(&self.app.state.db, id)
            .await
            .expect("query")
            .expect("account")
    }

    async fn count(&self, sql: &str) -> i64 {
        picsou::db::query_scalar(sql)
            .fetch_one(&self.app.state.db)
            .await
            .expect("count")
    }
}

fn eur_checking(id: &str, balance: &str) -> Value {
    json!({"id": id, "name": "Checking", "balance": balance.parse::<Value>().unwrap(),
           "display_balance": balance.parse::<Value>().unwrap(), "currency": {"code": "EUR"}})
}

fn usd_wallet() -> Value {
    json!({"id": "w1", "name": "Bitcoin bridge wallet", "balance": 9179.30, "display_balance": 7920.94,
           "currency": {"code": "USD", "symbol": "$"}})
}

fn create_new(id: &str, category: &str, name: &str, account_type: &str, currency: &str) -> Value {
    json!({"finaryId": id, "finaryName": name, "finaryCategory": category, "action": "CREATE_NEW",
           "newAccount": {"name": name, "type": account_type, "provider": "Finary", "currency": currency}})
}

fn map_existing(id: &str, category: &str, target: i64) -> Value {
    json!({"finaryId": id, "finaryName": id, "finaryCategory": category, "action": "MAP_EXISTING", "targetAccountId": target})
}

fn row<'a>(preview: &'a Value, finary_id: &str) -> &'a Value {
    preview["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["finaryId"] == finary_id)
        .expect("preview row")
}

#[tokio::test]
async fn credentials_are_encrypted_masked_and_scoped_to_the_member() {
    let f = Finary::start().await;
    let r = f.admin.get("/api/finary/status").send().await;
    assert_eq!(r.json(), json!({"connected": false}));

    f.connect().await;
    let stored: (String, String) =
        picsou::db::query_as("SELECT email, password FROM finary_session")
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    assert_ne!(stored.0, "user@example.com");
    assert_eq!(
        f.app.state.crypto.decrypt(&stored.0).unwrap(),
        "user@example.com"
    );
    assert_eq!(
        f.app.state.crypto.decrypt(&stored.1).unwrap(),
        "synthetic pass&1"
    );
    let status = f.admin.get("/api/finary/status").send().await.json();
    assert_eq!(status["connected"], true);
    assert_eq!(status["status"], "CONNECTED");
    assert_eq!(status["maskedEmail"], "u***@example.com");
    assert!(status.get("lastSyncedAt").is_none());

    f.app.create_member("dominique", "password-1234").await;
    let member = f.app.login("dominique", "password-1234").await;
    assert_eq!(
        member.get("/api/finary/status").send().await.json(),
        json!({"connected": false})
    );
    assert_eq!(
        member.delete("/api/finary/session").send().await.status,
        204
    );
    let r = member.post("/api/finary/check-totp").send().await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["detail"], "No Finary session for member");
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json()["connected"],
        true
    );

    let r = f
        .admin
        .post("/api/finary/login")
        .json(&json!({"email": "x@example.com", "password": "other"}))
        .send()
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(f.count("SELECT count(*) FROM finary_session").await, 1);
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json()["maskedEmail"],
        "***"
    );

    let r = f
        .admin
        .post("/api/finary/login")
        .json(&json!({"email": "only@example.com"}))
        .send()
        .await;
    assert_eq!(r.status, 500);

    assert_eq!(
        f.admin.delete("/api/finary/session").send().await.status,
        204
    );
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json(),
        json!({"connected": false})
    );
    assert_eq!(
        f.admin.delete("/api/finary/session").send().await.status,
        204
    );
}

#[tokio::test]
async fn login_for_an_unknown_member_returns_404() {
    let f = Finary::start().await;
    let r = f
        .admin
        .post("/api/finary/login?memberId=999999")
        .json(&json!({"email": "user@example.com", "password": "synthetic pass&1"}))
        .send()
        .await;
    assert_eq!(r.status, 404, "{}", r.text());
    assert_eq!(r.json()["detail"], "Family member not found");
}

#[tokio::test]
async fn check_totp_reads_the_second_factor_from_the_clerk_sign_in() {
    let f = Finary::start().await;
    f.connect().await;
    Mock::given(method("POST"))
        .and(path("/v1/client/sign_ins"))
        .and(query_param("__clerk_api_version", "2025-11-10"))
        .and(header("Origin", "https://app.finary.com"))
        .and(body_string_contains(
            "identifier=user%40example.com&password=synthetic+pass%261",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"response": {"id": "sia_1", "status": "needs_second_factor"}}),
            ),
        )
        .expect(1)
        .with_priority(1)
        .mount(&f.server)
        .await;
    f.clerk("needs_second_factor").await;
    let r = f.admin.post("/api/finary/check-totp").send().await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json(), json!({"totpRequired": true}));
}

#[tokio::test]
async fn check_totp_is_false_without_a_second_factor_and_maps_clerk_failures() {
    let f = Finary::start().await;
    f.connect().await;
    f.clerk("complete").await;
    assert_eq!(
        f.admin.post("/api/finary/check-totp").send().await.json(),
        json!({"totpRequired": false})
    );

    f.server.reset().await;
    ok(&f.server, "GET", "/v1/environment", json!({})).await;
    Mock::given(method("GET"))
        .and(path("/v1/client"))
        .respond_with(ResponseTemplate::new(401).set_body_string("token=secret"))
        .mount(&f.server)
        .await;
    let r = f.admin.post("/api/finary/check-totp").send().await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Invalid Finary credentials. Please check your email and password."
    );

    f.server.reset().await;
    ok(&f.server, "GET", "/v1/environment", json!({})).await;
    ok(&f.server, "GET", "/v1/client", json!({})).await;
    ok(
        &f.server,
        "POST",
        "/v1/client/sign_ins",
        json!({"response": {}}),
    )
    .await;
    let r = f.admin.post("/api/finary/check-totp").send().await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Finary sign-in failed. Please check your credentials and try again."
    );

    f.server.reset().await;
    Mock::given(method("GET"))
        .and(path("/v1/environment"))
        .respond_with(ResponseTemplate::new(403).set_body_string("session=leaked"))
        .mount(&f.server)
        .await;
    let r = f.admin.post("/api/finary/check-totp").send().await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Finary auth check failed: HTTP 403",
        "the upstream body never reaches the client"
    );
}

#[tokio::test]
async fn an_unreachable_clerk_is_a_bad_gateway() {
    let app = TestApp::builder()
        .with_admin()
        .env("FINARY_CLERK_URL", UNREACHABLE)
        .env("FINARY_API_URL", UNREACHABLE)
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let r = admin
        .post("/api/finary/login")
        .json(&json!({"email": "user@example.com", "password": "p"}))
        .send()
        .await;
    assert_eq!(r.status, 502);
    assert_eq!(
        r.json()["detail"],
        "Finary service is temporarily unavailable. Please try again later."
    );
    assert_eq!(
        admin.get("/api/finary/status").send().await.json(),
        json!({"connected": false}),
        "credentials Finary could not check are not stored"
    );
}

/// Clerk's sign-in answers with this status and body; environment and client succeed.
async fn sign_in_fails(server: &MockServer, status: u16, body: Value) {
    ok(server, "GET", "/v1/environment", json!({})).await;
    ok(server, "GET", "/v1/client", json!({})).await;
    Mock::given(method("POST"))
        .and(path("/v1/client/sign_ins"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .with_priority(1)
        .mount(server)
        .await;
}

const INVALID: &str = "Invalid Finary credentials. Please check your email and password.";

fn clerk_error(code: &str) -> Value {
    json!({"errors": [{"code": code, "message": "synthetic"}]})
}

#[tokio::test]
async fn login_with_credentials_finary_refuses_stores_nothing() {
    let f = Finary::start().await;
    for (status, body) in [
        (422, clerk_error("form_password_incorrect")),
        (422, clerk_error("form_identifier_not_found")),
        (401, json!({})),
    ] {
        f.server.reset().await;
        sign_in_fails(&f.server, status, body).await;
        let r = f
            .admin
            .post("/api/finary/login")
            .json(&json!({"email": "user@example.com", "password": "wrong"}))
            .send()
            .await;
        assert_eq!(r.status, 422, "{}", r.text());
        assert_eq!(r.json()["detail"], INVALID);
        assert_eq!(
            f.admin.get("/api/finary/status").send().await.json(),
            json!({"connected": false}),
            "the login form stays available after a {status}"
        );
    }

    f.server.reset().await;
    sign_in_fails(&f.server, 422, clerk_error("form_param_missing")).await;
    let r = f
        .admin
        .post("/api/finary/login")
        .json(&json!({"email": "user@example.com", "password": "p"}))
        .send()
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Finary auth check failed: HTTP 422",
        "another Clerk error is not reported as wrong credentials"
    );
    assert_eq!(f.count("SELECT count(*) FROM finary_session").await, 0);
}

#[tokio::test]
async fn login_stores_credentials_that_stop_at_the_second_factor() {
    let f = Finary::start().await;
    f.clerk("needs_second_factor").await;
    f.connect().await;
    let status = f.admin.get("/api/finary/status").send().await.json();
    assert_eq!(status["connected"], true);
    assert_eq!(status["status"], "CONNECTED");
}

#[tokio::test]
async fn stored_credentials_finary_now_refuses_are_forgotten() {
    for route in ["/api/finary/api-sync/preview", "/api/finary/api-sync/auto"] {
        let f = Finary::start().await;
        f.connect().await;
        f.server.reset().await;
        sign_in_fails(&f.server, 422, clerk_error("form_password_incorrect")).await;
        let r = f.admin.post(route).send().await;
        assert_eq!(r.status, 422, "{route}: {}", r.text());
        assert_eq!(r.json()["detail"], INVALID);
        assert_eq!(
            f.admin.get("/api/finary/status").send().await.json(),
            json!({"connected": false}),
            "{route} forgets the refused credentials"
        );
    }
}

#[tokio::test]
async fn a_refusal_of_replaced_credentials_keeps_the_new_ones() {
    let f = Finary::start().await;
    f.connect().await;
    f.server.reset().await;
    ok(&f.server, "GET", "/v1/environment", json!({})).await;
    ok(&f.server, "GET", "/v1/client", json!({})).await;
    // The sync signs in with the stored password; Finary refuses it, slowly enough for the
    // member to log in again with a password it accepts in the meantime.
    Mock::given(method("POST"))
        .and(path("/v1/client/sign_ins"))
        .and(body_string_contains("password=synthetic"))
        .respond_with(
            ResponseTemplate::new(422)
                .set_body_json(clerk_error("form_password_incorrect"))
                .set_delay(std::time::Duration::from_millis(1500)),
        )
        .mount(&f.server)
        .await;
    ok(
        &f.server,
        "POST",
        "/v1/client/sign_ins",
        json!({"response": {"id": "sia_2", "status": "complete", "createdSessionId": "sess_2"}}),
    )
    .await;
    let sync = async { f.admin.post("/api/finary/api-sync/auto").send().await };
    let relogin = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        f.admin
            .post("/api/finary/login")
            .json(&json!({"email": "user@example.com", "password": "renewed"}))
            .send()
            .await
    };
    let (synced, relogged) = tokio::join!(sync, relogin);
    assert_eq!(relogged.status, 200, "{}", relogged.text());
    assert_eq!(synced.status, 422, "{}", synced.text());
    let stored: String = picsou::db::query_scalar("SELECT password FROM finary_session")
        .fetch_one(&f.app.state.db)
        .await
        .expect("the renewed credentials survive the stale refusal");
    assert_eq!(f.app.state.crypto.decrypt(&stored).unwrap(), "renewed");
}

#[tokio::test]
async fn a_401_after_the_password_step_keeps_the_session() {
    // Only the sign-in POST judges the password. A 401 on the second factor (or the session
    // touch, or the tokens) is about Clerk's sign-in or session: the credentials stay stored.
    let f = Finary::start().await;
    f.connect().await;
    f.server.reset().await;
    f.clerk("needs_second_factor").await;
    Mock::given(method("POST"))
        .and(path("/v1/client/sign_ins/sia_1/attempt_second_factor"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({})))
        .mount(&f.server)
        .await;
    let r = f
        .admin
        .post("/api/finary/api-sync/preview?totp=123456")
        .send()
        .await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert_eq!(r.json()["detail"], INVALID);
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json()["connected"],
        true,
        "a refused second factor does not forget the password"
    );
}

/// What the server logs of a refused sync, with Clerk's answers to the password then the code.
async fn refused_sign_in_log(password: ResponseTemplate, code: ResponseTemplate) -> String {
    let f = Finary::start().await;
    f.connect().await;
    f.server.reset().await;
    ok(&f.server, "GET", "/v1/environment", json!({})).await;
    ok(&f.server, "GET", "/v1/client", json!({})).await;
    for (step, answer) in [("", password), ("/sia_1/attempt_second_factor", code)] {
        Mock::given(method("POST"))
            .and(path(format!("/v1/client/sign_ins{step}")))
            .respond_with(answer)
            .with_priority(1)
            .mount(&f.server)
            .await;
    }
    let (logs, _capture) = capture_logs();
    let r = f
        .admin
        .post("/api/finary/api-sync/preview?totp=123456")
        .send()
        .await;
    assert_eq!(r.status, 422, "{}", r.text());
    logs.text()
}

#[tokio::test]
async fn a_refused_sign_in_logs_clerks_codes_and_nothing_else_of_its_answers() {
    let asks_for_a_code = || {
        ResponseTemplate::new(200)
            .set_body_json(json!({"response": {"id": "sia_1", "status": "needs_second_factor"}}))
    };
    let refused = |status, code: &str| {
        ResponseTemplate::new(status).set_body_json(json!({"errors": [
            {"code": code, "message": "Verification of jane@example.com"},
            {"code": "Code of jane@example.com"},
        ]}))
    };
    let no_session = |status: &str| {
        ResponseTemplate::new(200)
            .set_body_json(json!({"response": {"status": status}, "client": {"sessions": []}}))
    };
    for (password, code, expected) in [
        (
            refused(422, "form_password_incorrect"),
            no_session("complete"),
            "(HTTP 422; codes: form_password_incorrect)",
        ),
        (
            asks_for_a_code(),
            refused(403, "protect_check_required"),
            "(HTTP 403; codes: protect_check_required)",
        ),
        (
            asks_for_a_code(),
            no_session("needs_protect_check"),
            "without a session (status: needs_protect_check)",
        ),
        (
            asks_for_a_code(),
            no_session("Check of jane@example.com"),
            "without a session (status: unreadable)",
        ),
    ] {
        let text = refused_sign_in_log(password, code).await;
        assert!(text.contains(expected), "{expected}: {text}");
        assert!(!text.contains("jane@example.com"), "{text}");
    }
}

#[tokio::test]
async fn a_failed_sync_for_another_reason_keeps_the_session() {
    let f = Finary::start().await;
    f.connect().await;
    f.server.reset().await;
    sign_in_fails(&f.server, 422, clerk_error("form_param_missing")).await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json()["connected"],
        true
    );
}

#[tokio::test]
async fn preview_without_a_session_or_a_token_fails_as_java_does() {
    let f = Finary::start().await;
    let r = f.admin.post("/api/finary/api-sync/preview").send().await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Finary not connected. Please log in first."
    );
    let (status, body) = f.execute("unknown", json!([])).await;
    assert_eq!(status, 422);
    assert_eq!(
        body["detail"],
        "Sync session expired or invalid -- please start a new sync"
    );
    let r = f
        .admin
        .post("/api/finary/api-sync/execute")
        .json(&json!({"mappings": []}))
        .send()
        .await;
    assert_eq!(r.status, 500);
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(
        r.json(),
        json!({"status": "NOT_CONNECTED", "accountsSynced": 0, "newAccountCount": 0})
    );
}

#[tokio::test]
async fn preview_asks_for_the_totp_then_sends_it_as_the_second_factor() {
    let f = Finary::start().await;
    f.connect().await;
    Mock::given(method("GET"))
        .and(path("/users/me/organizations"))
        .and(header("Authorization", "Bearer jwt-1"))
        .and(header("x-finary-client-id", "webapp"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": [{"id": "org-1", "members": [{"id": "mem-1", "user": {"fullname": "S"}}]}]})))
        .with_priority(1)
        .expect(1)
        .mount(&f.server)
        .await;
    f.clerk("needs_second_factor").await;
    f.empty_portfolio().await;
    let r = f.admin.post("/api/finary/api-sync/preview").send().await;
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["detail"], "TOTP required: account has 2FA enabled");
    let r = f
        .admin
        .post("/api/finary/api-sync/preview?totp=%20")
        .send()
        .await;
    assert_eq!(r.status, 403);

    Mock::given(method("POST"))
        .and(path("/v1/client/sign_ins/sia_1/attempt_second_factor"))
        .and(body_string_contains("strategy=totp&code=123456"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"client": {"sessions": [{"id": "sess_1"}]}})),
        )
        .expect(1)
        .mount(&f.server)
        .await;
    let r = f
        .admin
        .post("/api/finary/api-sync/preview?totp=123456")
        .send()
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["accounts"], json!([]));
    assert_eq!(r.json()["autoMapped"], true);
    let status = f.admin.get("/api/finary/status").send().await.json();
    assert_eq!(status["lastSyncedAt"], "2026-01-15T10:00:00Z");
}

#[tokio::test]
async fn preview_lists_loans_positive_and_keeps_native_balances_without_an_eur_witness() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("cryptos", json!([usd_wallet()])).await;
    f.accounts("checkings", json!([eur_checking("chk-1", "0.01")]))
        .await;
    ok(
        &f.server,
        "GET",
        "/users/me/loans",
        json!({"result": [{"id": "loan-1", "type": "loan", "name": "PRET CONSO Auto",
        "outstanding_amount": 12345.67, "monthly_repayment": 250.00, "currency": {"code": "EUR"},
        "institution": {"name": "Synthetic Bank"}}]}),
    )
    .await;
    let preview = f.preview().await;
    let wallet = row(&preview, "w1");
    assert_eq!(wallet["currentBalance"].to_string(), "9179.3");
    assert_eq!(wallet["nativeCurrency"], "USD");
    assert_eq!(wallet["finaryInstitution"], "Finary");
    assert_eq!(wallet["suggestedType"], "CRYPTO");
    let loan = row(&preview, "loan-1");
    assert_eq!(loan["finaryCategory"], "loans");
    assert_eq!(loan["suggestedType"], "LOAN");
    assert_eq!(loan["currentBalance"].to_string(), "12345.67");
    assert_eq!(loan["finaryInstitution"], "Synthetic Bank");
    assert_eq!(preview["autoMapped"], false);
    assert_eq!(preview["suggestedMappings"][0]["action"], "CREATE_NEW");
    assert!(
        preview["suggestedMappings"][0]
            .get("targetAccountId")
            .is_none()
    );
}

#[tokio::test]
async fn an_eur_witness_switches_every_balance_to_the_display_amount() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "10000000")]))
        .await;
    f.accounts("cryptos", json!([usd_wallet()])).await;
    let r = f.admin.post("/api/finary/api-sync/preview").send().await;
    assert!(
        r.text().contains("\"currentBalance\":1.0E7,"),
        "Jackson writes the double: {}",
        r.text()
    );
    let preview = r.json();
    assert_eq!(row(&preview, "w1")["currentBalance"].to_string(), "7920.94");
    assert_eq!(row(&preview, "w1")["nativeCurrency"], "EUR");

    let token = preview["fileToken"].as_str().unwrap();
    let (status, result) = f
        .execute(
            token,
            json!([create_new("w1", "cryptos", "Wallet", "CRYPTO", "USD")]),
        )
        .await;
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["accountsCreated"], 1);
    let created = f
        .reload(result["importedAccounts"][0]["id"].as_i64().unwrap())
        .await;
    assert_eq!(created.currency, "EUR");
    assert_eq!(created.current_balance, d("7920.94"));
    assert_eq!(created.color, "#f59e0b");
    assert_eq!(
        created.external_account_id.as_deref(),
        Some("finary_cryptos_w1")
    );
    assert!(created.is_manual);
    assert_eq!(
        result["importedAccounts"][0]["currentBalance"].to_string(),
        "7920.94"
    );
}

#[tokio::test]
async fn a_disagreeing_eur_account_disproves_the_display_currency() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "5000"),
        {"id": "chk-2", "name": "Other", "balance": 2000, "display_balance": 2000.02, "currency": {"code": "eur"}}])).await;
    f.accounts("cryptos", json!([usd_wallet()])).await;
    let preview = f.preview().await;
    assert_eq!(row(&preview, "w1")["nativeCurrency"], "USD");
    assert_eq!(
        row(&preview, "chk-2")["currentBalance"].to_string(),
        "2000.0"
    );
}

#[tokio::test]
async fn execute_creates_a_loan_and_spends_the_token() {
    let f = Finary::start().await;
    f.ready().await;
    ok(&f.server, "GET", "/users/me/loans", json!({"result": [{"id": "loan-1", "name": "PRET", "outstandingAmount": 12345.67, "currency": {"code": "EUR"}}]})).await;
    let preview = f.preview().await;
    let token = preview["fileToken"].as_str().unwrap();

    f.app.create_member("dominique", "password-1234").await;
    let member = f.app.login("dominique", "password-1234").await;
    let r = member
        .post("/api/finary/api-sync/execute")
        .json(&json!({"syncToken": token, "mappings": []}))
        .send()
        .await;
    assert_eq!(r.status, 422, "another member's token is no use to them");

    let (status, result) = f.execute(token, json!([create_new("loan-1", "loans", "PRET", "LOAN", "EUR"), {"finaryId": "ghost", "finaryCategory": "loans", "action": "SKIP"}])).await;
    assert_eq!(status, 200, "{result}");
    assert_eq!(
        result,
        json!({"accountsCreated": 1, "accountsMapped": 0, "accountsSkipped": 0, "snapshotsCreated": 0,
        "transactionsImported": 0, "importedAccounts": [{"id": result["importedAccounts"][0]["id"], "name": "PRET",
        "type": "LOAN", "currentBalance": 12345.67, "color": "#6366f1"}]})
    );
    let loan = f
        .reload(result["importedAccounts"][0]["id"].as_i64().unwrap())
        .await;
    assert_eq!(loan.current_balance, d("12345.67"));
    assert_eq!(
        loan.external_account_id.as_deref(),
        Some("finary_loans_loan-1")
    );
    assert_eq!(loan.provider.as_deref(), Some("Finary"));

    let (status, body) = f.execute(token, json!([])).await;
    assert_eq!(status, 422);
    assert_eq!(
        body["detail"],
        "Sync session expired or invalid -- please start a new sync"
    );
}

#[tokio::test]
async fn the_token_expires_after_ten_minutes() {
    let f = Finary::start().await;
    f.ready().await;
    let token = f.preview().await["fileToken"].as_str().unwrap().to_owned();
    f.app.clock.advance(std::time::Duration::from_secs(11 * 60));
    let (status, _) = f.execute(&token, json!([])).await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn two_rows_onto_one_account_are_rejected_before_anything_is_written() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000")]))
        .await;
    f.accounts(
        "investments",
        json!([{"id": "a", "name": "PEA", "balance": 100, "currency": {"code": "EUR"}}]),
    )
    .await;
    let target = f.account("Courant", AccountType::Checking, |_| {}).await;
    let owns_a = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_a".into())
        })
        .await;
    let token = f.preview().await["fileToken"].as_str().unwrap().to_owned();

    let (status, body) = f
        .execute(
            &token,
            json!([
                map_existing("chk-1", "checkings", target.id),
                map_existing("a", "investments", target.id)
            ]),
        )
        .await;
    assert_eq!(status, 422);
    assert_eq!(
        body["detail"],
        format!(
            "Two Finary accounts are mapped onto the same Picsou account {} -- pick a different account for one of them",
            target.id
        )
    );

    let (status, _) = f
        .execute(
            &token,
            json!([
                create_new("a", "investments", "PEA", "PEA", "EUR"),
                map_existing("chk-1", "checkings", owns_a.id)
            ]),
        )
        .await;
    assert_eq!(status, 422, "the upsert target counts too");
    assert_eq!(f.reload(target.id).await, target);
    assert_eq!(f.reload(owns_a.id).await, owns_a);

    let (status, body) = f
        .execute(
            &token,
            json!([
                map_existing("chk-1", "checkings", target.id),
                create_new("a", "investments", "PEA", "PEA", "EUR")
            ]),
        )
        .await;
    assert_eq!(status, 200, "a rejection leaves the token usable: {body}");
    assert_eq!(
        body["accountsMapped"], 2,
        "CREATE_NEW upserts the account holding its external id"
    );
    assert_eq!(f.reload(owns_a.id).await.current_balance, d("100"));
}

#[tokio::test]
async fn mapping_onto_another_connectors_account_keeps_its_id_and_holdings() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000")]))
        .await;
    f.accounts(
        "investments",
        json!([{"id": "inv-1", "name": "Trade Republic", "balance": 500, "display_balance": 500,
        "currency": {"code": "EUR"}, "securities": [], "cryptos": [], "fonds_euro": [], "fiats": [],
        "generic_assets": [], "scpis": [], "precious_metals": []}]),
    )
    .await;
    let tr = f
        .account("Trade Republic", AccountType::CompteTitres, |a| {
            a.is_manual = false;
            a.external_account_id = Some("tr_portfolio_42".into());
            a.cash_balance = Some(d("12"));
        })
        .await;
    picsou::db::query("INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'AAPL', 3, now(), now())")
        .bind(tr.id).execute(&f.app.state.db).await.unwrap();
    let preview = f.preview().await;
    let suggestion = preview["suggestedMappings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["finaryId"] == "inv-1")
        .unwrap();
    assert_eq!(
        suggestion["action"], "CREATE_NEW",
        "never suggested by name"
    );

    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([map_existing("inv-1", "investments", tr.id)]),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let after = f.reload(tr.id).await;
    assert_eq!(
        after.external_account_id.as_deref(),
        Some("tr_portfolio_42")
    );
    assert_eq!(after.current_balance, d("500"));
    assert_eq!(after.cash_balance, Some(d("12")));
    assert_eq!(f.count("SELECT count(*) FROM account_holding").await, 1);
}

#[tokio::test]
async fn matching_prefers_linked_ids_and_needs_a_unique_compatible_name() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000"), {"id": "chk-2", "name": " checking ", "balance": 1, "currency": {"code": "EUR"}}])).await;
    f.accounts("savings", json!([{"id": "sav-1", "slug": "livret", "name": "Livret", "balance": 1, "currency": {"code": "EUR"}}])).await;
    f.accounts(
        "real_estates",
        json!([{"id": "re-1", "name": "Flat", "balance": 1, "currency": {"code": "EUR"}}]),
    )
    .await;
    let by_name = f
        .account("Checking", AccountType::Checking, |a| {
            a.current_balance = d("12.5")
        })
        .await;
    let linked = f
        .account("Renamed", AccountType::Checking, |a| {
            a.external_account_id = Some("finary_checkings_chk-2".into())
        })
        .await;
    let legacy = f
        .account("Old", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_Savings_livret".into())
        })
        .await;
    f.account("Flat", AccountType::Savings, |_| {}).await;
    let preview = f.preview().await;
    let target = |id: &str| {
        preview["suggestedMappings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["finaryId"] == id)
            .unwrap()["targetAccountId"]
            .as_i64()
    };
    assert_eq!(target("chk-1"), Some(by_name.id));
    assert_eq!(target("chk-2"), Some(linked.id));
    assert_eq!(target("sav-1"), Some(legacy.id));
    assert_eq!(target("re-1"), None, "a SAVINGS account is no real estate");
    let existing = preview["existingPicsouAccounts"].as_array().unwrap();
    assert_eq!(existing.len(), 4);
    assert_eq!(existing[0]["currentBalance"].to_string(), "12.50000000");
    assert_eq!(existing[0]["isManual"], true);
    assert_eq!(existing[0]["listCollapsed"], false);
}

#[tokio::test]
async fn transactions_keep_their_currency_and_rebuild_the_history() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([
        {"id": "usd-1", "name": "US checking", "balance": 1000.0, "display_balance": 900.0, "currency": {"code": "USD"}},
        eur_checking("chk-1", "5000")])).await;
    f.transactions("checkings", json!([
        {"id": 1, "name": "coffee", "date": "2026-01-14T10:00:00Z", "value": -50, "transactionType": "debit", "currency": {"code": ""}, "account": {"id": "chk-1"}},
        {"id": 2, "name": "rent", "displayName": "Rent", "date": "2026-01-13T23:30:00-02:00", "value": -1000.5, "category": {"name": "Housing"}, "account": {"id": "chk-1"}},
        {"id": 3, "name": "usd", "date": "2026-01-12T10:00:00Z", "value": 100.0, "currency": {"code": "USD"}, "account": {"id": "usd-1"}}
    ])).await;
    let target = f.account("Courant", AccountType::Checking, |_| {}).await;
    picsou::db::query("INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) VALUES ($1, '2026-01-01', 'manual', 7, 'EUR', true, now()), ($1, '2026-01-02', 'synced', 9, 'EUR', false, now())")
        .bind(target.id).execute(&f.app.state.db).await.unwrap();
    // A row the import brings back keeps its recurring series.
    picsou::db::query("INSERT INTO recurring_series (member_id, label, expected_amount, cadence) VALUES ($1, 'Rent', -1000.5, 'MONTHLY')")
        .bind(f.member_id).execute(&f.app.state.db).await.unwrap();
    picsou::db::query("INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, recurring_series_id) SELECT $1, '2026-01-14', 'Rent', -1000.5, 'EUR', false, id FROM recurring_series")
        .bind(target.id).execute(&f.app.state.db).await.unwrap();
    let preview = f.preview().await;
    assert_eq!(preview["totalTransactionCount"], 3);
    assert_eq!(row(&preview, "chk-1")["transactionCount"], 2);

    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([map_existing("chk-1", "checkings", target.id)]),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["transactionsImported"], 2);
    let mut rows: Vec<TxRow> = picsou::db::query_as(
        "SELECT date::text, description, amount, category, native_currency FROM \"transaction\" WHERE account_id = $1 ORDER BY date")
        .bind(target.id).fetch_all(&f.app.state.db).await.unwrap();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    assert_eq!(
        rows.len(),
        3,
        "the manual row survives, the synced one is replaced"
    );
    assert_eq!(rows[0].1, "manual");
    assert_eq!(
        rows[1],
        (
            "2026-01-14".into(),
            "Rent".into(),
            d("-1000.5"),
            Some("Housing".into()),
            Some("EUR".into())
        ),
        "the UTC date of the instant"
    );
    assert_eq!(rows[2].3.as_deref(), Some(""));
    let linked = "SELECT COUNT(*) FROM \"transaction\" t JOIN recurring_series s ON s.id = t.recurring_series_id WHERE t.description = 'Rent'";
    assert_eq!(f.count(linked).await, 1);
    let snapshots: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(target.id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            ("2026-01-01".into(), d("6050.5")),
            ("2026-01-14".into(), d("5000")),
            ("2026-01-15".into(), d("5000"))
        ]
    );
    let after = f.reload(target.id).await;
    assert_eq!(
        after.external_account_id.as_deref(),
        Some("finary_checkings_chk-1")
    );
    assert_eq!(after.last_synced_at, Some(epoch()));
}

#[tokio::test]
async fn a_transaction_without_any_currency_aborts_the_whole_import() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts(
        "checkings",
        json!([eur_checking("chk-1", "1000"), {"id": "x-1", "name": "Mystery", "balance": 10}]),
    )
    .await;
    f.transactions("checkings", json!([{"id": 9, "name": "t", "date": "2026-01-14T10:00:00Z", "value": 1, "account": {"id": "x-1"}}])).await;
    let first = f.account("First", AccountType::Checking, |_| {}).await;
    let mystery = f.account("Mystery", AccountType::Checking, |_| {}).await;
    let preview = f.preview().await;
    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([
                map_existing("chk-1", "checkings", first.id),
                map_existing("x-1", "checkings", mystery.id)
            ]),
        )
        .await;
    assert_eq!(status, 422);
    assert_eq!(
        body["detail"],
        "Finary transaction 9 on account Mystery has no currency, and neither does its account"
    );
    assert_eq!(f.reload(first.id).await, first, "rolled back");
}

#[tokio::test]
async fn holdings_come_from_a_complete_snapshot_in_eur() {
    let f = Finary::start().await;
    f.ready().await;
    let fiat = json!({"id": "f1", "name": "Euro", "type": "user_fiat", "quantity": 3447.07, "display_current_value": 3447.07, "fiat": {"code": "EUR"}});
    let cash = json!({"id": "cash", "name": "Solde Espèces", "quantity": 3447.07, "display_current_value": 3447.07,
        "security": {"name": "Solde Espèces", "symbol": "000000000000"}});
    let axa = json!({"id": "s1", "name": "AXA", "type": "user_security", "quantity": 54, "display_buying_value": 1892.052,
        "display_current_value": 2420.28, "display_unrealized_pnl": 528.228, "security": {"name": "AXA", "isin": "fr0000120628"}});
    let btc = json!({"id": "h1", "type": "user_crypto", "quantity": 0.14427879, "display_buying_value": 7139.22,
        "display_current_price": 54900.27, "display_current_value": 7920.94, "display_unrealized_pnl": 781.73,
        "crypto": {"name": "Bitcoin", "code": "BTC"}});
    let fonds = json!({"id": "fe1", "name": "FDS EUROS SURAVENIR", "quantity": 1.0, "display_current_value": 20876.93});
    f.accounts("investments", json!([{"id": "pea-1", "name": "PEA", "balance": 1000, "display_balance": 1000, "currency": {"code": "EUR"},
        "securities": [null, axa, cash], "cryptos": [btc], "fonds_euro": [fonds], "fiats": [null, fiat],
        "generic_assets": [], "scpis": [], "precious_metals": []}])).await;
    let preview = f.preview().await;
    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([create_new("pea-1", "investments", "PEA", "PEA", "EUR")]),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let id = body["importedAccounts"][0]["id"].as_i64().unwrap();
    assert_eq!(f.reload(id).await.cash_balance, Some(d("6894.14")));
    let holdings: Vec<HoldingRow> = picsou::db::query_as(
        "SELECT ticker, name, quantity, average_buy_in, current_price, provider_value_eur, provider_pnl_eur, quote_currency FROM account_holding WHERE account_id = $1 ORDER BY ticker")
        .bind(id).fetch_all(&f.app.state.db).await.unwrap();
    assert_eq!(holdings.len(), 3);
    let isins: Vec<(String, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        isins,
        vec![
            ("BTC".into(), None),
            ("FINARY_FDS_EUROS_SURAVENIR".into(), None),
            ("FR0000120628".into(), Some("FR0000120628".into())),
        ],
        "a security keeps its upper-cased ISIN, crypto and a fonds euro have none"
    );
    assert_eq!(holdings[0].0, "BTC");
    assert_eq!(holdings[0].4, Some(d("54900.27")));
    assert_eq!(holdings[1].0, "FINARY_FDS_EUROS_SURAVENIR");
    assert_eq!(
        holdings[2],
        (
            "FR0000120628".into(),
            Some("AXA".into()),
            d("54"),
            Some(d("35.038")),
            Some(d("44.82000000")),
            Some(d("2420.28")),
            Some(d("528.228")),
            Some("EUR".into())
        ),
        "an unresolved ISIN is its own ticker"
    );
}

#[tokio::test]
async fn an_incomplete_snapshot_keeps_the_existing_holdings_and_cash() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("investments", json!([{"id": "pea-1", "name": "PEA", "balance": 1000, "display_balance": 1000, "currency": {"code": "EUR"},
        "securities": [], "cryptos": [], "fonds_euro": [], "fiats": [], "generic_assets": [], "scpis": []}])).await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| a.cash_balance = Some(d("500")))
        .await;
    picsou::db::query("INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'CW8', 3, now(), now())")
        .bind(pea.id).execute(&f.app.state.db).await.unwrap();
    let preview = f.preview().await;
    let (status, _) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([map_existing("pea-1", "investments", pea.id)]),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(f.reload(pea.id).await.cash_balance, Some(d("500")));
    assert_eq!(f.count("SELECT count(*) FROM account_holding").await, 1);
}

#[tokio::test]
async fn auto_sync_executes_when_every_account_is_mapped() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000")]))
        .await;
    let linked = f
        .account("Courant", AccountType::Checking, |a| {
            a.external_account_id = Some("finary_checkings_chk-1".into())
        })
        .await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(
        r.json(),
        json!({"status": "OK", "accountsSynced": 1, "newAccountCount": 0})
    );
    assert_eq!(f.reload(linked.id).await.current_balance, d("1000"));
    let direct = picsou::sync::finary::auto_sync(&f.app.state, f.member_id)
        .await
        .unwrap();
    assert_eq!(direct.status, picsou::sync::finary::AutoSyncStatus::Ok);

    f.accounts(
        "savings",
        json!([{"id": "new", "name": "New", "balance": 1, "currency": {"code": "EUR"}}]),
    )
    .await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(
        r.json(),
        json!({"status": "NEEDS_MAPPING", "accountsSynced": 0, "newAccountCount": 2})
    );
}

#[tokio::test]
async fn auto_sync_flags_a_session_that_needs_a_totp() {
    let f = Finary::start().await;
    f.connect().await;
    f.clerk("needs_second_factor").await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(
        r.json(),
        json!({"status": "TOTP_REQUIRED", "accountsSynced": 0, "newAccountCount": 0})
    );
    assert_eq!(
        f.admin.get("/api/finary/status").send().await.json()["status"],
        "TOTP_REQUIRED"
    );
    f.server.reset().await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(
        r.json()["status"],
        "TOTP_REQUIRED",
        "no sign-in is attempted while flagged"
    );
    picsou::db::query("UPDATE finary_session SET status = 'EXPIRED'")
        .execute(&f.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        f.admin
            .post("/api/finary/api-sync/auto")
            .send()
            .await
            .json()["status"],
        "NOT_CONNECTED"
    );
}

#[tokio::test]
async fn a_failing_category_is_retried_then_named() {
    let f = Finary::start().await;
    f.connect().await;
    f.clerk("complete").await;
    Mock::given(method("GET"))
        .and(path(format!("{PORTFOLIO}/checkings/accounts")))
        .respond_with(ResponseTemplate::new(503))
        .expect(3)
        .mount(&f.server)
        .await;
    let r = f.admin.post("/api/finary/api-sync/preview").send().await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["detail"],
        "Failed to fetch accounts from checkings"
    );
    let status = f.admin.get("/api/finary/status").send().await.json();
    assert!(
        status.get("lastSyncedAt").is_none(),
        "a failed preview writes nothing"
    );
}

#[tokio::test]
async fn oversized_finary_response_body_fails_preview() {
    let f = Finary::start().await;
    f.connect().await;
    f.clerk("complete").await;
    f.empty_portfolio().await;
    let huge = format!("{}{}", r#"{"result":[]}"#, " ".repeat(8 * 1024 * 1024));
    Mock::given(method("GET"))
        .and(path(format!("{PORTFOLIO}/checkings/accounts")))
        .respond_with(ResponseTemplate::new(200).set_body_raw(huge, "application/json"))
        .with_priority(1)
        .expect(1)
        .mount(&f.server)
        .await;

    let r = f.admin.post("/api/finary/api-sync/preview").send().await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert_eq!(
        r.json()["detail"],
        "Failed to fetch accounts from checkings"
    );
}

#[tokio::test]
async fn transactions_page_until_a_short_batch() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000")]))
        .await;
    let page: Vec<Value> = (0..200).map(|i| json!({"id": i, "name": "t", "date": "2026-01-10T10:00:00Z", "value": 1, "currency": {"code": "EUR"}, "account": {"id": "chk-1"}})).collect();
    f.transactions("checkings", json!(page)).await;
    Mock::given(method("GET"))
        .and(path(format!("{PORTFOLIO}/checkings/transactions")))
        .and(query_param("page", "2"))
        .and(query_param("per_page", "200"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": [page[0]]})))
        .expect(1)
        .with_priority(1)
        .mount(&f.server)
        .await;
    assert_eq!(f.preview().await["totalTransactionCount"], 201);
}

#[tokio::test]
async fn a_property_mapped_in_another_currency_is_carried_back_again_at_its_new_rate() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts(
        "real_estates",
        json!([{"id": "re-1", "name": "Flat", "balance": 275000, "currency": {"code": "EUR"}}]),
    )
    .await;
    let flat = f
        .account("Flat", AccountType::RealEstate, |a| {
            a.currency = "CHF".into();
            a.is_manual = true;
        })
        .await
        .id;
    // Drawn while the flat was in CHF.
    f.app
        .state
        .db
        .execute_batch(&format!(
            "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, purchase_date) \
             VALUES ({flat}, {member}, 240000, '2018-01-01'); \
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, carried_back) \
             VALUES ({flat}, '2018-01-01', 252000, 252000, now(), 'DERIVED', TRUE)",
            member = f.member_id,
        ))
        .await
        .unwrap();

    let preview = f.preview().await;
    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([map_existing("re-1", "real_estates", flat)]),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(f.reload(flat).await.currency, "EUR");
    let carried: rust_decimal::Decimal = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = '2018-01-01'",
    )
    .bind(flat)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(carried, d("240000"));
}

#[tokio::test]
async fn a_category_chosen_by_hand_survives_the_next_finary_sync() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1000")]))
        .await;
    f.transactions(
        "checkings",
        json!([{"id": 1, "name": "BAKERY", "date": "2026-01-14T10:00:00Z", "value": -50,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "chk-1"}}]),
    )
    .await;
    f.account("Courant", AccountType::Checking, |a| {
        a.external_account_id = Some("finary_checkings_chk-1".into());
    })
    .await;
    let sync = || async {
        let r = f.admin.post("/api/finary/api-sync/auto").send().await;
        assert_eq!(r.json()["status"], "OK", "{}", r.text());
    };
    sync().await;
    let id: i64 = picsou::db::query_scalar("SELECT id FROM \"transaction\"")
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    let categories = f.admin.get("/api/categories").send().await.json();
    let chosen = categories[3]["id"].as_i64().unwrap();
    let r = f
        .admin
        .put(&format!("/api/transactions/{id}/category"))
        .json(&json!({"categoryId": chosen}))
        .send()
        .await;
    assert_eq!(r.status, 204, "{}", r.text());

    sync().await;

    let after: Vec<(Option<i64>, bool)> =
        picsou::db::query_as("SELECT category_id, category_manual FROM \"transaction\"")
            .fetch_all(&f.app.state.db)
            .await
            .unwrap();
    assert_eq!(after, vec![(Some(chosen), true)]);
}

async fn slug_of(f: &Finary, description: &str) -> Option<String> {
    picsou::db::query_scalar(
        "SELECT c.slug FROM \"transaction\" t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.description = $1",
    )
    .bind(description)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap()
}

/// Two current accounts at Finary, and a transfer between them seven months ago: far past the 90
/// days every sync looks back.
async fn with_an_old_transfer() -> Finary {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts(
        "checkings",
        json!([eur_checking("chk-1", "1000"), eur_checking("chk-2", "300")]),
    )
    .await;
    f.transactions(
        "checkings",
        json!([
            {"id": 1, "name": "old out", "date": "2025-06-10T10:00:00Z", "value": -300, "account": {"id": "chk-1"}},
            {"id": 2, "name": "old in", "date": "2025-06-11T10:00:00Z", "value": 300, "account": {"id": "chk-2"}}
        ]),
    )
    .await;
    f
}

async fn map_both_accounts(f: &Finary) {
    for (name, id) in [
        ("Courant", "finary_checkings_chk-1"),
        ("Second", "finary_checkings_chk-2"),
    ] {
        f.account(name, AccountType::Checking, |a| {
            a.external_account_id = Some(id.into());
        })
        .await;
    }
}

#[tokio::test]
async fn an_import_run_from_the_sync_page_pairs_its_old_transfers() {
    let f = with_an_old_transfer().await;
    let preview = f.preview().await;
    let mappings = json!([
        create_new("chk-1", "checkings", "Courant", "CHECKING", "EUR"),
        create_new("chk-2", "checkings", "Second", "CHECKING", "EUR")
    ]);
    let (status, body) = f
        .execute(preview["fileToken"].as_str().unwrap(), mappings)
        .await;
    assert_eq!(status, 200, "{body}");
    for leg in ["old out", "old in"] {
        assert_eq!(slug_of(&f, leg).await.as_deref(), Some("virement-interne"));
    }

    let f = with_an_old_transfer().await;
    map_both_accounts(&f).await;
    let r = f.admin.post("/api/finary/api-sync/auto").send().await;
    assert_eq!(r.json()["status"], "OK", "{}", r.text());
    for leg in ["old out", "old in"] {
        assert_eq!(slug_of(&f, leg).await.as_deref(), Some("virement-interne"));
    }
}

#[tokio::test]
async fn an_old_row_filed_by_hand_is_not_made_a_transfer_by_the_next_finary_sync() {
    let f = with_an_old_transfer().await;
    map_both_accounts(&f).await;
    let sync = async || {
        picsou::sync::member_sync::resync_for_user(&f.app.state, f.member_id, None).await;
    };
    sync().await;
    assert_eq!(
        slug_of(&f, "old out").await.as_deref(),
        Some("virement-interne")
    );
    let debit: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE description = 'old out'")
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    let groceries =
        picsou::ledger::categorize::categories_by_slug(&f.app.state.db, f.member_id, epoch())
            .await
            .unwrap()
            .remove("courses")
            .unwrap()
            .id;
    let filed = f
        .admin
        .put(&format!("/api/transactions/{debit}/category"))
        .json(&json!({"categoryId": groceries}))
        .send()
        .await;
    assert_eq!(filed.status, 204, "{}", filed.text());

    f.app.clock.advance(std::time::Duration::from_secs(60));
    sync().await;

    assert_eq!(slug_of(&f, "old out").await.as_deref(), Some("courses"));
}

/// A current account Finary gives at 1,500 with its last row only, synced once.
async fn synced_at_1500() -> (Finary, i64) {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "1500")]))
        .await;
    f.transactions(
        "checkings",
        json!([{"id": 1, "name": "BAKERY", "date": "2026-01-14T10:00:00Z", "value": -50,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "chk-1"}}]),
    )
    .await;
    let account = f
        .account("Courant", AccountType::Checking, |a| {
            a.external_account_id = Some("finary_checkings_chk-1".into());
        })
        .await;
    f.sync_later().await;
    (f, account.id)
}

impl Finary {
    async fn sync_later(&self) {
        let r = self.admin.post("/api/finary/api-sync/auto").send().await;
        assert_eq!(r.json()["status"], "OK", "{}", r.text());
        self.app.clock.advance(std::time::Duration::from_secs(60));
    }

    /// The statements of the account: date, native balance, and whether it is the opening.
    async fn statements(&self, id: i64) -> Vec<(String, Decimal, bool)> {
        picsou::db::query_as(
            "SELECT date::text, native_balance, opening IS NOT NULL FROM balance_snapshot \
             WHERE account_id = $1 AND source = 'MANUAL' ORDER BY date",
        )
        .bind(id)
        .fetch_all(&self.app.state.db)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn a_manual_row_moves_the_balance_finary_gave() {
    let (f, id) = synced_at_1500().await;
    // A second sync replaces the opening of the first.
    f.sync_later().await;
    assert_eq!(
        f.statements(id).await,
        [("2026-01-15".to_owned(), d("1500"), true)]
    );

    let row = f
        .admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": "2026-01-15", "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(row.status, 201, "{}", row.text());

    assert_eq!(f.reload(id).await.current_balance, d("1490"));
}

/// Typed over the balance Finary gave the same day, a statement stays the member's.
#[tokio::test]
async fn a_statement_typed_after_a_sync_survives_the_next_one() {
    let (f, id) = synced_at_1500().await;
    let typed = f
        .admin
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"date": "2026-01-15", "balance": 1480}))
        .send()
        .await;
    assert_eq!(typed.status, 201, "{}", typed.text());

    f.sync_later().await;

    assert_eq!(
        f.statements(id).await,
        [("2026-01-15".to_owned(), d("1480"), true)]
    );
}

/// Ten coins bought 3,000 and worth 4,000. The sync runs, then the daily job: the point of the day
/// keeps what was paid, or the curve claims for good that nothing was gained that day.
#[tokio::test]
async fn the_point_of_a_finary_account_with_lines_keeps_its_cost() {
    let f = Finary::start().await;
    f.ready().await;
    let coins = json!({"id": "m1", "name": "Napoleon", "quantity": 10, "display_buying_value": 3000,
        "display_current_value": 4000, "display_unrealized_pnl": 1000});
    f.accounts(
        "commodities",
        json!([{"id": "gold-1", "name": "Gold", "balance": 4000, "display_balance": 4000,
            "currency": {"code": "EUR"}, "securities": [], "cryptos": [], "fonds_euro": [], "fiats": [],
            "generic_assets": [], "scpis": [], "precious_metals": [coins]}]),
    )
    .await;
    // The type the wizard suggests for this category.
    let gold = f
        .account("Gold", AccountType::Other, |a| {
            a.external_account_id = Some("finary_commodities_gold-1".into());
        })
        .await;

    f.sync_later().await;
    picsou::jobs::scheduler::daily_snapshots(&f.app.state)
        .await
        .unwrap();

    let point: (Decimal, Decimal) = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE account_id = $1",
    )
    .bind(gold.id)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(point, (d("4000"), d("3000")));
}

impl Finary {
    /// Finary said 1,400 on 10 January: what a sync of that day leaves.
    async fn given_on_the_tenth(&self, id: i64) {
        // Bound, as the app stores it: SQLite compares instants as text.
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, statement_entered_at, source) \
             VALUES ($1, '2026-01-10', 1400, 1400, $2, $2, 'DERIVED')",
        )
        .bind(id)
        .bind(
            "2026-01-10T07:05:00Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap(),
        )
        .execute(&self.app.state.db)
        .await
        .unwrap();
    }

    async fn point(&self, id: i64, day: &str) -> Option<Decimal> {
        picsou::db::query_scalar(
            "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
        )
        .bind(id)
        .bind(day.parse::<chrono::NaiveDate>().unwrap())
        .fetch_optional(&self.app.state.db)
        .await
        .unwrap()
    }
}

/// Finary gives 1,500 and the bakery of the 14th. The member types 1,480 over it: the 14th is still
/// drawn. The next sync brings nothing new, so it is drawn after it too.
#[tokio::test]
async fn a_statement_typed_over_a_sync_does_not_hide_the_past_at_the_next_one() {
    let (f, id) = synced_at_1500().await;
    let typed = f
        .admin
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"date": "2026-01-15", "balance": 1480}))
        .send()
        .await;
    assert_eq!(typed.status, 201, "{}", typed.text());
    assert!(f.point(id, "2026-01-14").await.is_some());

    f.sync_later().await;

    assert!(f.point(id, "2026-01-14").await.is_some());
}

/// Finary gives a livret by its balance alone. The member enters one row on 5 January and one on the
/// 15th. It said 1,400 on the 10th: the second row says nothing against it.
#[tokio::test]
async fn a_second_manual_row_keeps_the_days_finary_drew_since_the_first() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("savings", json!([eur_checking("sav-1", "1500")]))
        .await;
    let savings = f
        .account("Livret", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_savings_sav-1".into());
        })
        .await;
    let mut first = picsou::ledger::model::NewTransaction::new(
        savings.id,
        "2026-01-05".parse().unwrap(),
        "Entry",
        d("-10"),
    );
    first.is_manual = true;
    let entered = "2026-01-05T09:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    picsou::ledger::transactions::insert(&f.app.state.db, &first, entered)
        .await
        .unwrap();
    f.given_on_the_tenth(savings.id).await;
    f.sync_later().await;
    assert_eq!(f.point(savings.id, "2026-01-10").await, Some(d("1400")));

    let second = f
        .admin
        .post(&format!("/api/accounts/{}/transactions", savings.id))
        .json(&json!({"date": "2026-01-15", "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(second.status, 201, "{}", second.text());

    assert_eq!(f.point(savings.id, "2026-01-10").await, Some(d("1400")));
}

/// The oldest row Finary gives is of the 14th. What it said on the 10th stays at the next sync, which
/// brings nothing new, as it does when a row is typed.
#[tokio::test]
async fn a_sync_keeps_the_days_recorded_before_the_first_row() {
    let (f, id) = synced_at_1500().await;
    f.given_on_the_tenth(id).await;

    f.sync_later().await;

    assert_eq!(f.point(id, "2026-01-10").await, Some(d("1400")));
}

/// Finary gives a livret by its balance alone: 1,400 on the 10th, 1,500 today. The member enters a row
/// of the 8th. No row stands between the 8th and the 10th, so the account held 1,400 on the 8th, not
/// what it holds today.
#[tokio::test]
async fn a_day_drawn_before_a_recorded_one_leads_to_it() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("savings", json!([eur_checking("sav-1", "1500")]))
        .await;
    let savings = f
        .account("Livret", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_savings_sav-1".into());
        })
        .await;
    f.given_on_the_tenth(savings.id).await;
    f.sync_later().await;

    let row = f
        .admin
        .post(&format!("/api/accounts/{}/transactions", savings.id))
        .json(&json!({"date": "2026-01-08", "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(row.status, 201, "{}", row.text());

    assert_eq!(f.point(savings.id, "2026-01-10").await, Some(d("1400")));
    assert_eq!(f.point(savings.id, "2026-01-08").await, Some(d("1400")));
}

/// No sync on the 12th: the member types 10,000 instead of 10 that day, and the point of the day is
/// written from that row, not from Finary. The next sync says 1,500 and the member deletes the row.
/// Finary never said 11,500.
#[tokio::test]
async fn a_day_recorded_from_a_mistyped_row_does_not_outlive_it() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("savings", json!([eur_checking("sav-1", "1500")]))
        .await;
    let savings = f
        .account("Livret", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_savings_sav-1".into());
        })
        .await;
    // Bound, as the app stores it: SQLite compares instants as text.
    let typed_at = "2026-01-12T09:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    let mut mistake = picsou::ledger::model::NewTransaction::new(
        savings.id,
        "2026-01-12".parse().unwrap(),
        "Entry",
        d("10000"),
    );
    mistake.is_manual = true;
    let mistake = picsou::ledger::transactions::insert(&f.app.state.db, &mistake, typed_at)
        .await
        .unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, '2026-01-12', 11500, 11500, $2, 'DERIVED')",
    )
    .bind(savings.id)
    .bind(typed_at)
    .execute(&f.app.state.db)
    .await
    .unwrap();
    f.sync_later().await;

    let deleted = f
        .admin
        .delete(&format!(
            "/api/accounts/{}/transactions/{}",
            savings.id, mistake.id
        ))
        .send()
        .await;
    assert_eq!(deleted.status, 204, "{}", deleted.text());

    assert_ne!(f.point(savings.id, "2026-01-12").await, Some(d("11500")));
}

/// Finary gives a PEA at 1,500 and one movement of the 14th. What it said on the 10th stays at the next
/// sync, as on a current account.
#[tokio::test]
async fn a_sync_keeps_the_days_recorded_on_a_securities_account() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("investments", json!([eur_checking("pea-1", "1500")]))
        .await;
    f.transactions(
        "investments",
        json!([{"id": 1, "name": "FEE", "date": "2026-01-14T10:00:00Z", "value": -50,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_pea-1".into());
        })
        .await;
    f.given_on_the_tenth(pea.id).await;

    f.sync_later().await;

    assert_eq!(f.point(pea.id, "2026-01-10").await, Some(d("1400")));
}

/// Finary gives a livret by its balance alone, two days in a row. The row entered on the second day
/// does not erase the first one.
#[tokio::test]
async fn the_day_of_a_sync_stays_once_a_row_is_entered_after_the_next_one() {
    let mut f = Finary::start().await;
    f.ready().await;
    f.accounts("savings", json!([eur_checking("sav-1", "1500")]))
        .await;
    let savings = f
        .account("Livret", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_savings_sav-1".into());
        })
        .await;
    f.sync_later().await;
    f.app
        .clock
        .advance(std::time::Duration::from_secs(24 * 60 * 60));
    f.admin = f.app.login_admin().await;
    f.sync_later().await;

    let row = f
        .admin
        .post(&format!("/api/accounts/{}/transactions", savings.id))
        .json(&json!({"date": "2026-01-16", "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(row.status, 201, "{}", row.text());

    assert_eq!(f.point(savings.id, "2026-01-15").await, Some(d("1500")));
}

/// Finary gives a PEA by its value alone. Its first movement comes the next day: what the PEA was
/// worth the day before stays.
#[tokio::test]
async fn the_first_movement_of_a_securities_account_keeps_its_past_values() {
    let mut f = Finary::start().await;
    f.ready().await;
    f.accounts("investments", json!([eur_checking("pea-1", "1500")]))
        .await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_pea-1".into());
        })
        .await;
    f.sync_later().await;
    picsou::jobs::scheduler::daily_snapshots(&f.app.state)
        .await
        .unwrap();
    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));

    f.app
        .clock
        .advance(std::time::Duration::from_secs(24 * 60 * 60));
    f.admin = f.app.login_admin().await;
    f.transactions(
        "investments",
        json!([{"id": 1, "name": "FEE", "date": "2026-01-16T08:00:00Z", "value": -50,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    f.sync_later().await;

    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));
}

/// Finary gives a PEA at 1,500 and one movement of the 14th. No movement tells what the PEA is worth on
/// the days after it: the value of the 15th stays at the sync of the 16th.
#[tokio::test]
async fn a_sync_keeps_the_values_of_a_securities_account_since_its_first_movement() {
    let mut f = Finary::start().await;
    f.ready().await;
    f.accounts("investments", json!([eur_checking("pea-1", "1500")]))
        .await;
    f.transactions(
        "investments",
        json!([{"id": 1, "name": "FEE", "date": "2026-01-14T10:00:00Z", "value": -50,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_pea-1".into());
        })
        .await;
    f.sync_later().await;
    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));

    f.app
        .clock
        .advance(std::time::Duration::from_secs(24 * 60 * 60));
    f.admin = f.app.login_admin().await;
    f.sync_later().await;

    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));
}

/// Finary said 1,400 on the 10th at 07:05. The member entered 1,000 received that day at noon, and
/// Finary says 2,400 since.
async fn a_livret_with_a_deposit_after_the_sync_of_the_tenth() -> (Finary, i64) {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("savings", json!([eur_checking("sav-1", "2400")]))
        .await;
    let savings = f
        .account("Livret", AccountType::Savings, |a| {
            a.external_account_id = Some("finary_savings_sav-1".into());
        })
        .await;
    f.given_on_the_tenth(savings.id).await;
    let mut deposit = picsou::ledger::model::NewTransaction::new(
        savings.id,
        "2026-01-10".parse().unwrap(),
        "Deposit",
        d("1000"),
    );
    deposit.is_manual = true;
    let noon = "2026-01-10T12:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    picsou::ledger::transactions::insert(&f.app.state.db, &deposit, noon)
        .await
        .unwrap();
    f.sync_later().await;
    (f, savings.id)
}

/// The 1,400 of the morning do not hold the deposit of noon: the account held 1,400 on the 8th, not 400.
#[tokio::test]
async fn a_row_entered_after_the_sync_of_its_day_does_not_move_the_days_before() {
    let (f, id) = a_livret_with_a_deposit_after_the_sync_of_the_tenth().await;

    let row = f
        .admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": "2026-01-08", "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(row.status, 201, "{}", row.text());

    assert_eq!(f.point(id, "2026-01-08").await, Some(d("1400")));
}

/// The year opens at 1,400, and the 1,000 earn from 16 January: at 2.4%, 1.40 for the first fortnight
/// and 23 times 2.40.
#[tokio::test]
async fn a_row_entered_after_the_sync_of_its_day_does_not_lower_the_interest() {
    let (f, id) = a_livret_with_a_deposit_after_the_sync_of_the_tenth().await;
    let config = f
        .admin
        .put(&format!("/api/accounts/{id}/savings-config"))
        .json(&json!({"product": "COMMERCIAL", "annualRate": 2.4, "rateBasis": "NET"}))
        .send()
        .await;
    assert_eq!(config.status, 200, "{}", config.text());

    let projection = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await
        .json();

    assert_eq!(projection["projectedInterestFullYear"].to_string(), "56.60");
}

/// Finary gives a PEA by its value alone, then the next day the deposit of 5 January, as when a bank just
/// connected brings its movements later. The value recorded on the 15th stays, and the past starts on
/// the 5th, as it does when the movements come with the first sync.
#[tokio::test]
async fn movements_that_come_after_a_recorded_day_still_give_a_past() {
    let mut f = Finary::start().await;
    f.ready().await;
    f.accounts("investments", json!([eur_checking("pea-1", "1500")]))
        .await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_pea-1".into());
        })
        .await;
    f.sync_later().await;
    picsou::jobs::scheduler::daily_snapshots(&f.app.state)
        .await
        .unwrap();
    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));

    f.app
        .clock
        .advance(std::time::Duration::from_secs(24 * 60 * 60));
    f.admin = f.app.login_admin().await;
    f.transactions(
        "investments",
        json!([{"id": 1, "name": "DEPOSIT", "date": "2026-01-05T10:00:00Z", "value": 1000,
                "transactionType": "credit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    f.sync_later().await;

    assert_eq!(f.point(pea.id, "2026-01-15").await, Some(d("1500")));
    assert!(f.point(pea.id, "2026-01-05").await.is_some());
}

/// The member adds an empty PEA, which the daily job records at 0, and links it to Finary the next day:
/// 1,500, made of 200 received on the 2nd and 1,000 on the 5th among others. A PEA never owed money.
#[tokio::test]
async fn a_securities_account_added_empty_gets_no_negative_past() {
    let mut f = Finary::start().await;
    f.ready().await;
    let created = f
        .admin
        .post("/api/accounts")
        .json(&json!({"name": "PEA", "type": "PEA", "currency": "EUR", "isManual": true}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let pea = created.json()["id"].as_i64().unwrap();
    picsou::jobs::scheduler::daily_snapshots(&f.app.state)
        .await
        .unwrap();
    assert_eq!(f.point(pea, "2026-01-15").await, Some(d("0")));

    f.app
        .clock
        .advance(std::time::Duration::from_secs(24 * 60 * 60));
    f.admin = f.app.login_admin().await;
    f.accounts("investments", json!([eur_checking("pea-1", "1500")]))
        .await;
    f.transactions(
        "investments",
        json!([{"id": 1, "name": "DEPOSIT", "date": "2026-01-05T10:00:00Z", "value": 1000,
                "transactionType": "credit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}},
               {"id": 2, "name": "DEPOSIT", "date": "2026-01-02T10:00:00Z", "value": 200,
                "transactionType": "credit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    let preview = f.preview().await;
    let (status, body) = f
        .execute(
            preview["fileToken"].as_str().unwrap(),
            json!([map_existing("pea-1", "investments", pea)]),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let first = f.point(pea, "2026-01-02").await;
    assert!(
        first.is_none_or(|balance| balance >= Decimal::ZERO),
        "worth {first:?} on the 2nd"
    );
}

/// Picsou was off from the 11th to the 14th. On the 12th the member moved 1,000 from the current account
/// to the PEA: both held 1,400 on the 10th, and the two together hold 2,800 on every day since.
#[tokio::test]
async fn a_transfer_to_a_securities_account_does_not_lower_the_net_worth() {
    let f = Finary::start().await;
    f.ready().await;
    f.accounts("checkings", json!([eur_checking("chk-1", "400")]))
        .await;
    f.accounts("investments", json!([eur_checking("pea-1", "2400")]))
        .await;
    f.transactions(
        "checkings",
        json!([{"id": 1, "name": "TO PEA", "date": "2026-01-12T10:00:00Z", "value": -1000,
                "transactionType": "debit", "currency": {"code": "EUR"}, "account": {"id": "chk-1"}}]),
    )
    .await;
    f.transactions(
        "investments",
        json!([{"id": 2, "name": "DEPOSIT", "date": "2026-01-12T10:00:00Z", "value": 1000,
                "transactionType": "credit", "currency": {"code": "EUR"}, "account": {"id": "pea-1"}}]),
    )
    .await;
    let checking = f
        .account("Courant", AccountType::Checking, |a| {
            a.external_account_id = Some("finary_checkings_chk-1".into());
        })
        .await;
    let pea = f
        .account("PEA", AccountType::Pea, |a| {
            a.external_account_id = Some("finary_investments_pea-1".into());
        })
        .await;
    f.given_on_the_tenth(checking.id).await;
    f.given_on_the_tenth(pea.id).await;

    f.sync_later().await;

    let history = f
        .admin
        .get(&format!(
            "/api/history?accountIds={},{}&months=1",
            checking.id, pea.id
        ))
        .send()
        .await;
    assert_eq!(history.status, 200, "{}", history.text());
    let history = history.json();
    let of_the_twelfth = history
        .as_array()
        .unwrap()
        .iter()
        .find(|point| point["date"] == "2026-01-12")
        .expect("the day of the transfer");
    assert_eq!(of_the_twelfth["total"].as_f64(), Some(2800.0), "{history}");
}

/// What Finary answers from now on: the PEA's value, and its movements (day, name, amount).
async fn finary_says(f: &Finary, value: &str, movements: &[(&str, &str, i64)]) {
    f.server.reset().await;
    f.clerk("complete").await;
    f.empty_portfolio().await;
    f.accounts("investments", json!([eur_checking("pea-1", value)]))
        .await;
    let rows: Vec<Value> = (1..)
        .zip(movements)
        .map(|(id, (day, name, amount))| {
            json!({"id": id, "name": name, "date": format!("{day}T10:00:00Z"), "value": amount,
                   "transactionType": if *amount < 0 { "debit" } else { "credit" },
                   "currency": {"code": "EUR"}, "account": {"id": "pea-1"}})
        })
        .collect();
    f.transactions("investments", json!(rows)).await;
}

async fn pea(f: &Finary) -> i64 {
    f.account("PEA", AccountType::Pea, |a| {
        a.external_account_id = Some("finary_investments_pea-1".into());
    })
    .await
    .id
}

async fn days_later(f: &mut Finary, days: u64) {
    f.app
        .clock
        .advance(std::time::Duration::from_secs(days * 24 * 60 * 60));
    f.admin = f.app.login_admin().await;
}

/// The member puts 500 in a PEA on the 16th, and Finary tells of it on the 17th, as every day. Its value
/// only rises: 10,000, 10,100, 10,600 then 12,000. The curve must not lose 1,400 on the 17th.
#[tokio::test]
async fn a_deposit_told_the_next_day_draws_no_spike() {
    let mut f = Finary::start().await;
    f.ready().await;
    let pea = pea(&f).await;
    let before = [("2026-01-05", "DEPOSIT", 1000)];
    let since = [
        ("2026-01-16", "DEPOSIT", 500),
        ("2026-01-05", "DEPOSIT", 1000),
    ];
    finary_says(&f, "10000", &before).await;
    f.sync_later().await;
    days_later(&mut f, 1).await;
    finary_says(&f, "10100", &before).await;
    f.sync_later().await;
    days_later(&mut f, 1).await;
    finary_says(&f, "10600", &since).await;
    f.sync_later().await;
    days_later(&mut f, 1).await;
    finary_says(&f, "12000", &since).await;
    f.sync_later().await;

    let history = f
        .admin
        .get(&format!("/api/history?accountIds={pea}&months=1"))
        .send()
        .await;
    assert_eq!(history.status, 200, "{}", history.text());
    let history = history.json();
    // The last point on or before the day, as the curve carries it.
    let worth = |day: &str| {
        let mut points = history.as_array().unwrap().iter();
        let point = points
            .rfind(|point| point["date"].as_str().unwrap() <= day)
            .expect("a point");
        point["total"].as_f64().unwrap()
    };
    assert!(worth("2026-01-16") <= worth("2026-01-17"), "{history}");
}

/// A PEA linked on 15 January at 10,000. The member puts 500 in on the 20th; it is worth 10,600 at the end
/// of the month and 12,000 in February. January is a month of saving, not of 900 taken out.
#[tokio::test]
async fn the_month_a_pea_is_linked_is_no_loss_for_its_goal() {
    let mut f = Finary::start().await;
    f.ready().await;
    let pea = pea(&f).await;
    let goal = f
        .admin
        .post("/api/goals")
        .json(
            &json!({"name": "Apport", "type": "SAVINGS_TARGET", "targetAmount": 20000,
                      "deadline": "2026-12-31", "accountIds": [pea]}),
        )
        .send()
        .await;
    assert_eq!(goal.status, 201, "{}", goal.text());
    let goal = goal.json()["id"].as_i64().unwrap();
    let since = [
        ("2026-01-20", "DEPOSIT", 500),
        ("2025-12-20", "DEPOSIT", 1000),
    ];
    finary_says(&f, "10000", &since[1..]).await;
    f.sync_later().await;
    days_later(&mut f, 16).await;
    finary_says(&f, "10600", &since).await;
    f.sync_later().await;
    days_later(&mut f, 15).await;
    finary_says(&f, "12000", &since).await;
    f.sync_later().await;

    let months = f
        .admin
        .get(&format!("/api/goals/{goal}/months"))
        .send()
        .await;
    assert_eq!(months.status, 200, "{}", months.text());
    let months = months.json();
    let january = months
        .as_array()
        .unwrap()
        .iter()
        .find(|month| month["yearMonth"] == "2026-01")
        .expect("January");
    let saved = d(&january["actual"].to_string());
    assert!(saved >= d("500"), "{saved} saved in January");
}
