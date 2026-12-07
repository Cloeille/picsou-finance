//! Pause one Cognito reply after wiremock has selected it. Other requests can complete
//! while the first is in flight, even when both hit the same wiremock server.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::HeaderMap;
use axum::routing::post;
use tokio::sync::Notify;

#[derive(Default)]
struct Latch {
    armed: AtomicBool,
    arrived: Notify,
    release: Notify,
}

pub(super) struct CognitoGate {
    pub(super) url: String,
    latch: Arc<Latch>,
    task: tokio::task::JoinHandle<()>,
}

impl CognitoGate {
    pub(super) async fn start(upstream: String) -> Self {
        let latch = Arc::new(Latch::default());
        let handler_latch = Arc::clone(&latch);
        let client = reqwest::Client::new();
        let route = post(move |headers: HeaderMap, body: Bytes| {
            let latch = Arc::clone(&handler_latch);
            let request = client.post(upstream.clone()).headers(headers).body(body);
            async move {
                let pause = latch.armed.swap(false, Ordering::SeqCst);
                let response = request.send().await.unwrap();
                let status = response.status();
                let body = response.bytes().await.unwrap();
                if pause {
                    latch.arrived.notify_one();
                    latch.release.notified().await;
                }
                (status, body)
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, axum::Router::new().route("/", route))
                .await
                .unwrap();
        });
        Self { url, latch, task }
    }

    pub(super) async fn during<A, B>(
        &self,
        request: impl Future<Output = A>,
        meanwhile: impl Future<Output = B>,
    ) -> (A, B) {
        self.latch.armed.store(true, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(request, async {
                self.latch.arrived.notified().await;
                let output = meanwhile.await;
                self.latch.release.notify_one();
                output
            })
        })
        .await
        .expect("the request and its competitor must both finish")
    }
}

impl Drop for CognitoGate {
    fn drop(&mut self) {
        self.task.abort();
    }
}
