//! The shared sidecar layer: the shared key on every request, the key challenge, the detail
//! contract and the session table, exercised through the Bourse Direct endpoints.

use picsou::ledger::sidecar::{SidecarBank, SidecarErrorCode};
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{admin, app_with_sidecar};

const URL: &str = "BOURSE_DIRECT_AUTH_URL";

async fn initiate(
    sidecar: &MockServer,
    app: &picsou::testing::TestApp,
) -> picsou::testing::Response {
    let _ = sidecar;
    let (client, _) = admin(app).await;
    client
        .post("/api/bourse-direct/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await
}

async fn answering(status: u16, body: serde_json::Value) -> MockServer {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&sidecar)
        .await;
    sidecar
}

#[tokio::test]
async fn every_request_carries_the_trimmed_shared_key() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(header("X-Picsou-Sidecar-Key", "the-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "processId": "p", "mfaRequired": true })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("APP_SIDECAR_API_KEY", "  the-key ")
        .spawn()
        .await;

    assert_eq!(initiate(&sidecar, &app).await.status, 200);
}

#[tokio::test]
async fn sidecar_calls_stop_at_redirects() {
    // A 3xx reply cannot establish that the bank rejected credentials or a session.
    for (status, same_origin, detail) in [
        (302, false, Some("INVALID_CREDENTIALS")),
        (307, false, Some("SESSION_EXPIRED")),
        (307, true, None),
    ] {
        let sidecar = MockServer::start().await;
        let other = MockServer::start().await;
        let target = if same_origin { &sidecar } else { &other };
        let mut reply = ResponseTemplate::new(status)
            .insert_header("Location", format!("{}/next", target.uri()));
        if let Some(detail) = detail {
            reply = reply.set_body_json(json!({ "detail": detail }));
        }
        Mock::given(method("POST"))
            .and(path("/initiate"))
            .and(header("X-Picsou-Sidecar-Key", "the-key"))
            .respond_with(reply)
            .expect(1)
            .mount(&sidecar)
            .await;
        let app = picsou::testing::TestApp::builder()
            .with_admin()
            .env(URL, sidecar.uri())
            .env("APP_SIDECAR_API_KEY", "the-key")
            .spawn()
            .await;

        let response = initiate(&sidecar, &app).await;
        assert!(other.received_requests().await.unwrap().is_empty());
        assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
        assert_eq!(response.status, 422);
        assert_eq!(response.json()["code"], "UPSTREAM_UNAVAILABLE");
    }
}

#[tokio::test]
async fn no_key_header_is_sent_when_none_is_configured() {
    let sidecar = answering(200, json!({ "processId": "p", "mfaRequired": true })).await;
    let app = app_with_sidecar(URL, &sidecar).await;

    initiate(&sidecar, &app).await;

    let requests = sidecar.received_requests().await.unwrap();
    assert!(requests[0].headers.get("X-Picsou-Sidecar-Key").is_none());
}

#[tokio::test]
async fn the_sidecars_key_challenge_is_a_deployment_fault_not_a_bad_password() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .respond_with(
            ResponseTemplate::new(401).insert_header("WWW-Authenticate", "Picsou-Sidecar-Key"),
        )
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;

    let response = initiate(&sidecar, &app).await;

    assert_eq!(response.status, 422);
    let body = response.json();
    assert_eq!(body["code"], "SIDECAR_UNAUTHORIZED");
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("APP_SIDECAR_API_KEY")
    );
}

#[tokio::test]
async fn a_declared_detail_keeps_its_code_and_the_banks_wording() {
    let sidecar = answering(400, json!({ "detail": "INVALID_CREDENTIALS" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;

    let body = initiate(&sidecar, &app).await.json();

    assert_eq!(body["code"], "INVALID_CREDENTIALS");
    assert_eq!(
        body["detail"],
        SidecarBank::BourseDirect
            .message(SidecarErrorCode::InvalidCredentials)
            .unwrap()
    );
}

#[tokio::test]
async fn a_code_the_bank_never_declared_falls_through_to_the_status() {
    let sidecar = answering(503, json!({ "detail": "CAPTCHA_BLOCKED" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;

    let body = initiate(&sidecar, &app).await.json();

    assert_eq!(body["code"], "UPSTREAM_UNAVAILABLE");
    assert_eq!(
        body["detail"],
        SidecarBank::BourseDirect
            .message(SidecarErrorCode::UpstreamUnavailable)
            .unwrap()
    );
}

#[tokio::test]
async fn an_undeclared_code_on_a_client_error_reports_the_callers_message() {
    let sidecar = answering(400, json!({ "detail": "NOT_A_CODE" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;

    let body = initiate(&sidecar, &app).await.json();

    assert_eq!(body["code"], "UPSTREAM_UNAVAILABLE");
    assert_eq!(
        body["detail"],
        "Could not initiate Bourse Direct authentication"
    );
}

#[tokio::test]
async fn a_410_maps_to_the_code_the_client_was_built_with() {
    let sidecar = answering(410, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;

    assert_eq!(
        initiate(&sidecar, &app).await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
}

#[tokio::test]
async fn an_unreachable_sidecar_is_unavailable() {
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, picsou::testing::UNREACHABLE)
        .spawn()
        .await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/bourse-direct/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await;

    assert_eq!(response.status, 422);
    assert_eq!(response.json()["code"], "UPSTREAM_UNAVAILABLE");
}

#[tokio::test]
async fn a_body_larger_than_springs_default_buffer_is_decoded() {
    let sidecar = answering(
        200,
        json!({ "processId": "p", "mfaRequired": true, "mfaType": "x".repeat(400 * 1024) }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;

    let response = initiate(&sidecar, &app).await;

    assert_eq!(response.status, 200);
}

#[tokio::test]
async fn a_cleartext_sidecar_url_across_a_network_refuses_to_start() {
    let config = picsou::config::Config::load(&picsou::config::Env::from_map([
        ("JWT_SECRET", picsou::testing::JWT_SECRET),
        ("CRYPTO_ENCRYPTION_KEY", picsou::testing::CRYPTO_KEY),
        ("BOURSE_DIRECT_AUTH_URL", "http://sidecar.example.com:8001"),
    ]))
    .expect("config");
    let db = picsou::db::Db::from(picsou::db::sqlite::SqliteDb::open_in_memory().unwrap());

    let error = picsou::connectors::Connectors::new(&config, db)
        .err()
        .expect("refused");

    assert!(
        error
            .to_string()
            .contains("Bourse Direct sidecar URL is unusable"),
        "{error}"
    );
}

#[test]
fn all_17_connector_controllers_are_fully_covered() {
    use std::collections::BTreeSet;

    const CONTROLLERS: &[&str] = &[
        "AmexController",
        "AmundiController",
        "BanquePopulaireController",
        "BnpController",
        "BourseDirectController",
        "BoursoController",
        "CaisseEpargneController",
        "CicController",
        "CmesController",
        "CorumController",
        "DegiroController",
        "FortuneoController",
        "LbpController",
        "NatixisController",
        "RevolutController",
        "SofidyController",
        "TradeRepublicController",
    ];
    let var = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let normalize = |p: &str| var.replace_all(p, "{}").into_owned();

    let tsv = include_str!("../../../scripts/java_endpoints.tsv");
    let expected: BTreeSet<(String, String)> = tsv
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let mut cols = l.split('\t');
            let method = cols.next()?;
            let path = cols.next()?;
            let controller = cols.next()?;
            CONTROLLERS
                .contains(&controller)
                .then(|| (method.to_owned(), normalize(path)))
        })
        .collect();
    assert_eq!(expected.len(), 91);

    let routes = picsou::routes::all();
    let served: BTreeSet<(String, String)> = routes
        .list()
        .iter()
        .map(|(m, p)| (m.to_string(), normalize(p)))
        .collect();

    let missing: Vec<_> = expected.difference(&served).collect();
    assert!(missing.is_empty(), "T6 endpoints not served: {missing:?}");
}

#[tokio::test]
async fn startup_recovery_fails_the_in_flight_sync_of_every_bank() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, member_id) = admin(&app).await;
    let yesterday = app.state.clock.now() - chrono::Duration::days(1);
    // La Banque Postale keeps its sessions in a table of its own.
    let banks = SidecarBank::ALL
        .iter()
        .filter(|bank| !matches!(bank, SidecarBank::Lbp));
    for bank in banks {
        let region =
            matches!(bank, SidecarBank::BanquePopulaire).then_some("ALSACE_LORRAINE_CHAMPAGNE");
        picsou::db::query(
            "INSERT INTO sidecar_session (bank, member_id, session_state, region, last_validated_at, \
             is_active, sync_status, updated_at) VALUES ($1, $2, 'state', $3, $4, true, 'RUNNING', $4)",
        )
        .bind(bank.as_str())
        .bind(member_id)
        .bind(region)
        .bind(yesterday)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    picsou::connectors::recover_interrupted_syncs(&app.state)
        .await
        .unwrap();

    let stuck: Vec<String> = picsou::db::query_scalar(
        "SELECT bank FROM sidecar_session WHERE sync_status IN ('QUEUED', 'RUNNING') ORDER BY bank",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert!(
        stuck.is_empty(),
        "still in flight after a restart: {stuck:?}"
    );
}

#[tokio::test]
async fn scheduled_read_budget_is_per_bank_and_excludes_session_renewal() {
    use super::support::{settle, store_session};
    use picsou::ledger::sidecar::SidecarBank as Bank;

    // Each synthetic session names its bank. A single outage hits every bank on
    // the same tick, so replaying the whole member sync would exceed these budgets.
    let cases = [
        (Bank::Amex, "AMEX_AUTH_URL", "/accounts", 2),
        (Bank::Amundi, "AMUNDI_AUTH_URL", "/positions", 2),
        (Bank::BourseDirect, "BOURSE_DIRECT_AUTH_URL", "/accounts", 2),
        (Bank::Bourso, "BOURSO_AUTH_URL", "/accounts", 2),
        (Bank::Cic, "CIC_AUTH_URL", "/accounts/listing", 2),
        (Bank::Cmes, "CMES_AUTH_URL", "/positions", 2),
        (Bank::Corum, "CORUM_AUTH_URL", "/portfolio", 2),
        (Bank::Fortuneo, "FORTUNEO_AUTH_URL", "/accounts", 2),
        (Bank::Sofidy, "SOFIDY_AUTH_URL", "/positions", 2),
        (Bank::Bnp, "BNP_AUTH_URL", "/accounts", 1),
        (Bank::SocieteGenerale, "SG_AUTH_URL", "/accounts", 1),
        (Bank::Bricks, "BRICKS_AUTH_URL", "/portfolio", 1),
        (Bank::GroupamaEs, "GROUPAMA_ES_AUTH_URL", "/positions", 1),
        (Bank::Natixis, "NATIXIS_AUTH_URL", "/positions", 1),
        (
            Bank::PremiereBrique,
            "PREMIERE_BRIQUE_AUTH_URL",
            "/portfolio",
            1,
        ),
        (Bank::TradeRepublic, "TR_AUTH_URL", "/session", 1),
    ];
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(504)
                .insert_header("X-Picsou-Upstream-Transient", "1")
                .set_body_json(json!({"detail":"UPSTREAM_UNAVAILABLE"})),
        )
        .mount(&sidecar)
        .await;
    let mut builder = picsou::testing::TestApp::builder().with_admin();
    for (_, url, _, _) in cases {
        builder = builder.env(url, sidecar.uri());
    }
    let app = builder.spawn().await;
    let (client, owner) = admin(&app).await;
    for (bank, _, _, _) in cases {
        store_session(&app, bank, owner, bank.source()).await;
    }

    picsou::sync::member_sync::resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    let calls = sidecar.received_requests().await.unwrap();
    for (bank, _, route, attempts) in cases {
        let calls_for_bank = calls
            .iter()
            .filter(|r| {
                r.url.path() == route
                    && r.body_json::<serde_json::Value>().unwrap()["sessionState"] == bank.source()
            })
            .count();
        assert_eq!(calls_for_bank, attempts, "{bank:?}");
        let route = match bank {
            Bank::TradeRepublic => "tr",
            _ => bank.source(),
        };
        let after = client
            .get(&format!("/api/{route}/status"))
            .send()
            .await
            .json();
        assert_eq!(after["syncStatus"], "FAILED", "{bank:?}");
        assert_eq!(after["isActive"], true, "{bank:?}");
    }
    assert_eq!(calls.len(), cases.iter().map(|case| case.3).sum::<usize>());
}

#[tokio::test]
async fn every_status_preserves_the_last_successful_sync_during_recovery() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let (other, _) = super::support::member(&app, "another").await;
    let previous = app.state.clock.now() - chrono::Duration::days(1);
    let encrypted = app.state.crypto.encrypt("fixture").unwrap();
    // Interrupted imports touch both session tables, including the connectors
    // with bespoke status DTOs. None may use the recovery time as a success.
    for &bank in SidecarBank::ALL {
        if bank == SidecarBank::Lbp {
            picsou::db::query(
                "INSERT INTO lbp_session (member_id, session_state, is_active, sync_status, last_successful_sync_at) \
                 VALUES ($1, $2, true, 'RUNNING', $3)",
            )
            .bind(owner)
            .bind(&encrypted)
            .bind(previous)
            .execute(&app.state.db)
            .await
            .unwrap();
        } else {
            let region =
                (bank == SidecarBank::BanquePopulaire).then_some("ALSACE_LORRAINE_CHAMPAGNE");
            picsou::db::query(
                "INSERT INTO sidecar_session (bank, member_id, session_state, region, last_successful_sync_at, \
                 is_active, sync_status, updated_at) VALUES ($1, $2, $3, $4, $5, true, 'RUNNING', $5)",
            )
            .bind(bank.as_str())
            .bind(owner)
            .bind(&encrypted)
            .bind(region)
            .bind(previous)
            .execute(&app.state.db)
            .await
            .unwrap();
        }
    }
    picsou::connectors::recover_interrupted_syncs(&app.state)
        .await
        .unwrap();
    for &bank in SidecarBank::ALL {
        let route = if bank == SidecarBank::TradeRepublic {
            "tr"
        } else {
            bank.source()
        };
        let path = format!("/api/{route}/status");
        let body = client.get(&path).send().await.json();
        assert_eq!(body["syncStatus"], "FAILED", "{bank:?}");
        assert_eq!(body["lastSuccessfulSyncAt"], json!(previous), "{bank:?}");
        assert_ne!(body["lastSyncCompletedAt"], json!(previous), "{bank:?}");
        assert!(
            other
                .get(&path)
                .send()
                .await
                .json()
                .get("lastSuccessfulSyncAt")
                .is_none(),
            "{bank:?}"
        );
    }
}

/// The post-commit history sweep of a complete-ledger bank (here Bourso, `bourso_`) must never
/// fail the sync, like `a_failing_history_sweep_never_fails_the_sync` for `member_sync` (#1447).
#[tokio::test]
async fn a_failing_history_sweep_never_fails_the_sidecar_sync() {
    use super::support::{answer, settle, store_session};
    use picsou::ledger::sidecar::SidecarBank;
    use rust_decimal::Decimal;

    const BOURSO_URL: &str = "BOURSO_AUTH_URL";
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!([{
            "externalId": "chk-1", "name": "Compte courant", "type": "CHECKING", "balanceEur": 100,
            "positions": [], "snapshotComplete": true, "iban": "FR7630006000011234567890189",
            "transactions": []
        }]),
    )
    .await;
    let app = app_with_sidecar(BOURSO_URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, SidecarBank::Bourso, member_id, "plain-state").await;

    // Break the ledger read the post-commit sweep performs; the import itself never touches the
    // transaction table when the account lists no rows.
    picsou::db::query("ALTER TABLE \"transaction\" RENAME COLUMN tx_type TO tx_type_gone")
        .execute(&app.state.db)
        .await
        .unwrap();

    let (logs, _capture) = super::amex_remote::capture_logs().await;
    let queued = client.post("/api/bourso/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(&app).await;
    let status: serde_json::Value = client.get("/api/bourso/status").send().await.json();
    assert_eq!(
        status["syncStatus"], "SUCCESS",
        "a failed history sweep is logged and never changes the sync result"
    );
    assert!(
        picsou::ledger::reconstruct::reconstruct_provider_accounts(
            &app.state, member_id, "bourso_"
        )
        .await
        .is_err(),
        "the sweep itself can fail"
    );

    // The queued job itself reached the post-commit sweep and logged its failure (not just the
    // independent call above), then carried on to `after_import`: dividend classification also
    // reads the renamed column, so its error log can only appear after the sweep warning.
    let text = logs.text();
    let sweep_at = text.find("post-commit history reconstruction failed");
    let after_import_at = text.find(&format!(
        "Dividend classification failed for member {member_id}"
    ));
    assert!(
        sweep_at.is_some_and(|at| text[at..].contains(&format!("member={member_id}"))),
        "the queued job encountered the sweep failure:\n{text}"
    );
    assert!(
        after_import_at.is_some_and(|at| sweep_at.is_some_and(|s| s < at)),
        "execution continued past the failed sweep into after_import:\n{text}"
    );

    let account_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE member_id = $1 AND external_account_id = 'bourso_chk-1'",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let snapshots: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![("2026-01-15".to_string(), "100".parse().unwrap())],
        "only the sync-written anchor exists: the sweep failed, so no history was reconstructed"
    );
}
