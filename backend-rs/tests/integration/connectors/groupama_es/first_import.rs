//! A sign-in saves the confirmed legacy ids before the first statement can bind them.
use super::*;
use axum::{Json, Router, routing::post};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

fn plans(two: bool) -> Value {
    let mut plans = portfolio();
    if two {
        let mut second = plans[0].clone();
        second["name"] = json!("Second PEE");
        second["externalId"] = json!("p2");
        plans.as_array_mut().unwrap().push(second);
    }
    plans
}

#[derive(Default)]
struct Statement {
    first: AtomicBool,
    started: Notify,
    release: Notify,
}

async fn during_first_import(choices: &[bool], disconnects: bool) {
    // Serve one prototype import, then hold the new login's first read until
    // both the preview and the deletion have finished, with no sleep or polling.
    let gate = Arc::new(Statement::default());
    let signal = Arc::clone(&gate);
    let initial = plans(choices.len() == 2);
    let current = plans(choices.get(1) == Some(&true));
    let router = Router::new()
        .route(
            "/initiate",
            post(|| async { Json(json!({"mfaRequired":false,"sessionState":"browser"})) }),
        )
        .route(
            "/positions",
            post(move || {
                let signal = Arc::clone(&signal);
                let initial = initial.clone();
                let current = current.clone();
                async move {
                    if !signal.first.swap(true, Ordering::SeqCst) {
                        return Json(initial);
                    }
                    signal.started.notify_one();
                    signal.release.notified().await;
                    Json(current)
                }
            }),
        );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    let app = TestApp::builder().with_admin().env(URL, url).spawn().await;
    let (client, owner) = admin(&app).await;
    assert_eq!(
        sync_stored(&app, &client, BANK, owner, BASE).await["syncStatus"],
        "SUCCESS"
    );
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), choices.len());
    let id = rows[0].0;
    let accounts: Vec<_> = rows
        .iter()
        .zip(choices)
        .map(|(row, same)| json!({"id":row.0,"sameLogin":same}))
        .collect();
    let request = json!({"login":"saver","password":"synthetic","legacyAccounts":accounts});
    assert_eq!(client.post(INIT).json(&request).send().await.status, 200);
    tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
        .await
        .unwrap();
    let path = format!("/api/accounts/{id}");
    let preview = client
        .get(&format!("{path}/deletion-impact"))
        .send()
        .await
        .json();
    let removed = client.delete(&path).send().await;
    gate.release.notify_one();
    settle(&app).await;
    task.abort();
    assert_eq!(removed.status, 204);
    assert_eq!(history(&app, id).await, [d("30")]);
    assert_eq!(session_of(&app, BANK, owner).await.is_none(), disconnects);
    assert_eq!(preview["removesConnection"], disconnects);
    let live = account_rows(&app).await;
    assert!(live.iter().all(|row| row.0 != id));
    if let Some(other) = rows.get(1) {
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].0, other.0);
        assert_eq!(history(&app, other.0).await, [d("30")]);
        assert_eq!(live[0].1 == other.1, !choices[1]);
    } else {
        assert_eq!(live.is_empty(), disconnects);
    }
}

#[tokio::test]
async fn the_last_confirmed_plan_disconnects_before_its_first_statement() {
    during_first_import(&[true], true).await;
}

#[tokio::test]
async fn an_unrelated_legacy_plan_cannot_keep_the_session_alive() {
    during_first_import(&[true, false], true).await;
}

#[tokio::test]
async fn an_unclaimed_plan_cannot_disconnect_the_new_login() {
    during_first_import(&[false], false).await;
}

#[tokio::test]
async fn a_second_confirmed_legacy_plan_keeps_the_session_alive() {
    during_first_import(&[true, true], false).await;
}

#[tokio::test]
async fn only_remaining_plans_confirmed_for_the_sms_keep_the_attempt_alive() {
    for second_confirmed in [false, true] {
        let server = MockServer::start().await;
        let app = app_with_sidecar(URL, &server).await;
        let (client, owner) = admin(&app).await;
        answer(&server, "/positions", plans(true)).await;
        assert_eq!(
            sync_stored(&app, &client, BANK, owner, BASE).await["syncStatus"],
            "SUCCESS"
        );
        let rows = account_rows(&app).await;
        assert_eq!(rows.len(), 2);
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
        let request = json!({"login":"saver","password":"synthetic","legacyAccounts":[
            {"id":rows[0].0,"sameLogin":true},{"id":rows[1].0,"sameLogin":second_confirmed}
        ]});
        let started = client.post(INIT).json(&request).send().await.json();
        assert_eq!(started["processId"], "challenge");
        delete_with_impact(&client, rows[0].0, false).await;
        answer(&server, "/complete", json!({"sessionState":"browser"})).await;
        let result = complete(&client, "012345").await;
        settle(&app).await;
        if second_confirmed {
            assert_eq!(result["syncStatus"], "QUEUED");
            assert!(cancellation_ids(&server).await.is_empty());
        } else {
            assert_eq!(result["code"], "AUTH_ATTEMPT_EXPIRED");
            assert!(session_of(&app, BANK, owner).await.is_none());
        }
        let live = account_rows(&app).await;
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].0, rows[1].0);
        for row in rows {
            assert_eq!(history(&app, row.0).await, [d("30")]);
        }
    }
}
