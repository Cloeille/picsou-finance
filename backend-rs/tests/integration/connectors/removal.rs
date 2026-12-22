//! Removing a connection, by its Disconnect button or with its last account, against what its
//! bank connector is doing at that moment.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, Response, TestApp};
use serde_json::{Value, json};
use tokio::sync::Notify;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    DelayedNotify, admin, answer, app_with_sidecar, count, seed_account, session_of, store_session,
};
use crate::writer_free::Slow;

const DEADLINE: Duration = Duration::from_secs(10);

async fn account_id(app: &TestApp, external_id: &str) -> i64 {
    picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = $1")
        .bind(external_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Sends a login the sidecar answers late, and removes the connection while it waits.
async fn log_in_while_removing(
    sidecar: &MockServer,
    client: &Client,
    login: (&str, Value),
    sidecar_path: &str,
    removal: &str,
) -> (Response, Response) {
    let in_flight = Arc::new(Notify::new());
    Mock::given(method("POST"))
        .and(path(sidecar_path))
        .respond_with(DelayedNotify {
            in_flight: in_flight.clone(),
            delay: Duration::from_millis(500),
            // DEGIRO's sidecar has its own names for the same answer.
            body: json!({
                "mfaRequired": false,
                "sessionState": "fresh-state",
                "processId": "p-1",
                "totpRequired": false,
                "sessionBlob": "fresh-state",
            }),
        })
        .mount(sidecar)
        .await;
    let removing = async {
        tokio::time::timeout(DEADLINE, in_flight.notified())
            .await
            .expect("the login reaches the sidecar");
        client.delete(removal).send().await
    };
    let logging_in = client.post(login.0).json(&login.1).send();
    tokio::join!(logging_in, removing)
}

#[tokio::test]
async fn a_login_finishing_after_its_connection_was_removed_does_not_bring_it_back() {
    use SidecarBank as B;
    let code = || json!({ "processId": "p-1", "code": "123456" });
    let credentials = || json!({ "login": "12345678", "password": "secret" });
    let bourso = json!({ "customerId": "12345678", "password": "246810" });
    let corum = json!({ "login": "C123", "password": "secret", "remember": false });
    let lpb = json!({ "email": "member@example.com", "password": "secret" });
    for (bank, url, prefix, login, body, sidecar_path) in [
        (
            B::Bourso,
            "BOURSO_AUTH_URL",
            "bourso_",
            "auth/initiate",
            bourso,
            "/initiate",
        ),
        (
            B::Bourso,
            "BOURSO_AUTH_URL",
            "bourso_",
            "auth/complete",
            code(),
            "/complete",
        ),
        (
            B::BourseDirect,
            "BOURSE_DIRECT_AUTH_URL",
            "bd_",
            "auth/initiate",
            credentials(),
            "/initiate",
        ),
        (
            B::BourseDirect,
            "BOURSE_DIRECT_AUTH_URL",
            "bd_",
            "auth/complete",
            code(),
            "/complete",
        ),
        (
            B::Amundi,
            "AMUNDI_AUTH_URL",
            "amundi_",
            "auth/initiate",
            credentials(),
            "/initiate",
        ),
        (
            B::Fortuneo,
            "FORTUNEO_AUTH_URL",
            "ft_",
            "auth/complete",
            code(),
            "/complete",
        ),
        (
            B::Bricks,
            "BRICKS_AUTH_URL",
            "bricks_",
            "auth/complete",
            code(),
            "/complete",
        ),
        (
            B::Corum,
            "CORUM_AUTH_URL",
            "corum_life_",
            "auth",
            corum,
            "/initiate",
        ),
        (
            B::PremiereBrique,
            "PREMIERE_BRIQUE_AUTH_URL",
            "premiere_brique_",
            "auth",
            lpb,
            "/initiate",
        ),
    ] {
        for with_its_last_account in [true, false] {
            let case = format!("{bank:?} {login} (account: {with_its_last_account})");
            let sidecar = MockServer::start().await;
            let app = app_with_sidecar(url, &sidecar).await;
            let (client, member_id) = admin(&app).await;
            store_session(&app, bank, member_id, "old-state").await;
            let external_id = format!("{prefix}1");
            seed_account(
                &app,
                member_id,
                &external_id,
                "Compte",
                "SAVINGS",
                "Bank",
                false,
            )
            .await;
            let removal = if with_its_last_account {
                format!("/api/accounts/{}", account_id(&app, &external_id).await)
            } else {
                format!("/api/{}/session", bank.source())
            };

            let login = format!("/api/{}/{login}", bank.source());
            let login = (login.as_str(), body.clone());
            let (logged_in, removed) =
                log_in_while_removing(&sidecar, &client, login, sidecar_path, &removal).await;

            assert_eq!(removed.status, 204, "{case}: {}", removed.text());
            assert_eq!(logged_in.status, 422, "{case}: {}", logged_in.text());
            let detail = logged_in.json()["detail"].to_string();
            assert!(detail.contains("was removed during"), "{case}: {detail}");
            assert!(session_of(&app, bank, member_id).await.is_none(), "{case}");
        }
    }
}

#[tokio::test]
async fn a_degiro_login_finishing_after_its_removal_does_not_bring_it_back() {
    let initiate = json!({ "username": "member", "password": "secret" });
    let complete = json!({ "processId": "p-1", "code": "123456" });
    for (step, body) in [("initiate", initiate), ("complete", complete)] {
        for with_its_last_account in [true, false] {
            let case = format!("{step} (account: {with_its_last_account})");
            let sidecar = MockServer::start().await;
            let app = app_with_sidecar("DEGIRO_AUTH_URL", &sidecar).await;
            let (client, member_id) = admin(&app).await;
            let session = "INSERT INTO degiro_session (member_id, session_blob) VALUES ($1, 'old')";
            picsou::db::query(session)
                .bind(member_id)
                .execute(&app.state.db)
                .await
                .unwrap();
            let external_id = "degiro-portfolio";
            seed_account(
                &app,
                member_id,
                external_id,
                "DEGIRO",
                "COMPTE_TITRES",
                "DEGIRO",
                false,
            )
            .await;
            let removal = if with_its_last_account {
                format!("/api/accounts/{}", account_id(&app, external_id).await)
            } else {
                "/api/degiro/session".to_owned()
            };

            let login = format!("/api/degiro/auth/{step}");
            let login = (login.as_str(), body.clone());
            let asked = format!("/{step}");
            let (logged_in, removed) =
                log_in_while_removing(&sidecar, &client, login, &asked, &removal).await;

            assert_eq!(removed.status, 204, "{case}: {}", removed.text());
            assert_eq!(logged_in.status, 422, "{case}: {}", logged_in.text());
            let detail = logged_in.json()["detail"].to_string();
            assert!(detail.contains("was removed during"), "{case}: {detail}");
            let sessions = "SELECT count(*) FROM degiro_session";
            assert_eq!(count(&app, sessions).await, 0, "{case}");
        }
    }
}

/// The bank asks for a code, and the connection goes before the member types it.
#[tokio::test]
async fn a_code_typed_after_the_removal_does_not_bring_the_connection_back() {
    let credentials = || json!({ "login": "12345678", "password": "secret" });
    for (source, url, external_id, body) in [
        (
            "bourso",
            "BOURSO_AUTH_URL",
            "bourso_1",
            json!({ "customerId": "12345678", "password": "246810" }),
        ),
        (
            "bourse-direct",
            "BOURSE_DIRECT_AUTH_URL",
            "bd_1",
            credentials(),
        ),
        ("amundi", "AMUNDI_AUTH_URL", "amundi_1", credentials()),
        ("fortuneo", "FORTUNEO_AUTH_URL", "ft_1", credentials()),
        (
            "bricks",
            "BRICKS_AUTH_URL",
            "bricks_1",
            json!({ "email": "member@example.com", "password": "secret" }),
        ),
        (
            "degiro",
            "DEGIRO_AUTH_URL",
            "degiro-portfolio",
            json!({ "username": "member", "password": "secret" }),
        ),
        (
            "tr",
            "TR_AUTH_URL",
            "tr_pea",
            json!({ "phoneNumber": "+33600000000", "pin": "1234" }),
        ),
    ] {
        let sidecar = MockServer::start().await;
        answer(
            &sidecar,
            "/initiate",
            json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS", "totpRequired": true }),
        )
        .await;
        answer(
            &sidecar,
            "/complete",
            json!({ "sessionState": "fresh-state", "sessionBlob": "fresh-state" }),
        )
        .await;
        let app = app_with_sidecar(url, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        let name = "Compte";
        seed_account(&app, member_id, external_id, name, "SAVINGS", "Bank", false).await;
        let account = account_id(&app, external_id).await;
        let step = |step: &str| format!("/api/{source}/auth/{step}");
        let code = json!({ "processId": "p-1", "code": "123456" });

        let started = client.post(&step("initiate")).json(&body).send().await;
        assert_eq!(started.status, 200, "{source}: {}", started.text());
        let removed = client.delete(&format!("/api/accounts/{account}"));
        let removed = removed.send().await;
        assert_eq!(removed.status, 204, "{source}: {}", removed.text());
        let logged_in = client.post(&step("complete")).json(&code).send().await;

        assert_eq!(logged_in.status, 422, "{source}: {}", logged_in.text());
        let detail = logged_in.json()["detail"].to_string();
        assert!(detail.contains("was removed during"), "{source}: {detail}");
        for table in ["sidecar_session", "degiro_session"] {
            let sessions = format!("SELECT count(*) FROM {table}");
            assert_eq!(count(&app, &sessions).await, 0, "{source}");
        }

        // Signing in again is a new choice.
        let started = client.post(&step("initiate")).json(&body).send().await;
        assert_eq!(started.status, 200, "{source}: {}", started.text());
        let logged_in = client.post(&step("complete")).json(&code).send().await;
        assert_eq!(logged_in.status, 200, "{source}: {}", logged_in.text());
    }
}

/// A login replaces the row a removal waits for, so the removal must look for the new one.
#[tokio::test]
async fn disconnecting_while_a_login_stores_its_session_removes_that_session() {
    let bank = SidecarBank::Bourso;
    let app = TestApp::with_admin().await;
    let (client, member_id) = admin(&app).await;
    let old = store_session(&app, bank, member_id, "old-state").await;

    let mut login = app.state.db.begin().await.unwrap();
    picsou::db::query("DELETE FROM sidecar_session WHERE id = $1")
        .bind(old)
        .execute(&mut login)
        .await
        .unwrap();
    let replacing = "INSERT INTO sidecar_session \
        (bank, member_id, session_state, last_validated_at, is_active, sync_status) \
        VALUES ($1, $2, 'state', now(), true, 'QUEUED')";
    picsou::db::query(replacing)
        .bind(bank.as_str())
        .bind(member_id)
        .execute(&mut login)
        .await
        .unwrap();
    let storing = async {
        if app.state.db.is_sqlite() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        } else {
            tokio::time::timeout(DEADLINE, blocks_another(&mut login))
                .await
                .expect("the removal waits for the login");
        }
        login.commit().await.unwrap();
    };
    let removing = client.delete("/api/bourso/session").send();
    let (removed, ()) = tokio::join!(removing, storing);

    assert_eq!(removed.status, 204, "{}", removed.text());
    assert!(session_of(&app, bank, member_id).await.is_none());
}

/// BNP Paribas and La Banque Postale keep the keypad login they opened, which goes too.
#[tokio::test]
async fn a_keypad_login_is_dropped_with_the_last_account_of_its_connection() {
    for (source, url, prefix) in [
        ("bnp", "BNP_AUTH_URL", "bnp_"),
        ("lbp", "LBP_AUTH_URL", "lbp_"),
    ] {
        let table = if source == "bnp" {
            "sidecar_session"
        } else {
            "lbp_session"
        };
        for waits_on_the_bank in [true, false] {
            let sidecar = MockServer::start().await;
            let keys = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
            answer(
                &sidecar,
                "/initiate",
                json!({ "processId": "p-1", "keypad": { "keys": keys, "columns": 5 }, "expiresInSeconds": 300 }),
            )
            .await;
            answer(&sidecar, "/keypad", json!({ "status": "APPROVAL_PENDING" })).await;
            let app = app_with_sidecar(url, &sidecar).await;
            let (client, member_id) = admin(&app).await;
            let external_id = format!("{prefix}1");
            seed_account(
                &app,
                member_id,
                &external_id,
                "Compte",
                "CHECKING",
                "Bank",
                false,
            )
            .await;
            for (step, body) in [
                (
                    "initiate",
                    json!({ "customerId": "1234567890", "brand": "bnp" }),
                ),
                (
                    "keypad",
                    json!({ "processId": "p-1", "positions": [0, 1, 2, 3, 4, 5] }),
                ),
            ] {
                let mut body = body;
                if source == "lbp" && step == "initiate" {
                    body = json!({ "customerId": "1234567890", "rememberIdentifier": false });
                }
                let sent = client
                    .post(&format!("/api/{source}/auth/{step}"))
                    .json(&body);
                let sent = sent.send().await;
                assert_eq!(sent.status, 200, "{source} {step}: {}", sent.text());
            }
            let removal = format!("/api/accounts/{}", account_id(&app, &external_id).await);
            let complete = format!("/api/{source}/auth/complete");
            let body = json!({ "processId": "p-1" });

            let (logged_in, removed) = if waits_on_the_bank {
                let login = (complete.as_str(), body);
                log_in_while_removing(&sidecar, &client, login, "/complete", &removal).await
            } else {
                let removed = client.delete(&removal).send().await;
                (client.post(&complete).json(&body).send().await, removed)
            };

            assert_eq!(removed.status, 204, "{source}: {}", removed.text());
            assert_eq!(logged_in.status, 422, "{source}: {}", logged_in.text());
            assert_eq!(logged_in.json()["code"], "AUTH_ATTEMPT_EXPIRED");
            let sessions = format!("SELECT count(*) FROM {table}");
            assert_eq!(count(&app, &sessions).await, 0, "{source}");
        }
    }
}

/// A sync locks its connection, then writes the accounts. Deleting an account takes the same locks
/// in the same order, so each waits for the other's end instead of for each other.
#[tokio::test]
async fn deleting_the_last_account_waits_for_a_sync_that_is_writing_it() {
    let insert = |table: &str, columns: &str, values: &str| {
        format!("INSERT INTO {table} (member_id, {columns}) VALUES ($1, {values}) RETURNING id")
    };
    let sidecar_row = |bank: &str| {
        insert(
            "sidecar_session",
            "bank, session_state, last_validated_at, is_active, sync_status",
            &format!("'{bank}', 'state', now(), true, 'RUNNING'"),
        )
    };
    for (external_id, table, row, member_first) in [
        ("bourso_1", "sidecar_session", sidecar_row("BOURSO"), false),
        ("bnp_1", "sidecar_session", sidecar_row("BNP"), false),
        ("ft_1", "sidecar_session", sidecar_row("FORTUNEO"), true),
        (
            "premiere_brique_1",
            "sidecar_session",
            sidecar_row("PREMIERE_BRIQUE"),
            true,
        ),
        (
            "lbp_1",
            "lbp_session",
            insert(
                "lbp_session",
                "session_state, last_validated_at, is_active, sync_status",
                "'state', now(), true, 'RUNNING'",
            ),
            false,
        ),
        (
            "degiro-portfolio",
            "degiro_session",
            insert("degiro_session", "session_blob", "'blob'"),
            false,
        ),
        (
            "ibkr_1",
            "ibkr_connection",
            insert("ibkr_connection", "token, query_id", "'token', 'query'"),
            true,
        ),
        (
            "wallet_bitcoin_",
            "wallet_address",
            insert(
                "wallet_address",
                "chain, address",
                "'BITCOIN', 'bc1qexample'",
            ),
            false,
        ),
        (
            "wise_jar_102",
            "wise_connection",
            insert("wise_connection", "api_token", "'token'"),
            false,
        ),
        (
            "sfin_1",
            "simplefin_connection",
            insert("simplefin_connection", "access_url", "'url'"),
            false,
        ),
        (
            "crypto_exchange_meria",
            "crypto_exchange_session",
            insert(
                "crypto_exchange_session",
                "exchange_type, api_key",
                "'MERIA', 'key'",
            ),
            false,
        ),
    ] {
        let app = TestApp::with_admin().await;
        let (client, member_id) = admin(&app).await;
        let connection: i64 = picsou::db::query_scalar(&row)
            .bind(member_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        let external_id = match external_id.strip_suffix('_') {
            Some(_) => format!("{external_id}{connection}"),
            None => external_id.to_owned(),
        };
        seed_account(
            &app,
            member_id,
            &external_id,
            "Compte",
            "CHECKING",
            "Bank",
            false,
        )
        .await;
        let account = account_id(&app, &external_id).await;

        let mut sync = app.state.db.begin().await.unwrap();
        if member_first {
            picsou::db::query("SELECT id FROM family_member WHERE id = $1 FOR UPDATE")
                .bind(member_id)
                .fetch_one(&mut sync)
                .await
                .unwrap();
        }
        picsou::db::query(&format!("SELECT id FROM {table} WHERE id = $1 FOR UPDATE"))
            .bind(connection)
            .fetch_one(&mut sync)
            .await
            .unwrap();
        let writing = async {
            if app.state.db.is_sqlite() {
                // One writer at a time there: the deletion cannot start before the commit.
                tokio::time::sleep(Duration::from_millis(50)).await;
            } else {
                tokio::time::timeout(DEADLINE, blocks_another(&mut sync))
                    .await
                    .expect("the deletion waits for the sync");
            }
            picsou::db::query("UPDATE account SET current_balance = 60 WHERE id = $1")
                .bind(account)
                .execute(&mut sync)
                .await
                .unwrap_or_else(|e| panic!("{external_id}: {e}"));
            sync.commit().await.unwrap();
        };
        let deleting = client.delete(&format!("/api/accounts/{account}")).send();
        let (deleted, ()) = tokio::join!(deleting, writing);

        assert_eq!(deleted.status, 204, "{external_id}: {}", deleted.text());
        let left = format!("SELECT count(*) FROM {table}");
        assert_eq!(count(&app, &left).await, 0, "{external_id}");
        let live = "SELECT count(*) FROM account WHERE deleted_at IS NULL";
        assert_eq!(count(&app, live).await, 0, "{external_id}");
    }
}

/// A connection made with a token or an API key: no login, but the provider is asked before the
/// connection is stored.
#[derive(Debug, Clone, Copy)]
enum Token {
    Wise,
    Simplefin,
    Meria,
}

impl Token {
    const ALL: [Self; 3] = [Self::Wise, Self::Simplefin, Self::Meria];

    fn table(self) -> &'static str {
        match self {
            Self::Wise => "wise_connection",
            Self::Simplefin => "simplefin_connection",
            Self::Meria => "crypto_exchange_session",
        }
    }

    fn external_id(self) -> &'static str {
        match self {
            Self::Wise => "wise_jar_102",
            Self::Simplefin => "sfin_1",
            Self::Meria => "crypto_exchange_meria",
        }
    }

    fn connect(self, client: &Client) -> picsou::testing::Request {
        let claim = "https://beta-bridge.simplefin.org/simplefin/claim/abc";
        match self {
            Self::Wise => client
                .post("/api/wise/connect")
                .json(&json!({ "token": "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0" })),
            Self::Simplefin => client
                .post("/api/simplefin/connect")
                .json(&json!({ "token": STANDARD.encode(claim) })),
            Self::Meria => client
                .post("/api/crypto/exchange")
                .json(&json!({ "type": "MERIA", "apiKey": "synthetic-key" })),
        }
    }

    /// The request that disconnects it, or syncs it.
    async fn url(self, app: &TestApp, sync: bool) -> String {
        match (self, sync) {
            (Self::Wise, true) => "/api/wise/sync".to_owned(),
            (Self::Wise, false) => "/api/wise/connection".to_owned(),
            (Self::Simplefin, true) => "/api/simplefin/sync".to_owned(),
            (Self::Simplefin, false) => "/api/simplefin/connection".to_owned(),
            (Self::Meria, _) => {
                let id: i64 = picsou::db::query_scalar("SELECT id FROM crypto_exchange_session")
                    .fetch_one(&app.state.db)
                    .await
                    .unwrap();
                let action = if sync { "/sync" } else { "" };
                format!("/api/crypto/exchange/{id}{action}")
            }
        }
    }

    /// Answers every request of the provider, the first one of a connection through `first`.
    async fn answer(self, server: &MockServer, first: impl wiremock::Respond + 'static) {
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        let none = ok(json!({ "success": true, "data": [] }));
        let jar = json!([{
            "id": 102, "currency": "EUR", "type": "SAVINGS", "name": "Jar",
            "totalWorth": { "value": 60, "currency": "EUR" },
        }]);
        let account = json!({ "errors": [], "accounts": [{
            "id": "1", "name": "Checking", "currency": "EUR", "balance": "60.00",
            "balance-date": 1_768_046_400, "transactions": [],
        }] });
        let (first_path, others) = match self {
            Self::Wise => ("/v2/profiles", vec![("/v4/profiles/11/balances", ok(jar))]),
            Self::Simplefin => (
                "/simplefin/claim/abc",
                vec![("/simplefin/accounts", ok(account))],
            ),
            Self::Meria => (
                "/status",
                vec![
                    ("/wallets", none.clone()),
                    ("/stakings", none.clone()),
                    ("/lendings", none),
                ],
            ),
        };
        Mock::given(path(first_path))
            .respond_with(first)
            .mount(server)
            .await;
        for (url_path, answer) in others {
            Mock::given(path(url_path))
                .respond_with(answer)
                .mount(server)
                .await;
        }
    }

    fn first_answer(self) -> ResponseTemplate {
        let answer = ResponseTemplate::new(200);
        match self {
            Self::Wise => answer.set_body_json(json!([{ "id": 11, "type": "PERSONAL" }])),
            Self::Simplefin => {
                answer.set_body_string("https://user:synthetic@beta-bridge.simplefin.org/simplefin")
            }
            Self::Meria => answer.set_body_json(json!({ "success": true })),
        }
    }

    async fn app(self, server: &MockServer) -> TestApp {
        let app = TestApp::builder()
            .env("WISE_API_URL", server.uri())
            .env("MERIA_BASE_URL", server.uri())
            .with_admin()
            .spawn()
            .await;
        app.state.sync.simplefin.route_bridge_to(&server.uri());
        app
    }
}

#[tokio::test]
async fn a_token_accepted_after_its_connection_was_removed_does_not_bring_it_back() {
    for token in Token::ALL {
        for with_its_last_account in [true, false] {
            let case = format!("{token:?} (account: {with_its_last_account})");
            let server = MockServer::start().await;
            token.answer(&server, token.first_answer()).await;
            let app = token.app(&server).await;
            let (client, member_id) = admin(&app).await;
            let connected = token.connect(&client).send().await;
            assert!(
                connected.status.is_success(),
                "{case}: {}",
                connected.text()
            );
            let external_id = token.external_id();
            let exists = "SELECT count(*) FROM account";
            if count(&app, exists).await == 0 {
                let name = "Compte";
                seed_account(
                    &app,
                    member_id,
                    external_id,
                    name,
                    "CHECKING",
                    "Bank",
                    false,
                )
                .await;
            }
            let removal = if with_its_last_account {
                format!("/api/accounts/{}", account_id(&app, external_id).await)
            } else {
                token.url(&app, false).await
            };

            server.reset().await;
            let (slow, asked) = Slow::answering(token.first_answer());
            token.answer(&server, slow).await;
            let removing = async {
                tokio::time::timeout(DEADLINE, asked.notified())
                    .await
                    .expect("the provider is asked");
                client.delete(&removal).send().await
            };
            let (connected, removed) = tokio::join!(token.connect(&client).send(), removing);

            assert_eq!(removed.status, 204, "{case}: {}", removed.text());
            assert_eq!(connected.status, 422, "{case}: {}", connected.text());
            let detail = connected.json()["detail"].to_string();
            assert!(
                detail.contains("removed during the sign-in"),
                "{case}: {detail}"
            );
            let left = format!("SELECT count(*) FROM {}", token.table());
            assert_eq!(count(&app, &left).await, 0, "{case}");

            // Connecting again after the removal is a new choice.
            if !matches!(token, Token::Meria) {
                server.reset().await;
                token.answer(&server, token.first_answer()).await;
                let again = token.connect(&client).send().await;
                assert!(again.status.is_success(), "{case}: {}", again.text());
                assert_eq!(count(&app, &left).await, 1, "{case}");
            }
        }
    }
}

/// The counterpart of `deleting_the_last_account_waits_for_a_sync_that_is_writing_it`: a sync that
/// wrote an account before it locked its connection would deadlock with the deletion here.
#[tokio::test]
async fn a_token_sync_waits_for_the_removal_of_its_connection_and_writes_nothing() {
    for token in Token::ALL {
        let server = MockServer::start().await;
        token.answer(&server, token.first_answer()).await;
        let app = token.app(&server).await;
        let (client, member_id) = admin(&app).await;
        let connected = token.connect(&client).send().await;
        assert!(
            connected.status.is_success(),
            "{token:?}: {}",
            connected.text()
        );
        if count(&app, "SELECT count(*) FROM account").await == 0 {
            let (id, name) = (token.external_id(), "Compte");
            seed_account(&app, member_id, id, name, "CHECKING", "Bank", false).await;
        }
        let account = account_id(&app, token.external_id()).await;
        let sync = token.url(&app, true).await;

        let mut removal = app.state.db.begin().await.unwrap();
        let table = token.table();
        picsou::db::query(&format!("SELECT id FROM {table} FOR UPDATE"))
            .fetch_one(&mut removal)
            .await
            .unwrap();
        let removing = async {
            if app.state.db.is_sqlite() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            } else {
                tokio::time::timeout(DEADLINE, blocks_another(&mut removal))
                    .await
                    .expect("the sync waits for the removal");
            }
            picsou::db::query("UPDATE account SET current_balance = 7 WHERE id = $1")
                .bind(account)
                .execute(&mut removal)
                .await
                .unwrap_or_else(|e| panic!("{token:?}: {e}"));
            picsou::db::query(&format!("DELETE FROM {table}"))
                .execute(&mut removal)
                .await
                .unwrap();
            removal.commit().await.unwrap();
        };
        let (synced, ()) = tokio::join!(client.post(&sync).send(), removing);

        assert_eq!(synced.status, 422, "{token:?}: {}", synced.text());
        let detail = synced.json()["detail"].to_string();
        assert!(
            detail.contains("removed during the sync"),
            "{token:?}: {detail}"
        );
        let written = "SELECT count(*) FROM account WHERE current_balance <> 7";
        assert_eq!(count(&app, written).await, 0, "{token:?}");
    }
}

/// Returns once another transaction waits for a lock this one holds.
async fn blocks_another(tx: &mut picsou::db::DbTx<'_>) {
    loop {
        // Each poll must see the backends as they are now.
        picsou::db::query("SELECT pg_stat_clear_snapshot()")
            .execute(&mut *tx)
            .await
            .unwrap();
        let blocked: bool = picsou::db::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() \
             AND pg_backend_pid() = ANY(pg_blocking_pids(pid)))",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        if blocked {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
