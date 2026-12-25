//! A late reply cannot change a newer import, even with the same API key.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::HeaderMap;
use axum::routing;
use tokio::sync::Notify;

use super::*;

const NEW_WALLET: &str = r#"[{"symbol":"ETH","available":"3","inOrder":"0"}]"#;
const OLD_WALLET: &str = r#"[{"symbol":"EUR","available":"1","inOrder":"0"}]"#;

#[derive(Default)]
struct Pause {
    armed: AtomicBool,
    newer: AtomicBool,
    waiting: Notify,
    release: Notify,
}

enum Attempt {
    Sync,
    SameKey,
    Replace,
    FirstLogin,
}

async fn race_replacement(attempt: Attempt, old_reply: &'static str) {
    // Delay only the old read. The new key must be able to finish both reads
    // and commit before the delayed response is released, on either database.
    let pause = Arc::new(Pause::default());
    let signal = Arc::clone(&pause);
    let balance = routing::get(move |headers: HeaderMap| {
        let signal = Arc::clone(&signal);
        async move {
            match headers["bitvavo-access-key"].to_str().unwrap() {
                "replacement" => NEW_WALLET,
                KEY if signal.armed.swap(false, Ordering::SeqCst) => {
                    signal.newer.store(true, Ordering::SeqCst);
                    signal.waiting.notify_one();
                    signal.release.notified().await;
                    old_reply
                }
                KEY if signal.newer.load(Ordering::SeqCst) => NEW_WALLET,
                KEY => OLD_WALLET,
                _ => panic!("unexpected synthetic key"),
            }
        }
    });
    let router = axum::Router::new()
        .route(SPOT, balance)
        .route(STAKING, routing::get(|| async { "[]" }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    let app = TestApp::builder()
        .with_admin()
        .env("BITVAVO_BASE_URL", url)
        .spawn()
        .await;
    price(&app, "ETH", "100").await;
    let client = app.login_admin().await;
    let initial = if matches!(attempt, Attempt::FirstLogin) {
        None
    } else {
        let account = add(&client, credentials()).await;
        assert_eq!(account.status, 200, "{}", account.text());
        let id = account.json()["id"].as_i64().unwrap();
        let first = snapshots::find_by_account(&app.state.db, id).await.unwrap();
        app.clock.advance(Duration::from_secs(86_400));
        Some((id, first))
    };
    let client = app.login_admin().await;
    let status = format!("{EXCHANGE}/status");
    let session = get(&client, &status).await;
    let sync_path = format!("{EXCHANGE}/{}/sync", session[0]["id"]);
    let same_key = matches!(attempt, Attempt::SameKey);
    if same_key {
        // Keep the clock fixed across this successful sync and the two racing reads.
        // Timestamps rounded to database precision can be identical.
        let baseline = client.post(&sync_path).send().await;
        assert_eq!(baseline.status, 200, "{}", baseline.text());
    }
    pause.armed.store(true, Ordering::SeqCst);
    let late = async {
        match attempt {
            Attempt::Sync | Attempt::SameKey => client.post(&sync_path).send().await,
            Attempt::Replace | Attempt::FirstLogin => {
                let mut other = credentials();
                other["apiSecret"] = json!("superseded");
                add(&client, other).await
            }
        }
    };
    let current = async {
        pause.waiting.notified().await;
        let added = if same_key {
            client.post(&sync_path).send().await
        } else {
            let mut new = credentials();
            new["apiKey"] = json!("replacement");
            add(&client, new).await
        };
        assert_eq!(added.status, 200, "{}", added.text());
        let id = added.json()["id"].as_i64().unwrap();
        let edited = client
            .put(&format!("/api/accounts/{id}/holdings/ETH"))
            .json(&json!({"quantity": 3, "averageBuyIn": 7}))
            .send()
            .await;
        assert_eq!(edited.status, 200, "{}", edited.text());
        let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
        pause.release.notify_one();
        (id, history)
    };
    let (late, (id, history)) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(late, current)
    })
    .await
    .expect("both requests must complete");
    let sessions = get(&client, &status).await;
    assert_eq!(sessions.as_array().unwrap().len(), 1);
    let session_id = sessions[0]["id"].as_i64().unwrap();
    assert_eq!(session_status(&app, session_id).await, "CONNECTED");
    if let Some((existing, first)) = initial {
        assert_eq!(id, existing);
        assert!(history.contains(&first[0]));
        assert_eq!(session[0]["id"], session_id);
    }
    assert_eq!(holdings(&app, id).await, [("ETH".into(), d("3"))]);
    let products: Vec<(String, String, Decimal)> = picsou::db::query_as(
        "SELECT product, ticker, quantity FROM crypto_exchange_position WHERE account_id = $1",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(products, [("SPOT".into(), "ETH".into(), d("3"))]);
    let lines = get(&client, &format!("/api/accounts/{id}/holdings")).await;
    assert_eq!(d(&lines[0]["averageBuyIn"].to_string()), d("7"));
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
    assert_eq!(late.status, 422, "{}", late.text());
    task.abort();
}

#[tokio::test]
async fn late_same_key_refresh_cannot_prune_a_new_holding_and_its_edited_cost() {
    race_replacement(Attempt::SameKey, OLD_WALLET).await;
}

#[tokio::test]
async fn late_same_key_failure_cannot_mark_a_successful_refresh_as_failed() {
    race_replacement(Attempt::SameKey, "invalid response").await;
}

#[tokio::test]
async fn late_bitvavo_sync_cannot_prune_a_new_wallet() {
    race_replacement(Attempt::Sync, OLD_WALLET).await;
}

#[tokio::test]
async fn late_bitvavo_error_cannot_mark_the_new_credentials_as_failed() {
    race_replacement(Attempt::Sync, "invalid response").await;
}

#[tokio::test]
async fn a_delayed_replacement_cannot_overwrite_a_newer_login() {
    race_replacement(Attempt::Replace, OLD_WALLET).await;
}

#[tokio::test]
async fn two_first_logins_cannot_replace_the_first_committed_wallet() {
    race_replacement(Attempt::FirstLogin, OLD_WALLET).await;
}
