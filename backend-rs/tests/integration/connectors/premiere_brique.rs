//! La Première Brique over HTTP, the sidecar stubbed: the one-call sign-in, and a snapshot written
//! as loan, subscription and wallet accounts, with the session the sidecar refreshed. Synthetic
//! figures only.

use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::support::{
    admin, answer, app_with_sidecar, balances, d, fail, n, seed_relabelled, session_of, settle,
    store_session,
};

const URL: &str = "PREMIERE_BRIQUE_AUTH_URL";
const BANK: SidecarBank = SidecarBank::PremiereBrique;
const BASE: &str = "/api/premiere-brique";

fn loan(id: &str, name: &str, invested: &str, value: &str) -> Value {
    json!({
        "loanId": id, "kind": "OPERATION", "name": name, "status": "Finalisée",
        "investedEur": n(invested), "capitalRepaidEur": n("0"), "valueEur": n(value),
        "repaid": value == "0", "late": false
    })
}

fn pending(project: &str, amount: &str) -> Value {
    json!({
        "project": project, "amountEur": n(amount),
        "subscribedAt": "2026-12-05T10:00:00+01:00", "operationIds": ["op-1"]
    })
}

/// A portfolio answer: `pending` None stands for a wallet export the sidecar could not read.
fn snapshot(loans: Vec<Value>, wallet: &str, pending: Option<Vec<Value>>) -> Value {
    let total: Decimal = loans
        .iter()
        .map(|l| d(l["valueEur"].to_string().trim_matches('"')))
        .sum();
    json!({
        "currency": "EUR", "loans": loans, "loansTotalEur": n(&total.to_string()),
        "instalments": [], "walletEur": n(wallet),
        "walletOperations": if pending.is_some() { json!([]) } else { Value::Null },
        "walletOperationsTotalEur": if pending.is_some() { n(wallet) } else { Value::Null },
        "walletReconciled": if pending.is_some() { json!(true) } else { Value::Null },
        "pendingSubscriptions": pending.map_or(Value::Null, |p| json!(p)),
        "snapshotComplete": true,
        "sessionState": "{\"cookies\":[\"refreshed\"]}"
    })
}

async fn sync(app: &TestApp, client: &Client) -> Value {
    let queued = client.post(&format!("{BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    client.get(&format!("{BASE}/status")).send().await.json()
}

/// (name, type, balance, invested) of the account with `external_id`, if any.
async fn account(
    app: &TestApp,
    external_id: &str,
) -> Option<(i64, String, String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT id, name, type::text, current_balance, provider_invested_eur FROM account \
         WHERE external_account_id = $1 AND deleted_at IS NULL",
    )
    .bind(external_id)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_sign_in_stores_the_session_and_its_import_writes_every_account() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": null, "mfaRequired": false, "mfaType": null, "sessionState": "{\"cookies\":[]}" }),
    )
    .await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![
                loan("L1", "Projet Alpha", "1000", "750"),
                loan("L2", "Projet Beta", "500", "0"),
            ],
            "12.34",
            Some(vec![pending("Résidence Sapin 🎄", "250")]),
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let signed_in = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send()
        .await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    assert_eq!(signed_in.json()["isActive"], true);
    settle(&app).await;

    let status: Value = client.get(&format!("{BASE}/status")).send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let running = account(&app, "premiere_brique_loan_L1").await.unwrap();
    assert_eq!(
        (running.1.as_str(), running.2.as_str(), running.3, running.4),
        ("Projet Alpha", "CROWDFUNDING", d("750"), Some(d("1000")))
    );
    // A loan repaid before its first import gets no account.
    assert!(account(&app, "premiere_brique_loan_L2").await.is_none());
    let collecting = account(&app, "premiere_brique_pending_résidence-sapin")
        .await
        .unwrap();
    // Shown without LPB's emoji; the external id never depended on it.
    assert_eq!(
        (collecting.1.as_str(), collecting.2.as_str(), collecting.3),
        ("Résidence Sapin", "CROWDFUNDING", d("250"))
    );
    let wallet = account(&app, "premiere_brique_wallet").await.unwrap();
    assert_eq!((wallet.2.as_str(), wallet.3), ("CHECKING", d("12.34")));
    // The session the sidecar refreshed replaces the one the sign-in stored.
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "{\"cookies\":[\"refreshed\"]}"
    );
}

#[tokio::test]
async fn a_subscription_whose_collection_closed_becomes_its_loan() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Le Sapin 🎄", "250")])),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let subscription = account(&app, "premiere_brique_pending_le-sapin")
        .await
        .unwrap();

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L9", "Le Sapin", "250", "250")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let loan_account = account(&app, "premiere_brique_loan_L9").await.unwrap();
    assert_eq!(
        loan_account.0, subscription.0,
        "the same account carries on"
    );
    assert_eq!(loan_account.3, d("250"));
    assert!(
        account(&app, "premiere_brique_pending_le-sapin")
            .await
            .is_none()
    );
}

#[tokio::test]
async fn a_cancelled_subscription_drops_to_zero_but_an_unread_wallet_export_changes_nothing() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Projet Zeta", "300")])),
    )
    .await;
    sync(&app, &client).await;

    // The wallet export failed: the subscriptions are unknown, not gone.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", None)).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        account(&app, "premiere_brique_pending_projet-zeta")
            .await
            .unwrap()
            .3,
        d("300")
    );

    // Read again, without it: cancelled.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", Some(vec![]))).await;
    sync(&app, &client).await;
    assert_eq!(
        account(&app, "premiere_brique_pending_projet-zeta")
            .await
            .unwrap()
            .3,
        Decimal::ZERO
    );
}

#[tokio::test]
async fn a_loan_already_imported_is_kept_at_zero_once_repaid() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "400")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "0")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    assert_eq!(
        account(&app, "premiere_brique_loan_L1").await.unwrap().3,
        Decimal::ZERO
    );
}

#[tokio::test]
async fn loans_that_miss_their_total_fail_the_import_and_write_nothing() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "0",
        Some(vec![]),
    );
    body["loansTotalEur"] = n("751");
    answer(&sidecar, "/portfolio", body).await;

    let status = sync(&app, &client).await;
    assert_eq!(
        (
            status["syncStatus"].clone(),
            status["lastSyncError"].clone()
        ),
        (json!("FAILED"), json!("PORTFOLIO_INCOMPLETE"))
    );
    assert!(account(&app, "premiere_brique_loan_L1").await.is_none());
}

#[tokio::test]
async fn an_expired_session_ends_it_and_a_refused_recaptcha_keeps_its_code() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/portfolio",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    fail(
        &sidecar,
        "/initiate",
        403,
        json!({ "detail": "CAPTCHA_BLOCKED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;

    let status = sync(&app, &client).await;
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert!(!session_of(&app, BANK, member_id).await.unwrap().active);

    let refused = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send()
        .await;
    assert_eq!(
        refused.json()["code"],
        "CAPTCHA_BLOCKED",
        "{}",
        refused.text()
    );
}

#[tokio::test]
async fn a_blank_field_is_refused_before_the_sidecar_is_called() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let refused = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": " ", "password": "secret" }))
        .send()
        .await;
    assert_eq!(refused.status, 422, "{}", refused.text());
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_collection_closing_while_the_wallet_export_failed_still_carries_the_account_on() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Le Sapin 🎄", "1000")])),
    )
    .await;
    sync(&app, &client).await;
    let subscription = account(&app, "premiere_brique_pending_le-sapin")
        .await
        .unwrap();

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("L9", "Le Sapin", "1000", "1000")], "0", None),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // One account, the same one, at the loan's value: never the money twice.
    assert_eq!(
        account(&app, "premiere_brique_loan_L9").await.unwrap().0,
        subscription.0
    );
    let total: Decimal = picsou::db::query_scalar(
        "SELECT COALESCE(SUM(current_balance), 0) FROM account WHERE provider = 'La Première Brique' \
         AND type = 'CROWDFUNDING' AND deleted_at IS NULL",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(total, d("1000"));
}

#[tokio::test]
async fn a_subscription_the_sidecar_still_lists_is_not_counted_once_its_project_has_a_loan() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Le Sapin", "500", "500")],
            "0",
            Some(vec![
                pending("Le Sapin 🎄", "500"),
                pending("Projet Zeta", "100"),
                pending("PROJET ZETA", "50"),
            ]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(
        account(&app, "premiere_brique_pending_le-sapin")
            .await
            .is_none()
    );
    // Two labels with one key add up instead of overwriting each other.
    assert_eq!(
        account(&app, "premiere_brique_pending_projet-zeta")
            .await
            .unwrap()
            .3,
        d("150")
    );
}

#[tokio::test]
async fn a_refused_read_still_keeps_the_cookies_lpb_rewrote() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "0",
        Some(vec![]),
    );
    body["loansTotalEur"] = n("751");
    answer(&sidecar, "/portfolio", body).await;

    assert_eq!(
        sync(&app, &client).await["lastSyncError"],
        "PORTFOLIO_INCOMPLETE"
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "{\"cookies\":[\"refreshed\"]}"
    );
}

#[tokio::test]
async fn a_disconnect_during_the_sign_in_is_not_undone_by_it() {
    let sidecar = MockServer::start().await;
    // The sidecar holds its answer for 2 s; the test disconnects as soon as the sign-in reached
    // it, so the disconnect always lands while the sign-in waits.
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = reached.clone();
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/initiate"))
        .respond_with(move |_: &wiremock::Request| {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "{\"cookies\":[]}" }))
                .set_delay(std::time::Duration::from_secs(2))
        })
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let signing_in = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send();
    let disconnecting = async {
        while !reached.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        client.delete(&format!("{BASE}/session")).send().await
    };
    let (signed_in, disconnected) = tokio::join!(signing_in, disconnecting);

    assert_eq!(disconnected.status, 204);
    assert_ne!(signed_in.status, 200, "{}", signed_in.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn an_unreconciled_wallet_leaves_the_subscriptions_as_they_were() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Projet Zeta", "300")])),
    )
    .await;
    sync(&app, &client).await;

    // A subscription made between the balance and the operations: both would hold it.
    sidecar.reset().await;
    let mut body = snapshot(
        vec![],
        "1000",
        Some(vec![
            pending("Projet Zeta", "300"),
            pending("Projet Eta", "1000"),
        ]),
    );
    body["walletReconciled"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        account(&app, "premiere_brique_pending_projet-zeta")
            .await
            .unwrap()
            .3,
        d("300")
    );
    assert!(
        account(&app, "premiere_brique_pending_projet-eta")
            .await
            .is_none()
    );
}

#[tokio::test]
async fn verified_cookie_renewal_survives_failed_collection() {
    super::support::check_cookie_renewal(BANK, URL, "/portfolio", None, ".lapremierebrique.fr")
        .await;
}

#[tokio::test]
async fn a_renewal_survives_rollback_of_the_account_write() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    let db = &app.state.db;
    // Force a rollback after the accounts were written, in the same transaction
    // as the SUCCESS transition. A replacement cookie is already valid by then.
    db.execute_batch(if db.is_sqlite() {
        "CREATE TRIGGER refuse_commit BEFORE UPDATE ON sidecar_session \
         WHEN NEW.sync_status = 'SUCCESS' BEGIN SELECT RAISE(ABORT, 'commit failed'); END;"
    } else {
        "CREATE FUNCTION refuse_commit() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'commit failed'; END $$; \
         CREATE TRIGGER refuse_commit BEFORE UPDATE ON sidecar_session \
         FOR EACH ROW WHEN (NEW.sync_status = 'SUCCESS') EXECUTE FUNCTION refuse_commit();"
    })
    .await
    .unwrap();
    let mut body = snapshot(vec![], "41", None);
    body["sessionState"] = json!("replacement");
    answer(&sidecar, "/portfolio", body).await;
    let failed = sync(&app, &client).await;
    assert_eq!(failed["lastSyncError"], "INTERNAL_ERROR");
    assert_eq!(failed["isActive"], true);
    assert_eq!(
        super::support::count(&app, "SELECT count(*) FROM account").await,
        0
    );
    db.execute_batch(if db.is_sqlite() {
        "DROP TRIGGER refuse_commit"
    } else {
        "DROP TRIGGER refuse_commit ON sidecar_session"
    })
    .await
    .unwrap();
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "42", None)).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let requests = sidecar.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].body_json::<Value>().unwrap(),
        json!({"sessionState":"replacement"})
    );
}

fn operation(id: &str, kind: &str, amount: &str, at: &str) -> Value {
    json!({
        "operationId": id, "kind": kind, "label": format!("{kind} {id}"), "project": null,
        "instalmentNumber": null, "method": null, "amountEur": n(amount), "status": "Réussi",
        "succeeded": true, "executedAt": at
    })
}

/// (description, amount) of the wallet's transactions, oldest first.
async fn wallet_transactions(app: &TestApp) -> Vec<(String, Decimal)> {
    let wallet = account(app, "premiere_brique_wallet").await.unwrap().0;
    picsou::db::query_as(
        "SELECT description, amount FROM transaction WHERE account_id = $1 ORDER BY date, id",
    )
    .bind(wallet)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn category_of(app: &TestApp, description: &str) -> Option<String> {
    picsou::db::query_scalar(
        "SELECT c.slug FROM \"transaction\" t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.description = $1",
    )
    .bind(description)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn wallet_operations_become_gross_transactions_and_taxes_once() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    // Before the sign-in: moving the clock afterwards would age its session.
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut operations = vec![
        operation("top-up", "TOP_UP", "1000.00", "2026-12-01T10:00:00+01:00"),
        operation(
            "subscription",
            "SUBSCRIPTION",
            "-500.00",
            "2026-12-02T10:00:00+01:00",
        ),
        operation(
            "repayment",
            "REPAYMENT",
            "10.00",
            "2026-12-06T05:47:00+01:00",
        ),
        operation("csg", "CSG_CRDS", "-1.00", "2026-12-06T05:47:01+01:00"),
        operation("ir", "INCOME_TAX", "-0.70", "2026-12-06T05:47:01+01:00"),
        // An hour old, its withholdings not in the export yet: written gross all the same.
        operation("fresh", "REPAYMENT", "5.00", "2026-12-10T11:00:00+01:00"),
    ];
    let mut failed = operation("failed", "TOP_UP", "50.00", "2026-12-03T10:00:00+01:00");
    failed["succeeded"] = json!(false);
    failed["status"] = json!("Échec");
    operations.push(failed);
    operations[2]["project"] = json!("Projet Alpha 🏗️");
    operations[2]["instalmentNumber"] = json!(2);
    operations[5]["project"] = json!("Projet Alpha 🏗️");
    operations[5]["instalmentNumber"] = json!(3);
    // The schedule's instalments of those ranks, for the same gross amounts: 8 € of the first is
    // capital, none of the second (interest only).
    let schedule = json!([
        {
            "project": "Projet Alpha", "kind": "OPERATION", "number": 2, "status": "Payée",
            "paid": true, "dueOn": "2026-12-06", "paidOn": "2026-12-06", "amountEur": n("10.00"),
            "capitalOwedBeforeEur": n("100.00"), "interestEur": n("2.00"),
            "capitalEur": n("8.00"), "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        },
        {
            "project": "Projet Alpha", "kind": "OPERATION", "number": 3, "status": "Payée",
            "paid": true, "dueOn": "2026-12-10", "paidOn": "2026-12-10", "amountEur": n("5.00"),
            "capitalOwedBeforeEur": n("92.00"), "interestEur": n("5.00"),
            "capitalEur": n("0"), "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }
    ]);
    let mut body = snapshot(vec![], "513.30", Some(vec![]));
    body["walletOperations"] = json!(operations);
    body["instalments"] = schedule;
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("TOP_UP top-up".to_owned(), d("1000.00")),
            ("SUBSCRIPTION subscription".to_owned(), d("-500.00")),
            ("REPAYMENT repayment (capital)".to_owned(), d("8.00")),
            ("REPAYMENT repayment".to_owned(), d("2.00")),
            ("CSG_CRDS csg · REPAYMENT repayment".to_owned(), d("-1.00")),
            ("INCOME_TAX ir · REPAYMENT repayment".to_owned(), d("-0.70")),
            ("REPAYMENT fresh".to_owned(), d("5.00")),
        ]
    );
    // Money moved between the member's own accounts is not spending, nor income.
    for moved in [
        "TOP_UP top-up",
        "SUBSCRIPTION subscription",
        "REPAYMENT repayment (capital)",
    ] {
        assert_eq!(
            category_of(&app, moved).await.as_deref(),
            Some("virement-interne"),
            "{moved}"
        );
    }
    // The interest a repayment brings is capital income; an interest-only one is all interest.
    for interest in ["REPAYMENT repayment", "REPAYMENT fresh"] {
        assert_eq!(
            category_of(&app, interest).await.as_deref(),
            Some("revenus-capital"),
            "{interest}"
        );
    }
    // A move to or from a loan has no other side: out of the budget and of transfer pairing. A
    // top-up's other side is on the bank: it stays in.
    for (description, neutral) in [
        ("SUBSCRIPTION subscription", true),
        ("REPAYMENT repayment (capital)", true),
        ("TOP_UP top-up", false),
        ("REPAYMENT repayment", false),
    ] {
        let budget_neutral: bool = picsou::db::query_scalar(
            "SELECT budget_neutral FROM transaction WHERE description = $1",
        )
        .bind(description)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(budget_neutral, neutral, "{description}");
    }
    // A tax is a fee, so transfer pairing never retypes it; interest stays a plain credit.
    for (description, tx_type) in [
        ("CSG_CRDS csg · REPAYMENT repayment", Some("FEE")),
        ("INCOME_TAX ir · REPAYMENT repayment", Some("FEE")),
        ("REPAYMENT repayment", None),
    ] {
        let stored: Option<String> =
            picsou::db::query_scalar("SELECT tx_type FROM transaction WHERE description = $1")
                .bind(description)
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), tx_type, "{description}");
    }
    // What LPB withholds on a repayment is a tax.
    for withheld in [
        "CSG_CRDS csg · REPAYMENT repayment",
        "INCOME_TAX ir · REPAYMENT repayment",
    ] {
        assert_eq!(
            category_of(&app, withheld).await.as_deref(),
            Some("impots"),
            "{withheld}"
        );
    }

    // The next read has the fresh repayment's withholdings: only they are new, nothing twice.
    sidecar.reset().await;
    operations.push(operation(
        "csg-2",
        "CSG_CRDS",
        "-0.50",
        "2026-12-10T11:00:01+01:00",
    ));
    operations.push(operation(
        "ir-2",
        "INCOME_TAX",
        "-0.35",
        "2026-12-10T11:00:01+01:00",
    ));
    let mut body = snapshot(vec![], "512.45", Some(vec![]));
    body["walletOperations"] = json!(operations);
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let written = wallet_transactions(&app).await;
    assert_eq!(written.len(), 9, "{written:?}");
    assert_eq!(
        written[7..],
        [
            ("CSG_CRDS csg-2 · REPAYMENT fresh".to_owned(), d("-0.50")),
            ("INCOME_TAX ir-2 · REPAYMENT fresh".to_owned(), d("-0.35"))
        ]
    );

    // A read that does not add up to the balance writes no transaction.
    sidecar.reset().await;
    operations.push(operation(
        "late",
        "TOP_UP",
        "20.00",
        "2026-12-09T10:00:00+01:00",
    ));
    body["walletOperations"] = json!(operations);
    body["walletReconciled"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 9);
}

#[tokio::test]
async fn a_settled_split_a_failing_twin_and_a_stale_subscription_write_nothing_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut pending_twin = operation("twin", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
    pending_twin["succeeded"] = json!(false);
    pending_twin["status"] = json!("En cours");
    let mut repayment = operation("rep", "REPAYMENT", "10.00", "2026-12-06T05:47:00+01:00");
    repayment["project"] = json!("Lot ❶ 🏗️");
    repayment["instalmentNumber"] = json!(2);
    let instalment = |capital: &str| {
        json!([{
            "project": "Lot ❶", "kind": "OPERATION", "number": 2, "status": "Payée",
            "paid": true, "dueOn": "2026-12-06", "paidOn": "2026-12-06", "amountEur": n("10.00"),
            "capitalOwedBeforeEur": n("10.00"), "interestEur": n("0"), "capitalEur": n(capital),
            "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }])
    };
    let mut body = snapshot(
        vec![loan("L9", "Lot ❶ 🏗️", "300", "290")],
        "110",
        Some(vec![]),
    );
    body["walletOperations"] = json!([
        pending_twin.clone(),
        operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00"),
        repayment.clone(),
    ]);
    // All capital: only the capital line is written.
    body["instalments"] = instalment("10.00");
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 2);
    // The loan's account shows its name without emoji; the dingbat digit stays.
    assert_eq!(
        account(&app, "premiere_brique_loan_L9").await.unwrap().1,
        "Lot ❶"
    );
    // The twin failed, the schedule now says interest only.
    sidecar.reset().await;
    pending_twin["status"] = json!("Échec");
    body["walletOperations"] = json!([
        pending_twin,
        operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00"),
        repayment,
    ]);
    body["instalments"] = instalment("0");
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("TOP_UP top-up".to_owned(), d("100.00")),
            ("REPAYMENT rep (capital)".to_owned(), d("10.00")),
        ]
    );
    // A subscription account of that project left over from earlier, under another name (the
    // member renamed it): only its external id ties it to the project.
    picsou::db::query(
        "INSERT INTO account (name, type, currency, current_balance, is_manual, member_id, \
         provider, external_account_id) \
         VALUES ('Lot', 'CROWDFUNDING', 'EUR', 300, false, $1, 'La Première Brique', \
         'premiere_brique_pending_lot-❶')",
    )
    .bind(member_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    // Without the wallet export, the project's loan still says the subscription is over.
    sidecar.reset().await;
    let mut unread = snapshot(vec![loan("L9", "Lot ❶ 🏗️", "300", "290")], "110", None);
    unread["instalments"] = instalment("0");
    answer(&sidecar, "/portfolio", unread).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        account(&app, "premiere_brique_pending_lot-❶")
            .await
            .unwrap()
            .3,
        d("0")
    );
}

#[tokio::test]
async fn an_unreadable_wallet_operation_leaves_the_wallet_import_out_not_the_read() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "100",
        Some(vec![]),
    );
    let mut broken = operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
    // No offset: not a time the import can place.
    broken["executedAt"] = json!("2026-12-01T10:00:00");
    body["walletOperations"] = json!([broken]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        account(&app, "premiere_brique_loan_L1").await.unwrap().3,
        d("750")
    );
    assert_eq!(
        account(&app, "premiere_brique_wallet").await.unwrap().3,
        d("100")
    );
    assert!(wallet_transactions(&app).await.is_empty());
}

#[tokio::test]
async fn a_twin_listed_the_other_way_round_with_swapped_ids_writes_nothing_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Two identical top-ups (same label, amount and second): the sidecar numbers such twins in
    // the export's order, so when LPB lists them the other way round their ids swap.
    let twin = |id: &str, succeeded: bool| {
        let mut op = operation(id, "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
        op["label"] = json!("Crédit du compte");
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let mut body = snapshot(vec![], "100", Some(vec![]));
    body["walletOperations"] = json!([twin("twin-1", true), twin("twin-2", false)]);
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 1);

    // The pending twin now listed first takes the first id; the successful one the second.
    sidecar.reset().await;
    body["walletOperations"] = json!([twin("twin-1", false), twin("twin-2", true)]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 1);
}

#[tokio::test]
async fn a_pending_repayment_of_another_project_at_the_same_second_is_not_counted_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let repayment = |id: &str, project: &str, succeeded: bool| {
        let mut op = operation(id, "REPAYMENT", "10.00", "2026-11-24T08:35:26+01:00");
        op["project"] = json!(project);
        op["instalmentNumber"] = json!(3);
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let read = |operations: Vec<Value>, wallet: &str| {
        let mut body = snapshot(vec![], wallet, Some(vec![]));
        body["walletOperations"] = json!(operations);
        body
    };
    let total = |rows: Vec<(String, Decimal)>| rows.into_iter().map(|(_, a)| a).sum::<Decimal>();

    answer(
        &sidecar,
        "/portfolio",
        read(vec![repayment("b", "Projet B", true)], "10"),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("10.00"));

    // A repayment of a project that sorts first, same amount and second, still pending.
    sidecar.reset().await;
    let pending = vec![
        repayment("a", "Projet A", false),
        repayment("b", "Projet B", true),
    ];
    answer(&sidecar, "/portfolio", read(pending, "10")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("10.00"));

    // It goes through: one more transaction, the totals right.
    sidecar.reset().await;
    let done = vec![
        repayment("a", "Projet A", true),
        repayment("b", "Projet B", true),
    ];
    answer(&sidecar, "/portfolio", read(done, "20")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rows = wallet_transactions(&app).await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(total(rows), d("20.00"));
}

#[tokio::test]
async fn a_withholding_after_a_pending_repayment_names_no_earlier_one() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut pending = operation("later", "REPAYMENT", "12.00", "2026-10-05T15:00:00+02:00");
    pending["succeeded"] = json!(false);
    pending["status"] = json!("En cours");
    let mut body = snapshot(vec![], "9.40", Some(vec![]));
    body["walletOperations"] = json!([
        operation("earlier", "REPAYMENT", "10.00", "2026-10-05T09:00:00+02:00"),
        pending,
        operation("ir", "INCOME_TAX", "-0.60", "2026-10-05T15:00:01+02:00"),
    ]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // The tax keeps LPB's label: it was taken on the pending repayment, not the earlier one.
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("REPAYMENT earlier".to_owned(), d("10.00")),
            ("INCOME_TAX ir".to_owned(), d("-0.60")),
        ]
    );
}

#[tokio::test]
async fn a_gift_code_succeeding_at_an_interest_only_repayment_s_second_adds_only_itself() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut repayment = operation("rep", "REPAYMENT", "9.99", "2026-11-24T08:35:26+01:00");
    repayment["project"] = json!("Projet Alpha");
    repayment["instalmentNumber"] = json!(5);
    let gift = |succeeded: bool| {
        let mut op = operation("gift", "GIFT_CODE", "9.99", "2026-11-24T08:35:26+01:00");
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let read = |gift_done: bool, wallet: &str| {
        let mut body = snapshot(vec![], wallet, Some(vec![]));
        body["walletOperations"] = json!([gift(gift_done), repayment.clone()]);
        // An interest-only instalment: the repayment is written as `:interest` only.
        body["instalments"] = json!([{
            "project": "Projet Alpha", "kind": "OPERATION", "number": 5, "status": "Payée",
            "paid": true, "dueOn": "2026-11-24", "paidOn": "2026-11-24", "amountEur": n("9.99"),
            "capitalOwedBeforeEur": n("1000.00"), "interestEur": n("9.99"), "capitalEur": n("0"),
            "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }]);
        body
    };
    let total = |rows: Vec<(String, Decimal)>| rows.into_iter().map(|(_, a)| a).sum::<Decimal>();

    answer(&sidecar, "/portfolio", read(false, "9.99")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("9.99"));

    // The gift code goes through: only its own 9.99 is new.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", read(true, "19.98")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rows = wallet_transactions(&app).await;
    assert_eq!(total(rows.clone()), d("19.98"), "{rows:?}");
}

#[tokio::test]
async fn a_relabelled_account_is_carried_on_or_closed_like_any_other() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("1", "Le Sapin", "250", "250")], "0", Some(vec![])),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    for (id, name, kind, manual) in [
        ("premiere_brique_loan_gone", "Alpha", "CROWDFUNDING", false),
        ("premiere_brique_loan_kept", "Beta", "PEER_LOAN", true),
        (
            "premiere_brique_pending_le-sapin",
            "Le Sapin",
            "CROWDFUNDING",
            false,
        ),
    ] {
        seed_relabelled(&app, member_id, id, name, kind, manual).await;
    }

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(
        balances(&app).await,
        vec![
            ("premiere_brique_loan_1".into(), d("250")),
            ("premiere_brique_loan_gone".into(), d("0")),
            ("premiere_brique_loan_kept".into(), d("50")),
            ("premiere_brique_wallet".into(), d("0")),
        ],
        "the subscription became its loan, without a second account"
    );
}
