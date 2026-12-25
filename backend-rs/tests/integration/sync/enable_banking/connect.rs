//! SyncServiceTest: initiation, the OAuth callback and its failure paths.

use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::enable_banking::requisitions::RequisitionStatus;
use picsou::sync::enable_banking::retry_failed_reporting;
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use super::support::{
    bank, detail, empty_catalog, no_transactions, requisition, session, status_of,
};

async fn body_of(b: &super::support::Bank, route: &str) -> Value {
    let requests = b.server.received_requests().await.unwrap();
    let request = requests
        .iter()
        .find(|r| r.url.path() == route)
        .expect("request sent");
    serde_json::from_slice(&request.body).unwrap()
}

#[tokio::test]
async fn initiate_stores_a_created_requisition_with_its_nonce_and_the_catalog_logo() {
    let b = bank().await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url": "https://bank.test/authorize?x=1", "authorization_id": "auth-123"
        })))
        .mount(&b.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .and(query_param("country", "FR"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": [
            {"name": "Swan", "country": "FR", "psu_types": ["personal"], "logo": "https://logo.test/wrong.png"},
            {"name": "Swan", "country": "FR", "psu_types": ["business"], "logo": "https://logo.test/swan.png"}
        ]})))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/initiate")
        .json(&json!({"institutionId": "Swan::FR::business", "institutionName": "Swan"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.json(),
        json!({"requisitionId": "auth-123", "authLink": "https://bank.test/authorize?x=1"})
    );
    let auth = body_of(&b, "/auth").await;
    assert_eq!(auth["aspsp"], json!({"name": "Swan", "country": "FR"}));
    assert_eq!(auth["psu_type"], "business");
    assert_eq!(auth["redirect_url"], "https://picsou.test/sync/callback");
    assert_eq!(auth["access"]["valid_until"], "2026-04-15T10:00:00Z");
    let nonce = auth["state"].as_str().unwrap().to_owned();
    assert_eq!(uuid::Uuid::parse_str(&nonce).unwrap().get_version_num(), 4);

    let (id, member, logo, status, stored): (i64, i64, Option<String>, String, Option<String>) =
        picsou::db::query_as(
            "SELECT id, member_id, logo_url, status::text, oauth_state FROM requisition WHERE requisition_id = 'auth-123'",
        )
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert!(id > 0);
    assert_eq!(member, b.member_id);
    assert_eq!(
        logo.as_deref(),
        Some("https://logo.test/swan.png"),
        "exact id match wins"
    );
    assert_eq!(status, "CREATED");
    assert_eq!(stored.as_deref(), Some(nonce.as_str()));
}

// Since 2023 most EU banks grant a 180-day consent; asking 90 sent users back to their bank twice
// as often as needed.
#[tokio::test]
async fn initiate_asks_the_consent_length_the_bank_grants() {
    let b = bank().await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url": "https://bank.test/authorize?x=1", "authorization_id": "auth-180"
        })))
        .mount(&b.server)
        .await;
    // A broad search for Credit also matches the first 30 banks. The selected
    // bank must still be found by its own name when fetching its consent limit.
    let mut banks: Vec<_> = (0..30)
        .map(|i| json!({"name": format!("Crédit {i}"), "country": "FR"}))
        .collect();
    banks.push(json!({
        "name": "Credit", "country": "FR", "psu_types": ["personal"],
        "maximum_consent_validity": 15_552_000
    }));
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": banks})))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/initiate")
        .json(&json!({"institutionId": "Credit::FR::personal", "institutionName": "Credit"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let auth = body_of(&b, "/auth").await;
    // 180 days after 2026-01-15T10:00:00Z, less the 10-minute margin.
    assert_eq!(auth["access"]["valid_until"], "2026-07-14T09:50:00Z");
}

#[tokio::test]
async fn a_client_supplied_psu_type_outside_the_enum_is_sent_as_personal() {
    let b = bank().await;
    empty_catalog(&b.server).await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"url": "https://bank.test/a", "authorization_id": "auth-1"})),
        )
        .mount(&b.server)
        .await;
    let ok = b
        .admin
        .post("/api/sync/initiate")
        .json(&json!({"institutionId": "BoursoBank", "institutionName": "BoursoBank::evil"}))
        .send()
        .await;
    assert_eq!(ok.status, StatusCode::OK);
    let auth = body_of(&b, "/auth").await;
    assert_eq!(
        auth["aspsp"],
        json!({"name": "BoursoBank", "country": "FR"})
    );
    assert_eq!(auth["psu_type"], "personal");
}

#[tokio::test]
async fn initiate_upstream_failure_is_422_and_stores_nothing() {
    let b = bank().await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .respond_with(ResponseTemplate::new(400).set_body_string("ASPSP_NOT_FOUND"))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/initiate")
        .json(&json!({"institutionId": "Nope::FR::personal", "institutionName": "Nope"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&response.json()),
        "Enable Banking auth failed: ASPSP_NOT_FOUND"
    );
    let count: i64 = picsou::db::query_scalar("SELECT count(*) FROM requisition")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

fn exchange(session_id: &str) -> Mock {
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"session_id": session_id})))
}

#[tokio::test]
async fn complete_links_the_accounts_imports_transactions_and_clears_the_nonce() {
    let b = bank().await;
    let groceries = super::super::rule(&b.app, b.member_id, "KEYWORD", "boulangerie").await;
    super::super::rule(&b.app, b.member_id, "COUNTERPARTY", "employeur sa").await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .and(body_partial_json(json!({"code": "code-1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"session_id": "sess-1"})))
        .mount(&b.server)
        .await;
    session(
        &b.server,
        "sess-1",
        "uid-1",
        "FR7630006000011234567890189",
        "1234.50",
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/accounts/uid-1/transactions"))
        .and(query_param("date_from", "2025-10-17"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"transactions": [
            {"entry_reference": "E1", "transaction_amount": {"amount": "-12.34", "currency": "EUR"},
             "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-10",
             "creditor": {"name": "Bakery"}, "remittance_information": ["CARTE", " BOULANGERIE "]},
            {"transaction_amount": {"amount": "5.00", "currency": "EUR"}, "credit_debit_indicator": "DBIT",
             "status": "PDNG", "booking_date": "2026-01-14"},
            {"entry_reference": "E2", "transaction_amount": {"amount": 100, "currency": "EUR"},
             "credit_debit_indicator": "CRDT", "status": "BOOK", "value_date": "2026-01-11",
             "debtor": {"name": "Employeur SA"}}
        ]})))
        .mount(&b.server)
        .await;
    empty_catalog(&b.server).await;

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let accounts = response.json();
    assert_eq!(accounts.as_array().unwrap().len(), 1);
    let account = &accounts[0];
    assert_eq!(account["name"], "Compte courant");
    assert_eq!(account["type"], "CHECKING");
    assert_eq!(account["provider"], "Banque");
    assert_eq!(
        account["currentBalance"].to_string(),
        "1234.50",
        "the CLBD balance, scale kept"
    );
    assert_eq!(account["isManual"], false);
    assert_eq!(account["color"], "#6366f1");
    assert_eq!(account["listCollapsed"], false);
    assert!(
        account.get("iban").is_none(),
        "the IBAN never leaves the server"
    );

    let (status, nonce, session_id) = status_of(&b.app, id).await;
    assert_eq!(
        (status.as_str(), nonce, session_id.as_str()),
        ("LINKED", None, "sess-1")
    );
    let rows: Vec<(Option<String>, String, rust_decimal::Decimal)> = picsou::db::query_as(
        "SELECT external_id, description, amount FROM transaction ORDER BY date",
    )
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2, "the pending entry is skipped");
    assert_eq!(rows[0].1, "CARTE BOULANGERIE");
    let purchase: (Option<String>, Option<i64>) = picsou::db::query_as(
        "SELECT counterparty, category_id FROM transaction WHERE description = 'CARTE BOULANGERIE'",
    )
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(purchase, (Some("Bakery".into()), Some(groceries)));
    assert_eq!(rows[0].2, "-12.34".parse().unwrap());
    assert_eq!(rows[1].1, "Employeur SA");
    let payee: (Option<String>, Option<i64>) = picsou::db::query_as(
        "SELECT counterparty, category_id FROM transaction WHERE description = 'Employeur SA'",
    )
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(payee, (Some("Employeur SA".into()), Some(groceries)));
    let (iban, req_link): (Option<String>, Option<i64>) =
        picsou::db::query_as("SELECT iban, requisition_id FROM account")
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(iban.as_deref(), Some("FR7630006000011234567890189"));
    assert_eq!(req_link, Some(id));
    let snapshot: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot WHERE date = '2026-01-15'")
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(snapshot, "1234.50".parse().unwrap());

    // The nonce is single-use: replaying it falls back to legacy rows, of which there are none.
    let replay = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(replay.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&replay.json()),
        "Unknown or expired bank connection. Please initiate a new connection."
    );
}

#[tokio::test]
async fn an_unknown_state_falls_back_only_to_a_legacy_row_without_nonce() {
    let b = bank().await;
    let modern = requisition(
        &b.app,
        b.member_id,
        "auth-new",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-x"),
    )
    .await;
    let legacy = requisition(
        &b.app,
        b.member_id,
        "auth-old",
        "Legacy::FR",
        RequisitionStatus::Created,
        None,
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(ResponseTemplate::new(400).set_body_string("{\"error\":\"INVALID_CODE\"}"))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "forged"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&response.json()),
        "Enable Banking code exchange failed: {\"error\":\"INVALID_CODE\"}"
    );
    assert_eq!(
        status_of(&b.app, legacy).await.0,
        "FAILED",
        "the legacy row took the callback"
    );
    let (status, nonce, _) = status_of(&b.app, modern).await;
    assert_eq!(
        (status.as_str(), nonce.as_deref()),
        ("CREATED", Some("nonce-x"))
    );
}

#[tokio::test]
async fn an_exchange_failure_keeps_the_nonce_so_the_callback_can_be_replayed() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, nonce, session_id) = status_of(&b.app, id).await;
    assert_eq!(status, "FAILED");
    assert_eq!(nonce.as_deref(), Some("nonce-1"));
    assert_eq!(session_id, "auth-1");
}

#[tokio::test]
async fn a_fetch_failure_after_the_exchange_keeps_the_session_checkpoint() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    exchange("sess-1").mount(&b.server).await;
    Mock::given(method("GET"))
        .and(path("/sessions/sess-1"))
        .respond_with(ResponseTemplate::new(429).set_body_string("ASPSP_RATE_LIMIT_EXCEEDED"))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&response.json()),
        "Failed to fetch session: ASPSP_RATE_LIMIT_EXCEEDED"
    );
    let (status, nonce, session_id) = status_of(&b.app, id).await;
    assert_eq!(
        (status.as_str(), nonce, session_id.as_str()),
        ("FAILED", None, "sess-1")
    );
}

#[tokio::test]
async fn a_pending_empty_session_is_kept_retryable() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    exchange("sess-1").mount(&b.server).await;
    Mock::given(method("GET"))
        .and(path("/sessions/sess-1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"status": "PENDING", "accounts": []})),
        )
        .expect(3)
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json(), json!([]));
    let (status, _, session_id) = status_of(&b.app, id).await;
    assert_eq!((status.as_str(), session_id.as_str()), ("FAILED", "sess-1"));
    let error_code: Option<String> =
        picsou::db::query_scalar("SELECT error_code FROM requisition WHERE id = $1")
            .bind(id)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(error_code, None);
}

#[tokio::test]
async fn an_authorized_empty_session_marks_no_accounts_and_stops_background_retries() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    exchange("sess-1").mount(&b.server).await;
    Mock::given(method("GET"))
        .and(path("/sessions/sess-1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"status": "AUTHORIZED", "accounts": []})),
        )
        .expect(3)
        .mount(&b.server)
        .await;

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = response.json();
    assert_eq!(body["code"], "ENABLE_BANKING_NO_ACCOUNTS");
    assert!(
        detail(&body).contains("Enable Banking Control Panel"),
        "{body}"
    );

    let (status, nonce, session_id) = status_of(&b.app, id).await;
    assert_eq!(
        (status.as_str(), nonce, session_id.as_str()),
        ("FAILED", None, "sess-1")
    );
    let list = b.admin.get("/api/sync/status").send().await.json();
    assert_eq!(list[0]["status"], "FAILED");
    assert_eq!(list[0]["errorCode"], "ENABLE_BANKING_NO_ACCOUNTS");

    // Background retries skip this requisition: no further GET /sessions/sess-1 is sent.
    let retry = retry_failed_reporting(&b.app.state, b.member_id).await;
    assert_eq!(retry.status, SyncStatus::SkippedNotConnected);
    let session_calls = b
        .server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path() == "/sessions/sess-1")
        .count();
    assert_eq!(session_calls, 3);

    // Reconnecting clears the error code and starts a fresh OAuth flow.
    Mock::given(method("POST"))
        .and(path("/auth"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"url": "https://bank.test/reconnect", "authorization_id": "auth-2"}),
        ))
        .mount(&b.server)
        .await;
    let reconnect = b
        .admin
        .post(&format!("/api/sync/{id}/reconnect"))
        .send()
        .await;
    assert_eq!(reconnect.status, StatusCode::OK);
    let list_after = b.admin.get("/api/sync/status").send().await.json();
    assert_eq!(list_after[0]["status"], "CREATED");
    assert!(list_after[0].get("errorCode").is_none());
}

#[tokio::test]
async fn an_already_authorized_replay_refreshes_the_same_institution_only() {
    let b = bank().await;
    let other = requisition(
        &b.app,
        b.member_id,
        "sess-bnp",
        "BNP::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
    let same = requisition(
        &b.app,
        b.member_id,
        "sess-rev",
        "Revolut::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
    requisition(
        &b.app,
        b.member_id,
        "auth-rev",
        "Revolut::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-rev"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(
            ResponseTemplate::new(422).set_body_string("{\"error\":\"ALREADY_AUTHORIZED\"}"),
        )
        .mount(&b.server)
        .await;
    session(
        &b.server,
        "sess-rev",
        "uid-rev",
        "LT000000000000000001",
        "50.00",
    )
    .await;
    no_transactions(&b.server).await;
    empty_catalog(&b.server).await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-rev"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()[0]["provider"], "Revolut");
    let requests = b.server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|r| r.url.path() != "/sessions/sess-bnp")
    );
    let synced: Option<chrono::DateTime<chrono::Utc>> =
        picsou::db::query_scalar("SELECT last_synced_at FROM requisition WHERE id = $1")
            .bind(same)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert!(synced.is_some());
    assert_eq!(status_of(&b.app, other).await.0, "LINKED");
}

#[tokio::test]
async fn the_callback_completes_for_the_member_the_nonce_was_issued_to() {
    let b = bank().await;
    let managed = b.app.create_managed_member("Enfant").await;
    let id = requisition(
        &b.app,
        managed,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-kid"),
    )
    .await;
    exchange("sess-1").mount(&b.server).await;
    session(
        &b.server,
        "sess-1",
        "uid-1",
        "FR7600000000000000000000001",
        "10.00",
    )
    .await;
    no_transactions(&b.server).await;
    empty_catalog(&b.server).await;
    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "c", "state": "nonce-kid"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let owner: i64 = picsou::db::query_scalar("SELECT member_id FROM account")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(owner, managed);
    assert_eq!(status_of(&b.app, id).await.0, "LINKED");
}

#[tokio::test]
async fn complete_rejects_cross_member_and_independent_member_oauth_states() {
    let b = bank().await;
    let (_, partner_member) = b.app.create_member("partner", "partner-password-1").await;
    let partner = b.app.login("partner", "partner-password-1").await;

    let partner_req = requisition(
        &b.app,
        partner_member,
        "auth-partner",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-partner"),
    )
    .await;
    let admin_req = requisition(
        &b.app,
        b.member_id,
        "auth-admin",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-admin"),
    )
    .await;

    // Must never reach /sessions when the caller is not authorized for the state's owner.
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&b.server)
        .await;

    // 1. Admin tricked into submitting an independent member's state nonce must be rejected.
    let hijack = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "victim-code", "state": "nonce-partner"}))
        .send()
        .await;
    assert_eq!(hijack.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&hijack.json()),
        "Unknown or expired bank connection. Please initiate a new connection."
    );
    assert_eq!(status_of(&b.app, partner_req).await.0, "CREATED");

    // 2. Non-admin member submitting the admin's state nonce must also be rejected.
    let stolen = partner
        .post("/api/sync/complete")
        .json(&json!({"code": "admin-code", "state": "nonce-admin"}))
        .send()
        .await;
    assert_eq!(stolen.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        detail(&stolen.json()),
        "Unknown or expired bank connection. Please initiate a new connection."
    );
    assert_eq!(status_of(&b.app, admin_req).await.0, "CREATED");

    // 3. Admin with ?memberId=<managed> selected can still complete their own requisition.
    let b_own = bank().await;
    let managed2 = b_own.app.create_managed_member("Kid").await;
    let own_req = requisition(
        &b_own.app,
        b_own.member_id,
        "auth-own",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-own"),
    )
    .await;
    exchange("sess-own").mount(&b_own.server).await;
    session(
        &b_own.server,
        "sess-own",
        "uid-own",
        "FR7600000000000000000000002",
        "25.00",
    )
    .await;
    no_transactions(&b_own.server).await;
    empty_catalog(&b_own.server).await;
    let own_resp = b_own
        .admin
        .post(&format!("/api/sync/complete?memberId={managed2}"))
        .json(&json!({"code": "own-code", "state": "nonce-own"}))
        .send()
        .await;
    assert_eq!(own_resp.status, StatusCode::OK, "{}", own_resp.text());
    assert_eq!(status_of(&b_own.app, own_req).await.0, "LINKED");
}

/// The account's session and a three-movement 90-day ledger ending on 2026-01-12, for a balance
/// of 1234.50 (the frozen clock reads 2026-01-15).
async fn mount_ninety_day_ledger(b: &super::support::Bank, session_id: &str) {
    session(
        &b.server,
        session_id,
        "uid-1",
        "FR7630006000011234567890189",
        "1234.50",
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/accounts/uid-1/transactions"))
        .and(query_param("date_from", "2025-10-17"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"transactions": [
            {"entry_reference": "E1", "transaction_amount": {"amount": "-12.34", "currency": "EUR"},
             "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-10",
             "remittance_information": ["CARTE BOULANGERIE"]},
            {"entry_reference": "E2", "transaction_amount": {"amount": 100, "currency": "EUR"},
             "credit_debit_indicator": "CRDT", "status": "BOOK", "value_date": "2026-01-11",
             "debtor": {"name": "Employeur SA"}},
            {"entry_reference": "E3", "transaction_amount": {"amount": "-50.00", "currency": "EUR"},
             "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-12",
             "remittance_information": ["LOYER"]}
        ]})))
        .mount(&b.server)
        .await;
    empty_catalog(&b.server).await;
}

/// The 90-day window is walked back from today's balance: within the window the walk is exact
/// (each day = anchor minus everything booked after it), so a first connection reconstructs the
/// same history the scheduled cycle sweep would.
async fn assert_ninety_day_history(b: &super::support::Bank) {
    let tx_count: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM \"transaction\"")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(tx_count, 3, "transactions are still imported for Budget");
    let snapshots: Vec<(String, rust_decimal::Decimal, rust_decimal::Decimal)> =
        picsou::db::query_as(
            "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
        )
        .fetch_all(&b.app.state.db)
        .await
        .unwrap();
    let d = |s: &str| s.parse::<rust_decimal::Decimal>().unwrap();
    assert_eq!(
        snapshots,
        vec![
            ("2026-01-10".to_string(), d("1184.50"), d("1184.50")),
            ("2026-01-11".to_string(), d("1284.50"), d("1284.50")),
            ("2026-01-12".to_string(), d("1234.50"), d("1234.50")),
            ("2026-01-15".to_string(), d("1234.50"), d("1234.50")),
        ],
        "the 90-day window is back-propagated from today's anchor, frozen clock"
    );
}

#[tokio::test]
async fn complete_reconstructs_history_from_the_90_day_window() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .and(body_partial_json(json!({"code": "code-1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"session_id": "sess-1"})))
        .mount(&b.server)
        .await;
    mount_ninety_day_ledger(&b, "sess-1").await;

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(status_of(&b.app, id).await.0, "LINKED");

    assert_ninety_day_history(&b).await;
}

#[tokio::test]
async fn a_replayed_callback_reconstructs_history_like_the_first_one() {
    let b = bank().await;
    requisition(
        &b.app,
        b.member_id,
        "sess-1",
        "Banque::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
    requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .respond_with(
            ResponseTemplate::new(422).set_body_string("{\"error\":\"ALREADY_AUTHORIZED\"}"),
        )
        .mount(&b.server)
        .await;
    mount_ninety_day_ledger(&b, "sess-1").await;

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());

    assert_ninety_day_history(&b).await;
}

#[tokio::test]
async fn a_manual_retry_reconstructs_history_like_the_first_connection() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "sess-1",
        "Banque::FR::personal",
        RequisitionStatus::Failed,
        None,
    )
    .await;
    mount_ninety_day_ledger(&b, "sess-1").await;

    let retried = b.admin.post(&format!("/api/sync/{id}/retry")).send().await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.text());
    assert_eq!(status_of(&b.app, id).await.0, "LINKED");

    assert_ninety_day_history(&b).await;
}

/// Mocks a session whose only balance is an XPCD (expected) one: no booked CLBD/ITBD at all.
async fn xpcd_only_session(
    b: &super::support::Bank,
    session_id: &str,
    uid: &str,
    iban: &str,
    amount: &str,
) {
    Mock::given(method("GET"))
        .and(path(format!("/sessions/{session_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "session_id": session_id, "status": "AUTHORIZED", "accounts": [uid], "aspsp": {"name": "Banque Test"}
        })))
        .mount(&b.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{uid}/details")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "account_id": {"iban": iban}, "details": "Compte courant", "currency": "EUR"
        })))
        .mount(&b.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{uid}/balances")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "balances": [
                {"name": "Compte courant", "balance_amount": {"amount": amount, "currency": "EUR"}, "balance_type": "XPCD"}
            ]
        })))
        .mount(&b.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{uid}/transactions")))
        .and(query_param("date_from", "2025-10-17"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"transactions": [
            {"entry_reference": "E1", "transaction_amount": {"amount": "-12.34", "currency": "EUR"},
             "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-10",
             "remittance_information": ["CARTE BOULANGERIE"]}
        ]})))
        .mount(&b.server)
        .await;
}

#[tokio::test]
async fn an_available_only_balance_is_stored_but_never_anchors_the_reconstruction() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .and(body_partial_json(json!({"code": "code-1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"session_id": "sess-1"})))
        .mount(&b.server)
        .await;
    xpcd_only_session(
        &b,
        "sess-1",
        "uid-1",
        "FR7630006000011234567890189",
        "1234.50",
    )
    .await;
    empty_catalog(&b.server).await;

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(status_of(&b.app, id).await.0, "LINKED");

    // The account's own balance still follows the selected balance type, as before (#1447).
    let balance: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE member_id = $1")
            .bind(b.member_id)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(balance, "1234.50".parse().unwrap());

    // But an XPCD balance counts pending operations, so no snapshot — hence no reconstruction
    // anchor — is written from it: every reconstructed day would be permanently off.
    let snapshots: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(snapshots, 0, "an available-only balance writes no anchor");
    let tx_count: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM \"transaction\"")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(tx_count, 1, "the booked rows are still imported for Budget");
}

#[tokio::test]
async fn a_failing_history_sweep_never_fails_the_connection() {
    let b = bank().await;
    let id = requisition(
        &b.app,
        b.member_id,
        "auth-1",
        "Banque::FR::personal",
        RequisitionStatus::Created,
        Some("nonce-1"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sessions"))
        .and(body_partial_json(json!({"code": "code-1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"session_id": "sess-1"})))
        .mount(&b.server)
        .await;
    mount_ninety_day_ledger(&b, "sess-1").await;

    // Break the member row lock the sweep takes; the connection path itself never reads
    // family_member.created_at (auth selects display_name/avatar_color/is_managed only).
    picsou::db::query("ALTER TABLE family_member RENAME COLUMN created_at TO created_at_gone")
        .execute(&b.app.state.db)
        .await
        .unwrap();
    assert!(
        picsou::ledger::reconstruct::reconstruct_member_accounts(&b.app.state, b.member_id)
            .await
            .is_err(),
        "the sweep itself can fail"
    );

    let response = b
        .admin
        .post("/api/sync/complete")
        .json(&json!({"code": "code-1", "state": "nonce-1"}))
        .send()
        .await;
    assert_eq!(
        response.status,
        StatusCode::OK,
        "a failed history sweep is logged and never fails the connection: {}",
        response.text()
    );
    assert_eq!(status_of(&b.app, id).await.0, "LINKED");

    let tx_count: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM \"transaction\"")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(tx_count, 3, "the booked rows are still imported");
    // Only the sync-written anchor exists: the sweep failed, so no history was reconstructed.
    let snapshots: Vec<(String, rust_decimal::Decimal)> =
        picsou::db::query_as("SELECT date::text, balance FROM balance_snapshot ORDER BY date")
            .fetch_all(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        snapshots,
        vec![("2026-01-15".to_string(), "1234.50".parse().unwrap())]
    );
}
