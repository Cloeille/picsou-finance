//! The BienPrêter connector over HTTP, the sidecar stubbed. Synthetic data only: the e-mail-code
//! login, the portfolio written as a loans account and a wallet, and the error paths.

use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::TestApp;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, count, d, fail, n, session_of, settle, store_session,
    sync_stored,
};

const URL: &str = "BIENPRETER_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Bienpreter;
const BASE: &str = "/api/bienpreter";
const LOANS: &str = "bienpreter_loans";
const WALLET: &str = "bienpreter_wallet";

fn loan(id: &str, name: &str, invested: &str, repaid: &str, value: &str) -> Value {
    json!({
        "loanId": id, "kind": "OPERATION", "name": name, "status": "En cours",
        "collectedOn": "2025-03-01", "maturityOn": "2027-03-01", "ratePercent": n("9.5"),
        "investedEur": n(invested), "capitalRepaidEur": n(repaid), "valueEur": n(value),
        "repaid": value == "0", "late": false
    })
}

#[allow(clippy::too_many_arguments)]
fn instalment(
    project: &str,
    number: u32,
    status: &str,
    paid: bool,
    due_on: &str,
    paid_on: Option<&str>,
    amount: &str,
    capital_owed: &str,
    interest: &str,
    capital: &str,
) -> Value {
    json!({
        "project": project, "kind": "OPERATION", "number": number, "status": status,
        "paid": paid, "dueOn": due_on, "paidOn": paid_on,
        "amountEur": n(amount), "capitalOwedBeforeEur": n(capital_owed),
        "interestEur": n(interest), "capitalEur": n(capital),
        "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
    })
}

fn operation(
    id: &str,
    kind: &str,
    label: &str,
    amount: &str,
    at: &str,
    project: Option<&str>,
    number: Option<u32>,
) -> Value {
    json!({
        "operationId": id, "kind": kind, "label": label, "project": project,
        "instalmentNumber": number, "method": null, "amountEur": n(amount),
        "status": "Réussi", "succeeded": true, "executedAt": at
    })
}

fn snapshot(
    loans: Vec<Value>,
    instalments: Vec<Value>,
    wallet: &str,
    operations: Vec<Value>,
    reconciled: bool,
    complete: bool,
) -> Value {
    let total: Decimal = loans
        .iter()
        .map(|l| d(l["valueEur"].to_string().trim_matches('"')))
        .sum();
    json!({
        "currency": "EUR", "loans": loans, "loansTotalEur": n(&total.to_string()),
        "instalments": instalments, "walletEur": n(wallet),
        "walletOperations": operations, "walletOperationsTotalEur": n(wallet),
        "walletReconciled": reconciled, "snapshotComplete": complete,
        "sessionState": "refreshed-state"
    })
}

fn portfolio() -> Value {
    snapshot(
        vec![
            loan("L1", "Projet Alpha", "1000", "200", "800"),
            loan("L2", "Projet Beta", "500", "0", "500"),
        ],
        vec![
            instalment(
                "Projet Alpha",
                1,
                "Payée",
                true,
                "2026-12-06",
                Some("2026-12-06"),
                "208.00",
                "1000",
                "8.00",
                "200.00",
            ),
            instalment(
                "Projet Alpha",
                2,
                "Programmée",
                false,
                "2027-01-06",
                None,
                "208.00",
                "800",
                "8.00",
                "200.00",
            ),
            instalment(
                "Projet Beta",
                1,
                "Programmée",
                false,
                "2027-01-06",
                None,
                "100.00",
                "500",
                "0.00",
                "500.00",
            ),
        ],
        "193.00",
        vec![
            operation(
                "top-up",
                "TOP_UP",
                "Dépôt",
                "1500.00",
                "2026-12-01T10:00:00+01:00",
                None,
                None,
            ),
            operation(
                "sub-alpha",
                "SUBSCRIPTION",
                "Souscription Projet Alpha",
                "-1000.00",
                "2026-12-02T10:00:00+01:00",
                Some("Projet Alpha"),
                None,
            ),
            operation(
                "sub-beta",
                "SUBSCRIPTION",
                "Souscription Projet Beta",
                "-500.00",
                "2026-12-03T10:00:00+01:00",
                Some("Projet Beta"),
                None,
            ),
            operation(
                "rep-alpha",
                "REPAYMENT",
                "Remboursement Projet Alpha",
                "208.00",
                "2026-12-06T08:00:00+01:00",
                Some("Projet Alpha"),
                Some(1),
            ),
            operation(
                "csg-alpha",
                "CSG_CRDS",
                "Prélèvements fiscaux",
                "-10.00",
                "2026-12-06T08:00:01+01:00",
                None,
                None,
            ),
            operation(
                "ir-alpha",
                "INCOME_TAX",
                "Prélèvements fiscaux",
                "-5.00",
                "2026-12-06T08:00:01+01:00",
                None,
                None,
            ),
        ],
        true,
        true,
    )
}

async fn account(app: &TestApp, external_id: &str) -> Option<(String, String, String, Decimal)> {
    picsou::db::query_as(
        "SELECT name, type::text, provider, current_balance FROM account \
         WHERE external_account_id = $1 AND deleted_at IS NULL",
    )
    .bind(external_id)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

async fn lines(app: &TestApp) -> Vec<(String, String, Decimal)> {
    picsou::db::query_as(
        "SELECT h.ticker, h.name, h.provider_value_eur FROM account_holding h \
         JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = $1 AND a.deleted_at IS NULL ORDER BY h.name",
    )
    .bind(LOANS)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn wallet_transactions(app: &TestApp) -> Vec<(String, Decimal)> {
    picsou::db::query_as(
        "SELECT t.description, t.amount FROM transaction t \
         JOIN account a ON a.id = t.account_id \
         WHERE a.external_account_id = $1 ORDER BY t.date, t.id",
    )
    .bind(WALLET)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn sync_now(app: &TestApp, client: &picsou::testing::Client) -> Value {
    let queued = client.post(&format!("{BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    client.get(&format!("{BASE}/status")).send().await.json()
}

#[tokio::test]
async fn a_code_sign_in_stores_the_session_and_imports_the_portfolio() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(
            json!({ "email": "member@example.test", "password": "secret" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL", "sessionState": null
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(json!({ "processId": "p-1", "code": "123456" })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "sessionState": "{\"cookies\":[\"signed-in\"]}" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(portfolio()))
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post(&format!("{BASE}/auth/initiate"))
        .json(&json!({ "email": "member@example.test", "password": "secret" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let initiated = initiated.json();
    assert_eq!(initiated["mfaRequired"], true);
    assert_eq!(initiated["mfaType"], "EMAIL");
    assert!(session_of(&app, BANK, member_id).await.is_none());

    let completed = client
        .post(&format!("{BASE}/auth/complete"))
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    assert_eq!(completed.json()["isActive"], true);
    settle(&app).await;

    let status: Value = client.get(&format!("{BASE}/status")).send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let loans_account = account(&app, LOANS).await.unwrap();
    assert_eq!(
        (
            loans_account.0.as_str(),
            loans_account.1.as_str(),
            loans_account.2.as_str(),
            loans_account.3
        ),
        (
            "BienPrêter (prêts)",
            "CROWDFUNDING",
            "BienPrêter",
            d("1300")
        )
    );
    let written = lines(&app).await;
    assert_eq!(
        written
            .iter()
            .map(|l| (l.1.as_str(), l.2))
            .collect::<Vec<_>>(),
        vec![("Projet Alpha", d("800")), ("Projet Beta", d("500"))]
    );
    assert!(written[0].0.starts_with("BIP-OPERATION-"), "{written:?}");

    let providers: Vec<String> =
        picsou::db::query_scalar("SELECT provider FROM crowdfunding_loan ORDER BY name")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(providers, vec!["BIENPRETER", "BIENPRETER"]);
    assert_eq!(
        count(&app, "SELECT COUNT(*) FROM crowdfunding_instalment").await,
        3
    );

    let wallet = account(&app, WALLET).await.unwrap();
    assert_eq!(
        (
            wallet.0.as_str(),
            wallet.1.as_str(),
            wallet.2.as_str(),
            wallet.3
        ),
        ("BienPrêter", "CHECKING", "BienPrêter", d("193"))
    );
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("Dépôt".to_owned(), d("1500.00")),
            ("Souscription Projet Alpha".to_owned(), d("-1000.00")),
            ("Souscription Projet Beta".to_owned(), d("-500.00")),
            (
                "Remboursement Projet Alpha (capital)".to_owned(),
                d("200.00")
            ),
            ("Remboursement Projet Alpha".to_owned(), d("8.00")),
            (
                "Prélèvements fiscaux · Remboursement Projet Alpha".to_owned(),
                d("-10.00")
            ),
            (
                "Prélèvements fiscaux · Remboursement Projet Alpha".to_owned(),
                d("-5.00")
            ),
        ]
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "refreshed-state"
    );

    // A second import writes no duplicate loan, line or transaction.
    assert_eq!(sync_now(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        2
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM account_holding").await, 2);
    assert_eq!(
        count(&app, "SELECT COUNT(*) FROM crowdfunding_loan").await,
        2
    );
    assert_eq!(wallet_transactions(&app).await.len(), 7);
}

#[tokio::test]
async fn a_wrong_code_is_rejected_and_a_malformed_code_is_refused_before_the_sidecar() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    fail(
        &sidecar,
        "/complete",
        400,
        json!({ "detail": "INVALID_OTP" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post(&format!("{BASE}/auth/initiate"))
        .json(&json!({ "email": "member@example.test", "password": "secret" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let wrong = client
        .post(&format!("{BASE}/auth/complete"))
        .json(&json!({ "processId": "p-1", "code": "000000" }))
        .send()
        .await;
    let malformed = client
        .post(&format!("{BASE}/auth/complete"))
        .json(&json!({ "processId": "p-1", "code": "12a" }))
        .send()
        .await;

    assert_eq!(wrong.json()["code"], "INVALID_OTP");
    assert_eq!(malformed.status, 422);
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn an_expired_session_ends_it_but_an_otp_error_does_not() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/portfolio",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(status["isActive"], false);

    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/portfolio",
        400,
        json!({ "detail": "INVALID_OTP" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["lastSyncError"], "INVALID_OTP");
    assert_eq!(
        status["isActive"], true,
        "a wrong code never deactivates a stored session"
    );
}

#[tokio::test]
async fn an_incomplete_or_changed_portfolio_fails_and_writes_nothing() {
    let sidecar = MockServer::start().await;
    let mut body = portfolio();
    body["loansTotalEur"] = n("1301");
    answer(&sidecar, "/portfolio", body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["syncStatus"], "FAILED");
    assert_eq!(status["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(
        status["isActive"], true,
        "a partial snapshot leaves the stored session usable"
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM account").await, 0);

    let sidecar = MockServer::start().await;
    let mut body = portfolio();
    body["snapshotComplete"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["lastSyncError"], "PORTFOLIO_INCOMPLETE");

    let sidecar = MockServer::start().await;
    let mut body = portfolio();
    body["currency"] = json!("USD");
    answer(&sidecar, "/portfolio", body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    assert_eq!(status["syncStatus"], "FAILED");
    assert_eq!(status["lastSyncError"], "UPSTREAM_FORMAT_CHANGED");
    assert_eq!(status["isActive"], true);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM account").await, 0);
}

#[tokio::test]
async fn a_session_removed_during_the_sign_in_is_not_recreated() {
    let sidecar = MockServer::start().await;
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = reached.clone();
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(move |_: &wiremock::Request| {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            ResponseTemplate::new(200)
                .set_body_json(json!({ "sessionState": "{\"cookies\":[]}" }))
                .set_delay(std::time::Duration::from_secs(2))
        })
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "old-state").await;

    let signing_in = client
        .post(&format!("{BASE}/auth/complete"))
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send();
    let disconnecting = async {
        while !reached.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        client.delete(&format!("{BASE}/session")).send().await
    };
    let (completed, cleared) = tokio::join!(signing_in, disconnecting);

    assert_eq!(cleared.status, 204);
    assert_ne!(completed.status, 200, "{}", completed.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
}
