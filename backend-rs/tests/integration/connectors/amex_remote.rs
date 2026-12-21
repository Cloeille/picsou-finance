//! The AMEX remote-browser login on server and Docker installs: the sidecar's `/remote/*` paths,
//! and the WebSocket relay of its display to the member's browser.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use futures::{SinkExt, StreamExt};
use picsou::ledger::sidecar::SidecarBank;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{admin, answer, member, session_of, settle, store_session};

const URL: &str = "AMEX_AUTH_URL";
const KEY: &str = "remote-test-key";
const BANK: SidecarBank = SidecarBank::Amex;

async fn docker_app(sidecar_url: &str) -> picsou::testing::TestApp {
    picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar_url)
        .env("APP_SIDECAR_API_KEY", KEY)
        .spawn()
        .await
}

fn cookie_header(client: &picsou::testing::Client) -> String {
    format!(
        "access_token={}; refresh_token={}",
        client.cookie("access_token").expect("access cookie"),
        client.cookie("refresh_token").unwrap_or_default(),
    )
}

async fn view(
    app: &picsou::testing::TestApp,
    client: &picsou::testing::Client,
    process_id: &str,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    tokio_tungstenite::tungstenite::Error,
> {
    let url = format!(
        "{}/api/amex/webview/view/{process_id}",
        app.base_url.replacen("http", "ws", 1)
    );
    let mut request = url.into_client_request().expect("ws request");
    request
        .headers_mut()
        .insert("cookie", cookie_header(client).parse().expect("cookie"));
    request.headers_mut().insert(
        "sec-websocket-protocol",
        "binary".parse().expect("protocol"),
    );
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(stream, _)| stream)
}

fn refused_with(error: tokio_tungstenite::tungstenite::Error) -> u16 {
    match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => response.status().as_u16(),
        other => panic!("expected an HTTP refusal, got {other}"),
    }
}

/// A sidecar that speaks both `/remote/start` (plain HTTP) and `/remote/view/{id}` (WebSocket) on
/// one port, as the real one does. The WebSocket sends `from-sidecar` first, echoes every binary
/// frame it receives prefixed with `echo:`, and records the handshake headers.
/// Path, sidecar key and subprotocol of each WebSocket handshake the fake received.
type Handshakes = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

struct FakeSidecar {
    url: String,
    handshake: Handshakes,
    closed: Arc<tokio::sync::Notify>,
}

async fn fake_sidecar(process_id: &'static str) -> FakeSidecar {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let handshake = Arc::new(Mutex::new(Vec::new()));
    let closed = Arc::new(tokio::sync::Notify::new());
    let (seen, notify) = (handshake.clone(), closed.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (seen, notify) = (seen.clone(), notify.clone());
            tokio::spawn(async move {
                let mut head = [0_u8; 2048];
                let n = stream.peek(&mut head).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&head[..n]).to_ascii_lowercase();
                if !text.contains("upgrade: websocket") {
                    let mut buffer = vec![0_u8; 4096];
                    let _ = stream.read(&mut buffer).await;
                    let body =
                        json!({ "processId": process_id, "status": "WAITING_LOGIN" }).to_string();
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    return;
                }
                #[allow(clippy::result_large_err)] // the Callback trait fixes the error type
                let callback = |request: &WsRequest,
                                mut response: WsResponse|
                 -> Result<WsResponse, ErrorResponse> {
                    let header = |name: &str| {
                        request
                            .headers()
                            .get(name)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned)
                    };
                    seen.lock().expect("lock").push((
                        request.uri().path().to_owned(),
                        header("x-picsou-sidecar-key").unwrap_or_default(),
                        header("sec-websocket-protocol"),
                    ));
                    response
                        .headers_mut()
                        .insert("sec-websocket-protocol", "binary".parse().expect("proto"));
                    Ok(response)
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, callback).await
                else {
                    return;
                };
                let _ = socket
                    .send(Message::Binary(b"from-sidecar".to_vec().into()))
                    .await;
                while let Some(Ok(message)) = socket.next().await {
                    if let Message::Binary(bytes) = message {
                        let mut reply = b"echo:".to_vec();
                        reply.extend_from_slice(&bytes);
                        let _ = socket.send(Message::Binary(reply.into())).await;
                    }
                }
                notify.notify_one();
            });
        }
    });
    FakeSidecar {
        url,
        handshake,
        closed,
    }
}

#[tokio::test]
async fn docker_start_sends_the_remote_paths_the_member_profile_and_the_viewport() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/start"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .and(body_json(json!({
            "profileKey": format!("member-{member_id}"),
            "viewport": { "width": 412, "height": 860 }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "remote-1", "status": "WAITING_LOGIN"
        })))
        .expect(1)
        .mount(&sidecar)
        .await;

    let started = client
        .post("/api/amex/webview/start")
        .json(&json!({ "viewport": { "width": 412, "height": 860 } }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(started.header("cache-control"), Some("no-store"));
    assert_eq!(
        started.json(),
        json!({ "processId": "remote-1", "status": "WAITING_LOGIN", "remoteView": true })
    );
}

#[tokio::test]
async fn docker_start_works_without_a_body_and_sends_no_viewport() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/start"))
        .and(body_json(
            json!({ "profileKey": format!("member-{member_id}") }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "remote-2", "status": "WAITING_LOGIN"
        })))
        .expect(1)
        .mount(&sidecar)
        .await;

    let started = client.post("/api/amex/webview/start").send().await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(started.json()["processId"], "remote-2");
    assert_eq!(started.json()["remoteView"], true);
}

#[tokio::test]
async fn docker_start_rejects_a_malformed_body() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    let started = client
        .post("/api/amex/webview/start")
        .body("application/json", "{not json")
        .send()
        .await;
    assert_eq!(started.status, 400, "{}", started.text());
}

#[tokio::test]
async fn docker_status_done_stores_the_session_and_queues_a_sync() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "other-remote").await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-3", "status": "WAITING_LOGIN" }),
    )
    .await;
    assert_eq!(
        client.post("/api/amex/webview/start").send().await.status,
        200
    );

    // Another member cannot poll the attempt.
    assert_eq!(
        other
            .get("/api/amex/webview/status/remote-3")
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );

    Mock::given(method("GET"))
        .and(path("/remote/status/remote-3"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "DONE",
            "sessionState": "{\"cookies\":[]}"
        })))
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/accounts", json!([])).await;

    let done = client.get("/api/amex/webview/status/remote-3").send().await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["status"], "SYNCING");
    assert_eq!(done.json()["session"]["webviewLoginSupported"], true);
    assert!(done.json().get("sessionState").is_none());
    settle(&app).await;

    let row = session_of(&app, BANK, member_id).await.expect("session");
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        "{\"cookies\":[]}"
    );
    let calls = sidecar.received_requests().await.expect("requests");
    assert!(
        calls
            .iter()
            .any(|r| r.method.as_str() == "POST" && r.url.path() == "/accounts"),
        "the queued sync called /accounts"
    );
}

#[tokio::test]
async fn docker_cancel_calls_the_remote_cancel_path() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-4", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/remote/cancel/remote-4"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "cancelled": true })))
        .expect(1)
        .mount(&sidecar)
        .await;
    client.post("/api/amex/webview/start").send().await;
    let cancelled = client
        .post("/api/amex/webview/cancel/remote-4")
        .send()
        .await;
    assert_eq!(cancelled.json()["cancelled"], true);
}

#[tokio::test]
async fn a_remote_attempt_outlives_the_desktop_deadline_while_the_member_reads_a_code() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-5", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/remote-5"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "status": "WAITING_LOGIN" })),
        )
        .mount(&sidecar)
        .await;
    client.post("/api/amex/webview/start").send().await;

    // Eight minutes away in the mail app: past the Desktop's six, inside the sidecar's ten.
    app.clock.advance(std::time::Duration::from_secs(8 * 60));
    let waiting = client.get("/api/amex/webview/status/remote-5").send().await;
    assert_eq!(waiting.status, 200, "{}", waiting.text());
    assert_eq!(waiting.json()["status"], "WAITING_LOGIN");

    app.clock.advance(std::time::Duration::from_secs(4 * 60));
    let expired = client.get("/api/amex/webview/status/remote-5").send().await;
    assert_ne!(expired.status, 200);
}

#[tokio::test]
async fn clearing_the_session_forgets_the_member_profile_on_the_sidecar() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .and(body_json(
            json!({ "profileKey": format!("member-{member_id}") }),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&sidecar)
        .await;

    let cleared = client.delete("/api/amex/session").send().await;
    assert_eq!(cleared.status, 204, "{}", cleared.text());
}

#[tokio::test]
async fn clearing_the_session_succeeds_when_the_sidecar_is_down() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sidecar)
        .await;
    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);
}

#[tokio::test]
async fn desktop_never_calls_remote_paths_on_clear_and_has_no_view() {
    let sidecar = MockServer::start().await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, _) = admin(&app).await;
    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);
    assert!(
        sidecar
            .received_requests()
            .await
            .expect("requests")
            .iter()
            .all(|r| !r.url.path().starts_with("/remote")),
        "Desktop talks to /webview only"
    );
    let refused = view(&app, &client, "remote-5").await.expect_err("404");
    assert_eq!(refused_with(refused), 404);
}

#[tokio::test]
async fn the_view_relays_bytes_both_ways_and_presents_the_sidecar_key() {
    let sidecar = fake_sidecar("remote-6").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    let started = client.post("/api/amex/webview/start").send().await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(started.json()["processId"], "remote-6");

    let mut socket = view(&app, &client, "remote-6").await.expect("upgrade");
    let first = socket.next().await.expect("frame").expect("ok");
    assert_eq!(first, Message::Binary(b"from-sidecar".to_vec().into()));
    socket
        .send(Message::Binary(b"RFB 003.008\n".to_vec().into()))
        .await
        .expect("send");
    let echoed = socket.next().await.expect("frame").expect("ok");
    assert_eq!(
        echoed,
        Message::Binary(b"echo:RFB 003.008\n".to_vec().into())
    );

    assert_eq!(
        *sidecar.handshake.lock().expect("lock"),
        vec![(
            "/remote/view/remote-6".to_owned(),
            KEY.to_owned(),
            Some("binary".to_owned())
        )]
    );

    // The member's side ending closes the sidecar's.
    socket.close(None).await.expect("close");
    tokio::time::timeout(std::time::Duration::from_secs(5), sidecar.closed.notified())
        .await
        .expect("the sidecar side closed");
}

#[tokio::test]
async fn another_member_gets_404_on_the_view_and_the_sidecar_is_never_called() {
    let sidecar = fake_sidecar("remote-7").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "other-view").await;
    assert_eq!(
        client.post("/api/amex/webview/start").send().await.status,
        200
    );

    let refused = view(&app, &other, "remote-7").await.expect_err("404");
    assert_eq!(refused_with(refused), 404);
    let unknown = view(&app, &client, "no-such-attempt")
        .await
        .expect_err("404");
    assert_eq!(refused_with(unknown), 404);
    let invalid = view(&app, &client, "bad.id").await.expect_err("400");
    assert_eq!(refused_with(invalid), 400);
    assert!(sidecar.handshake.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn the_view_needs_a_session() {
    let sidecar = fake_sidecar("remote-8").await;
    let app = docker_app(&sidecar.url).await;
    let url = format!(
        "{}/api/amex/webview/view/remote-8",
        app.base_url.replacen("http", "ws", 1)
    );
    let refused = tokio_tungstenite::connect_async(url)
        .await
        .map(|_| ())
        .expect_err("refused");
    assert_eq!(refused_with(refused), 401);
}

#[tokio::test]
async fn the_view_refuses_a_foreign_origin() {
    let sidecar = fake_sidecar("remote-9").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    client.post("/api/amex/webview/start").send().await;
    let url = format!(
        "{}/api/amex/webview/view/remote-9",
        app.base_url.replacen("http", "ws", 1)
    );
    let mut request = url.into_client_request().expect("ws request");
    request
        .headers_mut()
        .insert("cookie", cookie_header(&client).parse().expect("cookie"));
    request
        .headers_mut()
        .insert("origin", "https://evil.example".parse().expect("origin"));
    let refused = tokio_tungstenite::connect_async(request)
        .await
        .map(|_| ())
        .expect_err("refused");
    assert_eq!(refused_with(refused), 403);
    assert!(sidecar.handshake.lock().expect("lock").is_empty());
}

/// Traefik forwards a WebSocket upgrade with `X-Forwarded-Proto: wss` (#1400). The view then belongs
/// to the https origin the member's page has; a page on plain http is still another origin.
#[tokio::test]
async fn the_view_takes_its_https_origin_from_a_proxy_that_forwards_wss() {
    let sidecar = fake_sidecar("remote-12").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    client.post("/api/amex/webview/start").send().await;
    let host = app.base_url.trim_start_matches("http://").to_owned();
    let upgrade = |origin: String| {
        let url = format!(
            "{}/api/amex/webview/view/remote-12",
            app.base_url.replacen("http", "ws", 1)
        );
        let mut request = url.into_client_request().expect("ws request");
        let headers = request.headers_mut();
        headers.insert("cookie", cookie_header(&client).parse().expect("cookie"));
        headers.insert(
            "sec-websocket-protocol",
            "binary".parse().expect("protocol"),
        );
        headers.insert("x-forwarded-proto", "wss".parse().expect("proto"));
        headers.insert("origin", origin.parse().expect("origin"));
        request
    };

    let plain = tokio_tungstenite::connect_async(upgrade(format!("http://{host}")))
        .await
        .map(|_| ())
        .expect_err("an http page is another origin");
    assert_eq!(refused_with(plain), 403);
    assert!(sidecar.handshake.lock().expect("lock").is_empty());

    tokio_tungstenite::connect_async(upgrade(format!("https://{host}")))
        .await
        .expect("the https page is this server");
}

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        std::io::Write::write(&mut *self.0.lock().expect("log lock"), bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl LogBuffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log lock")).into_owned()
    }
}

struct CaptureGuard {
    _subscriber: tracing::subscriber::DefaultGuard,
    _lock: tokio::sync::MutexGuard<'static, ()>,
}

async fn capture_logs() -> (LogBuffer, CaptureGuard) {
    let lock = crate::LOG_CAPTURE.lock().await;
    let logs = LogBuffer::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let guard = CaptureGuard {
        _subscriber: tracing::subscriber::set_default(subscriber),
        _lock: lock,
    };
    (logs, guard)
}

#[tokio::test]
async fn a_failed_profile_deletion_is_logged_without_failing_the_removal() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sidecar)
        .await;
    let (logs, _capture) = capture_logs().await;

    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);

    let text = logs.text();
    assert!(
        text.contains("remote profile was not deleted")
            && text.contains(&format!("member={member_id}"))
            && text.contains("status=500"),
        "{text}"
    );
}

#[tokio::test]
async fn an_unreachable_sidecar_is_logged_on_profile_deletion() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    drop(sidecar);
    let (logs, _capture) = capture_logs().await;

    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);

    let text = logs.text();
    assert!(text.contains("remote profile was not deleted"), "{text}");
    assert!(
        !text.contains("127.0.0.1"),
        "the sidecar address leaked: {text}"
    );
}

#[tokio::test]
async fn a_deleted_profile_is_not_logged_as_a_failure() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&sidecar)
        .await;
    let (logs, _capture) = capture_logs().await;

    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);

    assert!(!logs.text().contains("was not deleted"), "{}", logs.text());
}

async fn reconcile_requests(sidecar: &MockServer) -> Vec<serde_json::Value> {
    sidecar
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|r| r.url.path() == "/remote/reconcile")
        .map(|r| r.body_json().expect("json body"))
        .collect()
}

#[tokio::test]
async fn reconcile_keeps_the_members_with_an_amex_session_and_nobody_else() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (_, admin_id) = admin(&app).await;
    let (_, other_id) = member(&app, "other").await;
    let (_, without_session) = member(&app, "without-session").await;
    let (_, other_bank) = member(&app, "other-bank").await;
    store_session(&app, BANK, admin_id, "state").await;
    store_session(&app, BANK, other_id, "state").await;
    store_session(&app, SidecarBank::Bnp, other_bank, "state").await;
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": 2 })))
        .mount(&sidecar)
        .await;

    let deleted = picsou::connectors::amex::reconcile_remote_profiles(&app.state).await;

    assert_eq!(deleted, Some(2));
    let mut sent = reconcile_requests(&sidecar).await;
    assert_eq!(sent.len(), 1);
    let mut keep: Vec<String> = serde_json::from_value(sent.remove(0)["keep"].clone()).unwrap();
    keep.sort();
    let mut expected = vec![format!("member-{admin_id}"), format!("member-{other_id}")];
    expected.sort();
    assert_eq!(keep, expected);
    assert!(
        !keep.contains(&format!("member-{without_session}"))
            && !keep.contains(&format!("member-{other_bank}"))
    );
}

#[tokio::test]
async fn reconcile_sends_an_empty_keep_list_when_no_member_has_a_session() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": 0 })))
        .mount(&sidecar)
        .await;

    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app.state).await,
        Some(0)
    );
    assert_eq!(
        reconcile_requests(&sidecar).await,
        vec![json!({ "keep": [] })]
    );
}

#[tokio::test]
async fn reconcile_retries_a_forget_the_sidecar_refused() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state").await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": 1 })))
        .mount(&sidecar)
        .await;
    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);

    picsou::connectors::amex::reconcile_remote_profiles(&app.state).await;

    // The session is gone, so the profile is no longer in the keep list: the sidecar deletes it.
    assert_eq!(
        reconcile_requests(&sidecar).await,
        vec![json!({ "keep": [] })]
    );
}

#[tokio::test]
async fn reconcile_is_not_called_when_the_sessions_cannot_be_listed() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    picsou::db::query("DROP TABLE sidecar_session")
        .execute(&app.state.db)
        .await
        .expect("drop");
    let (logs, _capture) = capture_logs().await;

    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app.state).await,
        None
    );

    assert!(
        reconcile_requests(&sidecar).await.is_empty(),
        "an empty keep list sent by mistake would delete every profile"
    );
    assert!(logs.text().contains("reconcile skipped"), "{}", logs.text());
}

#[tokio::test]
async fn reconcile_failures_are_logged_without_the_sidecar_address() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sidecar)
        .await;
    let (logs, _capture) = capture_logs().await;
    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app.state).await,
        None
    );
    assert!(logs.text().contains("status=500"), "{}", logs.text());

    drop(sidecar);
    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app.state).await,
        None
    );
    assert!(!logs.text().contains("127.0.0.1"), "{}", logs.text());
}

#[tokio::test]
async fn desktop_never_calls_reconcile() {
    let sidecar = MockServer::start().await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app.state).await,
        None
    );
    assert!(
        sidecar
            .received_requests()
            .await
            .expect("requests")
            .is_empty()
    );
}

#[tokio::test]
async fn the_view_handshake_is_rate_limited_per_client() {
    let sidecar = fake_sidecar("remote-10").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    let mut last = 0;
    for _ in 0..31 {
        let refused = view(&app, &client, "no-such-attempt")
            .await
            .expect_err("refused");
        last = refused_with(refused);
    }
    assert_eq!(last, 429);
}

#[tokio::test]
async fn a_message_over_the_cap_closes_the_relay() {
    let sidecar = fake_sidecar("remote-11").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    assert_eq!(
        client.post("/api/amex/webview/start").send().await.status,
        200
    );
    let mut socket = view(&app, &client, "remote-11").await.expect("upgrade");
    let _ = socket.next().await;
    let big = vec![0_u8; 300 * 1024];
    let _ = socket.send(Message::Binary(big.into())).await;
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match socket.next().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(
        ended.is_ok(),
        "the relay stayed open after an oversized message"
    );
}
