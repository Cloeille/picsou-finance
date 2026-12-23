//! The Revolut remote-browser login on server and Docker installs: the sidecar's `/remote/*`
//! paths, and the WebSocket relay of its display to the member's browser.

use std::sync::{Arc, Mutex};

use futures::{SinkExt, StreamExt};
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

use super::support::{admin, answer, member, settle};

const URL: &str = "REVOLUT_AUTH_URL";
const KEY: &str = "remote-test-key";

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

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

async fn view(
    app: &picsou::testing::TestApp,
    client: &picsou::testing::Client,
    process_id: &str,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let url = format!(
        "{}/api/revolut/webview/view/{process_id}",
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

/// Path, sidecar key and subprotocol of each WebSocket handshake the fake received.
type Handshakes = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

/// A sidecar that speaks both `/remote/start` (plain HTTP) and `/remote/view/{id}` (WebSocket) on
/// one port, as the real one does. The WebSocket sends `from-sidecar` first and echoes every
/// binary frame prefixed with `echo:`.
struct FakeSidecar {
    url: String,
    handshake: Handshakes,
}

async fn fake_sidecar(process_id: &'static str) -> FakeSidecar {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let handshake: Handshakes = Arc::new(Mutex::new(Vec::new()));
    let seen = handshake.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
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
            });
        }
    });
    FakeSidecar { url, handshake }
}

#[tokio::test]
async fn docker_start_sends_the_remote_path_the_member_profile_and_the_viewport() {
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
        .post("/api/revolut/webview/start")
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

    let started = client.post("/api/revolut/webview/start").send().await;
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
        .post("/api/revolut/webview/start")
        .body("application/json", "{not json")
        .send()
        .await;
    assert_eq!(started.status, 400, "{}", started.text());
}

#[tokio::test]
async fn docker_status_advertises_the_interactive_login_and_stays_disconnected_without_a_session() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    let status = client.get("/api/revolut/status").send().await.json();
    assert_eq!(status["webviewLoginSupported"], true);
    assert_eq!(status["remoteLogin"], true);
    assert_eq!(status["remembered"], false);
}

#[tokio::test]
async fn docker_status_done_stores_the_session_and_queues_the_harvest() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "other-remote").await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-3", "status": "WAITING_LOGIN" }),
    )
    .await;
    assert_eq!(
        client
            .post("/api/revolut/webview/start")
            .send()
            .await
            .status,
        200
    );

    // Another member cannot poll the attempt.
    assert_eq!(
        other
            .get("/api/revolut/webview/status/remote-3")
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );

    Mock::given(method("GET"))
        .and(path("/remote/status/remote-3"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "FETCHING" })))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    let fetching = client
        .get("/api/revolut/webview/status/remote-3")
        .send()
        .await;
    assert_eq!(fetching.json()["status"], "FETCHING");

    Mock::given(method("GET"))
        .and(path("/remote/status/remote-3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "DONE" })))
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/sync", json!({ "accounts": [] })).await;

    let done = client
        .get("/api/revolut/webview/status/remote-3")
        .send()
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(done.json()["status"], "SYNCING");
    assert_eq!(done.json()["session"]["connected"], true);
    assert_eq!(done.json()["session"]["webviewLoginSupported"], true);
    settle(&app).await;

    let calls = sidecar.received_requests().await.expect("requests");
    assert!(
        calls
            .iter()
            .any(|r| r.method.as_str() == "POST" && r.url.path() == "/sync"),
        "the queued discovery called /sync"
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
    client.post("/api/revolut/webview/start").send().await;
    let cancelled = client
        .post("/api/revolut/webview/cancel/remote-4")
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
    client.post("/api/revolut/webview/start").send().await;

    // Eight minutes away approving in the phone app: past the Desktop's six, inside the sidecar's ten.
    app.clock.advance(std::time::Duration::from_secs(8 * 60));
    let waiting = client
        .get("/api/revolut/webview/status/remote-5")
        .send()
        .await;
    assert_eq!(waiting.status, 200, "{}", waiting.text());
    assert_eq!(waiting.json()["status"], "WAITING_LOGIN");

    app.clock.advance(std::time::Duration::from_secs(4 * 60));
    let expired = client
        .get("/api/revolut/webview/status/remote-5")
        .send()
        .await;
    assert_ne!(expired.status, 200);
}

#[tokio::test]
async fn a_fetching_attempt_outlives_the_ten_minutes_the_sidecar_suspends_its_ttl_for() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-fetch", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/remote-fetch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "FETCHING" })))
        .mount(&sidecar)
        .await;
    client.post("/api/revolut/webview/start").send().await;

    // The member signed in two minutes in: the sidecar now harvests, its own clock stopped.
    app.clock.advance(std::time::Duration::from_secs(2 * 60));
    let fetching = client
        .get("/api/revolut/webview/status/remote-fetch")
        .send()
        .await;
    assert_eq!(fetching.json()["status"], "FETCHING");

    // Past the 660 s of an attempt still waiting for the member, inside the harvest's 900 s.
    app.clock.advance(std::time::Duration::from_secs(9 * 60));
    let still = client
        .get("/api/revolut/webview/status/remote-fetch")
        .send()
        .await;
    assert_eq!(still.status, 200, "{}", still.text());
    assert_eq!(still.json()["status"], "FETCHING");
}

#[tokio::test]
async fn polling_a_fetching_attempt_does_not_keep_it_alive_past_its_harvest_bound() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "remote-bound", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/remote-bound"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "FETCHING" })))
        .mount(&sidecar)
        .await;
    client.post("/api/revolut/webview/start").send().await;

    // First FETCHING poll at 2 min fixes the bound at 2 + 16 min; a poll at 12 min must not move it.
    app.clock.advance(std::time::Duration::from_secs(2 * 60));
    let first = client
        .get("/api/revolut/webview/status/remote-bound")
        .send()
        .await;
    assert_eq!(first.json()["status"], "FETCHING");
    app.clock.advance(std::time::Duration::from_secs(10 * 60));
    let again = client
        .get("/api/revolut/webview/status/remote-bound")
        .send()
        .await;
    assert_eq!(again.json()["status"], "FETCHING");

    // 19 min: past the bound the first poll set, though within 16 min of the last poll.
    app.clock.advance(std::time::Duration::from_secs(7 * 60));
    let relogged = app.login_admin().await;
    let expired = relogged
        .get("/api/revolut/webview/status/remote-bound")
        .send()
        .await;
    assert_eq!(
        expired.json()["code"],
        "AUTH_ATTEMPT_EXPIRED",
        "{}",
        expired.text()
    );
}

#[tokio::test]
async fn forgetting_the_connection_forgets_the_member_profile_and_the_sidecar_session() {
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
    Mock::given(method("DELETE"))
        .and(path(format!("/session/{member_id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "cleared": true })))
        .expect(1)
        .mount(&sidecar)
        .await;

    assert_eq!(
        client.delete("/api/revolut/session").send().await.status,
        204
    );
    sidecar.verify().await;
}

#[tokio::test]
async fn forgetting_succeeds_when_the_sidecar_refuses_the_profile_deletion() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (client, _) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&sidecar)
        .await;
    assert_eq!(
        client.delete("/api/revolut/session").send().await.status,
        204
    );
}

#[tokio::test]
async fn desktop_keeps_the_webview_paths_and_has_no_remote_view_or_profile_calls() {
    let sidecar = MockServer::start().await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, member_id) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/webview/start"))
        .and(body_json(json!({ "memberId": member_id.to_string() })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "wv-1", "status": "WAITING_LOGIN"
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    let started = client
        .post("/api/revolut/webview/start")
        .json(&json!({ "viewport": { "width": 412, "height": 860 } }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(
        started.json(),
        json!({ "processId": "wv-1", "status": "WAITING_LOGIN" })
    );
    let status = client.get("/api/revolut/status").send().await.json();
    assert!(status.get("remoteLogin").is_none(), "{status}");

    assert_eq!(
        client.delete("/api/revolut/session").send().await.status,
        204
    );
    assert!(
        sidecar
            .received_requests()
            .await
            .expect("requests")
            .iter()
            .all(|r| !r.url.path().starts_with("/remote")),
        "Desktop talks to /webview only"
    );
    let refused = view(&app, &client, "wv-1").await.expect_err("404");
    assert_eq!(refused_with(refused), 404);
}

#[tokio::test]
async fn the_view_relays_bytes_both_ways_and_presents_the_sidecar_key() {
    let sidecar = fake_sidecar("remote-6").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    let started = client.post("/api/revolut/webview/start").send().await;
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
}

#[tokio::test]
async fn another_member_gets_404_on_the_view_and_the_sidecar_is_never_called() {
    let sidecar = fake_sidecar("remote-7").await;
    let app = docker_app(&sidecar.url).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "other-view").await;
    assert_eq!(
        client
            .post("/api/revolut/webview/start")
            .send()
            .await
            .status,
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
        "{}/api/revolut/webview/view/remote-8",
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
    client.post("/api/revolut/webview/start").send().await;
    let url = format!(
        "{}/api/revolut/webview/view/remote-9",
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
async fn reconcile_keeps_the_members_with_a_revolut_session_and_nobody_else() {
    let sidecar = MockServer::start().await;
    let app = docker_app(&sidecar.uri()).await;
    let (_, admin_id) = admin(&app).await;
    let (_, without_session) = member(&app, "without-session").await;
    picsou::db::query(
        "INSERT INTO revolut_session (member_id, credentials_enc, remember_credentials, last_synced_at, created_at, updated_at) \
         VALUES ($1, NULL, FALSE, NULL, $2, $2)",
    )
    .bind(admin_id)
    .bind(app.state.clock.now())
    .execute(&app.state.db)
    .await
    .expect("session row");
    Mock::given(method("POST"))
        .and(path("/remote/reconcile"))
        .and(header("X-Picsou-Sidecar-Key", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "deleted": 2 })))
        .mount(&sidecar)
        .await;

    let deleted = picsou::connectors::revolut::reconcile_remote_profiles(&app.state).await;

    assert_eq!(deleted, Some(2));
    assert_eq!(
        reconcile_requests(&sidecar).await,
        vec![json!({ "keep": [format!("member-{admin_id}")] })]
    );
    assert_ne!(admin_id, without_session);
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
        picsou::connectors::revolut::reconcile_remote_profiles(&app.state).await,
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
