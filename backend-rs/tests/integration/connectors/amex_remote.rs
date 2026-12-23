//! The AMEX remote-browser login on server and Docker installs: the sidecar's `/remote/*` paths,
//! and the WebSocket relay of its display to the member's browser.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use futures::{SinkExt, StreamExt};
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::UNREACHABLE;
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
pub(crate) struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        std::io::Write::write(&mut *self.0.lock().expect("log lock"), bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl LogBuffer {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log lock")).into_owned()
    }
}

pub(crate) struct CaptureGuard {
    _subscriber: tracing::subscriber::DefaultGuard,
    _lock: tokio::sync::MutexGuard<'static, ()>,
}

pub(crate) async fn capture_logs() -> (LogBuffer, CaptureGuard) {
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
    let app = docker_app(UNREACHABLE).await;
    let (client, _) = admin(&app).await;
    let (logs, _capture) = capture_logs().await;

    assert_eq!(client.delete("/api/amex/session").send().await.status, 204);

    let text = logs.text();
    assert!(
        text.contains("remote profile was not deleted") && text.contains("sidecar unreachable"),
        "{text}"
    );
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
    let app_without_sidecar = docker_app(UNREACHABLE).await;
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

    assert_eq!(
        picsou::connectors::amex::reconcile_remote_profiles(&app_without_sidecar.state).await,
        None
    );
    assert!(
        logs.text().contains("sidecar unreachable"),
        "{}",
        logs.text()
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

// Automatic reconnection: the stored login the sync types into the sidecar's Firefox.

const LOGIN: &str = "amex-user";
const PASSWORD: &str = "s3cret-pass";

fn card_accounts() -> serde_json::Value {
    json!([{
        "externalId": "card-1", "name": "Platinum", "type": "CREDIT_CARD", "balanceEur": 10.5,
        "amountDue": 1.5, "dueDate": "2026-02-01", "rewardPoints": 1,
        "transactions": [], "pendingComplete": true, "snapshotComplete": true
    }])
}

async fn enable(client: &picsou::testing::Client) -> picsou::testing::Response {
    client
        .put("/api/amex/auto-reconnect")
        .json(&json!({ "login": LOGIN, "password": PASSWORD }))
        .send()
        .await
}

/// `/accounts` answers SESSION_EXPIRED to the `old` state and the card to `new`.
async fn expiring_accounts(sidecar: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(wiremock::matchers::body_partial_json(
            json!({ "sessionState": "old" }),
        ))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(wiremock::matchers::body_partial_json(
            json!({ "sessionState": "new" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(card_accounts()))
        .mount(sidecar)
        .await;
}

async fn relogin_attempt(sidecar: &MockServer, status: serde_json::Value) {
    answer(
        sidecar,
        "/remote/relogin",
        json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(status))
        .mount(sidecar)
        .await;
}

async fn paths(sidecar: &MockServer, verb: &str) -> Vec<String> {
    sidecar
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|r| r.method.as_str() == verb)
        .map(|r| r.url.path().to_owned())
        .collect()
}

async fn stored(app: &picsou::testing::TestApp, member_id: i64) -> Option<String> {
    session_of(app, BANK, member_id)
        .await
        .expect("session")
        .encrypted_credentials
}

/// A connected, idle session on the old state, then the sync the daily job would queue.
async fn sync_expired(
    app: &picsou::testing::TestApp,
    client: &picsou::testing::Client,
    member_id: i64,
    with_credentials: bool,
) -> serde_json::Value {
    super::support::store_session(app, BANK, member_id, "old").await;
    if with_credentials {
        assert_eq!(enable(client).await.status, 200);
    }
    let queued = client.post("/api/amex/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    client.get("/api/amex/status").send().await.json()
}

#[tokio::test]
async fn enabling_stores_the_login_encrypted_and_never_echoes_it() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let before = client.get("/api/amex/status").send().await.json();
    assert_eq!(before["autoReconnect"], false);

    // No session row to attach it to: a conflict, nothing stored.
    let refused = enable(&client).await;
    assert_eq!(refused.status, 409, "{}", refused.text());

    super::support::store_session(&app, BANK, member_id, "old").await;
    let enabled = enable(&client).await;
    assert_eq!(enabled.status, 200, "{}", enabled.text());
    assert_eq!(enabled.json()["autoReconnect"], true);
    for body in [
        enabled.text(),
        client.get("/api/amex/status").send().await.text(),
    ] {
        assert!(!body.contains(LOGIN) && !body.contains(PASSWORD), "{body}");
    }
    let ciphertext = stored(&app, member_id).await.expect("stored");
    assert!(!ciphertext.contains(PASSWORD));
    let plain: serde_json::Value =
        serde_json::from_str(&app.state.crypto.decrypt(&ciphertext).unwrap()).unwrap();
    assert_eq!(plain, json!({ "login": LOGIN, "password": PASSWORD }));

    let disabled = client.delete("/api/amex/auto-reconnect").send().await;
    assert_eq!(disabled.status, 200, "{}", disabled.text());
    assert_eq!(disabled.json()["autoReconnect"], false);
    assert!(stored(&app, member_id).await.is_none());
}

#[tokio::test]
async fn enabling_validates_the_body() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;
    for body in [
        json!({ "login": "", "password": "x" }),
        json!({ "login": "x", "password": " " }),
        json!({ "login": "x" }),
        json!({ "login": "x", "password": "p".repeat(201) }),
    ] {
        let response = client
            .put("/api/amex/auto-reconnect")
            .json(&body)
            .send()
            .await;
        assert_eq!(response.status, 422, "{body}: {}", response.text());
    }
    assert!(stored(&app, member_id).await.is_none());
}

/// The sidecar types each character as a key press and refuses a control character (Unicode
/// category Cc), so a value that carries one would be stored, reported as enabled, and then
/// refused at the next expiry. It is refused up front instead.
#[tokio::test]
async fn enabling_refuses_a_login_or_password_the_sidecar_cannot_type() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;
    for body in [
        json!({ "login": "x\n", "password": "p" }),
        json!({ "login": "a\tb", "password": "p" }),
        json!({ "login": "x", "password": "p\r" }),
        json!({ "login": "x", "password": "p\u{7f}" }),
        json!({ "login": "x\u{85}", "password": "p" }),
        json!({ "login": "x", "password": "p\u{0}q" }),
    ] {
        let response = client
            .put("/api/amex/auto-reconnect")
            .json(&body)
            .send()
            .await;
        assert_eq!(response.status, 422, "{body}: {}", response.text());
    }
    assert!(stored(&app, member_id).await.is_none());
    assert_eq!(
        client.get("/api/amex/status").send().await.json()["autoReconnect"],
        false
    );

    let printable = client
        .put("/api/amex/auto-reconnect")
        .json(&json!({ "login": "jean dupont", "password": "pässwörd 12 \u{200b}" }))
        .send()
        .await;
    assert_eq!(printable.status, 200, "{}", printable.text());
}

#[tokio::test]
async fn desktop_has_no_auto_reconnect() {
    let sidecar = MockServer::start().await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;

    let status = client.get("/api/amex/status").send().await.json();
    assert!(status.get("autoReconnect").is_none(), "{status}");
    assert_eq!(enable(&client).await.status, 404);
    assert_eq!(
        client
            .delete("/api/amex/auto-reconnect")
            .send()
            .await
            .status,
        404
    );
    assert!(stored(&app, member_id).await.is_none());
}

#[tokio::test]
async fn an_expired_session_logs_in_again_once_with_the_stored_login_then_reads() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(&sidecar, json!({ "status": "DONE", "sessionState": "new" })).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    assert_eq!(after["isActive"], true);
    assert_eq!(after["autoReconnect"], true);
    let row = session_of(&app, BANK, member_id).await.expect("session");
    assert_eq!(app.state.crypto.decrypt(&row.session_state).unwrap(), "new");
    assert!(row.encrypted_credentials.is_some());
    let posts = paths(&sidecar, "POST").await;
    assert_eq!(
        posts.iter().filter(|p| *p == "/remote/relogin").count(),
        1,
        "{posts:?}"
    );
    assert_eq!(posts.iter().filter(|p| *p == "/accounts").count(), 2);
    let relogin = sidecar
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.url.path() == "/remote/relogin")
        .expect("relogin call");
    assert_eq!(
        relogin.body_json::<serde_json::Value>().unwrap(),
        json!({ "profileKey": format!("member-{member_id}"), "login": LOGIN, "password": PASSWORD })
    );
}

#[tokio::test]
async fn a_refused_login_is_wiped_and_the_run_ends_session_expired() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(
        &sidecar,
        json!({ "status": "FAILED", "errorCode": "INVALID_CREDENTIALS" }),
    )
    .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["isActive"], false, "{after}");
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(after["autoReconnect"], false);
    assert!(stored(&app, member_id).await.is_none());
    let posts = paths(&sidecar, "POST").await;
    assert_eq!(posts.iter().filter(|p| *p == "/accounts").count(), 1);
}

#[tokio::test]
async fn a_code_request_keeps_the_login_and_ends_session_expired() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(
        &sidecar,
        json!({ "status": "FAILED", "errorCode": "SESSION_EXPIRED" }),
    )
    .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["isActive"], false, "{after}");
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(after["autoReconnect"], true);
    assert!(stored(&app, member_id).await.is_some());
    let posts = paths(&sidecar, "POST").await;
    assert_eq!(posts.iter().filter(|p| *p == "/remote/relogin").count(), 1);
}

#[tokio::test]
async fn a_relogin_that_cannot_start_keeps_the_login() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    super::support::fail(&sidecar, "/remote/relogin", 503, json!({})).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert!(stored(&app, member_id).await.is_some());
}

/// A relogin that ends for a reason that may pass leaves the session active, so the next run
/// tries the stored login again instead of waiting for a manual login forever.
#[tokio::test]
async fn a_relogin_the_sidecar_could_not_finish_is_retried_on_the_next_run() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(
        &sidecar,
        json!({ "status": "FAILED", "errorCode": "UPSTREAM_UNAVAILABLE" }),
    )
    .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;
    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert_eq!(after["autoReconnect"], true);

    assert_eq!(client.post("/api/amex/sync").send().await.status, 202);
    settle(&app).await;
    let posts = paths(&sidecar, "POST").await;
    assert_eq!(
        posts.iter().filter(|p| *p == "/remote/relogin").count(),
        2,
        "{posts:?}"
    );
    assert!(stored(&app, member_id).await.is_some());
}

/// The relogin budget is per member: once spent, the run ends UPSTREAM_UNAVAILABLE without
/// typing the login, and the session stays active for a later run.
#[tokio::test]
async fn a_spent_relogin_budget_keeps_the_session_for_a_later_run() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(&sidecar, json!({ "status": "DONE", "sessionState": "new" })).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    let policy = &picsou::http::rate_limit::policies::AMEX_RELOGIN;
    while app.state.limits.try_consume(policy, &member_id.to_string()) {}

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert!(stored(&app, member_id).await.is_some());
    assert!(
        !paths(&sidecar, "POST")
            .await
            .iter()
            .any(|p| p == "/remote/relogin")
    );
}

/// A status the sidecar refuses (here its key) is not a pending relogin: the run stops at once
/// instead of holding the single AMEX worker for the whole relogin timeout, and cancels it.
#[tokio::test]
async fn a_refused_status_read_ends_the_wait_at_once() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    answer(
        &sidecar,
        "/remote/relogin",
        json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "detail": "no" })))
        .mount(&sidecar)
        .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert_eq!(paths(&sidecar, "GET").await.len(), 1);
    wait_for_post(&sidecar, "/remote/cancel/relogin-1").await;
}

/// The relogin wait runs on the injected clock: once RELOGIN_TIMEOUT has passed on it, the run
/// gives up after the poll in flight, cancels the attempt and keeps the session.
#[tokio::test]
async fn a_relogin_still_waiting_when_the_clock_runs_out_is_cancelled() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    answer(
        &sidecar,
        "/remote/relogin",
        json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    let app = docker_app(&sidecar.uri()).await;
    let clock = Arc::clone(&app.clock);
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(move |_: &wiremock::Request| {
            clock.advance(std::time::Duration::from_secs(3 * 60));
            ResponseTemplate::new(200).set_body_json(json!({ "status": "WAITING_LOGIN" }))
        })
        .mount(&sidecar)
        .await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert_eq!(paths(&sidecar, "GET").await.len(), 1);
    wait_for_post(&sidecar, "/remote/cancel/relogin-1").await;
    assert!(stored(&app, member_id).await.is_some());
}

/// A relogin whose first status read leaves 2.5 s on the injected clock, which bounds the next read:
/// each later one stays silent for longer, or answers `then` once `silent` reads have timed out.
async fn relogin_with_a_slow_status(
    sidecar: &MockServer,
    clock: Arc<picsou::clock::FixedClock>,
    silent: usize,
    then: serde_json::Value,
) {
    answer(
        sidecar,
        "/remote/relogin",
        json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    let reads = std::sync::atomic::AtomicUsize::new(0);
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(move |_: &wiremock::Request| {
            let waiting = json!({ "status": "WAITING_LOGIN" });
            match reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => {
                    clock.advance(std::time::Duration::from_millis(177_500));
                    ResponseTemplate::new(200).set_body_json(waiting)
                }
                read if read <= silent => {
                    if read == silent && then.is_null() {
                        clock.advance(std::time::Duration::from_secs(1));
                    }
                    ResponseTemplate::new(200)
                        .set_body_json(waiting)
                        .set_delay(std::time::Duration::from_secs(5))
                }
                _ => ResponseTemplate::new(200).set_body_json(&then),
            }
        })
        .mount(sidecar)
        .await;
}

#[tokio::test]
async fn a_status_read_that_times_out_is_asked_again_and_the_sync_completes() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    let app = docker_app(&sidecar.uri()).await;
    let done = json!({ "status": "DONE", "sessionState": "new" });
    relogin_with_a_slow_status(&sidecar, Arc::clone(&app.clock), 1, done).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    assert_eq!(paths(&sidecar, "GET").await.len(), 3);
}

#[tokio::test]
async fn a_status_that_never_answers_ends_the_run_and_keeps_the_session() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    let app = docker_app(&sidecar.uri()).await;
    relogin_with_a_slow_status(&sidecar, Arc::clone(&app.clock), 2, json!(null)).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert_eq!(after["isActive"], true);
    assert_eq!(paths(&sidecar, "GET").await.len(), 3);
    wait_for_post(&sidecar, "/remote/cancel/relogin-1").await;
    assert!(stored(&app, member_id).await.is_some());
}

/// Saving the login calls nothing at AMEX: it has its own budget, not the relogin's 3 per hour,
/// so correcting a typo a few times is never refused.
#[tokio::test]
async fn saving_the_login_has_its_own_budget() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;

    for _ in 0..10 {
        assert_eq!(enable(&client).await.status, 200);
    }
    assert_eq!(enable(&client).await.status, 429);
    let policy = &picsou::http::rate_limit::policies::AMEX_RELOGIN;
    assert!(app.state.limits.try_consume(policy, &member_id.to_string()));
}

/// The stored login belongs to the member who saved it: another member reads, saves and wipes
/// only their own.
#[tokio::test]
async fn another_member_never_reads_or_changes_the_stored_login() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    let ciphertext = stored(&app, member_id).await.expect("stored");
    let (other, _) = member(&app, "other-member").await;

    let status = other.get("/api/amex/status").send().await.json();
    assert_eq!(status["autoReconnect"], false, "{status}");
    assert_eq!(enable(&other).await.status, 409);
    let wiped = other.delete("/api/amex/auto-reconnect").send().await;
    assert_eq!(wiped.status, 200, "{}", wiped.text());

    assert_eq!(stored(&app, member_id).await, Some(ciphertext));
    assert_eq!(
        client.get("/api/amex/status").send().await.json()["autoReconnect"],
        true
    );
}

#[tokio::test]
async fn a_sidecar_redirect_never_carries_the_login_or_the_key_elsewhere() {
    let sidecar = MockServer::start().await;
    let elsewhere = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    Mock::given(method("POST"))
        .and(path("/remote/relogin"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/collect", elsewhere.uri())),
        )
        .mount(&sidecar)
        .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, true).await;

    assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE", "{after}");
    assert!(stored(&app, member_id).await.is_some());
    let leaked = elsewhere.received_requests().await.expect("requests");
    assert!(
        leaked.is_empty(),
        "{} requests followed the redirect",
        leaked.len()
    );
}

#[tokio::test]
async fn without_a_stored_login_the_sidecar_is_never_asked_to_relogin() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    relogin_attempt(&sidecar, json!({ "status": "DONE", "sessionState": "new" })).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;

    let after = sync_expired(&app, &client, member_id, false).await;

    assert_eq!(after["isActive"], false, "{after}");
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    assert!(
        !paths(&sidecar, "POST")
            .await
            .iter()
            .any(|p| p.starts_with("/remote/relogin"))
    );
}

#[tokio::test]
async fn unreadable_stored_credentials_are_cleared() {
    for damaged in [Some(r#"{"login":"x"}"#), None] {
        let sidecar = MockServer::start().await;
        expiring_accounts(&sidecar).await;
        relogin_attempt(&sidecar, json!({ "status": "DONE", "sessionState": "new" })).await;
        let app = docker_app(&sidecar.uri()).await;
        let (client, member_id) = admin(&app).await;
        super::support::store_session(&app, BANK, member_id, "old").await;
        // Incomplete JSON, then a ciphertext that no longer decrypts.
        let ciphertext = damaged.map_or_else(
            || "not-a-ciphertext".to_owned(),
            |plain| app.state.crypto.encrypt(plain).unwrap(),
        );
        picsou::db::query("UPDATE sidecar_session SET encrypted_credentials = $1")
            .bind(ciphertext)
            .execute(&app.state.db)
            .await
            .unwrap();

        client.post("/api/amex/sync").send().await;
        settle(&app).await;

        let after = client.get("/api/amex/status").send().await.json();
        assert_eq!(after["lastSyncError"], "SESSION_EXPIRED", "{after}");
        assert_eq!(after["autoReconnect"], false);
        assert!(stored(&app, member_id).await.is_none());
        assert!(
            !paths(&sidecar, "POST")
                .await
                .iter()
                .any(|p| p.starts_with("/remote/relogin"))
        );
    }
}

#[tokio::test]
async fn the_stored_login_survives_a_new_manual_login() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    let before = stored(&app, member_id).await.expect("stored");

    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-keep", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/remote-keep"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "DONE", "sessionState": "new" })),
        )
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/accounts", card_accounts()).await;
    assert_eq!(
        client.post("/api/amex/webview/start").send().await.status,
        200
    );
    let done = client
        .get("/api/amex/webview/status/remote-keep")
        .send()
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    settle(&app).await;

    assert_eq!(stored(&app, member_id).await, Some(before));
    let status = client.get("/api/amex/status").send().await.json();
    assert_eq!(status["autoReconnect"], true);
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
}

#[tokio::test]
async fn credentials_stored_while_a_relogin_is_pending_survive_its_refusal() {
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    answer(
        &sidecar,
        "/remote/relogin",
        json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "FAILED", "errorCode": "INVALID_CREDENTIALS" }))
                .set_delay(std::time::Duration::from_millis(1500)),
        )
        .mount(&sidecar)
        .await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    assert_eq!(
        client.post("/api/amex/sync").send().await.status,
        202,
        "queued"
    );

    for _ in 0..50 {
        if paths(&sidecar, "POST")
            .await
            .iter()
            .any(|p| p == "/remote/relogin")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let replaced = client
        .put("/api/amex/auto-reconnect")
        .json(&json!({ "login": "replacement-user", "password": "replacement-pass" }))
        .send()
        .await;
    assert_eq!(replaced.status, 200, "{}", replaced.text());
    settle(&app).await;

    let after = client.get("/api/amex/status").send().await.json();
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED", "{after}");
    assert_eq!(after["autoReconnect"], true, "{after}");
    let kept = stored(&app, member_id).await.expect("replacement survives");
    let plain: serde_json::Value =
        serde_json::from_str(&app.state.crypto.decrypt(&kept).unwrap()).unwrap();
    assert_eq!(
        plain,
        json!({ "login": "replacement-user", "password": "replacement-pass" })
    );
}

/// Credential writes lock the member row, then the session row. The manual-login completion
/// used to read the session first and then needed the member for the reinsert's foreign key,
/// so it crossed a PUT/DELETE holding the member and waiting for the session: a deadlock on
/// PostgreSQL. SQLite serializes writers behind one gate and has no row locks to cross.
#[tokio::test]
async fn manual_login_completion_takes_the_member_lock_before_the_session() {
    if picsou::testing::is_sqlite_test_db() {
        return;
    }
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-order", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/remote-order"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "DONE", "sessionState": "new" })),
        )
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/accounts", card_accounts()).await;
    assert_eq!(
        client.post("/api/amex/webview/start").send().await.status,
        200
    );

    // A credential write in flight: it holds the member and is about to take the session.
    let mut tx = app.state.db.begin().await.unwrap();
    let _: i64 = picsou::db::query_scalar("SELECT id FROM family_member WHERE id = $1 FOR UPDATE")
        .bind(member_id)
        .fetch_one(&mut tx)
        .await
        .unwrap();
    let poller = client.clone();
    let completion = tokio::spawn(async move {
        poller
            .get("/api/amex/webview/status/remote-order")
            .send()
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!completion.is_finished(), "completion waits for the member");

    let locked = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        picsou::db::query_scalar::<i64>(
            "SELECT id FROM sidecar_session WHERE bank = 'AMEX' AND member_id = $1 FOR UPDATE",
        )
        .bind(member_id)
        .fetch_one(&mut tx),
    )
    .await
    .expect("the session is not held by a completion waiting on the member");
    locked.expect("session lock: no deadlock");
    tx.commit().await.unwrap();

    let done = tokio::time::timeout(std::time::Duration::from_secs(10), completion)
        .await
        .expect("completion ends once the member is free")
        .unwrap();
    assert_eq!(done.status, 200, "{}", done.text());
    settle(&app).await;
}

async fn forgetting_profile(sidecar: &MockServer) -> Arc<Mutex<Vec<std::time::Instant>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(move |_: &wiremock::Request| {
            log.lock().unwrap().push(std::time::Instant::now());
            ResponseTemplate::new(204)
        })
        .mount(sidecar)
        .await;
    asked
}

async fn wait_for_post(sidecar: &MockServer, wanted: &str) {
    for _ in 0..100 {
        if paths(sidecar, "POST").await.iter().any(|p| p == wanted) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the sidecar never received {wanted}");
}

/// A disconnect forgets the member's profile on the sidecar. An automatic relogin whose start is
/// still in flight would create that profile after the forget, and type the credentials into it.
/// The disconnect therefore waits for the start to be answered, so the forget reaches the
/// sidecar after the attempt exists and cancels it.
#[tokio::test]
async fn a_disconnect_waits_for_an_automatic_relogin_start_before_forgetting_the_profile() {
    let start_delay = std::time::Duration::from_millis(1500);
    let sidecar = MockServer::start().await;
    expiring_accounts(&sidecar).await;
    let start_asked = Arc::new(Mutex::new(None));
    let log = Arc::clone(&start_asked);
    Mock::given(method("POST"))
        .and(path("/remote/relogin"))
        .respond_with(move |_: &wiremock::Request| {
            *log.lock().unwrap() = Some(std::time::Instant::now());
            ResponseTemplate::new(200)
                .set_body_json(json!({ "processId": "relogin-1", "status": "WAITING_LOGIN" }))
                .set_delay(start_delay)
        })
        .mount(&sidecar)
        .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/relogin-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "CANCELLED" })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/remote/cancel/relogin-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "cancelled": true })))
        .mount(&sidecar)
        .await;
    let forgotten = forgetting_profile(&sidecar).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    assert_eq!(client.post("/api/amex/sync").send().await.status, 202);
    wait_for_post(&sidecar, "/remote/relogin").await;

    let cleared = client.delete("/api/amex/session").send().await;
    assert_eq!(cleared.status, 204, "{}", cleared.text());
    settle(&app).await;

    let start_asked = start_asked.lock().unwrap().expect("start requested");
    let forget_asked = *forgotten
        .lock()
        .unwrap()
        .first()
        .expect("profile forgotten");
    assert!(
        forget_asked >= start_asked + start_delay,
        "the forget reached the sidecar {:?} after the start, before it was answered",
        forget_asked.duration_since(start_asked)
    );
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

/// A disconnect that lands while the sync is still reading with the expired session leaves the
/// sync nothing to log in with: no relogin is sent, so no profile is created after the forget.
#[tokio::test]
async fn a_disconnect_during_the_read_sends_no_automatic_relogin() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "detail": "SESSION_EXPIRED" }))
                .set_delay(std::time::Duration::from_millis(1500)),
        )
        .mount(&sidecar)
        .await;
    relogin_attempt(&sidecar, json!({ "status": "DONE", "sessionState": "new" })).await;
    let forgotten = forgetting_profile(&sidecar).await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "old").await;
    assert_eq!(enable(&client).await.status, 200);
    assert_eq!(client.post("/api/amex/sync").send().await.status, 202);
    wait_for_post(&sidecar, "/accounts").await;

    let cleared = client.delete("/api/amex/session").send().await;
    assert_eq!(cleared.status, 204, "{}", cleared.text());
    settle(&app).await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

    let posts = paths(&sidecar, "POST").await;
    assert!(!posts.iter().any(|p| p == "/remote/relogin"), "{posts:?}");
    assert_eq!(forgotten.lock().unwrap().len(), 1);
    assert!(session_of(&app, BANK, member_id).await.is_none());
}
