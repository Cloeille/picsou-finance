//! TradeRepublicController, TradeRepublicSyncService and TradeRepublicAdapter over HTTP: the
//! tr-auth sidecar stubbed with wiremock, TR's WebSocket with a local stub server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use picsou::connectors::trade_republic::ws::{self, Message};
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, assert_left_alone, count, d, edit_account, fail, keep_by_hand,
    member, session_of, settle,
};

const URL: &str = "TR_AUTH_URL";
const BANK: SidecarBank = SidecarBank::TradeRepublic;

/// What the stub WebSocket answers each subscription with.
#[derive(Clone, Default)]
struct TrSocket {
    /// Frame after the id ("A {...}" or "E {...}") per secAccNo.
    portfolios: HashMap<String, String>,
    /// instrument answer per ISIN; an absent one answers {"exchangeIds":["LSX"]}.
    instruments: HashMap<String, String>,
    /// last price, or whole answer, per ticker id (ISIN.venue); an absent one answers FORBIDDEN.
    prices: HashMap<String, String>,
    /// availableCash answer per cash account number, the global one under "".
    cash: HashMap<String, String>,
    auth_error: bool,
}

impl TrSocket {
    fn answer(&self, message: &str) -> Option<String> {
        if message.starts_with("connect ") {
            return Some("connected".to_owned());
        }
        let mut parts = message.splitn(3, ' ');
        let (_, id, payload) = (parts.next()?, parts.next()?, parts.next()?);
        let sub: Value = serde_json::from_str(payload).ok()?;
        if self.auth_error {
            return Some(format!(
                r#"{id} E {{"errors":[{{"errorCode":"AUTHENTICATION_ERROR"}}]}}"#
            ));
        }
        Some(match sub["type"].as_str()? {
            "availableCash" => {
                let key = sub["accountNumber"].as_str().unwrap_or("");
                let answer = self.cash.get(key)?;
                if answer.starts_with("A ") || answer.starts_with("E ") {
                    format!("{id} {answer}")
                } else {
                    format!("{id} A {answer}")
                }
            }
            "compactPortfolioByType" => {
                format!("{id} {}", self.portfolios.get(sub["secAccNo"].as_str()?)?)
            }
            "instrument" => {
                let isin = sub["id"].as_str()?;
                let answer = self
                    .instruments
                    .get(isin)
                    .cloned()
                    .unwrap_or_else(|| r#"{"exchangeIds":["LSX"]}"#.to_owned());
                format!("{id} A {answer}")
            }
            "ticker" => match self.prices.get(sub["id"].as_str()?) {
                Some(answer) if answer.starts_with('{') => format!("{id} A {answer}"),
                Some(price) => {
                    let quote = json!({ "price": price });
                    let ticker = json!({ "bid": quote, "ask": quote, "last": quote });
                    format!("{id} A {ticker}")
                }
                None => format!(r#"{id} E {{"errors":[{{"errorCode":"FORBIDDEN"}}]}}"#),
            },
            _ => return None,
        })
    }
}

/// Serves \`socket\` on a local port; returns its ws:// URL and the handshake Cookie headers seen.
async fn serve(socket: TrSocket) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let cookies = Arc::new(Mutex::new(Vec::new()));
    let seen = cookies.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let socket = socket.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read_exact(&mut byte).await.is_err() {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let header = |name: &str| {
                    head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case(name)
                            .then(|| v.trim().to_owned())
                    })
                };
                seen.lock()
                    .unwrap()
                    .push(header("cookie").unwrap_or_default());
                let key = header("sec-websocket-key").unwrap_or_default();
                let response = format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                    ws::accept_key(&key)
                );
                if stream.write_all(response.as_bytes()).await.is_err() {
                    return;
                }
                while let Ok(message) = ws::read_message(&mut stream).await {
                    let Message::Text(text) = message else {
                        return;
                    };
                    if let Some(reply) = socket.answer(&text)
                        && ws::write_frame(&mut stream, ws::OP_TEXT, reply.as_bytes(), false)
                            .await
                            .is_err()
                    {
                        return;
                    }
                }
            });
        }
    });
    (url, cookies)
}

fn claims(owner: Value) -> Value {
    json!({ "act": { "acc": { "owner": owner } } })
}

async fn mount_session(sidecar: &MockServer, owner: Value) {
    answer(
        sidecar,
        "/session",
        json!({ "sessionToken": "live-token", "claims": claims(owner) }),
    )
    .await;
}

async fn mount_export(sidecar: &MockServer, csv: &str) {
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(csv.to_owned(), "text/csv"))
        .mount(sidecar)
        .await;
}

const HEADER: &str = "datetime,date,account_type,category,type,asset_class,name,symbol,shares,price,amount,fee,tax,currency,original_amount,original_currency,fx_rate,description,transaction_id";

fn export(rows: &[&str]) -> String {
    let mut lines = vec![HEADER.to_owned()];
    lines.extend(rows.iter().map(|r| (*r).to_owned()));
    lines.join("\n")
}

async fn app(sidecar: &MockServer, socket: TrSocket) -> (TestApp, Arc<Mutex<Vec<String>>>) {
    let app = app_with_sidecar(URL, sidecar).await;
    let (url, cookies) = serve(socket).await;
    app.state.connectors.trade_republic.set_ws_url(url);
    (app, cookies)
}

async fn store_state(
    app: &TestApp,
    member_id: i64,
    plain: &str,
    active: bool,
    status: &str,
) -> i64 {
    let encrypted = app.state.crypto.encrypt(plain).unwrap();
    picsou::db::query_scalar(
        "INSERT INTO sidecar_session (bank, member_id, session_state, last_validated_at, is_active, sync_status) \
         VALUES ('TRADE_REPUBLIC', $1, $2, now(), $3, $4) RETURNING id",
    )
    .bind(member_id)
    .bind(encrypted)
    .bind(active)
    .bind(status)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn sync(app: &TestApp, client: &Client) -> Value {
    let queued = client.post("/api/tr/sync").send().await;
    assert_eq!(queued.status, 200, "{}", queued.text());
    settle(app).await;
    client.get("/api/tr/status").send().await.json()
}

async fn account(
    app: &TestApp,
    member_id: i64,
    external_id: &str,
) -> Option<(i64, String, String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT id, name, type::text, current_balance, cash_balance FROM account \
         WHERE external_account_id = $1 AND member_id = $2 AND deleted_at IS NULL",
    )
    .bind(external_id)
    .bind(member_id)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

async fn holdings(
    app: &TestApp,
    account_id: i64,
) -> Vec<(
    String,
    Decimal,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
)> {
    picsou::db::query_as(
        "SELECT ticker, quantity, average_buy_in, current_price, provider_value_eur FROM account_holding \
         WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

fn multipart(csv: &str) -> (&'static str, String) {
    (
        "multipart/form-data; boundary=XyZ",
        format!(
            "--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"export.csv\"\r\nContent-Type: text/csv\r\n\r\n{csv}\r\n--XyZ--\r\n"
        ),
    )
}

async fn upload(client: &Client, path: &str, csv: &str) -> picsou::testing::Response {
    let (content_type, body) = multipart(csv);
    client.post(path).body(content_type, body).send().await
}

fn securities_socket(portfolio: &str) -> TrSocket {
    TrSocket {
        portfolios: HashMap::from([("SEC1".to_owned(), portfolio.to_owned())]),
        cash: HashMap::from([(
            String::new(),
            r#"[{"accountNumber":"CASH1","currencyId":"EUR","amount":100}]"#.to_owned(),
        )]),
        ..TrSocket::default()
    }
}

fn default_owner() -> Value {
    json!({ "default": { "sec": ["SEC1"], "cash": ["CASH1"] } })
}

#[tokio::test]
async fn status_without_a_session_is_inactive_and_idle() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client.get("/api/tr/status").send().await;

    assert_eq!(response.status, 200);
    assert_eq!(
        response.json(),
        json!({ "isActive": false, "syncStatus": "IDLE" })
    );
}

#[tokio::test]
async fn initiate_relays_the_flow_and_the_countdown() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(
            json!({ "phoneNumber": "+33612345678", "pin": "a long password!!" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "p-1", "flow": "confirmInApp", "countdownInSeconds": 120
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let response = client
        .post("/api/tr/auth/initiate")
        .json(&json!({ "phoneNumber": "+33612345678", "pin": "a long password!!" }))
        .send()
        .await;

    assert_eq!(response.status, 200);
    assert_eq!(
        response.json(),
        json!({
            "processId": "p-1", "flow": "confirmInApp", "countdownInSeconds": 120,
            "startedAt": "2026-01-15T10:00:00Z"
        })
    );
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

/// A page that lost the answer of `complete` reads the status: only the session of its own login
/// may look like it, not the one it replaces, whatever its syncs (#1476).
#[tokio::test]
async fn the_status_dates_the_session_from_its_login_so_an_older_one_is_told_apart() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/session", 503, json!({})).await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "flow": "confirmInApp", "countdownInSeconds": 120 }),
    )
    .await;
    answer(
        &sidecar,
        "/complete",
        json!({ "sessionState": "plain-state" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;
    // The fixture leaves the date to the database, which reads the real clock.
    picsou::db::query("UPDATE sidecar_session SET created_at = $1")
        .bind(app.state.clock.now())
        .execute(&app.state.db)
        .await
        .unwrap();
    let at = |value: &Value, field: &str| {
        chrono::DateTime::parse_from_rfc3339(value[field].as_str().expect(field)).unwrap()
    };
    app.clock.advance(std::time::Duration::from_secs(60));

    let attempt = client
        .post("/api/tr/auth/initiate")
        .json(&json!({ "phoneNumber": "+33612345678", "pin": "1234" }))
        .send()
        .await
        .json();
    app.clock.advance(std::time::Duration::from_secs(30));
    let resynced = sync(&app, &client).await;
    assert_eq!(resynced["isActive"], true);
    assert!(at(&resynced, "connectedAt") < at(&attempt, "startedAt"));

    let completed = client
        .post("/api/tr/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(&app).await;
    let connected = client.get("/api/tr/status").send().await.json();
    assert!(at(&connected, "connectedAt") >= at(&attempt, "startedAt"));
}

#[tokio::test]
async fn initiate_maps_the_sidecar_codes() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/initiate", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/tr/auth/initiate")
        .json(&json!({ "phoneNumber": "+33612345678", "pin": "1234" }))
        .send()
        .await;

    assert_eq!(response.status, 422);
    assert_eq!(response.json()["code"], "INVALID_CREDENTIALS");
}

#[tokio::test]
async fn a_blank_process_id_is_a_format_change() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": " ", "flow": "otp" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/tr/auth/initiate")
        .json(&json!({ "phoneNumber": "+33612345678", "pin": "1234" }))
        .send()
        .await;

    assert_eq!(response.status, 422);
    assert_eq!(response.json()["code"], "UPSTREAM_FORMAT_CHANGED");
}

#[tokio::test]
async fn reconnect_uses_the_stored_phone_of_a_deactivated_session_and_status_masks_it() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(
            json!({ "phoneNumber": "+33612345699", "pin": "4321" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "p-2", "flow": "authenticator", "countdownInSeconds": 30
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_state(
        &app,
        member_id,
        r#"{"refresh":"r","phone":" +33612345699 "}"#,
        false,
        "IDLE",
    )
    .await;

    let status = client.get("/api/tr/status").send().await.json();
    let response = client
        .post("/api/tr/auth/reconnect")
        .json(&json!({ "pin": "4321" }))
        .send()
        .await;

    assert_eq!(status["maskedPhone"], "+33 * ** ** ** 99");
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["flow"], "authenticator");
}

#[tokio::test]
async fn reconnect_without_a_stored_phone_is_a_409() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, r#"{"refresh":"r"}"#, true, "IDLE").await;

    let response = client
        .post("/api/tr/auth/reconnect")
        .json(&json!({ "pin": "1234" }))
        .send()
        .await;

    assert_eq!(response.status, 409);
    assert_eq!(response.json()["code"], "INVALID_SESSION_STATE");
    assert!(
        client
            .get("/api/tr/status")
            .send()
            .await
            .json()
            .get("maskedPhone")
            .is_none()
    );
}

#[tokio::test]
async fn validation_runs_before_the_auth_budget_which_initiate_and_reconnect_share() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for _ in 0..5 {
        let invalid = client
            .post("/api/tr/auth/initiate")
            .json(&json!({ "phoneNumber": "", "pin": "" }))
            .send()
            .await;
        assert_eq!(invalid.status, 422);
        assert!(invalid.json()["errors"].is_object());
    }
    for _ in 0..2 {
        let counted = client
            .post("/api/tr/auth/initiate")
            .json(&json!({ "phoneNumber": "+33612345678", "pin": "1234" }))
            .send()
            .await;
        assert_eq!(counted.status, 422);
    }
    assert_eq!(
        client
            .post("/api/tr/auth/reconnect")
            .json(&json!({ "pin": "1234" }))
            .send()
            .await
            .status,
        409
    );

    let limited = client
        .post("/api/tr/auth/reconnect")
        .json(&json!({ "pin": "1234" }))
        .send()
        .await;

    assert_eq!(limited.status, 429);
    assert_eq!(
        limited.json()["detail"],
        "Too many authentication attempts. Please wait before trying again."
    );
}

#[tokio::test]
async fn complete_accepts_four_or_six_digits_or_no_code_only() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/complete", 410, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for tan in [json!(null), json!("1234"), json!("123456")] {
        let response = client
            .post("/api/tr/auth/complete")
            .json(&json!({ "processId": "p-1", "tan": tan }))
            .send()
            .await;
        assert_eq!(response.status, 422);
        assert_eq!(response.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    }
    for tan in ["12345", "12a4", "1234567"] {
        let response = client
            .post("/api/tr/auth/complete")
            .json(&json!({ "processId": "p-1", "tan": tan }))
            .send()
            .await;
        assert_eq!(
            response.json()["errors"]["tan"],
            r#"must match "\d{4}|\d{6}""#
        );
    }
}

#[tokio::test]
async fn ten_syncs_are_permitted_then_the_eleventh_is_rate_limited() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for _ in 0..10 {
        assert_eq!(client.post("/api/tr/sync").send().await.status, 422);
    }

    let limited = client.post("/api/tr/sync").send().await;

    assert_eq!(limited.status, 429);
    assert_eq!(
        limited.json()["detail"],
        "Too many Trade Republic synchronization requests. Please wait before retrying."
    );
}

#[tokio::test]
async fn complete_stores_the_session_lifts_tombstones_and_runs_the_first_import() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(json!({ "processId": "p-1", "tan": null })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "plain-state" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    mount_session(&sidecar, default_owner()).await;
    mount_export(
        &sidecar,
        &export(&["2025-12-01T10:00:00Z,2025-12-01,DEFAULT,TRADING,BUY,STOCK,Acme,ACM,2,100,-200.00,0,0,EUR,,,,,tx-1"]),
    )
    .await;
    let socket = securities_socket(
        r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"US0000000001","netSize":"2","averageBuyIn":"90"}]}]}"#,
    );
    let socket = TrSocket {
        prices: HashMap::from([("US0000000001.LSX".to_owned(), "100".to_owned())]),
        ..socket
    };
    let (app, cookies) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at, deleted_at) VALUES ($1, 'TR Titres', 'COMPTE_TITRES', \
         'Trade Republic', 'EUR', 0, 'tr_securities', false, '#3b82f6', now(), now(), now())",
    )
    .bind(member_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    let response = client
        .post("/api/tr/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["isActive"], true);
    let status = client.get("/api/tr/status").send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "plain-state"
    );
    assert_eq!(
        cookies.lock().unwrap().as_slice(),
        ["tr_session=live-token"]
    );
    let (securities, name, _, balance, _) = account(&app, member_id, "tr_securities")
        .await
        .expect("restored");
    assert_eq!((name.as_str(), balance), ("TR Titres", d("200")));
    assert_eq!(
        holdings(&app, securities).await,
        vec![(
            "US0000000001".to_owned(),
            d("2"),
            Some(d("90")),
            Some(d("100")),
            Some(d("200"))
        )]
    );
    let (cash, _, kind, cash_balance, _) = account(&app, member_id, "tr_cash").await.unwrap();
    assert_eq!((kind.as_str(), cash_balance), ("CHECKING", d("100")));
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {cash}")
        )
        .await,
        1
    );
    let sec_amounts: Vec<Decimal> =
        picsou::db::query_scalar("SELECT amount FROM \"transaction\" WHERE account_id = $1")
            .bind(securities)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        sec_amounts.into_iter().filter(|a| *a == d("200")).count(),
        1
    );
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM balance_snapshot WHERE account_id = {securities}")
        )
        .await,
        1
    );
}

/// An illiquid bond's placeholder book is no price, and a private fund is quoted on the venue its
/// instrument answer names. Without one, the read ends without waiting for a price (#1322).
#[tokio::test]
async fn a_placeholder_bond_book_is_ignored_and_a_private_fund_is_priced_on_its_venue() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let mut socket = securities_socket(
        r#"A {"categories":[
            {"categoryType":"bonds","positions":[
                {"isin":"XS0000000001","netSize":"1000","averageBuyIn":"0.967"},
                {"isin":"XS0000000002","netSize":"1000","averageBuyIn":"0.9"}]},
            {"categoryType":"privateMarkets","positions":[
                {"isin":"LU0000000001","instrumentType":"privateFund","netSize":"10","averageBuyIn":"100"},
                {"isin":"LU0000000002","instrumentType":"privateFund","netSize":"5","averageBuyIn":"100"}]}
        ]}"#,
    );
    for (isin, answer) in [
        (
            "XS0000000001",
            r#"{"exchangeIds":["LSX"],"bondInfo":{"currency":"EUR"}}"#,
        ),
        (
            "XS0000000002",
            r#"{"exchangeIds":["LSX"],"bondInfo":{"currency":"EUR"}}"#,
        ),
        ("LU0000000001", r#"{"exchangeIds":["APL"]}"#),
        ("LU0000000002", r#"{"exchangeIds":[]}"#),
    ] {
        socket
            .instruments
            .insert(isin.to_owned(), answer.to_owned());
    }
    for (ticker, answer) in [
        (
            "XS0000000001.LSX",
            r#"{"bid":{"price":"0.75"},"ask":{"price":"2.3"},"last":{"price":"0.75"}}"#,
        ),
        (
            "XS0000000002.LSX",
            r#"{"bid":{"price":"90"},"ask":{"price":"94"},"last":{"price":"92"}}"#,
        ),
        ("LU0000000001.APL", "115.5"),
        // What a guessed venue would answer.
        ("LU0000000002.LSX", "1"),
    ] {
        socket.prices.insert(ticker.to_owned(), answer.to_owned());
    }
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (securities, _, _, balance, _) = account(&app, member_id, "tr_securities").await.unwrap();
    // 1000 x 0.967 at cost + 1000 x 0.92 + 10 x 115.5 + 5 x 100 at cost.
    assert_eq!(balance, d("3542.00"));
    let prices: Vec<(String, Option<Decimal>)> = holdings(&app, securities)
        .await
        .into_iter()
        .map(|line| (line.0, line.3))
        .collect();
    assert_eq!(
        prices,
        [
            ("LU0000000001".to_owned(), Some(d("115.5"))),
            ("LU0000000002".to_owned(), None),
            ("XS0000000001".to_owned(), None),
            ("XS0000000002".to_owned(), Some(d("0.92"))),
        ]
    );
}

#[tokio::test]
async fn a_disconnect_during_the_wait_stores_nothing() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "sessionState": "plain-state" }))
                .set_delay(Duration::from_millis(700)),
        )
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let login = client
        .post("/api/tr/auth/complete")
        .json(&json!({ "processId": "p-1", "tan": "1234" }))
        .send();
    let disconnect = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        client.delete("/api/tr/session").send().await
    };
    let (login, disconnect) = tokio::join!(login, disconnect);

    assert_eq!(disconnect.status, 204);
    assert_eq!(login.status, 422);
    assert_eq!(login.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn a_rejected_second_factor_stores_nothing() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/complete",
        422,
        json!({ "detail": "INVALID_OTP" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let response = client
        .post("/api/tr/auth/complete")
        .json(&json!({ "processId": "p-1", "tan": "1234" }))
        .send()
        .await;

    assert_eq!(response.json()["code"], "INVALID_OTP");
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn a_session_the_sidecar_reports_expired_is_deactivated_not_deleted() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/session", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["isActive"], false);
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert!(session_of(&app, BANK, member_id).await.is_some());
}

#[tokio::test]
async fn a_transient_sidecar_failure_keeps_the_session_connected() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/session", 503, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["isActive"], true);
    assert_eq!(status["lastSyncError"], "UPSTREAM_UNAVAILABLE");
}

#[tokio::test]
async fn a_token_trade_republic_refuses_fails_the_sync_but_keeps_the_session() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    let socket = TrSocket {
        auth_error: true,
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(
        (status["isActive"].clone(), status["lastSyncError"].clone()),
        (json!(true), json!("UPSTREAM_UNAVAILABLE"))
    );
    assert!(account(&app, member_id, "tr_cash").await.is_none());
}

#[tokio::test]
async fn sync_merges_duplicate_tickers_scales_bonds_splits_crypto_and_stores_the_pea_pocket() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": { "sec": ["PEA1"], "cash": ["PCASH"] }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            (
                "SEC1".to_owned(),
                r#"A {"categories":[
                    {"categoryType":"stocksAndETFs","positions":[
                        {"isin":"IE0000000001","netSize":"10","averageBuyIn":"10"},
                        {"isin":"IE0000000002","netSize":"30","averageBuyIn":"20"}]},
                    {"categoryType":"bonds","positions":[{"isin":"DE0000000003","netSize":"1000","averageBuyIn":"0.95"}]},
                    {"categoryType":"cryptos","positions":[{"isin":"XF000BTC0017","netSize":"0.5","averageBuyIn":"30000"}]}
                ]}"#
                    .replace('\n', ""),
            ),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
        ]),
        instruments: HashMap::from([
            ("XF000BTC0017".to_owned(), r#"{"exchangeIds":["BHS"]}"#.to_owned()),
            ("DE0000000003".to_owned(), r#"{"exchangeIds":["LSX"],"bondInfo":{"currency":"EUR"}}"#.to_owned()),
        ]),
        prices: HashMap::from([
            ("IE0000000001.LSX".to_owned(), "12".to_owned()),
            ("DE0000000003.LSX".to_owned(), "98.25".to_owned()),
            ("XF000BTC0017.BHS".to_owned(), "60000".to_owned()),
        ]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":"55.5"}]"#.to_owned()),
            ("PCASH".to_owned(), r#"{"value":"250"}"#.to_owned()),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (securities, _, _, balance, _) = account(&app, member_id, "tr_securities").await.unwrap();
    // 10 x 12 priced + 30 x 20 at cost + 1000 x 0.9825 bond.
    assert_eq!(balance, d("1702.50"));
    let lines = holdings(&app, securities).await;
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(
        lines[0],
        (
            "DE0000000003".to_owned(),
            d("1000"),
            Some(d("0.95")),
            Some(d("0.9825")),
            Some(d("982.50"))
        )
    );
    assert_eq!(
        lines[2],
        (
            "IE0000000002".to_owned(),
            d("30"),
            Some(d("20")),
            None,
            Some(d("600.00"))
        )
    );
    let isins: Vec<(String, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(securities)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        isins,
        vec![
            ("DE0000000003".into(), Some("DE0000000003".into())),
            ("IE0000000001".into(), Some("IE0000000001".into())),
            ("IE0000000002".into(), Some("IE0000000002".into())),
        ]
    );
    let (crypto, name, kind, crypto_balance, _) =
        account(&app, member_id, "tr_crypto").await.unwrap();
    assert_eq!(
        (name.as_str(), kind.as_str(), crypto_balance),
        ("TR Crypto", "CRYPTO", d("30000.00"))
    );
    assert_eq!(holdings(&app, crypto).await[0].3, Some(d("60000")));
    let crypto_isins: Vec<Option<String>> = picsou::db::query_scalar(
        "SELECT isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(crypto)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        crypto_isins,
        vec![None],
        "TR crypto pseudo-ISINs must never be stored on crypto holdings"
    );
    let (_, pea_name, _, pea_balance, pea_cash) = account(&app, member_id, "tr_pea").await.unwrap();
    assert_eq!(
        (pea_name.as_str(), pea_balance, pea_cash),
        ("TR PEA", d("250"), Some(d("250")))
    );
    assert_eq!(
        account(&app, member_id, "tr_cash").await.unwrap().3,
        d("55.5")
    );
}

#[tokio::test]
async fn duplicate_ticker_merge_keeps_the_first_valid_isin() {
    let sidecar = MockServer::start().await;
    let figi = MockServer::start().await;
    let yahoo = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    Mock::given(method("POST"))
        .and(path("/v3/mapping"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"data": [{"ticker": "TTE", "exchCode": "FP", "name": "TOTALENERGIES SE"}]}
        ])))
        .mount(&figi)
        .await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/TTE.PA"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 55.2}
            }]}})),
        )
        .mount(&yahoo)
        .await;
    let socket = securities_socket(
        r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[
            {"isin":"FR0000120271","netSize":"2","averageBuyIn":"50"},
            {"isin":"TTE.PA","netSize":"3","averageBuyIn":"60"}
        ]}]}"#,
    );
    let app = TestApp::builder()
        .env(URL, sidecar.uri())
        .env("OPENFIGI_BASE_URL", figi.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .with_admin()
        .spawn()
        .await;
    let (url, _) = serve(socket).await;
    app.state.connectors.trade_republic.set_ws_url(url);
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (securities, ..) = account(&app, member_id, "tr_securities").await.unwrap();
    let rows: Vec<(String, Decimal, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, quantity, isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(securities)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![("TTE.PA".to_owned(), d("5"), Some("FR0000120271".to_owned()))]
    );
}

#[tokio::test]
async fn an_errored_portfolio_frame_keeps_the_previous_holdings() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let (app, _) = app(
        &sidecar,
        securities_socket(r#"E {"errors":[{"errorCode":"INTERNAL"}]}"#),
    )
    .await;
    let (client, member_id) = admin(&app).await;
    let account_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR Titres', 'COMPTE_TITRES', 'Trade Republic', \
         'EUR', 500, 'tr_securities', false, '#3b82f6', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query("INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'KEEP', 5, now(), now())")
        .bind(account_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert_eq!(
        account(&app, member_id, "tr_securities").await.unwrap().3,
        d("500")
    );
    assert_eq!(holdings(&app, account_id).await.len(), 1);
}

#[tokio::test]
async fn an_emptied_portfolio_clears_the_holdings_and_an_empty_titres_is_never_created() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let (app, _) = app(&sidecar, securities_socket(r#"A {"categories":[]}"#)).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    sync(&app, &client).await;

    assert!(account(&app, member_id, "tr_securities").await.is_none());
    assert!(account(&app, member_id, "tr_cash").await.is_some());
}

/// Also once the member keeps TR Cash by hand, which then receives no entry any more.
#[tokio::test]
async fn the_export_window_starts_three_years_back_then_two_weeks_before_the_newest_entry() {
    for kept_by_hand in [false, true] {
        check_export_window(kept_by_hand).await;
    }
}

async fn check_export_window(kept_by_hand: bool) {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    let today = picsou::testing::epoch().date_naive();
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .and(body_json(json!({ "sessionState": "plain-state", "from": "2023-01-15", "to": today.to_string() })))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            export(&["2025-12-20T10:00:00Z,2025-12-20,DEFAULT,CASH,INTEREST,,,,,,1.10,0,0,EUR,,,,Interest,tx-9"]),
            "text/csv",
        ))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/transactions"))
        .and(body_json(
            json!({ "sessionState": "plain-state", "from": "2025-12-06", "to": today.to_string() }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(export(&[]), "text/csv"))
        .expect(1)
        .mount(&sidecar)
        .await;
    let (app, _) = app(&sidecar, securities_socket(r#"A {"categories":[]}"#)).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    sync(&app, &client).await;
    if kept_by_hand {
        edit_account(&app, &client, "tr_cash", "PEER_LOAN", Some("Jane Doe")).await;
    }
    let second = sync(&app, &client).await;

    assert_eq!(second["syncStatus"], "SUCCESS");
    let (cash, ..) = account(&app, member_id, "tr_cash").await.unwrap();
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {cash}")
        )
        .await,
        1
    );
}

#[tokio::test]
async fn an_expired_session_on_the_export_still_fails_the_sync() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    fail(&sidecar, "/transactions", 401, json!({})).await;
    let (app, _) = app(&sidecar, securities_socket(r#"A {"categories":[]}"#)).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert!(account(&app, member_id, "tr_cash").await.is_none());
}

#[tokio::test]
async fn the_accounts_csv_creates_then_updates_by_name() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let first = upload(
        &client,
        "/api/tr/import",
        "name,type,balance\r\nPEA TR,PEA,15000.50\r\nOdd,WHATEVER,3\r\nbroken\r\nBad,PEA,x",
    )
    .await;
    let second = upload(&client, "/api/tr/import", "PEA TR,PEA,16000").await;

    assert_eq!(first.status, 200, "{}", first.text());
    let body = first.json();
    assert_eq!(body.as_array().unwrap().len(), 2);
    assert_eq!(body[0]["name"], "PEA TR");
    assert_eq!(body[0]["provider"], "Trade Republic");
    assert_eq!(body[0]["color"], "#10b981");
    assert_eq!(body[1]["type"], "OTHER");
    assert_eq!(second.json()[0]["id"], body[0]["id"]);
    assert_eq!(
        account(&app, member_id, "tr_csv_pea_tr").await.unwrap().3,
        d("16000")
    );
}

#[tokio::test]
async fn an_upload_without_the_file_part_is_a_400() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/tr/import")
        .body(
            "multipart/form-data; boundary=XyZ",
            "--XyZ\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\nx\r\n--XyZ--\r\n",
        )
        .send()
        .await;

    assert_eq!(response.status, 400);
    assert_eq!(
        response.json()["detail"],
        "Required part 'file' is not present."
    );
}

#[tokio::test]
async fn the_transactions_csv_books_both_legs_once_and_only_for_the_owner() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "dominique").await;
    let imported = upload(
        &client,
        "/api/tr/import",
        "Cash TR,CHECKING,10\nPEA TR,PEA,100\nCTO TR,COMPTE_TITRES,50",
    )
    .await
    .json();
    let cash = imported[0]["id"].as_i64().unwrap();
    let pea = imported[1]["id"].as_i64().unwrap();
    let csv = export(&[
        r#"2024-03-01T10:00:00Z,2024-03-01,PEA,TRADING,BUY,ETF,World,IWDA,2,100,"-200,50",0,0,EUR,,,,,tx-1"#,
        "2024-03-02T10:00:00Z,2024-03-02,DEFAULT,CASH,INTEREST,,,,,,1.10,0,0,EUR,,,,Interest,tx-2",
        "2024-03-03T10:00:00Z,2024-03-03,DEFAULT,CASH,TRANSFER_IN,,,,,,100,0,0,EUR,,,,Deposit,tx-3",
        "2024-03-04T10:00:00Z,2024-03-04,DEFAULT,CASH,CARD_PAYMENT,,,,,,-5,0,0,USD,,,,Shop,tx-4",
    ]);
    let path = format!("/api/tr/accounts/{cash}/transactions/import-csv");

    let first = upload(&client, &path, &csv).await;
    let again = upload(&client, &path, &csv).await;
    let spoofed = upload(&other, &path, &csv).await;

    assert_eq!(
        first.json(),
        json!({ "inserted": 3, "skipped": 0, "nonEur": 1 })
    );
    assert_eq!(
        again.json(),
        json!({ "inserted": 0, "skipped": 2, "nonEur": 1 })
    );
    assert_eq!(spoofed.status, 404);
    let (cash_amount, cash_kind, cash_category, cash_slug): (
        Decimal,
        String,
        String,
        Option<String>,
    ) = picsou::db::query_as(
        "SELECT t.amount, t.tx_type::text, c.kind::text, c.slug \
         FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
         WHERE t.external_id = 'tx-1_cash'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(cash_amount, d("-200.50"));
    assert_eq!(cash_kind, "WITHDRAWAL");
    assert_eq!(cash_category, "TRANSFER");
    assert_eq!(cash_slug.as_deref(), Some("investissement"));
    let (inv_account, inv_amount, inv_kind, description, inv_category, inv_slug): (
        i64,
        Decimal,
        String,
        String,
        String,
        Option<String>,
    ) = picsou::db::query_as(
        "SELECT t.account_id, t.amount, t.tx_type::text, t.description, c.kind::text, c.slug \
         FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
         WHERE t.external_id = 'tx-1_inv'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(inv_account, pea);
    assert_eq!(inv_amount, d("200.50"));
    assert_eq!(inv_kind, "DEPOSIT");
    assert_eq!(description, "BUY World");
    assert_eq!(inv_category, "TRANSFER");
    assert_eq!(inv_slug.as_deref(), Some("investissement"));
    assert_eq!(
        count(
            &app,
            &format!(
                "SELECT count(*) FROM category WHERE slug = 'investissement-titres' AND member_id = {member_id}"
            )
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" WHERE external_id = 'tx-2_cash' AND category_id IS NULL"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn csv_import_books_sells_titres_and_crypto_as_transfer_and_respects_category_state() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (alice, alice_id) = admin(&app).await;
    let (bob, bob_id) = member(&app, "bob").await;
    let (carol, carol_id) = member(&app, "carol").await;

    // 1. SELL on TR Titres and BUY on TR Crypto both book cash + inv legs as TRANSFER/investissement.
    let imported = upload(
        &alice,
        "/api/tr/import",
        "Cash TR,CHECKING,100\nCTO TR,COMPTE_TITRES,500\nCrypto TR,CRYPTO,200",
    )
    .await
    .json();
    let alice_cash = imported[0]["id"].as_i64().unwrap();
    let alice_cto = imported[1]["id"].as_i64().unwrap();
    let alice_crypto = imported[2]["id"].as_i64().unwrap();
    let csv = export(&[
        "2025-11-12T10:00:00Z,2025-11-12,DEFAULT,TRADING,SELL,STOCK,Acme,ACM,1,150,150.00,0,0,EUR,,,,,sell-cto-1",
        "2025-11-13T10:00:00Z,2025-11-13,CRYPTO,TRADING,BUY,CRYPTO,Bitcoin,BTC,0.01,50000,-500.00,0,0,EUR,,,,,buy-crypto-1",
    ]);
    let res = upload(
        &alice,
        &format!("/api/tr/accounts/{alice_cash}/transactions/import-csv"),
        &csv,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(
        res.json(),
        json!({ "inserted": 4, "skipped": 0, "nonEur": 0 })
    );

    type TradeLegRow = (String, i64, Decimal, String, String, Option<String>, i64);
    let legs: Vec<TradeLegRow> = picsou::db::query_as(
        "SELECT t.external_id, t.account_id, t.amount, t.tx_type::text, c.kind::text, c.slug, c.member_id \
         FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
         WHERE t.external_id IN ('sell-cto-1_cash', 'sell-cto-1_inv', 'buy-crypto-1_cash', 'buy-crypto-1_inv') \
         ORDER BY t.external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        legs,
        vec![
            (
                "buy-crypto-1_cash".to_owned(),
                alice_cash,
                d("-500.00"),
                "WITHDRAWAL".to_owned(),
                "TRANSFER".to_owned(),
                Some("investissement".to_owned()),
                alice_id,
            ),
            (
                "buy-crypto-1_inv".to_owned(),
                alice_crypto,
                d("500.00"),
                "DEPOSIT".to_owned(),
                "TRANSFER".to_owned(),
                Some("investissement".to_owned()),
                alice_id,
            ),
            (
                "sell-cto-1_cash".to_owned(),
                alice_cash,
                d("150.00"),
                "DEPOSIT".to_owned(),
                "TRANSFER".to_owned(),
                Some("investissement".to_owned()),
                alice_id,
            ),
            (
                "sell-cto-1_inv".to_owned(),
                alice_cto,
                d("-150.00"),
                "WITHDRAWAL".to_owned(),
                "TRANSFER".to_owned(),
                Some("investissement".to_owned()),
                alice_id,
            ),
        ]
    );

    // 2. Archived `investissement` for Bob leaves both legs uncategorized (never leaks Alice's category).
    assert_eq!(bob.get("/api/categories").send().await.status, 200);
    let bob_inv_cat: i64 = picsou::db::query_scalar(
        "SELECT id FROM category WHERE member_id = $1 AND slug = 'investissement'",
    )
    .bind(bob_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        bob.delete(&format!("/api/categories/{bob_inv_cat}"))
            .send()
            .await
            .status,
        204
    );
    let accounts_csv = "Cash TR,CHECKING,100\nPEA TR,PEA,0";
    let bob_accounts = upload(&bob, "/api/tr/import", accounts_csv).await;
    let bob_cash = bob_accounts.json()[0]["id"].as_i64().unwrap();
    let bob_csv = export(&[
        "2025-11-14T10:00:00Z,2025-11-14,PEA,TRADING,BUY,ETF,World,CW8,1,100,-100.00,0,0,EUR,,,,,bob-arch",
    ]);
    let bob_res = upload(
        &bob,
        &format!("/api/tr/accounts/{bob_cash}/transactions/import-csv"),
        &bob_csv,
    )
    .await;
    assert_eq!(bob_res.status, 200, "{}", bob_res.text());
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" \
             WHERE external_id IN ('bob-arch_cash', 'bob-arch_inv') AND category_id IS NULL"
        )
        .await,
        2
    );

    // 3. Re-kinded `investissement` (EXPENSE instead of TRANSFER) for Carol also leaves legs uncategorized.
    assert_eq!(carol.get("/api/categories").send().await.status, 200);
    let carol_inv_cat: i64 = picsou::db::query_scalar(
        "SELECT id FROM category WHERE member_id = $1 AND slug = 'investissement'",
    )
    .bind(carol_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        carol
            .put(&format!("/api/categories/{carol_inv_cat}"))
            .json(&json!({"name": "Investissement", "kind": "EXPENSE"}))
            .send()
            .await
            .status,
        200
    );
    let carol_accounts = upload(&carol, "/api/tr/import", accounts_csv).await;
    let carol_cash = carol_accounts.json()[0]["id"].as_i64().unwrap();
    let carol_csv = export(&[
        "2025-11-15T10:00:00Z,2025-11-15,PEA,TRADING,BUY,ETF,World,CW8,1,100,-100.00,0,0,EUR,,,,,carol-exp",
    ]);
    let carol_res = upload(
        &carol,
        &format!("/api/tr/accounts/{carol_cash}/transactions/import-csv"),
        &carol_csv,
    )
    .await;
    assert_eq!(carol_res.status, 200, "{}", carol_res.text());
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" \
             WHERE external_id IN ('carol-exp_cash', 'carol-exp_inv') AND category_id IS NULL"
        )
        .await,
        2
    );
    let old_categories = count(
        &app,
        "SELECT count(*) FROM category WHERE slug = 'investissement-titres'",
    )
    .await;
    assert_eq!(old_categories, 0);
}

#[tokio::test]
async fn csv_rejected_rows_cannot_abort_a_valid_cash_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let accounts = upload(&client, "/api/tr/import", "Cash TR,CHECKING,10")
        .await
        .json();
    let path = format!(
        "/api/tr/accounts/{}/transactions/import-csv",
        accounts[0]["id"]
    );
    // PostgreSQL cannot bind a NUL in a text array. None of the rejected
    // rows should send its id to the database, even for deduplication.
    let cash =
        "2024-03-01T10:00:00Z,2024-03-01,DEFAULT,CASH,INTEREST,,,,,,1.10,0,0,EUR,,,,Interest,valid";
    let invalid = cash.replace(",valid", ",bad\0id");
    let csv = export(&[
        &invalid.replace(",EUR,", ",USD,"),
        &invalid.replace(",INTEREST,", ",TRANSFER_OUT,"),
        &invalid.replace(",1.10,", ",invalid,"),
        &invalid.replace(",2024-03-01,", ",invalid,"),
        cash,
    ]);
    let response = upload(&client, &path, &csv).await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!({"inserted": 1, "skipped": 0, "nonEur": 1})
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" WHERE external_id = 'valid_cash'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn csv_replay_recognizes_a_retained_leg_if_its_account_is_deleted_mid_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let accounts = upload(
        &client,
        "/api/tr/import",
        "Cash TR,CHECKING,10\nCTO TR,COMPTE_TITRES,50",
    )
    .await
    .json();
    let path = format!(
        "/api/tr/accounts/{}/transactions/import-csv",
        accounts[0]["id"]
    );
    let trade = "2024-03-01T10:00:00Z,2024-03-01,DEFAULT,TRADING,BUY,STOCK,Acme,ACM,1,100,-100,0,0,EUR,,,,,old";
    let first = upload(&client, &path, &export(&[trade])).await;
    assert_eq!(first.json()["inserted"], 2);

    // Reproduce the tombstone between account selection and the second lookup
    // without depending on the scheduling of a concurrent delete.
    let db = &app.state.db;
    let delete = "UPDATE account SET deleted_at = updated_at WHERE id = \
                  (SELECT account_id FROM \"transaction\" WHERE external_id = 'old_inv')";
    let trigger = if db.is_sqlite() {
        format!(
            "CREATE TRIGGER remove_titres AFTER INSERT ON \"transaction\" \
             WHEN NEW.external_id = 'interest_cash' BEGIN {delete}; END;"
        )
    } else {
        format!(
            "CREATE FUNCTION remove_titres() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN {delete}; RETURN NEW; END $$; \
             CREATE TRIGGER remove_titres AFTER INSERT ON \"transaction\" \
             FOR EACH ROW WHEN (NEW.external_id = 'interest_cash') EXECUTE FUNCTION remove_titres();"
        )
    };
    db.execute_batch(&trigger).await.unwrap();
    let cash = "2024-03-02T10:00:00Z,2024-03-02,DEFAULT,CASH,INTEREST,,,,,,1.10,0,0,EUR,,,,Interest,interest";
    let mut batch = vec![cash; 256];
    batch.push(trade);
    let replay = upload(&client, &path, &export(&batch)).await;
    assert_eq!(replay.status, 200, "{}", replay.text());
    assert_eq!(
        replay.json(),
        json!({"inserted": 1, "skipped": 256, "nonEur": 0})
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" t JOIN account a ON a.id = t.account_id \
             WHERE t.external_id = 'old_inv' AND a.deleted_at IS NOT NULL"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn crypto_replay_recognizes_an_older_titres_leg_across_batches() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let accounts = upload(
        &client,
        "/api/tr/import",
        "Cash TR,CHECKING,10\nCTO TR,COMPTE_TITRES,50",
    )
    .await
    .json();
    let path = format!(
        "/api/tr/accounts/{}/transactions/import-csv",
        accounts[0]["id"]
    );
    let trade = "2024-03-01T10:00:00Z,2024-03-01,CRYPTO,TRADING,BUY,COIN,Bitcoin,BTC,1,100,-100,0,0,EUR,,,,,old";
    let first = upload(&client, &path, &export(&[trade])).await.json();
    assert_eq!(first["inserted"], 2);
    let crypto = upload(&client, "/api/tr/import", "Crypto TR,CRYPTO,100")
        .await
        .json();
    assert_eq!(crypto[0]["type"], "CRYPTO");

    let new = trade.replace(",old", ",new");
    let mut batch = vec![new.as_str(); 257];
    batch.push(trade);
    // A new trade after the chunk boundary must still classify both legs as transfers.
    let later = trade.replace(",old", ",later");
    batch.push(&later);
    let replay = upload(&client, &path, &export(&batch)).await.json();
    assert_eq!(replay, json!({"inserted": 4, "skipped": 257, "nonEur": 0}));
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" WHERE external_id = 'old_inv'"
        )
        .await,
        1
    );
    assert_eq!(count(&app, &format!("SELECT count(*) FROM \"transaction\" WHERE external_id = 'new_inv' AND account_id = {}", crypto[0]["id"])).await, 1);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
             WHERE t.external_id IN ('later_cash', 'later_inv') \
             AND c.kind = 'TRANSFER' AND c.slug = 'investissement'"
        )
        .await,
        2
    );
}

#[tokio::test]
async fn multiple_tax_wrapper_fr_entries_consolidate_into_one_pea_account() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1", "PCASH2", "PCASH3"]
            }
        }),
    )
    .await;
    mount_export(
        &sidecar,
        &export(&[
            "2025-11-10T10:00:00Z,2025-11-10,PEA,TRADING,BUY,ETF,World ETF,CW8,2,500,-1000.00,0,0,EUR,,,,,pea-tx-1",
            "2025-12-10T10:00:00Z,2025-12-10,PEA,TRADING,BUY,ETF,World ETF,CW8,1,520,-520.00,0,0,EUR,,,,,pea-tx-2",
        ]),
    )
    .await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            (
                "SEC1".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"US0000000001","netSize":"1","averageBuyIn":"100"}]}]}"#
                    .to_owned(),
            ),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"3","averageBuyIn":"506.67"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([
            ("US0000000001.LSX".to_owned(), "110".to_owned()),
            ("LU0000000001.LSX".to_owned(), "550".to_owned()),
        ]),
        cash: HashMap::from([
            (
                String::new(),
                r#"[{"accountNumber":"CASH1","currencyId":"EUR","amount":42.5}]"#.to_owned(),
            ),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","currencyId":"EUR","amount":0}]"#.to_owned(),
            ),
            (
                "PCASH2".to_owned(),
                r#"[{"accountNumber":"PCASH2","currencyId":"EUR","amount":0}]"#.to_owned(),
            ),
            (
                "PCASH3".to_owned(),
                r#"[{"accountNumber":"PCASH3","currencyId":"EUR","amount":80}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert!(account(&app, member_id, "tr_pea_2").await.is_none());
    assert!(account(&app, member_id, "tr_pea_3").await.is_none());
    let (pea_id, pea_name, pea_type, pea_balance, pea_cash) = account(&app, member_id, "tr_pea")
        .await
        .expect("single tr_pea");
    // 3 * 550 (securities) + 80 (PEA cash pocket) = 1730.
    assert_eq!(
        (pea_name.as_str(), pea_type.as_str(), pea_balance, pea_cash),
        ("TR PEA", "PEA", d("1730"), Some(d("80")))
    );
    assert_eq!(
        holdings(&app, pea_id).await,
        vec![(
            "LU0000000001".to_owned(),
            d("3"),
            Some(d("506.67")),
            Some(d("550")),
            Some(d("1650"))
        )]
    );
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {pea_id}")
        )
        .await,
        2
    );
    // TR Titres and TR Cash remain intact.
    assert_eq!(
        account(&app, member_id, "tr_securities").await.unwrap().3,
        d("110")
    );
    assert_eq!(
        account(&app, member_id, "tr_cash").await.unwrap().3,
        d("42.5")
    );
}

#[tokio::test]
async fn tax_wrapper_fr_with_three_sec_and_one_cash_merges_positions_and_cash() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"2","averageBuyIn":"100"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([("LU0000000001.LSX".to_owned(), "120".to_owned())]),
        cash: HashMap::from([
            (
                String::new(),
                r#"[{"accountNumber":"CASH1","currencyId":"EUR","amount":10}]"#.to_owned(),
            ),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","currencyId":"EUR","amount":75}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert!(account(&app, member_id, "tr_pea_2").await.is_none());
    assert!(account(&app, member_id, "tr_pea_3").await.is_none());
    let (pea_id, _, _, pea_balance, pea_cash) = account(&app, member_id, "tr_pea").await.unwrap();
    // 2 * 120 + 75 = 315.
    assert_eq!((pea_balance, pea_cash), (d("315"), Some(d("75"))));
    assert_eq!(holdings(&app, pea_id).await.len(), 1);
}

#[tokio::test]
async fn tax_wrapper_fr_errored_active_sub_account_keeps_previous_holdings() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1", "PCASH2", "PCASH3"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"E {"errors":[{"errorCode":"INTERNAL"}]}"#.to_owned(),
            ),
        ]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            ("PCASH1".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH2".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH3".to_owned(), r#"[{"amount":80}]"#.to_owned()),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    let pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 1500, 'tr_pea', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'KEEP', 3, now(), now())",
    )
    .bind(pea_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert_eq!(
        account(&app, member_id, "tr_pea").await.unwrap().3,
        d("1500")
    );
    assert_eq!(holdings(&app, pea_id).await.len(), 1);
}

#[tokio::test]
async fn tax_wrapper_fr_closed_sub_account_error_does_not_block_active_positions_or_cash() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA3"],
                "cash": ["PCASH1", "PCASH3"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA1".to_owned(),
                r#"E {"errors":[{"errorCode":"FORBIDDEN"}]}"#.to_owned(),
            ),
            (
                "PEA3".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"4","averageBuyIn":"100"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([("LU0000000001.LSX".to_owned(), "125".to_owned())]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            (
                "PCASH1".to_owned(),
                r#"E {"errors":[{"errorCode":"FORBIDDEN"}]}"#.to_owned(),
            ),
            (
                "PCASH3".to_owned(),
                r#"[{"accountNumber":"PCASH3","currencyId":"EUR","amount":50}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (pea_id, _, _, pea_balance, pea_cash) = account(&app, member_id, "tr_pea").await.unwrap();
    // 4 * 125 + 50 = 550.
    assert_eq!((pea_balance, pea_cash), (d("550"), Some(d("50"))));
    assert_eq!(holdings(&app, pea_id).await.len(), 1);
}

#[tokio::test]
async fn partial_sub_account_error_keeps_previous_pea_and_crypto_holdings() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1", "SEC2"], "cash": ["CASH1"] },
            "tax_wrapper_fr": { "sec": ["PEA1", "PEA2"], "cash": ["PCASH1"] }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let pos = r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"4","averageBuyIn":"100"}]}]}"#;
    let err = r#"E {"errors":[{"errorCode":"INTERNAL"}]}"#;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), pos.to_owned()),
            ("SEC2".to_owned(), err.to_owned()),
            ("PEA1".to_owned(), pos.to_owned()),
            ("PEA2".to_owned(), err.to_owned()),
        ]),
        prices: HashMap::from([("LU0000000001.LSX".to_owned(), "125".to_owned())]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","currencyId":"EUR","amount":50}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    let pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 1500, 'tr_pea', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let crypto_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR Crypto', 'CRYPTO', 'Trade Republic', \
         'EUR', 30000, 'tr_crypto', false, '#f59e0b', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    for (acc_id, ticker, qty) in [
        (pea_id, "KEEP1", "3"),
        (pea_id, "KEEP2", "2"),
        (crypto_id, "BTC", "0.5"),
    ] {
        picsou::db::query(
            "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now())",
        )
        .bind(acc_id)
        .bind(ticker)
        .bind(d(qty))
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert_eq!(
        account(&app, member_id, "tr_pea").await.unwrap().3,
        d("1500")
    );
    assert_eq!(
        holdings(&app, pea_id)
            .await
            .into_iter()
            .map(|h| h.0)
            .collect::<Vec<_>>(),
        vec!["KEEP1", "KEEP2"]
    );
    assert_eq!(
        account(&app, member_id, "tr_crypto").await.unwrap().3,
        d("30000")
    );
    assert_eq!(
        holdings(&app, crypto_id)
            .await
            .into_iter()
            .map(|h| h.0)
            .collect::<Vec<_>>(),
        vec!["BTC"]
    );
}

#[tokio::test]
async fn tax_wrapper_fr_all_empty_sub_accounts_clear_stale_holdings() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1", "PCASH2", "PCASH3"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA3".to_owned(), r#"A {"categories":[]}"#.to_owned()),
        ]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            ("PCASH1".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH2".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH3".to_owned(), r#"[{"amount":25}]"#.to_owned()),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    let pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 1500, 'tr_pea', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'SOLD', 3, now(), now())",
    )
    .bind(pea_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    let status = sync(&app, &client).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (_, _, _, pea_balance, pea_cash) = account(&app, member_id, "tr_pea").await.unwrap();
    assert_eq!((pea_balance, pea_cash), (d("25"), Some(d("25"))));
    assert!(holdings(&app, pea_id).await.is_empty());
}

#[tokio::test]
async fn sync_zeroes_legacy_duplicate_pea_accounts_preserving_past_snapshots_and_transactions() {
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1", "PCASH2", "PCASH3"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"3","averageBuyIn":"500"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([("LU0000000001.LSX".to_owned(), "550".to_owned())]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","amount":0}]"#.to_owned(),
            ),
            (
                "PCASH2".to_owned(),
                r#"[{"accountNumber":"PCASH2","amount":0}]"#.to_owned(),
            ),
            (
                "PCASH3".to_owned(),
                r#"[{"accountNumber":"PCASH3","amount":80}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    let past_date = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
    let pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 0, 'tr_pea', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type, external_id, \
         native_currency, created_at) VALUES ($1, $2, 'BUY World ETF', 1500, 'DEPOSIT', \
         'existing-pea_inv', 'EUR', now())",
    )
    .bind(pea_id)
    .bind(chrono::NaiveDate::from_ymd_opt(2025, 11, 10).unwrap())
    .execute(&app.state.db)
    .await
    .unwrap();
    let pea2_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA 2', 'PEA', 'Trade Republic', \
         'EUR', 0, 'tr_pea_2', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
         VALUES ($1, $2, 0, 0, 'DERIVED', now())",
    )
    .bind(pea2_id)
    .bind(past_date)
    .execute(&app.state.db)
    .await
    .unwrap();
    // The member edited this one's provider: it is still a duplicate.
    let pea3_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, cash_balance, \
         external_account_id, is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA 3', 'PEA', \
         'My label', 'EUR', 1730, 80, 'tr_pea_3', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO account_holding (account_id, ticker, isin, quantity, average_buy_in, current_price, \
         provider_value_eur, created_at, updated_at) VALUES ($1, 'LU0000000001', 'LU0000000001', 3, 500, \
         550, 1650, now(), now())",
    )
    .bind(pea3_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
         VALUES ($1, $2, 1730, 1580, 'DERIVED', now())",
    )
    .bind(pea3_id)
    .bind(past_date)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type, external_id, \
         native_currency, created_at) VALUES ($1, $2, 'Manual note', 10, 'DEPOSIT', \
         'legacy-pea3-tx', 'EUR', now())",
    )
    .bind(pea3_id)
    .bind(past_date)
    .execute(&app.state.db)
    .await
    .unwrap();
    store_state(&app, member_id, "plain-state", true, "IDLE").await;

    // A member is taking over a fourth duplicate while this same sync clears the third.
    let taken: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, current_balance, external_account_id, is_manual) \
         VALUES ($1, 'Fourth', 'PEA', 99, 'tr_pea_4', false) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let mut edit = app.state.db.begin().await.unwrap();
    picsou::db::query(
        "UPDATE account SET is_manual = true, external_account_id = NULL WHERE id = $1",
    )
    .bind(taken)
    .execute(&mut edit)
    .await
    .unwrap();
    let status = if app.state.db.is_sqlite() {
        // SQLite serializes writers before cleanup can read the row.
        edit.commit().await.unwrap();
        sync(&app, &client).await
    } else {
        let finish_edit = async {
            // Release the row only once this writer actually blocks the sync.
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    // Each poll must see new backends even if sync started after this transaction.
                    picsou::db::query("SELECT pg_stat_clear_snapshot()")
                        .execute(&mut edit)
                        .await
                        .unwrap();
                    let blocked: bool = picsou::db::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() \
                         AND pg_backend_pid() = ANY(pg_blocking_pids(pid)))",
                    )
                    .fetch_one(&mut edit)
                    .await
                    .unwrap();
                    if blocked {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.expect("sync must wait for the pending edit");
            // Sync has passed the earlier duplicates in id order. Deleting a cleared one
            // must still be able to lock it, even while the session is held by sync.
            picsou::db::query("SELECT id FROM account WHERE id = $1 FOR UPDATE NOWAIT")
                .bind(pea2_id)
                .execute(&mut edit)
                .await
                .expect("an empty duplicate needs no cleanup lock");
            edit.commit().await.unwrap();
        };
        let (status, ()) = tokio::join!(sync(&app, &client), finish_edit);
        status
    };
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let kept: (bool, Option<String>, Decimal) = picsou::db::query_as(
        "SELECT is_manual, external_account_id, current_balance FROM account WHERE id = $1",
    )
    .bind(taken)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(kept, (true, None, d("99")));
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM balance_snapshot WHERE account_id = {taken}")
        )
        .await,
        0
    );
    // tr_pea carries all positions, cash pocket, and balance; its existing transaction stays.
    let (_, _, _, pea_balance, pea_cash) = account(&app, member_id, "tr_pea").await.unwrap();
    assert_eq!((pea_balance, pea_cash), (d("1730"), Some(d("80"))));
    assert_eq!(holdings(&app, pea_id).await.len(), 1);
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {pea_id}")
        )
        .await,
        1
    );
    // tr_pea_3 is zeroed with no holdings, today's snapshot at 0, past snapshot and transaction intact.
    let (_, _, _, pea3_balance, pea3_cash) = account(&app, member_id, "tr_pea_3").await.unwrap();
    assert_eq!((pea3_balance, pea3_cash), (Decimal::ZERO, None));
    assert!(holdings(&app, pea3_id).await.is_empty());
    let pea3_synced: Option<chrono::DateTime<chrono::Utc>> =
        picsou::db::query_scalar("SELECT last_synced_at FROM account WHERE id = $1")
            .bind(pea3_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(pea3_synced.is_some());
    let today = app.state.clock.today();
    let pea3_snapshots: Vec<(chrono::NaiveDate, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date, balance, invested_amount FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(pea3_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        pea3_snapshots,
        vec![
            (past_date, d("1730"), d("1580")),
            (today, Decimal::ZERO, Decimal::ZERO),
        ]
    );
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {pea3_id}")
        )
        .await,
        1
    );
    // tr_pea_2 was already at zero: untouched, no extra snapshot added.
    let (_, _, _, pea2_balance, pea2_cash) = account(&app, member_id, "tr_pea_2").await.unwrap();
    assert_eq!((pea2_balance, pea2_cash), (Decimal::ZERO, None));
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM balance_snapshot WHERE account_id = {pea2_id}")
        )
        .await,
        1
    );
}

#[tokio::test]
async fn sync_leaves_legacy_duplicate_pea_untouched_when_tr_pea_is_not_persisted() {
    // 1. Portfolio error prevents tr_pea from persisting: tr_pea_3 keeps balance and holdings.
    let sidecar = MockServer::start().await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": {
                "sec": ["PEA1", "PEA2", "PEA3"],
                "cash": ["PCASH1", "PCASH2", "PCASH3"]
            }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let error_socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"E {"errors":[{"errorCode":"INTERNAL"}]}"#.to_owned(),
            ),
        ]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            ("PCASH1".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH2".to_owned(), r#"[{"amount":0}]"#.to_owned()),
            ("PCASH3".to_owned(), r#"[{"amount":80}]"#.to_owned()),
        ]),
        ..TrSocket::default()
    };
    let (app_err, _) = app(&sidecar, error_socket).await;
    let (client_err, member_err) = admin(&app_err).await;
    let pea3_err: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, cash_balance, \
         external_account_id, is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA 3', 'PEA', \
         'Trade Republic', 'EUR', 1730, 80, 'tr_pea_3', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_err)
    .fetch_one(&app_err.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'KEEP', 3, now(), now())",
    )
    .bind(pea3_err)
    .execute(&app_err.state.db)
    .await
    .unwrap();
    store_state(&app_err, member_err, "plain-state", true, "IDLE").await;

    let status = sync(&app_err, &client_err).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (_, _, _, bal, cash) = account(&app_err, member_err, "tr_pea_3").await.unwrap();
    assert_eq!((bal, cash), (d("1730"), Some(d("80"))));
    assert_eq!(holdings(&app_err, pea3_err).await.len(), 1);

    // 2. Soft-deleted tr_pea is skipped (Ok(None)): tr_pea_3 also stays untouched.
    let sidecar2 = MockServer::start().await;
    mount_session(
        &sidecar2,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": { "sec": ["PEA1"], "cash": ["PCASH1"] }
        }),
    )
    .await;
    fail(&sidecar2, "/transactions", 503, json!({})).await;
    let ok_socket = TrSocket {
        portfolios: HashMap::from([
            ("SEC1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA1".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"3","averageBuyIn":"500"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([("LU0000000001.LSX".to_owned(), "550".to_owned())]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":10}]"#.to_owned()),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","amount":80}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app_skip, _) = app(&sidecar2, ok_socket).await;
    let (client_skip, member_skip) = admin(&app_skip).await;
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at, deleted_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 0, 'tr_pea', false, '#10b981', now(), now(), now())",
    )
    .bind(member_skip)
    .execute(&app_skip.state.db)
    .await
    .unwrap();
    let pea3_skip: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, cash_balance, \
         external_account_id, is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA 3', 'PEA', \
         'Trade Republic', 'EUR', 1730, 80, 'tr_pea_3', false, '#10b981', now(), now()) RETURNING id",
    )
    .bind(member_skip)
    .fetch_one(&app_skip.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, 'KEEP', 3, now(), now())",
    )
    .bind(pea3_skip)
    .execute(&app_skip.state.db)
    .await
    .unwrap();
    store_state(&app_skip, member_skip, "plain-state", true, "IDLE").await;

    let status = sync(&app_skip, &client_skip).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert!(account(&app_skip, member_skip, "tr_pea").await.is_none());
    let (_, _, _, bal, cash) = account(&app_skip, member_skip, "tr_pea_3").await.unwrap();
    assert_eq!((bal, cash), (d("1730"), Some(d("80"))));
    assert_eq!(holdings(&app_skip, pea3_skip).await.len(), 1);
}

#[tokio::test]
async fn complete_auth_restores_deleted_tr_accounts_except_legacy_duplicate_peas() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "plain-state" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    mount_session(
        &sidecar,
        json!({
            "default": { "sec": ["SEC1"], "cash": ["CASH1"] },
            "tax_wrapper_fr": { "sec": ["PEA1", "PEA2", "PEA3"], "cash": ["PCASH1"] }
        }),
    )
    .await;
    fail(&sidecar, "/transactions", 503, json!({})).await;
    let socket = TrSocket {
        portfolios: HashMap::from([
            (
                "SEC1".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"US0000000001","netSize":"1","averageBuyIn":"100"}]}]}"#
                    .to_owned(),
            ),
            ("PEA1".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            ("PEA2".to_owned(), r#"A {"categories":[]}"#.to_owned()),
            (
                "PEA3".to_owned(),
                r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[{"isin":"LU0000000001","netSize":"2","averageBuyIn":"200"}]}]}"#
                    .to_owned(),
            ),
        ]),
        prices: HashMap::from([
            ("US0000000001.LSX".to_owned(), "110".to_owned()),
            ("LU0000000001.LSX".to_owned(), "250".to_owned()),
        ]),
        cash: HashMap::from([
            (String::new(), r#"[{"amount":25}]"#.to_owned()),
            (
                "PCASH1".to_owned(),
                r#"[{"accountNumber":"PCASH1","amount":50}]"#.to_owned(),
            ),
        ]),
        ..TrSocket::default()
    };
    let (app, _) = app(&sidecar, socket).await;
    let (client, member_id) = admin(&app).await;
    for (name, kind, ext_id) in [
        ("TR Titres", "COMPTE_TITRES", "tr_securities"),
        ("TR PEA", "PEA", "tr_pea"),
        ("TR PEA 2", "PEA", "tr_pea_2"),
        ("TR PEA 3", "PEA", "tr_pea_3"),
    ] {
        picsou::db::query(
            "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
             is_manual, color, created_at, updated_at, deleted_at) VALUES ($1, $2, $3::account_type, \
             'Trade Republic', 'EUR', 0, $4, false, '#10b981', now(), now(), now())",
        )
        .bind(member_id)
        .bind(name)
        .bind(kind)
        .bind(ext_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    let response = client
        .post("/api/tr/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        account(&app, member_id, "tr_securities").await.unwrap().3,
        d("110")
    );
    assert_eq!(
        account(&app, member_id, "tr_pea").await.unwrap().3,
        d("550")
    );
    assert!(account(&app, member_id, "tr_pea_2").await.is_none());
    assert!(account(&app, member_id, "tr_pea_3").await.is_none());
    assert_eq!(
        count(
            &app,
            &format!(
                "SELECT count(*) FROM account WHERE member_id = {member_id} \
                 AND external_account_id IN ('tr_pea_2', 'tr_pea_3') AND deleted_at IS NOT NULL"
            )
        )
        .await,
        2
    );
}

#[tokio::test]
async fn csv_import_routes_pea_trades_to_canonical_tr_pea_over_older_pea_accounts() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let t1 = chrono::DateTime::parse_from_rfc3339("2024-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let t2 = chrono::DateTime::parse_from_rfc3339("2024-01-02T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let t3 = chrono::DateTime::parse_from_rfc3339("2025-01-02T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let cash_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR Cash', 'CHECKING', 'Trade Republic', \
         'EUR', 1000, 'tr_cash', false, '#6366f1', $2, $2) RETURNING id",
    )
    .bind(member_id)
    .bind(t1)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    // Created earlier than tr_pea so ORDER BY created_at, id returns it before tr_pea.
    let older_pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA 3', 'PEA', 'Trade Republic', \
         'EUR', 0, 'tr_pea_3', false, '#10b981', $2, $2) RETURNING id",
    )
    .bind(member_id)
    .bind(t2)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let canonical_pea_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color, created_at, updated_at) VALUES ($1, 'TR PEA', 'PEA', 'Trade Republic', \
         'EUR', 0, 'tr_pea', false, '#10b981', $2, $2) RETURNING id",
    )
    .bind(member_id)
    .bind(t3)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let csv = export(&[
        "2025-11-10T10:00:00Z,2025-11-10,PEA,TRADING,BUY,ETF,World ETF,CW8,2,500,-1000.00,0,0,EUR,,,,,pea-csv-1",
    ]);
    let path = format!("/api/tr/accounts/{cash_id}/transactions/import-csv");
    let response = upload(&client, &path, &csv).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!({ "inserted": 2, "skipped": 0, "nonEur": 0 })
    );
    let inv_account_id: i64 = picsou::db::query_scalar(
        "SELECT account_id FROM \"transaction\" WHERE external_id = 'pea-csv-1_inv'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(inv_account_id, canonical_pea_id);
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM \"transaction\" WHERE account_id = {older_pea_id}")
        )
        .await,
        0
    );
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    mount_session(&sidecar, default_owner()).await;
    mount_export(&sidecar, &export(&[])).await;
    let (app, _) = app(
        &sidecar,
        securities_socket(
            r#"A {"categories":[{"categoryType":"stocksAndETFs","positions":[
                {"isin":"IE0000000001","netSize":"10","averageBuyIn":"10"}]}]}"#,
        ),
    )
    .await;
    let (client, member_id) = admin(&app).await;
    store_state(&app, member_id, "state-1", true, "IDLE").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    for external_id in ["tr_cash", "tr_securities"] {
        keep_by_hand(&app, &client, external_id).await;
    }

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    for external_id in ["tr_cash", "tr_securities"] {
        assert_left_alone(&app, external_id).await;
    }
}

async fn insert_tr_account(app: &TestApp, member_id: i64, kind: &str, external_id: &str) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, \
         external_account_id, is_manual, color, created_at, updated_at) VALUES ($1, $3, $2::account_type, \
         'Trade Republic', 'EUR', 0, $3, false, '#6366f1', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .bind(kind)
    .bind(external_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// (external id of the account, external id of the leg), oldest first.
async fn legs(app: &TestApp) -> Vec<(String, String)> {
    picsou::db::query_as(
        "SELECT a.external_account_id, t.external_id FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id ORDER BY t.id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn trades_reach_the_other_accounts_while_tr_cash_is_kept_by_hand() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_tr_account(&app, member_id, "CHECKING", "tr_cash").await;
    let pea = insert_tr_account(&app, member_id, "PEA", "tr_pea").await;
    keep_by_hand(&app, &client, "tr_cash").await;

    let csv = export(&[
        "2025-11-10T10:00:00Z,2025-11-10,PEA,TRADING,BUY,ETF,World ETF,CW8,2,500,-1000.00,0,0,EUR,,,,,trade-1",
        "2025-11-11T10:00:00Z,2025-11-11,DEFAULT,CASH,CARD,,,,,,-10.00,0,0,EUR,,,,Coffee,card-1",
    ]);
    let path = format!("/api/tr/accounts/{pea}/transactions/import-csv");
    let response = upload(&client, &path, &csv).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(legs(&app).await, [("tr_pea".into(), "trade-1_inv".into())]);
    assert_left_alone(&app, "tr_cash").await;
}

/// TR Titres stands in for a crypto account that never existed, and an older PEA for TR PEA: not for
/// ones the member converted, whose legs would be written there a second time.
#[tokio::test]
async fn no_other_account_receives_the_trades_of_one_kept_by_hand() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let cash = insert_tr_account(&app, member_id, "CHECKING", "tr_cash").await;
    for (kind, external_id) in [
        ("COMPTE_TITRES", "tr_securities"),
        ("CRYPTO", "tr_crypto"),
        ("PEA", "tr_pea_2"),
        ("PEA", "tr_pea"),
    ] {
        insert_tr_account(&app, member_id, kind, external_id).await;
    }
    let path = format!("/api/tr/accounts/{cash}/transactions/import-csv");
    let trades = |n: u32| {
        [
            format!(
                "2025-11-1{n}T10:00:00Z,2025-11-1{n},PEA,TRADING,BUY,ETF,World ETF,CW8,2,500,-1000.00,0,0,EUR,,,,,pea-{n}"
            ),
            format!(
                "2025-11-1{n}T11:00:00Z,2025-11-1{n},CRYPTO,TRADING,BUY,CRYPTO,Bitcoin,BTC,0.01,50000,-500.00,0,0,EUR,,,,,crypto-{n}"
            ),
        ]
    };
    let import = async |rows: &[String]| {
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let response = upload(&client, &path, &export(&rows)).await;
        assert_eq!(response.status, 200, "{}", response.text());
    };
    import(&trades(1)).await;
    let mut expected: Vec<(String, String)> = vec![
        ("tr_cash".into(), "pea-1_cash".into()),
        ("tr_pea".into(), "pea-1_inv".into()),
        ("tr_cash".into(), "crypto-1_cash".into()),
        ("tr_crypto".into(), "crypto-1_inv".into()),
    ];
    assert_eq!(legs(&app).await, expected);
    for external_id in ["tr_pea", "tr_crypto"] {
        edit_account(&app, &client, external_id, "PEER_LOAN", Some("Jane Doe")).await;
    }

    import(&[trades(1), trades(2)].concat()).await;

    // The money did leave TR Cash.
    expected.push(("tr_cash".into(), "pea-2_cash".into()));
    expected.push(("tr_cash".into(), "crypto-2_cash".into()));
    assert_eq!(legs(&app).await, expected);
}
