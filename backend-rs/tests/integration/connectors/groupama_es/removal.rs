//! A member can keep accounts from several Groupama customer numbers. A pending
//! challenge and a stored session do not necessarily belong to the same one.
use super::super::support::DelayedNotify;
use super::*;
use wiremock::{
    Mock,
    matchers::{method, path},
};

#[tokio::test]
async fn deleting_the_active_plan_keeps_a_replacement_sms_and_both_histories() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    direct_login(&app, &client, &server, "previous", "50").await;
    let old = account_rows(&app).await[0].0;
    server.reset().await;
    challenge(&server, "challenge").await;
    answer(&server, "/cancel", json!({})).await;
    assert_eq!(initiate(&client).await["processId"], "challenge");
    delete_with_impact(&client, old, true).await;
    assert!(session_of(&app, BANK, owner).await.is_none());
    answer(&server, "/complete", json!({"sessionState":"replacement"})).await;
    answer(&server, "/positions", portfolio()).await;
    assert_eq!(complete(&client, "012345").await["syncStatus"], "QUEUED");
    settle(&app).await;
    assert!(cancellation_ids(&server).await.is_empty());
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].0, old);
    assert_eq!(history(&app, old).await, [d("50")]);
    assert_eq!(history(&app, rows[0].0).await, [d("30")]);
}

#[tokio::test]
async fn cancelling_the_old_logins_sms_leaves_the_new_session_alone() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let old = account_rows(&app).await[0].0;
    direct_login(&app, &client, &server, "current", "50").await;
    let live = session_of(&app, BANK, owner).await.unwrap();
    server.reset().await;
    challenge(&server, "challenge").await;
    answer(&server, "/cancel", json!({})).await;
    assert_eq!(initiate(&client).await["processId"], "challenge");
    delete_with_impact(&client, old, false).await;
    assert_eq!(
        complete(&client, "012345").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while cancellation_ids(&server).await.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(cancellation_ids(&server).await, ["challenge"]);
    assert_eq!(session_of(&app, BANK, owner).await.unwrap().id, live.id);
    assert_eq!(history(&app, old).await, [d("30")]);
    assert_eq!(account_rows(&app).await[0].2, d("50"));
}

#[tokio::test]
async fn only_a_confirmed_legacy_plan_can_cancel_a_login_with_no_stored_session() {
    for confirmed in [false, true] {
        let server = MockServer::start().await;
        let app = app_with_sidecar(URL, &server).await;
        let (client, owner) = admin(&app).await;
        answer(&server, "/positions", portfolio()).await;
        let first = sync_stored(&app, &client, BANK, owner, BASE).await;
        assert_eq!(first["syncStatus"], "SUCCESS");
        let (old, legacy, _) = account_rows(&app).await.remove(0);
        assert_eq!(legacy, "groupama_es_p1");
        assert_eq!(
            client
                .delete("/api/groupama-es/session")
                .send()
                .await
                .status,
            204
        );
        challenge(&server, "challenge").await;
        answer(&server, "/cancel", json!({})).await;
        let request = json!({
            "login":"saver","password":"synthetic",
            "legacyAccounts":[{"id":old,"sameLogin":confirmed}]
        });
        let started = client.post(INIT).json(&request).send().await.json();
        assert_eq!(started["processId"], "challenge");
        delete_with_impact(&client, old, false).await;
        answer(&server, "/complete", json!({"sessionState":"browser"})).await;
        let result = complete(&client, "012345").await;
        settle(&app).await;
        if confirmed {
            assert_eq!(result["code"], "AUTH_ATTEMPT_EXPIRED");
            assert!(account_rows(&app).await.is_empty());
            assert!(session_of(&app, BANK, owner).await.is_none());
        } else {
            assert_eq!(result["syncStatus"], "QUEUED");
            assert_ne!(account_rows(&app).await[0].0, old);
            assert!(cancellation_ids(&server).await.is_empty());
        }
        assert_eq!(history(&app, old).await, [d("30")]);
    }
}

async fn finish_during_removal(same_login: bool) {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    let login = if same_login { "saver" } else { "previous" };
    direct_login(&app, &client, &server, login, "50").await;
    let old = account_rows(&app).await[0].0;
    server.reset().await;
    challenge(&server, "challenge").await;
    assert_eq!(initiate(&client).await["processId"], "challenge");
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(DelayedNotify {
            in_flight: reached.clone(),
            delay: Duration::from_secs(2),
            body: json!({"sessionState":"browser"}),
        })
        .mount(&server)
        .await;
    answer(&server, "/cancel", json!({})).await;
    answer(&server, "/positions", portfolio()).await;
    let delete = async {
        tokio::time::timeout(Duration::from_secs(5), reached.notified())
            .await
            .unwrap();
        delete_with_impact(&client, old, true).await;
    };
    let (result, ()) = tokio::join!(complete(&client, "1234"), delete);
    settle(&app).await;
    if same_login {
        assert_eq!(result["code"], "AUTH_ATTEMPT_EXPIRED");
        assert!(session_of(&app, BANK, owner).await.is_none());
        assert!(account_rows(&app).await.is_empty());
    } else {
        assert_eq!(result["syncStatus"], "QUEUED");
        assert!(cancellation_ids(&server).await.is_empty());
        assert_eq!(account_rows(&app).await[0].2, d("30"));
    }
    assert_eq!(history(&app, old).await, [d("50")]);
}

#[tokio::test]
async fn same_customer_cannot_restore_the_session_while_confirming_a_code() {
    finish_during_removal(true).await;
}

#[tokio::test]
async fn another_customer_can_finish_confirming_a_code_during_removal() {
    finish_during_removal(false).await;
}
