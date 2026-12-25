//! A plan handed over to the member must not be rewritten by a later statement.
use super::super::support::edit_account;
use super::*;
use picsou::ledger::{accounts, model::AccountType};

async fn changed_statement(server: &MockServer) {
    server.reset().await;
    let mut plans = portfolio();
    plans[0]["balanceEur"] = json!("60");
    plans[0]["positions"][0]["valueEur"] = json!("60");
    plans[0]["positions"][0]["label"] = json!("Replacement fund");
    answer(server, "/positions", plans).await;
}

#[tokio::test]
async fn the_import_waiting_on_a_manual_conversion_rechecks_ownership() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let id = account_rows(&app).await[0].0;
    let before = history(&app, id).await;
    changed_statement(&server).await;
    let mut tx = app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE account SET type = 'PEER_LOAN', is_manual = true, current_balance = 0, name = 'Private loan' WHERE id = $1")
        .bind(id).execute(&mut tx).await.unwrap();
    let release = async {
        app.wait_for_blocked(1).await;
        tx.commit().await.unwrap();
    };
    let (queued, ()) = tokio::join!(client.post("/api/groupama-es/sync").send(), release);
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let saved = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.is_manual);
    assert_eq!(saved.name, "Private loan");
    assert_eq!(saved.current_balance, d("0"));
    assert_eq!(saved.account_type, AccountType::PeerLoan);
    assert_eq!(history(&app, id).await, before);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE name = 'Fonds A'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn a_second_category_change_leaves_the_former_plan_under_manual_control() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let (id, external, _) = account_rows(&app).await.remove(0);
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(&app, &client, &external, kind, Some("Private")).await;
    }
    let before = history(&app, id).await;
    let manual = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(manual.is_manual);
    changed_statement(&server).await;
    assert_eq!(
        client.post("/api/groupama-es/sync").send().await.status,
        202
    );
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let saved = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.is_manual);
    assert_eq!(saved.account_type, AccountType::Brokerage);
    assert_eq!(saved.current_balance, manual.current_balance);
    assert_eq!(history(&app, id).await, before);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE name = 'Replacement fund'"
        )
        .await,
        0
    );
}
