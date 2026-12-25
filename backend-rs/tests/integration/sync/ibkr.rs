//! IbkrControllerTest, IbkrSyncServiceTest and IbkrStatusWriterTest over HTTP, with the Flex Web
//! Service stubbed by wiremock. Synthetic account ids and tokens only.

use crate::connectors::support::{assert_left_alone, keep_by_hand};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use http::StatusCode;
use picsou::db::AsDbHandle;
use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::ibkr;
use picsou::testing::{ADMIN_USERNAME, Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::writer_free::{Slow, stays_writable_while};

const TOKEN: &str = "123456789012345678901234";
const QUERY: &str = "987654";

fn dec(value: &str) -> Decimal {
    Decimal::from_str(value).unwrap()
}

struct Fixture {
    app: TestApp,
    server: MockServer,
    admin: Client,
    member_id: i64,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_openfigi(None).await
    }

    /// The ISIN resolver points at `openfigi` when given one; it is unreachable otherwise.
    async fn with_openfigi(openfigi: Option<&MockServer>) -> Self {
        Self::with_providers(openfigi, None).await
    }

    /// Like with_openfigi, Yahoo pointing at `yahoo` when given one.
    async fn with_providers(openfigi: Option<&MockServer>, yahoo: Option<&MockServer>) -> Self {
        let server = MockServer::start().await;
        Self::build(server.uri(), server, openfigi, yahoo).await
    }

    async fn build(
        flex: String,
        server: MockServer,
        openfigi: Option<&MockServer>,
        yahoo: Option<&MockServer>,
    ) -> Self {
        let mut builder = TestApp::builder().env("IBKR_FLEX_URL", flex);
        if let Some(openfigi) = openfigi {
            builder = builder.env("OPENFIGI_BASE_URL", openfigi.uri());
        }
        if let Some(yahoo) = yahoo {
            builder = builder.env("YAHOO_FINANCE_BASE_URL", yahoo.uri());
        }
        let app = builder.with_admin().spawn().await;
        let admin = app.login_admin().await;
        let member_id = picsou::auth::users::find_by_username(&app.state.db, ADMIN_USERNAME)
            .await
            .unwrap()
            .unwrap()
            .member_id;
        Self {
            app,
            server,
            admin,
            member_id,
        }
    }

    async fn connect(&self) {
        let response = self
            .admin
            .post("/api/ibkr/connect")
            .json(&json!({"token": format!("  {TOKEN} "), "queryId": format!(" {QUERY}")}))
            .send()
            .await;
        assert_eq!(
            response.status,
            StatusCode::NO_CONTENT,
            "{}",
            response.text()
        );
    }

    async fn status(&self) -> Value {
        let response = self.admin.get("/api/ibkr/status").send().await;
        assert_eq!(response.status, StatusCode::OK);
        response.json()
    }

    /// Waits for the trade history the sync may have started in the background.
    async fn sync(&self) -> (StatusCode, Value) {
        let response = self.admin.post("/api/ibkr/sync").send().await;
        let connection: Option<i64> =
            picsou::db::query_scalar("SELECT id FROM ibkr_connection WHERE member_id = $1")
                .bind(self.member_id)
                .fetch_optional(&self.app.state.db)
                .await
                .unwrap();
        if let Some(id) = connection {
            for _ in 0..1200 {
                if !ibkr::trade_history_running(&self.app.state, id) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            assert!(
                !ibkr::trade_history_running(&self.app.state, id),
                "the trade history never finished"
            );
        }
        (response.status, response.json())
    }

    /// SendRequest answers a reference code; GetStatement serves the bodies in order, the last
    /// one for every further poll.
    async fn flex(&self, statements: &[&str]) {
        Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .and(query_param("t", TOKEN))
            .and(query_param("q", QUERY))
            .and(query_param("v", "3"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<FlexStatementResponse timestamp=\"x\"><Status>Success</Status>\
                 <ReferenceCode>5550001</ReferenceCode><Url>https://example.invalid</Url>\
                 </FlexStatementResponse>",
            ))
            .mount(&self.server)
            .await;
        for (index, body) in statements.iter().enumerate() {
            let mock = Mock::given(method("GET"))
                .and(path("/GetStatement"))
                .and(query_param("t", TOKEN))
                .and(query_param("q", "5550001"))
                .respond_with(ResponseTemplate::new(200).set_body_string(*body));
            let mock = if index + 1 < statements.len() {
                mock.up_to_n_times(1)
            } else {
                mock
            };
            mock.mount(&self.server).await;
        }
    }

    async fn price(&self, ticker: &str, price: &str) {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES ($1, $2, $3)",
        )
        .bind(ticker)
        .bind(self.app.state.clock.today())
        .bind(dec(price))
        .execute(&self.app.state.db)
        .await
        .unwrap();
    }

    async fn holdings(&self, account_id: i64) -> Vec<(String, Decimal, Option<Decimal>)> {
        picsou::db::query_as(
            "SELECT ticker, quantity, average_buy_in FROM account_holding WHERE account_id = $1 \
             ORDER BY ticker",
        )
        .bind(account_id)
        .fetch_all(&self.app.state.db)
        .await
        .unwrap()
    }

    async fn account_count(&self) -> i64 {
        picsou::db::query_scalar(
            "SELECT count(*) FROM account WHERE external_account_id LIKE 'ibkr_%'",
        )
        .fetch_one(&self.app.state.db)
        .await
        .unwrap()
    }
}

fn statement(account_information: &str, positions: &str) -> String {
    format!(
        "<FlexQueryResponse queryName=\"OpenPositions\" type=\"AF\"><FlexStatements count=\"1\">\
         <FlexStatement accountId=\"U1234567\" period=\"LastBusinessDay\">{account_information}\
         <OpenPositions>{positions}</OpenPositions></FlexStatement></FlexStatements></FlexQueryResponse>"
    )
}

/// AAPL in USD (150 x 0.92 = 138 EUR cost basis) with its LOT duplicate, an EUR ETF, a cash line,
/// a zero line, an option, and a USD line without fxRateToBase.
const MIXED: &str = r#"
    <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92" assetCategory="STK"
        symbol="AAPL" description="APPLE INC" isin="US0378331005" position="10" markPrice="200.00"
        costBasisPrice="150.00" levelOfDetail="SUMMARY" />
    <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92" assetCategory="STK"
        symbol="AAPL" description="APPLE INC" isin="US0378331005" position="10" markPrice="200.00"
        costBasisPrice="150.00" levelOfDetail="LOT" />
    <OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
        symbol="IWDA" description="ISHARES CORE MSCI WORLD" isin="IE00B4L5Y983" position="5"
        markPrice="90.00" costBasisPrice="80.00" levelOfDetail="SUMMARY" />
    <OpenPosition accountId="U1234567" currency="USD" assetCategory="CASH" symbol="USD.CASH"
        position="500" markPrice="1" levelOfDetail="SUMMARY" />
    <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92" assetCategory="STK"
        symbol="ZRO" position="0" markPrice="5" levelOfDetail="SUMMARY" />
    <OpenPosition accountId="U1234567" currency="USD" fxRateToBase="0.92" assetCategory="OPT"
        symbol="SPY 240119C00470000" position="1" markPrice="2" levelOfDetail="SUMMARY" />
    <OpenPosition accountId="U1234567" currency="USD" assetCategory="STK" symbol="PLTR"
        description="PALANTIR" position="8" markPrice="45" costBasisPrice="40" levelOfDetail="SUMMARY" />
"#;

#[tokio::test]
async fn status_reads_not_connected_until_a_connection_is_stored() {
    let f = Fixture::new().await;
    assert_eq!(f.status().await, json!({"connected": false}));

    f.connect().await;
    let status = f.status().await;
    assert_eq!(status["connected"], json!(true));
    assert_eq!(status["status"], json!("CONNECTED"));
    assert_eq!(status["maskedToken"], json!("••••••1234"));
    assert!(status["connectionId"].is_i64());
    assert!(status.get("lastSyncedAt").is_none());
}

#[tokio::test]
async fn credentials_are_trimmed_and_encrypted_at_rest() {
    let f = Fixture::new().await;
    f.connect().await;
    let (token, query_id): (String, String) =
        picsou::db::query_as("SELECT token, query_id FROM ibkr_connection WHERE member_id = $1")
            .bind(f.member_id)
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    assert!(!token.contains(TOKEN) && !query_id.contains(QUERY));
    assert_eq!(f.app.state.crypto.decrypt(&token).unwrap(), TOKEN);
    assert_eq!(f.app.state.crypto.decrypt(&query_id).unwrap(), QUERY);

    // Reconnecting replaces the row rather than adding one.
    f.connect().await;
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM ibkr_connection")
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[tokio::test]
async fn connect_validates_both_fields() {
    let f = Fixture::new().await;
    let response = f
        .admin
        .post("/api/ibkr/connect")
        .json(&json!({"token": " ", "unknown": 1}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = response.json();
    assert_eq!(body["title"], json!("Validation failed"));
    assert_eq!(
        body["errors"],
        json!({"token": "must not be blank", "queryId": "must not be blank"})
    );
    let unreadable = f
        .admin
        .post("/api/ibkr/connect")
        .body("application/json", "{")
        .send()
        .await;
    assert_eq!(unreadable.status, StatusCode::BAD_REQUEST);
    assert_eq!(f.status().await, json!({"connected": false}));
}

#[tokio::test]
async fn endpoints_require_a_signed_in_user() {
    let f = Fixture::new().await;
    let anonymous = f.app.client();
    assert_eq!(
        anonymous.get("/api/ibkr/status").send().await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        anonymous.post("/api/ibkr/sync").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn connections_are_scoped_to_the_member() {
    let f = Fixture::new().await;
    f.connect().await;
    f.app.create_member("bob", "password-1234").await;
    let bob = f.app.login("bob", "password-1234").await;

    let status = bob.get("/api/ibkr/status").send().await.json();
    assert_eq!(status, json!({"connected": false}));
    let sync = bob.post("/api/ibkr/sync").send().await;
    assert_eq!(sync.status, StatusCode::UNPROCESSABLE_ENTITY);
    let deleted = bob.delete("/api/ibkr/connection").send().await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    assert_eq!(f.status().await["connected"], json!(true));
}

#[tokio::test]
async fn delete_clears_the_connection_and_answers_204_when_there_is_none() {
    let f = Fixture::new().await;
    f.connect().await;
    assert!(
        ibkr::delete_connection(&f.app.state, f.member_id)
            .await
            .unwrap()
    );
    assert!(
        !ibkr::delete_connection(&f.app.state, f.member_id)
            .await
            .unwrap()
    );
    f.connect().await;
    for _ in 0..2 {
        let response = f.admin.delete("/api/ibkr/connection").send().await;
        assert_eq!(response.status, StatusCode::NO_CONTENT);
        assert!(response.body.is_empty());
    }
    assert_eq!(f.status().await, json!({"connected": false}));
}

#[tokio::test]
async fn sync_without_a_connection_is_a_sync_error() {
    let f = Fixture::new().await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["title"], json!("Unprocessable Entity"));
    assert_eq!(
        body["detail"],
        json!(
            "No Interactive Brokers connection. Please connect from the Interactive Brokers page."
        )
    );
    assert_eq!(body["instance"], json!("/api/ibkr/sync"));
    assert!(body.get("code").is_none());
}

#[tokio::test]
async fn sync_maps_positions_onto_one_account_with_converted_cost_basis() {
    let f = Fixture::new().await;
    f.connect().await;
    // Recorded under the ISINs: a line with an ISIN reads the 7-day recorded ISIN price when the
    // ISIN sources return nothing, never its ticker's (#706).
    f.price("US0378331005", "180").await;
    f.price("IE00B4L5Y983", "90").await;
    f.flex(&[&statement("", MIXED)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let accounts = body.as_array().unwrap();
    assert_eq!(accounts.len(), 1);
    let account = &accounts[0];
    assert_eq!(account["name"], json!("IBKR U1234567"));
    assert_eq!(account["type"], json!("COMPTE_TITRES"));
    assert_eq!(account["provider"], json!("Interactive Brokers"));
    assert_eq!(account["currency"], json!("EUR"));
    assert_eq!(account["color"], json!("#d81222"));
    assert_eq!(account["isManual"], json!(false));
    assert_eq!(account["hidden"], json!(false));
    assert_eq!(account["listCollapsed"], json!(false));
    assert_eq!(account["lastSyncedAt"], json!("2026-01-15T10:00:00Z"));
    // PLTR is valued at nothing: no recorded price. 10 x 180 + 5 x 90.
    let balance = dec(&account["currentBalance"].to_string());
    assert_eq!(balance, dec("2250"));
    assert_eq!(dec(&account["currentBalanceEur"].to_string()), dec("2250"));

    let id = account["id"].as_i64().unwrap();
    let holdings = f.holdings(id).await;
    let tickers: Vec<&str> = holdings.iter().map(|h| h.0.as_str()).collect();
    assert_eq!(tickers, ["AAPL", "IWDA", "PLTR"]);
    assert_eq!(holdings[0].1, dec("10"));
    assert_eq!(holdings[0].2, Some(dec("138")));
    assert_eq!(holdings[1].2, Some(dec("80")));
    // A USD line without fxRateToBase keeps an unknown cost basis, not 40 "EUR".
    assert_eq!(holdings[2].2, None);
    let isins: Vec<(String, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        isins,
        vec![
            ("AAPL".into(), Some("US0378331005".into())),
            ("IWDA".into(), Some("IE00B4L5Y983".into())),
            ("PLTR".into(), None),
        ],
        "a line without an ISIN stores none"
    );

    let (balance, external): (Decimal, String) = picsou::db::query_as(
        "SELECT current_balance, external_account_id FROM account WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(balance, dec("2250"));
    assert_eq!(external, "ibkr_U1234567");
    let snapshot: Decimal = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
    )
    .bind(id)
    .bind(f.app.state.clock.today())
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(snapshot, dec("2250"));

    let status = f.status().await;
    assert_eq!(status["status"], json!("CONNECTED"));
    assert_eq!(status["lastSyncedAt"], json!("2026-01-15T10:00:00Z"));
}

#[tokio::test]
async fn an_isin_line_without_an_isin_quote_keeps_its_statement_value() {
    let f = Fixture::new().await;
    f.connect().await;
    // A price recorded under the ticker is never read for a line carrying an ISIN (#706): the
    // statement mark is the only value left. 10 x 200 USD x 0.92 = 1840 EUR; PLTR has no ISIN
    // and no quote, so it stays unpriced.
    f.price("AAPL", "999").await;
    f.flex(&[&statement("", MIXED)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let account = &body[0];
    // IWDA: 5 x 90 EUR = 450.
    assert_eq!(dec(&account["currentBalance"].to_string()), dec("2290"));
    let id = account["id"].as_i64().unwrap();
    let values: Vec<(String, Option<Decimal>)> = picsou::db::query_as(
        "SELECT ticker, provider_value_eur FROM account_holding WHERE account_id = $1 \
         ORDER BY ticker",
    )
    .bind(id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        values,
        vec![
            ("AAPL".into(), Some(dec("1840"))),
            ("IWDA".into(), Some(dec("450"))),
            ("PLTR".into(), None),
        ]
    );
}

#[tokio::test]
async fn a_resync_replaces_holdings_and_an_emptied_account_is_worth_zero() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("AAPL", "180").await;
    f.flex(&[&statement("", MIXED)]).await;
    let (_, first) = f.sync().await;
    let id = first[0]["id"].as_i64().unwrap();

    f.server.reset().await;
    f.flex(&[&statement(
        "<AccountInformation accountId=\"U1234567\" currency=\"EUR\" />",
        "",
    )])
    .await;
    let (status, second) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second[0]["id"].as_i64(), Some(id));
    assert_eq!(dec(&second[0]["currentBalance"].to_string()), Decimal::ZERO);
    assert!(f.holdings(id).await.is_empty());
    assert_eq!(f.account_count().await, 1);
}

#[tokio::test]
async fn opposite_legs_netting_to_zero_persist_no_holding() {
    let f = Fixture::new().await;
    f.connect().await;
    let legs = r#"
        <OpenPosition accountId="U1234567" currency="EUR" assetCategory="STK" symbol="ABC"
            position="5" markPrice="10" costBasisPrice="9" levelOfDetail="SUMMARY" />
        <OpenPosition accountId="U1234567" currency="EUR" assetCategory="STK" symbol="ABC"
            position="-5" markPrice="10" costBasisPrice="11" levelOfDetail="SUMMARY" />"#;
    f.flex(&[&statement("", legs)]).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(f.holdings(body[0]["id"].as_i64().unwrap()).await.is_empty());
}

#[tokio::test]
async fn a_non_eur_base_currency_fails_the_sync_and_persists_nothing() {
    let f = Fixture::new().await;
    f.connect().await;
    f.flex(&[&statement(
        "<AccountInformation accountId=\"U1234567\" currency=\"USD\" />",
        MIXED,
    )])
    .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = body["detail"].as_str().unwrap();
    assert!(
        detail.contains("IBKR account base currency is USD"),
        "{detail}"
    );
    assert!(detail.contains("EUR-based accounts"), "{detail}");
    assert_eq!(f.account_count().await, 0);
    // The ERROR status survives the rolled-back sync.
    assert_eq!(f.status().await["status"], json!("ERROR"));
}

#[tokio::test]
async fn an_expired_token_surfaces_ibkr_message_and_needs_reauth() {
    let f = Fixture::new().await;
    f.connect().await;
    Mock::given(method("GET"))
        .and(path("/SendRequest"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1012</ErrorCode>\
             <ErrorMessage>Token has expired.</ErrorMessage></FlexStatementResponse>",
        ))
        .mount(&f.server)
        .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["detail"],
        json!("Interactive Brokers: Token has expired. (code 1012)")
    );
    // The code every connector gives a session only a new login clears.
    assert_eq!(body["code"], json!("SESSION_EXPIRED"));
    assert_eq!(f.status().await["status"], json!("REAUTH_REQUIRED"));

    let result = ibkr::resync_reporting(&f.app.state, f.member_id).await;
    assert_eq!(result.source, "ibkr");
    assert_eq!(result.status, SyncStatus::NeedsReauth);
    assert_eq!(result.message, "Reauthentication required");
    assert_eq!(f.status().await["status"], json!("REAUTH_REQUIRED"));

    // A new token clears it.
    f.connect().await;
    assert_eq!(f.status().await["status"], json!("CONNECTED"));
}

/// Hold the first Flex reply until the competing operation has committed, forwarding
/// subsequent requests to the fixture. A slow CI worker cannot reverse the order.
async fn during_first_reply(
    first: &'static str,
    meanwhile: impl AsyncFnOnce(&Fixture),
) -> (Fixture, (StatusCode, Value)) {
    use axum::routing::get;
    use tokio::sync::Notify;

    let server = MockServer::start().await;
    let upstream = server.uri();
    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let waiting = Arc::clone(&arrived);
    let resume = Arc::clone(&release);
    let initial = Arc::new(AtomicBool::new(true));
    let route = get(move |uri: axum::http::Uri| {
        let hold = initial.swap(false, Ordering::SeqCst);
        let waiting = Arc::clone(&waiting);
        let resume = Arc::clone(&resume);
        let url = format!("{upstream}{uri}");
        async move {
            if hold {
                waiting.notify_one();
                resume.notified().await;
                return first.to_owned();
            }
            reqwest::get(url).await.unwrap().text().await.unwrap()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, axum::Router::new().fallback(route))
            .await
            .unwrap();
    });
    let f = Fixture::build(base, server, None, None).await;
    f.connect().await;
    let (sync, ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(f.sync(), async {
            arrived.notified().await;
            meanwhile(&f).await;
            release.notify_one();
        })
    })
    .await
    .expect("both operations must finish");
    task.abort();
    (f, sync)
}

const REFUSED: &str = "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1015</ErrorCode>\
    <ErrorMessage>Token is invalid.</ErrorMessage></FlexStatementResponse>";
const SUCCESS: &str = "<FlexStatementResponse><Status>Success</Status>\
    <ReferenceCode>5550001</ReferenceCode></FlexStatementResponse>";

#[tokio::test]
async fn a_token_pasted_while_the_old_one_is_refused_stays_connected() {
    let expired = "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1012</ErrorCode>\
        <ErrorMessage>Token has expired.</ErrorMessage></FlexStatementResponse>";
    let (f, sync) = during_first_reply(expired, async |f| f.connect().await).await;
    assert_eq!(sync.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(sync.1["code"], json!("SESSION_EXPIRED"));
    assert_eq!(f.status().await["status"], json!("CONNECTED"));
}

async fn refuse_token(f: &Fixture, token: &str) {
    Mock::given(method("GET"))
        .and(path("/SendRequest"))
        .and(query_param("t", token))
        .respond_with(ResponseTemplate::new(200).set_body_string(REFUSED))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/GetStatement"))
        .respond_with(ResponseTemplate::new(200).set_body_string(statement(CASH_REPORT, "")))
        .mount(&f.server)
        .await;
    assert_eq!(f.sync().await.1["code"], "SESSION_EXPIRED");
    assert_eq!(f.status().await["status"], "REAUTH_REQUIRED");
}

#[tokio::test]
async fn stale_positions_cannot_clear_a_new_tokens_refusal() {
    let (f, stale) = during_first_reply(SUCCESS, async |f| {
        let response = f
            .admin
            .post("/api/ibkr/connect")
            .json(&json!({"token": "replacement-token", "queryId": QUERY}))
            .send()
            .await;
        assert_eq!(response.status, StatusCode::NO_CONTENT);
        refuse_token(f, "replacement-token").await;
    })
    .await;
    assert_eq!(f.status().await["status"], "REAUTH_REQUIRED");
    assert_eq!(f.account_count().await, 0);
    assert_eq!(stale.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn stale_positions_cannot_clear_the_same_tokens_refusal() {
    let (f, stale) = during_first_reply(SUCCESS, async |f| refuse_token(f, TOKEN).await).await;
    assert_eq!(f.status().await["status"], "REAUTH_REQUIRED");
    assert_eq!(f.account_count().await, 0);
    assert_eq!(stale.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_late_generic_error_cannot_clear_the_same_tokens_refusal() {
    let invalid_query = "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1014</ErrorCode>\
        <ErrorMessage>Query is invalid.</ErrorMessage></FlexStatementResponse>";
    let (f, failed) =
        during_first_reply(invalid_query, async |f| refuse_token(f, TOKEN).await).await;
    assert_eq!(failed.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(f.status().await["status"], "REAUTH_REQUIRED");
}

#[tokio::test]
async fn only_a_successful_retry_can_clear_a_refusal_without_reconnecting() {
    let f = Fixture::new().await;
    f.connect().await;
    refuse_token(&f, TOKEN).await;
    f.server.reset().await;
    // A provider outage gives no evidence that the refused token works again.
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&f.server)
        .await;
    assert_eq!(f.sync().await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(f.status().await["status"], "REAUTH_REQUIRED");
    f.server.reset().await;
    f.flex(&[&statement(CASH_REPORT, "")]).await;
    assert_eq!(f.sync().await.0, StatusCode::OK);
    assert_eq!(f.status().await["status"], "CONNECTED");
}

#[tokio::test]
async fn another_flex_refusal_is_an_uncoded_error() {
    let f = Fixture::new().await;
    f.connect().await;
    Mock::given(method("GET"))
        .and(path("/SendRequest"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1014</ErrorCode>\
             <ErrorMessage>Query is invalid.</ErrorMessage></FlexStatementResponse>",
        ))
        .mount(&f.server)
        .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.get("code").is_none(), "{body}");
    assert_eq!(f.status().await["status"], json!("ERROR"));
    let result = ibkr::resync_reporting(&f.app.state, f.member_id).await;
    assert_eq!(result.status, SyncStatus::Failed);
}

#[tokio::test]
async fn upstream_failures_map_to_sync_errors() {
    let f = Fixture::new().await;
    f.connect().await;
    let cases = [
        (
            ResponseTemplate::new(500).set_body_string("<oops/>"),
            "Interactive Brokers returned HTTP 500. Please check your token and try again.",
        ),
        (
            ResponseTemplate::new(200).set_body_string("  "),
            "Interactive Brokers returned an empty response. Please try again.",
        ),
        (
            ResponseTemplate::new(200).set_body_string("<html><body>Maintenance<br></body></html>"),
            "Interactive Brokers returned an unexpected (non-XML) response.",
        ),
        (
            ResponseTemplate::new(200).set_body_string(
                "<!DOCTYPE r [<!ENTITY x SYSTEM \"file:///etc/hosts\">]><r>&x;</r>",
            ),
            "Interactive Brokers returned an unexpected (non-XML) response.",
        ),
        (
            ResponseTemplate::new(200).set_body_string(
                "<FlexStatementResponse><Status>Success</Status></FlexStatementResponse>",
            ),
            "IBKR did not return a reference code. Check your token and query id.",
        ),
        (
            ResponseTemplate::new(200).set_body_string(
                "<FlexStatementResponse><Status>Warn</Status></FlexStatementResponse>",
            ),
            "Interactive Brokers: IBKR rejected the Flex request (root=FlexStatementResponse, status=Warn)",
        ),
    ];
    for (template, expected) in cases {
        f.server.reset().await;
        Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .respond_with(template)
            .mount(&f.server)
            .await;
        let (status, body) = f.sync().await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["detail"], json!(expected));
        // Never echoes the token, whatever failed.
        assert!(!body.to_string().contains(TOKEN));
        f.app.clock.advance(std::time::Duration::from_secs(60));
    }
}

#[tokio::test]
async fn an_unreachable_service_is_a_sync_error_without_the_token() {
    // Nothing listens on the discard port.
    let app = TestApp::builder()
        .env("IBKR_FLEX_URL", "http://127.0.0.1:9")
        .with_admin()
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let connect = admin
        .post("/api/ibkr/connect")
        .json(&json!({"token": TOKEN, "queryId": QUERY}))
        .send()
        .await;
    assert_eq!(connect.status, StatusCode::NO_CONTENT);
    let response = admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = response.json()["detail"].as_str().unwrap().to_owned();
    assert!(
        detail.starts_with("Unable to reach Interactive Brokers: "),
        "{detail}"
    );
    assert!(!detail.contains(TOKEN), "{detail}");
}

#[tokio::test]
async fn a_statement_still_generating_is_polled_again() {
    let f = Fixture::new().await;
    f.connect().await;
    f.flex(&[
        "<FlexStatementResponse><Status>Warn</Status><ErrorCode>1019</ErrorCode>\
         <ErrorMessage>Statement generation in progress. Please try again shortly.</ErrorMessage>\
         </FlexStatementResponse>",
        &statement("", MIXED),
    ])
    .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_statement_error_on_get_statement_is_reported() {
    let f = Fixture::new().await;
    f.connect().await;
    f.flex(&[
        "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1015</ErrorCode>\
              <ErrorMessage>Token is invalid.</ErrorMessage></FlexStatementResponse>",
    ])
    .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["detail"],
        json!("Interactive Brokers: Token is invalid. (code 1015)")
    );
    assert_eq!(body["code"], json!("SESSION_EXPIRED"));
    assert_eq!(f.status().await["status"], json!("REAUTH_REQUIRED"));
}

#[tokio::test]
async fn several_sections_for_one_account_are_refused() {
    let f = Fixture::new().await;
    f.connect().await;
    f.flex(&["<FlexQueryResponse><FlexStatements count=\"2\">\
              <FlexStatement accountId=\"U1234567\"><OpenPositions/></FlexStatement>\
              <FlexStatement accountId=\"U1234567\"><OpenPositions/></FlexStatement>\
              </FlexStatements></FlexQueryResponse>"])
        .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("Last Business Day")
    );
    assert_eq!(f.account_count().await, 0);
}

#[tokio::test]
async fn undecryptable_credentials_read_as_error_and_ask_to_reconnect() {
    let f = Fixture::new().await;
    f.connect().await;
    picsou::db::query("UPDATE ibkr_connection SET token = 'not-a-ciphertext'")
        .execute(&f.app.state.db)
        .await
        .unwrap();
    let status = f.status().await;
    assert_eq!(status["connected"], json!(true));
    assert_eq!(status["status"], json!("ERROR"));
    assert_eq!(status["maskedToken"], json!("••••"));

    let (code, body) = f.sync().await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = body["detail"].as_str().unwrap();
    assert!(
        detail.contains("decrypt") && detail.contains("reconnect"),
        "{detail}"
    );
    assert!(f.server.received_requests().await.unwrap().is_empty());
    let stored: String = picsou::db::query_scalar("SELECT status FROM ibkr_connection")
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    assert_eq!(stored, "ERROR");

    let result = ibkr::resync_reporting(&f.app.state, f.member_id).await;
    assert_eq!(result.status, SyncStatus::Failed);
    assert_eq!(result.message, "Sync failed");
}

#[tokio::test]
async fn a_soft_deleted_account_is_not_resurrected() {
    let f = Fixture::new().await;
    f.connect().await;
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, currency, current_balance, external_account_id, \
         is_manual, color, hidden, deleted_at, created_at, updated_at) VALUES ($1, 'Gone', \
         'COMPTE_TITRES', 'EUR', 0, 'ibkr_U1234567', false, '#d81222', false, now(), now(), now())",
    )
    .bind(f.member_id)
    .execute(&f.app.state.db)
    .await
    .unwrap();
    f.flex(&[&statement("", MIXED)]).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
    let holdings: i64 = picsou::db::query_scalar("SELECT count(*) FROM account_holding")
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    assert_eq!(holdings, 0);
    let status = f.status().await;
    assert_eq!(status["status"], json!("CONNECTED"));
    assert!(status["lastSyncedAt"].is_string());
}

#[tokio::test]
async fn sync_is_rate_limited_per_client_ip() {
    let f = Fixture::new().await;
    for _ in 0..6 {
        let (status, _) = f.sync().await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        body["detail"],
        json!("Too many sync requests. Please wait a moment before trying again.")
    );
    let other_ip = f
        .admin
        .post("/api/ibkr/sync")
        .header("X-Forwarded-For", "10.0.0.6")
        .send()
        .await;
    // The in-process peer is not a trusted proxy, so the header changes nothing.
    assert_eq!(other_ip.status, StatusCode::TOO_MANY_REQUESTS);
    f.app.clock.advance(std::time::Duration::from_secs(60));
    assert_eq!(f.sync().await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn resync_reporting_skips_without_connection_and_reports_success() {
    let f = Fixture::new().await;
    let skipped = ibkr::resync_reporting(&f.app.state, f.member_id).await;
    assert_eq!(skipped.status, SyncStatus::SkippedNotConnected);
    assert_eq!(skipped.message, "No connection");
    assert!(f.server.received_requests().await.unwrap().is_empty());

    f.connect().await;
    f.flex(&[&statement("", MIXED)]).await;
    let synced = ibkr::resync_reporting(&f.app.state, f.member_id).await;
    assert_eq!(synced.status, SyncStatus::Synced);
    assert_eq!(synced.message, "");
    assert_eq!(f.account_count().await, 1);
}

#[tokio::test]
async fn the_database_stays_writable_while_the_tickers_are_resolved() {
    let openfigi = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!([
        {"data": [{"ticker": "IWDA", "exchCode": "NA", "name": "ISHARES CORE MSCI WORLD"}]}
    ])));
    Mock::given(method("POST"))
        .and(path("/v3/mapping"))
        .respond_with(slow)
        .mount(&openfigi)
        .await;
    let f = Fixture::with_openfigi(Some(&openfigi)).await;
    f.connect().await;
    f.flex(&[&statement(
        "",
        r#"<OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
            symbol="IWDA" description="ISHARES CORE MSCI WORLD" isin="IE00B4L5Y983" position="5"
            markPrice="90.00" costBasisPrice="80.00" levelOfDetail="SUMMARY" />"#,
    )])
    .await;

    let (status, body) = stays_writable_while(&f.app.state.db, &asked, f.sync()).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().expect("the synced account");
    assert_eq!(f.holdings(id).await.len(), 1);
}

#[tokio::test]
async fn oversized_flex_response_body_fails_the_sync() {
    let f = Fixture::new().await;
    f.connect().await;
    let huge = format!(
        "<FlexStatementResponse timestamp=\"x\"><Status>Success</Status>\
         <ReferenceCode>5550001</ReferenceCode></FlexStatementResponse>{}",
        " ".repeat(8 * 1024 * 1024)
    );
    Mock::given(method("GET"))
        .and(path("/SendRequest"))
        .respond_with(ResponseTemplate::new(200).set_body_string(huge))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/GetStatement"))
        .respond_with(ResponseTemplate::new(200).set_body_string(statement("", "")))
        .mount(&f.server)
        .await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["detail"],
        json!("Interactive Brokers returned an unexpected (non-XML) response.")
    );
    assert!(!body.to_string().contains(TOKEN));
}

#[tokio::test]
async fn duplicate_ticker_merge_keeps_the_first_valid_isin() {
    let f = Fixture::new().await;
    f.connect().await;
    let legs = r#"
        <OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
            symbol="AAPL" description="APPLE INC" isin="us0378331005" position="4" markPrice="200"
            costBasisPrice="150" levelOfDetail="SUMMARY" />
        <OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
            symbol="AAPL" description="APPLE INC" isin="US037833100A" position="6" markPrice="200"
            costBasisPrice="160" levelOfDetail="SUMMARY" />"#;
    f.flex(&[&statement("", legs)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    let rows: Vec<(String, Decimal, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, quantity, isin FROM account_holding WHERE account_id = $1 ORDER BY ticker",
    )
    .bind(id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            "AAPL".to_owned(),
            dec("10"),
            Some("US0378331005".to_owned())
        )]
    );
}

/// Two legs of one ticker with different marks: the stored statement value is the sum of each
/// leg's quantity x mark, whichever leg the statement lists first.
#[tokio::test]
async fn merged_legs_keep_the_sum_of_their_own_marks_as_statement_value() {
    let leg = |isin: &str, mark: &str| {
        format!(
            r#"<OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
                symbol="AAPL" description="APPLE INC" isin="{isin}" position="5" markPrice="{mark}"
                costBasisPrice="90" levelOfDetail="SUMMARY" />"#
        )
    };
    for (first, second) in [("100", "200"), ("200", "100")] {
        let f = Fixture::new().await;
        f.connect().await;
        let legs = format!(
            "{}{}",
            leg("US0378331005", first),
            leg("US037833100A", second)
        );
        f.flex(&[&statement("", &legs)]).await;

        let (status, body) = f.sync().await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = body[0]["id"].as_i64().unwrap();
        let rows: Vec<(String, Decimal, Option<Decimal>)> = picsou::db::query_as(
            "SELECT ticker, quantity, provider_value_eur FROM account_holding \
             WHERE account_id = $1",
        )
        .bind(id)
        .fetch_all(&f.app.state.db)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![("AAPL".to_owned(), dec("10"), Some(dec("1500")))],
            "marks {first} then {second}"
        );
    }
}

/// Positions of a query that also carries the Trades section (empty on the last business day),
/// for an account opened on 2024-12-01, as of Tuesday 2026-01-13.
fn statement_with_trades(positions: &str) -> String {
    format!(
        "<FlexQueryResponse><FlexStatements count=\"1\"><FlexStatement accountId=\"U1234567\" \
         fromDate=\"20260113\" toDate=\"20260113\">\
         <AccountInformation accountId=\"U1234567\" currency=\"EUR\" dateOpened=\"20241201\"/>\
         <OpenPositions>{positions}</OpenPositions><Trades/></FlexStatement></FlexStatements>\
         </FlexQueryResponse>"
    )
}

/// IWDA bought then partly sold in EUR, AAPL bought and sold in USD at 0.9, and rows that are not
/// one execution of a security: an order summary, a forex conversion and a cancellation.
const TRADES: &str = r#"<FlexQueryResponse><FlexStatements count="1">
    <FlexStatement accountId="U1234567" fromDate="20241201" toDate="20251130"><Trades>
    <Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK" symbol="IWDA"
        description="ISHARES CORE MSCI WORLD" isin="IE00B4L5Y983" tradeID="1001" tradeDate="20250303"
        buySell="BUY" quantity="8" tradePrice="80" ibCommission="-2" netCash="-642"
        levelOfDetail="EXECUTION" />
    <Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK" symbol="IWDA"
        isin="IE00B4L5Y983" tradeDate="20250303" buySell="BUY" quantity="8" tradePrice="80"
        levelOfDetail="ORDER" />
    <Trade accountId="U1234567" currency="USD" fxRateToBase="0.9" assetCategory="STK" symbol="AAPL"
        description="APPLE INC" isin="US0378331005" tradeID="1002" tradeDate="20250310"
        buySell="BUY" quantity="2" tradePrice="150" ibCommission="-1" netCash="-301"
        levelOfDetail="EXECUTION" />
    <Trade accountId="U1234567" currency="USD" fxRateToBase="0.9" assetCategory="CASH"
        symbol="EUR.USD" tradeID="1003" tradeDate="20250310" buySell="SELL" quantity="-300"
        tradePrice="1.1" levelOfDetail="EXECUTION" />
    <Trade accountId="U1234567" currency="USD" fxRateToBase="0.9" assetCategory="STK" symbol="AAPL"
        isin="US0378331005" tradeID="1004" tradeDate="20250401" buySell="SELL" quantity="-2"
        tradePrice="160" ibCommission="-1" netCash="319" levelOfDetail="EXECUTION" />
    <Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK" symbol="IWDA"
        isin="IE00B4L5Y983" tradeID="1005" tradeDate="20250410" buySell="BUY (Ca.)" quantity="1"
        tradePrice="81" levelOfDetail="EXECUTION" />
    <Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK" symbol="IWDA"
        isin="IE00B4L5Y983" tradeID="1006" tradeDate="20250602" buySell="SELL" quantity="-3"
        tradePrice="90" ibCommission="-2" netCash="268" levelOfDetail="EXECUTION" />
    </Trades></FlexStatement></FlexStatements></FlexQueryResponse>"#;

impl Fixture {
    /// Every dated SendRequest (the trade history) answers its own reference code, whose
    /// statement is `trades`.
    async fn flex_history(&self, trades: &str) {
        Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .and(|request: &wiremock::Request| request.url.query_pairs().any(|(k, _)| k == "fd"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<FlexStatementResponse><Status>Success</Status>\
                 <ReferenceCode>5550002</ReferenceCode></FlexStatementResponse>",
            ))
            .with_priority(2)
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/GetStatement"))
            .and(query_param("q", "5550002"))
            .respond_with(ResponseTemplate::new(200).set_body_string(trades))
            .mount(&self.server)
            .await;
    }

    /// The fd..td ranges of the dated requests received so far.
    async fn history_ranges(&self) -> Vec<(String, String)> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/SendRequest")
            .filter_map(|r| {
                let param = |name: &str| {
                    r.url
                        .query_pairs()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| v.into_owned())
                };
                Some((param("fd")?, param("td")?))
            })
            .collect()
    }

    async fn price_on(&self, ticker: &str, date: &str, price: &str) {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES ($1, $2, $3)",
        )
        .bind(ticker)
        .bind(chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap())
        .bind(dec(price))
        .execute(&self.app.state.db)
        .await
        .unwrap();
    }

    async fn trades(
        &self,
        account_id: i64,
    ) -> Vec<(
        String,
        String,
        Decimal,
        Decimal,
        Option<Decimal>,
        Option<Decimal>,
        String,
    )> {
        picsou::db::query_as(
            "SELECT external_id, tx_type, quantity, amount, price_per_unit, fees, native_currency \
             FROM \"transaction\" WHERE account_id = $1 ORDER BY date, external_id",
        )
        .bind(account_id)
        .fetch_all(&self.app.state.db)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn the_trade_history_is_imported_once_and_draws_the_past_balances() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.price_on("IWDA", "2025-07-01", "95").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    // From the opening day to two days ago (today is 2026-01-15), a year per request.
    assert_eq!(
        f.history_ranges().await,
        vec![
            ("20241201".into(), "20251130".into()),
            ("20251201".into(), "20260113".into()),
        ]
    );
    // Both windows answered the same statement: each trade is stored once, in EUR.
    let expected = vec![
        (
            "ibkr_trade_1001".to_owned(),
            "BUY".to_owned(),
            dec("8"),
            dec("-642"),
            Some(dec("80")),
            Some(dec("2")),
            "EUR".to_owned(),
        ),
        (
            "ibkr_trade_1002".to_owned(),
            "BUY".to_owned(),
            dec("2"),
            dec("-270.9"),
            Some(dec("135")),
            Some(dec("0.9")),
            "EUR".to_owned(),
        ),
        (
            "ibkr_trade_1004".to_owned(),
            "SELL".to_owned(),
            dec("2"),
            dec("287.1"),
            Some(dec("144")),
            Some(dec("0.9")),
            "EUR".to_owned(),
        ),
        (
            "ibkr_trade_1006".to_owned(),
            "SELL".to_owned(),
            dec("3"),
            dec("268"),
            Some(dec("90")),
            Some(dec("2")),
            "EUR".to_owned(),
        ),
    ];
    assert_eq!(f.trades(id).await, expected);

    // The replay values 8 IWDA before AAPL was bought, and the 5 kept after the sale.
    let past: Vec<(chrono::NaiveDate, Decimal)> = picsou::db::query_as(
        "SELECT date, balance FROM balance_snapshot WHERE account_id = $1 AND date < $2 ORDER BY date",
    )
    .bind(id)
    .bind(f.app.state.clock.today())
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    let on = |day: &str| {
        let day = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
        past.iter().find(|(date, _)| *date == day).map(|(_, b)| *b)
    };
    assert_eq!(on("2025-03-05"), Some(dec("680")));
    assert_eq!(on("2025-07-01"), Some(dec("475")));

    // The next sync asks again from a week before the day it fetched through, and imports
    // nothing twice.
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        f.history_ranges().await.last().cloned(),
        Some(("20260106".into(), "20260113".into()))
    );
    assert_eq!(f.trades(id).await, expected);

    // A later statement cancels the IWDA sale: the stored trade goes.
    f.server.reset().await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(
        r#"<FlexQueryResponse><FlexStatements count="1"><FlexStatement accountId="U1234567">
        <Trades><Trade accountId="U1234567" currency="EUR" assetCategory="STK" symbol="IWDA"
            tradeID="1007" origTradeID="1006" tradeDate="20260112" buySell="SELL (Ca.)"
            quantity="3" levelOfDetail="EXECUTION" /></Trades>
        </FlexStatement></FlexStatements></FlexQueryResponse>"#,
    )
    .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(f.trades(id).await, expected[..3].to_vec());

    // New credentials may cover other accounts or dates: the history is asked from the opening.
    f.connect().await;
    assert_eq!(f.trades_fetched_through().await, None);
    // An import started with the previous credentials no longer owns the connection.
    let connection = picsou::sync::ibkr::connection::find_by_member(&f.app.state.db, f.member_id)
        .await
        .unwrap()
        .unwrap();
    let previous = connection.credentials_generation - 1;
    let mut tx = f.app.state.db.begin().await.unwrap();
    assert!(
        !ibkr::connection::still_owned(&mut tx, connection.id, previous)
            .await
            .unwrap()
    );
    assert!(
        ibkr::connection::still_owned(&mut tx, connection.id, connection.credentials_generation)
            .await
            .unwrap()
    );
    tx.rollback().await.unwrap();
}

const IWDA_5: &str = r#"<OpenPosition accountId="U1234567" currency="EUR" fxRateToBase="1"
    assetCategory="STK" symbol="IWDA" isin="IE00B4L5Y983" position="5" markPrice="90"
    costBasisPrice="80" levelOfDetail="SUMMARY" />"#;

impl Fixture {
    /// The day the history of U1234567 was fetched through.
    async fn trades_fetched_through(&self) -> Option<chrono::NaiveDate> {
        picsou::db::query_scalar(
            "SELECT h.fetched_through FROM ibkr_trade_history h JOIN account a ON a.id = h.account_id \
             WHERE a.external_account_id = 'ibkr_U1234567'",
        )
        .fetch_optional(&self.app.state.db)
        .await
        .unwrap()
    }

    /// The dated SendRequest for `fd` answers `body` (`times` times, every time when None),
    /// ahead of flex_history's success.
    async fn dated_answer(&self, fd: &str, body: &str, times: Option<u64>) {
        let mock = Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .and(query_param("fd", fd))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .with_priority(1);
        let mock = match times {
            Some(n) => mock.up_to_n_times(n),
            None => mock,
        };
        mock.mount(&self.server).await;
    }
}

const FAIL_1003: &str = "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1003</ErrorCode>\
    <ErrorMessage>Statement is not available.</ErrorMessage></FlexStatementResponse>";

#[tokio::test]
async fn a_rate_limited_window_is_asked_again() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    f.dated_answer(
        "20251201",
        "<FlexStatementResponse><Status>Fail</Status><ErrorCode>1018</ErrorCode>\
         <ErrorMessage>Too many requests have been made from this token.</ErrorMessage>\
         </FlexStatementResponse>",
        Some(1),
    )
    .await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ranges = f.history_ranges().await;
    assert_eq!(
        ranges,
        vec![
            ("20241201".into(), "20251130".into()),
            ("20251201".into(), "20260113".into()),
            ("20251201".into(), "20260113".into()),
        ],
        "the rate-limited window is asked again"
    );
    assert_eq!(f.trades(body[0]["id"].as_i64().unwrap()).await.len(), 4);
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 13)
    );
}

#[tokio::test]
async fn a_failed_history_still_syncs_the_positions() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    // A window without statement fails the history, never reads as an empty year.
    f.dated_answer("20251201", FAIL_1003, None).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(f.holdings(id).await.len(), 1);
    assert!(f.trades(id).await.is_empty());
    // Not recorded as fetched: the next sync starts again from the opening.
    assert_eq!(f.trades_fetched_through().await, None);
    assert_eq!(f.status().await["status"], json!("CONNECTED"));
}

#[tokio::test]
async fn no_history_without_the_opening_date_or_for_a_deleted_account() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    let without_opening = statement_with_trades(IWDA_5).replace(" dateOpened=\"20241201\"", "");
    f.flex(&[&without_opening]).await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(f.history_ranges().await.is_empty());

    picsou::db::query(
        "UPDATE account SET deleted_at = now() WHERE external_account_id = 'ibkr_U1234567'",
    )
    .execute(&f.app.state.db)
    .await
    .unwrap();
    f.server.reset().await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(f.history_ranges().await.is_empty());
}

#[tokio::test]
async fn a_query_without_the_trades_section_asks_for_no_history() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    // Dated and opened: only the missing Trades section keeps the history from being asked.
    let without_trades = statement_with_trades(IWDA_5).replace("<Trades/>", "");
    assert_ne!(without_trades, statement_with_trades(IWDA_5));
    f.flex(&[&without_trades]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(f.history_ranges().await.is_empty());
    assert!(f.trades(body[0]["id"].as_i64().unwrap()).await.is_empty());
}

#[tokio::test]
async fn an_account_without_opening_date_does_not_block_the_others() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    // U1234567 reports its opening, U7654321 does not.
    let two_accounts = format!(
        "<FlexQueryResponse><FlexStatements count=\"2\">\
         <FlexStatement accountId=\"U1234567\" toDate=\"20260113\">\
         <AccountInformation accountId=\"U1234567\" currency=\"EUR\" dateOpened=\"20241201\"/>\
         <OpenPositions>{IWDA_5}</OpenPositions><Trades/></FlexStatement>\
         <FlexStatement accountId=\"U7654321\" toDate=\"20260113\">\
         <AccountInformation accountId=\"U7654321\" currency=\"EUR\"/>\
         <OpenPositions/><Trades/></FlexStatement></FlexStatements></FlexQueryResponse>"
    );
    f.flex(&[&two_accounts]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        f.history_ranges().await.len(),
        2,
        "U1234567 from its opening"
    );
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 13)
    );
    let other_progress: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM ibkr_trade_history h JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = 'ibkr_U7654321'",
    )
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(other_progress, 0, "U7654321 waits for its opening date");
}

impl Fixture {
    /// The trade history answers `trades` after two seconds, long enough for the test's own
    /// requests to land first. A response held until the test releases it would block the
    /// others: wiremock answers on a single thread.
    async fn delayed_history(&self, trades: &str) {
        Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .and(|request: &wiremock::Request| request.url.query_pairs().any(|(k, _)| k == "fd"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<FlexStatementResponse><Status>Success</Status>\
                 <ReferenceCode>5550002</ReferenceCode></FlexStatementResponse>",
            ))
            .with_priority(2)
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/GetStatement"))
            .and(query_param("q", "5550002"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(trades)
                    .set_delay(std::time::Duration::from_secs(2)),
            )
            .mount(&self.server)
            .await;
    }

    async fn connection_id(&self) -> i64 {
        picsou::db::query_scalar("SELECT id FROM ibkr_connection")
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }

    /// Waits for every background import of the connection.
    async fn wait_for_history(&self, connection_id: i64) {
        for _ in 0..600 {
            if !ibkr::trade_history_running(&self.app.state, connection_id) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the trade history never finished");
    }
}

#[tokio::test]
async fn an_import_overtaken_by_a_reconnection_writes_nothing() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    // The history answers after the reconnection.
    f.delayed_history(TRADES).await;

    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let id = response.json()[0]["id"].as_i64().unwrap();
    f.connect().await;
    let connection_id = f.connection_id().await;
    assert!(
        ibkr::trade_history_running(&f.app.state, connection_id),
        "the reconnection landed while the import was still fetching"
    );
    f.wait_for_history(connection_id).await;
    assert!(
        f.trades(id).await.is_empty(),
        "no trade from the previous credentials"
    );
    assert_eq!(f.trades_fetched_through().await, None);
}

#[tokio::test]
async fn positions_synced_again_during_an_import_defer_its_history() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    // The second sync reports 2 IWDA: 3 sold after the day the first import fetches through.
    f.flex(&[
        &statement_with_trades(IWDA_5),
        &statement_with_trades(&IWDA_5.replace("position=\"5\"", "position=\"2\"")),
    ])
    .await;
    f.delayed_history(TRADES).await;

    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let id = response.json()[0]["id"].as_i64().unwrap();
    // Same clock: the two syncs write the same timestamp, only the holdings differ.
    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let connection_id = f.connection_id().await;
    assert!(
        ibkr::trade_history_running(&f.app.state, connection_id),
        "the first import was still fetching"
    );
    f.wait_for_history(connection_id).await;

    // The trades are stored, but compared with the newer holdings they would take 3 IWDA off
    // every day: nothing is drawn until an import fetched for those holdings.
    assert_eq!(f.trades(id).await.len(), 4);
    assert_eq!(f.balance_on(id, "2025-03-05").await, None);
}

#[tokio::test]
async fn no_history_for_a_statement_without_its_date() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    let undated =
        statement_with_trades(IWDA_5).replace(" fromDate=\"20260113\" toDate=\"20260113\"", "");
    assert_ne!(undated, statement_with_trades(IWDA_5));
    f.flex(&[&undated]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(f.history_ranges().await.is_empty());
}

#[tokio::test]
async fn the_past_is_drawn_again_when_a_price_arrives_later() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    let drawn_on = |day: &'static str| {
        let db = f.app.state.db.clone();
        async move {
            picsou::db::query_scalar::<i64>(
                "SELECT count(*) FROM balance_snapshot WHERE account_id = $1 AND date = $2",
            )
            .bind(id)
            .bind(chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap())
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(drawn_on("2025-03-05").await, 0, "no price that day yet");

    // The price arrives; the next sync has no new trade, yet draws the day.
    f.price_on("IWDA", "2025-03-05", "85").await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(drawn_on("2025-03-05").await, 1);
}

impl Fixture {
    async fn balance_on(&self, account_id: i64, day: &str) -> Option<Decimal> {
        picsou::db::query_scalar(
            "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
        )
        .bind(account_id)
        .bind(chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap())
        .fetch_optional(&self.app.state.db)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn a_sync_after_a_reconnection_imports_while_the_previous_import_runs() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.delayed_history(TRADES).await;

    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let id = response.json()[0]["id"].as_i64().unwrap();
    f.connect().await;
    // The new credentials' sync starts its own import while the previous one still waits; that
    // one then writes nothing.
    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let connection_id = f.connection_id().await;
    let generations: Vec<i32> = f
        .app
        .state
        .sync
        .ibkr
        .history_running
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| *id == connection_id)
        .map(|(_, generation)| *generation)
        .collect();
    assert_eq!(
        generations.len(),
        2,
        "both credentials' imports run at once: {generations:?}"
    );
    f.wait_for_history(connection_id).await;
    assert_eq!(f.trades(id).await.len(), 4);
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 13)
    );
}

const IWDA_BOUGHT_IN_2025: &str = r#"<Trade accountId="U1234567" currency="EUR" fxRateToBase="1"
    assetCategory="STK" symbol="IWDA" isin="IE00B4L5Y983" tradeID="2001" tradeDate="20250303"
    buySell="BUY" quantity="8" tradePrice="80" levelOfDetail="EXECUTION" />"#;

/// IWDA: 3 sold on Wednesday 2026-01-14, the day the positions describe.
const IWDA_SOLD_ON_THE_14TH: &str = r#"<Trade accountId="U1234567" currency="EUR" fxRateToBase="1"
    assetCategory="STK" symbol="IWDA" isin="IE00B4L5Y983" tradeID="2002" tradeDate="20260114"
    buySell="SELL" quantity="-3" tradePrice="90" levelOfDetail="EXECUTION" />"#;

fn trades_statement(trades: &str) -> String {
    format!(
        "<FlexQueryResponse><FlexStatements count=\"1\"><FlexStatement accountId=\"U1234567\">\
         <Trades>{trades}</Trades></FlexStatement></FlexStatements></FlexQueryResponse>"
    )
}

#[tokio::test]
async fn the_history_is_fetched_through_the_day_the_positions_describe() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2026-01-13", "90").await;
    // The positions are those of 2026-01-14, after the sale.
    let dated = statement_with_trades(IWDA_5).replace("20260113", "20260114");
    f.flex(&[&dated]).await;
    // Only a window through 2026-01-14 reports the sale.
    f.flex_history(&trades_statement(IWDA_BOUGHT_IN_2025)).await;
    Mock::given(method("GET"))
        .and(path("/SendRequest"))
        .and(query_param("fd", "20251201"))
        .and(query_param("td", "20260114"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<FlexStatementResponse><Status>Success</Status>\
             <ReferenceCode>5550003</ReferenceCode></FlexStatementResponse>",
        ))
        .with_priority(1)
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/GetStatement"))
        .and(query_param("q", "5550003"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(trades_statement(&format!(
                "{IWDA_BOUGHT_IN_2025}{IWDA_SOLD_ON_THE_14TH}"
            ))),
        )
        .mount(&f.server)
        .await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(
        f.history_ranges().await.last().cloned(),
        Some(("20251201".into(), "20260114".into()))
    );
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 14)
    );
    // The sale is in the trades: the 8 shares held the day before are all counted.
    assert_eq!(f.balance_on(id, "2026-01-13").await, Some(dec("720")));
}

#[tokio::test]
async fn no_day_is_drawn_past_the_day_the_trades_were_fetched_through() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2026-01-13", "90").await;
    f.price_on("IWDA", "2026-01-14", "90").await;
    // Positions of 2026-01-13: the trades are fetched through that day.
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(f.balance_on(id, "2026-01-13").await, Some(dec("450")));
    assert_eq!(
        f.balance_on(id, "2026-01-14").await,
        None,
        "its trades are not fetched yet"
    );
}

#[tokio::test]
async fn a_failed_price_backfill_is_asked_again_for_stored_trades() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(|request: &wiremock::Request| request.url.path().starts_with("/v8/finance/chart/AAPL"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&yahoo)
        .await;
    let f = Fixture::with_providers(None, Some(&yahoo)).await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let aapl_prices = || async {
        picsou::db::query_scalar::<i64>("SELECT count(*) FROM price_snapshot WHERE ticker = 'AAPL'")
            .fetch_one(&f.app.state.db)
            .await
            .unwrap()
    };
    assert_eq!(aapl_prices().await, 0, "the provider failed");

    // The provider is back; the next import brings no AAPL trade, yet asks for its prices.
    yahoo.reset().await;
    let day = |d: i64| 1_768_478_400 - d * 86_400;
    Mock::given(method("GET"))
        .and(|request: &wiremock::Request| request.url.path().starts_with("/v8/finance/chart/AAPL"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 150.0},
                "timestamp": [day(2), day(1)],
                "indicators": {"quote": [{"close": [148.5, 150.25]}]}
            }]}})),
        )
        .mount(&yahoo)
        .await;
    f.server.reset().await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(&trades_statement("")).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(aapl_prices().await > 0, "AAPL's prices asked again");
}

#[tokio::test]
async fn an_account_whose_positions_pass_the_fetched_day_is_not_drawn() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    // U7654321's statement ends a day earlier: the trades stop on 2026-01-12, before the day
    // U1234567's positions describe.
    let two_accounts = format!(
        "<FlexQueryResponse><FlexStatements count=\"2\">\
         <FlexStatement accountId=\"U1234567\" toDate=\"20260113\">\
         <AccountInformation accountId=\"U1234567\" currency=\"EUR\" dateOpened=\"20241201\"/>\
         <OpenPositions>{IWDA_5}</OpenPositions><Trades/></FlexStatement>\
         <FlexStatement accountId=\"U7654321\" toDate=\"20260112\">\
         <AccountInformation accountId=\"U7654321\" currency=\"EUR\" dateOpened=\"20241201\"/>\
         <OpenPositions/><Trades/></FlexStatement></FlexStatements></FlexQueryResponse>"
    );
    f.flex(&[&two_accounts]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 12)
    );
    assert_eq!(f.trades(id).await.len(), 4, "the trades are stored");
    assert_eq!(
        f.balance_on(id, "2025-03-05").await,
        None,
        "a sale on 2026-01-13 would be missing from them"
    );

    // Its cash is stored from the opening: the next import does not ask from it again, and draws
    // the days.
    f.server.reset().await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260105".to_owned())
    );
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
}

#[tokio::test]
async fn a_sync_writing_the_same_holdings_during_an_import_still_draws_its_history() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.delayed_history(TRADES).await;

    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    let id = response.json()[0]["id"].as_i64().unwrap();
    f.app.clock.advance(std::time::Duration::from_secs(60));
    let response = f.admin.post("/api/ibkr/sync").send().await;
    assert_eq!(response.status, StatusCode::OK);
    f.wait_for_history(f.connection_id().await).await;

    // The holdings are those the trades were fetched for: the past is drawn.
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
}

#[tokio::test]
async fn a_saturday_statement_waits_for_the_trades_of_its_day() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    // Positions of Saturday 2026-01-10: IBKR serves no range ending on a Saturday.
    let saturday = statement_with_trades(IWDA_5).replace("20260113", "20260110");
    f.flex(&[&saturday]).await;
    f.flex_history(TRADES).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(
        f.history_ranges().await.last().cloned(),
        Some(("20251201".into(), "20260109".into()))
    );
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 9)
    );
    assert_eq!(f.trades(id).await.len(), 4);
    assert_eq!(
        f.balance_on(id, "2025-03-05").await,
        None,
        "the Saturday's trades are not fetched yet"
    );
}

impl Fixture {
    /// The `ibkr_` account an Open Positions export without Account ID used to produce, holding
    /// one stale line.
    async fn numberless_account(&self) -> i64 {
        let id: i64 = picsou::db::query_scalar(
            "INSERT INTO account (member_id, name, type, currency, current_balance, \
             external_account_id, is_manual, color, hidden, created_at, updated_at) VALUES ($1, \
             'IBKR ', 'COMPTE_TITRES', 'EUR', 450, 'ibkr_', false, '#d81222', false, now(), now()) \
             RETURNING id",
        )
        .bind(self.member_id)
        .fetch_one(&self.app.state.db)
        .await
        .unwrap();
        picsou::db::query(
            "INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) \
             VALUES ($1, 'IWDA', 5, now(), now())",
        )
        .bind(id)
        .execute(&self.app.state.db)
        .await
        .unwrap();
        id
    }

    async fn balance_and_deleted(&self, id: i64) -> (Decimal, bool) {
        picsou::db::query_as(
            "SELECT current_balance, deleted_at IS NOT NULL FROM account WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&self.app.state.db)
        .await
        .unwrap()
    }
}

const IWDA_WITHOUT_ACCOUNT_ID: &str = r#"<OpenPosition currency="EUR" fxRateToBase="1"
    assetCategory="STK" symbol="IWDA" isin="IE00B4L5Y983" position="5" markPrice="90"
    costBasisPrice="80" levelOfDetail="SUMMARY" />"#;

#[tokio::test]
async fn positions_without_account_id_sync_to_their_account_and_empty_the_numberless_one() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    let numberless = f.numberless_account().await;
    f.flex(&[&statement("", IWDA_WITHOUT_ACCOUNT_ID)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let accounts = body.as_array().unwrap();
    assert_eq!(accounts.len(), 1);
    let id = accounts[0]["id"].as_i64().unwrap();
    assert_ne!(id, numberless);
    assert_eq!(
        f.holdings(id).await.len(),
        1,
        "the position lands on U1234567"
    );
    // Emptied like a liquidated account, not deleted: its history and links stay.
    assert!(f.holdings(numberless).await.is_empty());
    assert_eq!(
        f.balance_and_deleted(numberless).await,
        (Decimal::ZERO, false)
    );
    let today: Decimal = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
    )
    .bind(numberless)
    .bind(f.app.state.clock.today())
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(today, Decimal::ZERO);
    assert_eq!(f.status().await["connected"], json!(true));
}

#[tokio::test]
async fn the_numberless_account_is_kept_while_a_real_account_is_not_written() {
    let f = Fixture::new().await;
    f.connect().await;
    let numberless = f.numberless_account().await;
    // The user deleted the empty real account and kept the one holding the positions.
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, currency, current_balance, external_account_id, \
         is_manual, color, hidden, deleted_at, created_at, updated_at) VALUES ($1, 'IBKR U1234567', \
         'COMPTE_TITRES', 'EUR', 0, 'ibkr_U1234567', false, '#d81222', false, now(), now(), now())",
    )
    .bind(f.member_id)
    .execute(&f.app.state.db)
    .await
    .unwrap();
    f.flex(&[&statement("", IWDA_WITHOUT_ACCOUNT_ID)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!([]));
    assert_eq!(f.holdings(numberless).await.len(), 1, "left as it was");
    assert_eq!(
        f.balance_and_deleted(numberless).await,
        (Decimal::from(450), false)
    );
}

#[tokio::test]
async fn a_response_naming_no_account_leaves_the_numberless_account_alone() {
    let f = Fixture::new().await;
    f.connect().await;
    let numberless = f.numberless_account().await;
    f.flex(&[
        "<FlexQueryResponse queryName=\"OpenPositions\" type=\"AF\">\
              <FlexStatements count=\"0\"></FlexStatements></FlexQueryResponse>",
    ])
    .await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!([]));
    assert_eq!(f.holdings(numberless).await.len(), 1, "left as it was");
    assert_eq!(
        f.balance_and_deleted(numberless).await,
        (Decimal::from(450), false)
    );
}

#[tokio::test]
async fn a_trade_overflowing_the_numeric_columns_is_skipped_without_blocking_the_rest() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    // PostgreSQL transaction.{amount,quantity,price_per_unit,fees} are NUMERIC(20, 8) (|v| < 1e12).
    // Without the guard, quantity=1e12 passes Decimal arithmetic and aborts the whole import.
    let oversized = r#"<Trade accountId="U1234567" currency="EUR" fxRateToBase="1"
        assetCategory="STK" symbol="IWDA" isin="IE00B4L5Y983" tradeID="2099" tradeDate="20250304"
        buySell="BUY" quantity="1000000000000" tradePrice="1" netCash="-1"
        levelOfDetail="EXECUTION" />"#;
    f.flex_history(&trades_statement(&format!(
        "{oversized}{IWDA_BOUGHT_IN_2025}"
    )))
    .await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    let imported: Vec<String> = f
        .trades(id)
        .await
        .into_iter()
        .map(|(external_id, ..)| external_id)
        .collect();
    assert_eq!(imported, vec!["ibkr_trade_2001"]);
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 13)
    );
}

/// The Cash Report's base-currency summary of U1234567: 1,234.56 EUR across its currencies.
const CASH_REPORT: &str = r#"<AccountInformation accountId="U1234567" currency="EUR"/>
    <CashReport>
    <CashReportCurrency accountId="U1234567" currency="BASE_SUMMARY" endingCash="1234.56"/>
    <CashReportCurrency accountId="U1234567" currency="EUR" endingCash="1000"/>
    <CashReportCurrency accountId="U1234567" currency="USD" endingCash="255"/>
    </CashReport>"#;

#[tokio::test]
async fn the_cash_report_counts_in_the_balance_and_todays_snapshot() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("US0378331005", "180").await;
    f.price("IE00B4L5Y983", "90").await;
    f.flex(&[&statement(CASH_REPORT, MIXED)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let account = &body[0];
    // 10 x 180 + 5 x 90 in securities, plus the cash.
    assert_eq!(dec(&account["currentBalance"].to_string()), dec("3484.56"));
    assert_eq!(dec(&account["cashBalance"].to_string()), dec("1234.56"));
    let id = account["id"].as_i64().unwrap();
    let snapshot: Decimal = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
    )
    .bind(id)
    .bind(f.app.state.clock.today())
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(snapshot, dec("3484.56"));
}

#[tokio::test]
async fn an_account_holding_only_cash_is_worth_its_cash_until_the_section_goes() {
    let f = Fixture::new().await;
    f.connect().await;
    f.flex(&[&statement(CASH_REPORT, "")]).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(dec(&body[0]["currentBalance"].to_string()), dec("1234.56"));

    // The query no longer carries the Cash Report: the cash is not known any more.
    f.server.reset().await;
    f.flex(&[&statement("", "")]).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body[0]["id"].as_i64(), Some(id));
    assert_eq!(dec(&body[0]["currentBalance"].to_string()), Decimal::ZERO);
    assert_eq!(body[0]["cashBalance"], Value::Null);
}

#[tokio::test]
async fn cash_without_a_known_base_currency_is_ignored() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("US0378331005", "180").await;
    f.price("IE00B4L5Y983", "90").await;
    // A USD-based account without AccountInformation: its endingCash is not in euros.
    let cash_only = CASH_REPORT.replace(
        r#"<AccountInformation accountId="U1234567" currency="EUR"/>"#,
        "",
    );
    f.flex(&[&statement(&cash_only, MIXED)]).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(dec(&body[0]["currentBalance"].to_string()), dec("2250"));
    assert_eq!(body[0]["cashBalance"], Value::Null);
}

#[tokio::test]
async fn the_cash_of_each_day_counts_in_the_reconstructed_history() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IE00B4L5Y983", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.price_on("IWDA", "2025-03-06", "86").await;
    // The Cash Report broken out by day: 50 EUR at the end of Wednesday 2025-03-05, nothing
    // reported on Thursday.
    let with_cash = TRADES.replace(
        "<Trades>",
        "<CashReport>\
         <CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
         fromDate=\"20250304\" toDate=\"20250304\" endingCash=\"700\"/>\
         <CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
         fromDate=\"20250305\" toDate=\"20250305\" endingCash=\"50\"/>\
         </CashReport><Trades>",
    );
    f.flex(&[&statement_with_trades(IWDA_5)]).await;
    f.flex_history(&with_cash).await;

    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    let stored: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM ibkr_cash_history WHERE account_id = $1")
            .bind(id)
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    assert_eq!(stored, 2);
    // 8 IWDA x 85 + the day's 50 EUR of cash.
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    // No row on Thursday: the last known cash carries on. 8 x 86 + 50.
    assert_eq!(f.balance_on(id, "2025-03-06").await, Some(dec("738")));
}

#[tokio::test]
async fn a_day_with_everything_sold_is_worth_its_cash() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    // The last sale takes the 8 shares and leaves 770 EUR; nothing is held since.
    let cash = |day: &str| {
        format!(
            "<CashReport><CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
             fromDate=\"{day}\" toDate=\"{day}\" endingCash=\"770\"/></CashReport>"
        )
    };
    let sold = TRADES
        .replace("quantity=\"-3\"", "quantity=\"-8\"")
        .replace("<Trades>", &format!("{}<Trades>", cash("20250602")));
    let statement = statement_with_trades("").replace(
        "<OpenPositions>",
        &format!("{}<OpenPositions>", cash("20260113")),
    );
    f.flex(&[&statement]).await;
    f.flex_history(&sold).await;

    let (status, body) = f.sync().await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(f.balance_on(id, "2025-06-03").await, Some(dec("770")));
    // A day a held share has no price stays undrawn, cash or not.
    assert_eq!(f.balance_on(id, "2025-05-30").await, None);
}

impl Fixture {
    /// The last sync asked from the opening when `expected` is 20241201, else from `expected`
    /// only.
    async fn assert_asked(&self, expected: &str) {
        if expected == "20241201" {
            assert!(
                self.asked_from_opening().await,
                "{:?}",
                self.history_ranges().await
            );
        } else {
            assert_eq!(
                self.history_ranges()
                    .await
                    .first()
                    .map(|(fd, _)| fd.clone()),
                Some(expected.to_owned())
            );
            assert!(!self.asked_from_opening().await);
        }
    }

    /// Whether the last sync asked the history from the opening (2024-12-01).
    async fn asked_from_opening(&self) -> bool {
        self.history_ranges()
            .await
            .iter()
            .any(|(fd, _)| fd == "20241201")
    }

    /// The progress a history imported before the day-by-day cash was stored carries.
    async fn forget_cash_from_opening(&self) {
        picsou::db::query(
            "UPDATE ibkr_trade_history SET cash_from_opening = $1, cash_drawn = $1, \
             cash_asked_through = NULL",
        )
        .bind(false)
        .execute(&self.app.state.db)
        .await
        .unwrap();
    }

    async fn cash_drawn(&self) -> bool {
        picsou::db::query_scalar("SELECT cash_drawn FROM ibkr_trade_history")
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }

    /// Turns the row of `day` into one the reconstruction did not write.
    async fn mark_snapshot(&self, account_id: i64, day: &str, source: &str, balance: &str) {
        let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
        // Written at noon on its own day, as a sync writes its point.
        let written = date.and_hms_opt(12, 0, 0).unwrap().and_utc();
        let updated = picsou::db::query(
            "UPDATE balance_snapshot SET source = $1, balance = $2, created_at = $3 \
             WHERE account_id = $4 AND date = $5",
        )
        .bind(source)
        .bind(dec(balance))
        .bind(written)
        .bind(account_id)
        .bind(date)
        .execute(&self.app.state.db)
        .await
        .unwrap();
        assert_eq!(updated.rows_affected(), 1, "no row on {day}");
    }

    /// Changes a row the reconstruction wrote, as a price that moved since would.
    async fn set_balance(&self, account_id: i64, day: &str, balance: &str) {
        picsou::db::query(
            "UPDATE balance_snapshot SET balance = $1 WHERE account_id = $2 AND date = $3",
        )
        .bind(dec(balance))
        .bind(account_id)
        .bind(chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap())
        .execute(&self.app.state.db)
        .await
        .unwrap();
    }

    /// Moves to the next day, signed in again.
    async fn next_day(&mut self) {
        self.app
            .clock
            .advance(std::time::Duration::from_secs(24 * 3600));
        self.admin = self.app.login_admin().await;
    }

    /// Syncs again with the positions of `positions_day` and the history `trades`.
    async fn sync_again(&self, positions_day: &str, trades: &str) {
        self.server.reset().await;
        self.flex(&[&statement_with_trades_on(IWDA_5, positions_day)])
            .await;
        self.flex_history(trades).await;
        let (status, body) = self.sync().await;
        assert_eq!(status, StatusCode::OK, "{body}");
        self.wait_for_history(self.connection_id().await).await;
    }
}

/// [`statement_with_trades`] as of `day`: on Wednesday 2026-01-14, the day before the sync, the
/// positions are as recent as the sync, so the replay carries today's lines back.
fn statement_with_trades_on(positions: &str, day: &str) -> String {
    statement_with_trades(positions).replace(
        "fromDate=\"20260113\" toDate=\"20260113\"",
        &format!("fromDate=\"{day}\" toDate=\"{day}\""),
    )
}

/// TRADES with the Cash Report broken out by day: 50 EUR at the end of Wednesday 2025-03-05 and
/// of Thursday 2025-03-06, 60 EUR on Friday 2025-03-07, and the last days the history reaches.
fn trades_with_daily_cash() -> String {
    let day = |date: &str, cash: &str| {
        format!(
            "<CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
             fromDate=\"{date}\" toDate=\"{date}\" endingCash=\"{cash}\"/>"
        )
    };
    TRADES.replace(
        "<Trades>",
        &format!(
            "<CashReport>{}{}{}{}{}{}</CashReport><Trades>",
            day("20250305", "50"),
            day("20250306", "50"),
            day("20250307", "60"),
            day("20260113", "60"),
            day("20260114", "60"),
            day("20260115", "60")
        ),
    )
}

/// The prices of IWDA on the days the cash tests look at, and the first sync, without cash.
async fn synced_without_cash(f: &Fixture) -> i64 {
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.price_on("IWDA", "2025-03-06", "86").await;
    f.price_on("IWDA", "2025-03-07", "87").await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    f.flex_history(TRADES).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
    id
}

/// A history imported before the day-by-day cash was stored, whose query breaks the Cash Report
/// out by day since: a sync of the last week stored some days, the past was drawn without them.
async fn imported_before_the_cash(f: &Fixture) -> i64 {
    let id = synced_without_cash(f).await;
    f.forget_cash_from_opening().await;
    f.sync_again("20260114", &trades_with_daily_cash()).await;
    // Until a day is stored, nothing proves the query breaks the cash out: not asked again.
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260107".to_owned())
    );
    assert!(!f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
    id
}

#[tokio::test]
async fn a_history_drawn_before_its_cash_is_asked_again_and_drawn_with_it() {
    let f = Fixture::new().await;
    let id = imported_before_the_cash(&f).await;
    // Rows the reconstruction did not write: a sync's point of its day and a MANUAL row.
    f.mark_snapshot(id, "2025-03-06", "DERIVED", "2").await;
    f.mark_snapshot(id, "2025-03-07", "MANUAL", "1").await;

    // The cash is stored by day now: the history is asked from the opening again, once.
    f.sync_again("20260114", &trades_with_daily_cash()).await;
    assert!(f.asked_from_opening().await);
    // The day drawn without its cash is drawn again: 8 IWDA x 85 + 50.
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    // The sync's point and the MANUAL row stay as they were.
    assert_eq!(f.balance_on(id, "2025-03-06").await, Some(dec("2")));
    assert_eq!(f.balance_on(id, "2025-03-07").await, Some(dec("1")));
    assert!(f.cash_drawn().await);

    // Drawn once: a later change of a drawn row stays, the next import only fills holes.
    f.set_balance(id, "2025-03-05", "700").await;
    f.sync_again("20260114", &trades_with_daily_cash()).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260107".to_owned())
    );
    assert!(!f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("700")));
}

#[tokio::test]
async fn positions_older_than_the_sync_still_draw_the_cash_in() {
    let f = Fixture::new().await;
    let id = imported_before_the_cash(&f).await;

    // Positions of Tuesday synced on Thursday (a Monday sync of Friday's statement): drawn from
    // the sync's holdings all the same.
    f.sync_again("20260113", &trades_with_daily_cash()).await;
    assert!(f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_day_the_redraw_cannot_draw_keeps_its_row() {
    let f = Fixture::new().await;
    let id = imported_before_the_cash(&f).await;
    // A day drawn once that the replay no longer draws (IWDA has no price that day any more).
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, \
         source) VALUES ($1, $2, $3, $3, $4, $5)",
    )
    .bind(id)
    .bind(chrono::NaiveDate::from_ymd_opt(2025, 3, 4).unwrap())
    .bind(dec("5"))
    .bind(f.app.state.clock.now())
    .bind("DERIVED")
    .execute(&f.app.state.db)
    .await
    .unwrap();

    f.sync_again("20260114", &trades_with_daily_cash()).await;
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert_eq!(f.balance_on(id, "2025-03-04").await, Some(dec("5")));
    // Drawn once all the same: the next imports do not replay it again.
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_reconnection_before_the_cash_is_drawn_still_draws_it() {
    let f = Fixture::new().await;
    let id = imported_before_the_cash(&f).await;
    // A new token: the progress is forgotten, the days drawn without cash stay.
    f.connect().await;
    f.sync_again("20260114", &trades_with_daily_cash()).await;
    assert!(f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_query_without_daily_cash_is_not_asked_from_the_opening_until_it_has_some() {
    let mut f = Fixture::new().await;
    // A first import whose query does not break the cash out by day: nothing proves the past
    // has its cash yet.
    let id = synced_without_cash(&f).await;
    assert!(!f.cash_drawn().await);

    // No day of cash: never asked from the opening for nothing.
    for _ in 0..2 {
        f.sync_again("20260114", TRADES).await;
        assert_eq!(
            f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
            Some("20260107".to_owned())
        );
        assert!(!f.asked_from_opening().await);
    }
    // "Breakout by Day" enabled: the next day's sync stores a day later than the first
    // import asked, then the past is asked once and drawn with its cash.
    f.next_day().await;
    for expected in ["20260107", "20241201", "20260108"] {
        f.sync_again("20260115", &trades_with_daily_cash()).await;
        f.assert_asked(expected).await;
    }
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_first_import_draws_its_days_with_the_cash_without_drawing_them_again() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    f.flex_history(&trades_with_daily_cash()).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    let id = body[0]["id"].as_i64().unwrap();
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn years_of_cash_days_are_stored_once_each() {
    let f = Fixture::new().await;
    let id = synced_without_cash(&f).await;
    let first = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
    let mut days: Vec<(chrono::NaiveDate, Decimal)> = (0..450u64)
        .map(|i| (first + chrono::Days::new(i), Decimal::from(i)))
        .collect();
    // The same day twice in one import: the later figure wins.
    days.push((first, dec("7")));
    let mut tx = f.app.state.db.begin().await.unwrap();
    ibkr::connection::record_cash_days(&mut tx.as_handle(), id, &days)
        .await
        .unwrap();
    // Again, as the overlapping week of the next import.
    ibkr::connection::record_cash_days(&mut tx.as_handle(), id, &days[440..])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let stored = ibkr::connection::cash_history(&f.app.state.db, id)
        .await
        .unwrap();
    assert_eq!(stored.len(), 450);
    assert_eq!(stored.get(&first), Some(&dec("7")));
    assert_eq!(
        stored.get(&(first + chrono::Days::new(449))),
        Some(&Decimal::from(449))
    );
}

#[tokio::test]
async fn an_opening_fetch_without_cash_marks_nothing_and_a_later_one_draws_it() {
    let mut f = Fixture::new().await;
    let id = imported_before_the_cash(&f).await;
    // Asked from the opening, but the answer brings no cash: nothing is drawn or marked.
    f.sync_again("20260114", TRADES).await;
    assert!(f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
    assert!(!f.cash_drawn().await);

    // A later day of cash is stored: the past is asked again and drawn with it.
    f.next_day().await;
    for expected in ["20260107", "20241201"] {
        f.sync_again("20260115", &trades_with_daily_cash()).await;
        f.assert_asked(expected).await;
    }
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_query_that_loses_its_daily_cash_is_not_asked_from_the_opening_again_and_again() {
    let mut f = Fixture::new().await;
    imported_before_the_cash(&f).await;
    // "Breakout by Day" turned off again: asked from the opening once, then from a week before,
    // whether the same statement day is synced again or a later one.
    for (positions_day, expected) in [
        ("20260114", "20241201"),
        ("20260114", "20260107"),
        ("20260115", "20260107"),
    ] {
        if positions_day == "20260115" {
            f.next_day().await;
        }
        f.sync_again(positions_day, TRADES).await;
        f.assert_asked(expected).await;
    }
}

#[tokio::test]
async fn an_opening_fetch_ending_before_the_last_day_of_cash_is_not_asked_again() {
    let f = Fixture::new().await;
    imported_before_the_cash(&f).await;
    // Positions of the day before the last day of cash stored, and no cash in the answer: asked
    // from the opening once, then not again for that same stored day.
    for expected in ["20241201", "20260106"] {
        f.sync_again("20260113", TRADES).await;
        f.assert_asked(expected).await;
    }
}

#[tokio::test]
async fn a_single_day_of_cash_from_the_opening_is_no_proof() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    // A query without "Breakout by Day" answering a single day's summary row (as its last window
    // does when it spans one day): read as one day of cash, the same in both windows here.
    f.flex_history(&TRADES.replace(
        "<Trades>",
        "<CashReport><CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
         fromDate=\"20260114\" toDate=\"20260114\" endingCash=\"60\"/></CashReport><Trades>",
    ))
    .await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    let covered: bool =
        picsou::db::query_scalar("SELECT cash_from_opening FROM ibkr_trade_history")
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    assert!(!covered);
    // Nor is that lone day stored proof enough to ask the opening again.
    f.sync_again("20260114", TRADES).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260107".to_owned())
    );
    assert!(!f.asked_from_opening().await);
}

#[tokio::test]
async fn a_lone_stored_day_of_cash_does_not_ask_the_opening_again() {
    let f = Fixture::new().await;
    let id = synced_without_cash(&f).await;
    // Imported before the cash was stored, with a single day of cash since: a one-day summary
    // row, which a query without "Breakout by Day" gives too.
    f.forget_cash_from_opening().await;
    let mut tx = f.app.state.db.begin().await.unwrap();
    ibkr::connection::record_cash_days(
        &mut tx.as_handle(),
        id,
        &[(
            chrono::NaiveDate::from_ymd_opt(2026, 1, 14).unwrap(),
            dec("60"),
        )],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    f.sync_again("20260114", TRADES).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260107".to_owned())
    );
    assert!(!f.asked_from_opening().await);
}

/// `trades` with an IWDA share bought and sold back on Wednesday 2026-01-14.
fn with_a_round_trip_on_the_14th(trades: &str) -> String {
    trades.replace(
        "</Trades>",
        r#"<Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
            symbol="IWDA" isin="IE00B4L5Y983" tradeID="2001" tradeDate="20260114" buySell="BUY"
            quantity="1" tradePrice="90" ibCommission="0" netCash="-90" levelOfDetail="EXECUTION" />
        <Trade accountId="U1234567" currency="EUR" fxRateToBase="1" assetCategory="STK"
            symbol="IWDA" isin="IE00B4L5Y983" tradeID="2002" tradeDate="20260114" buySell="SELL"
            quantity="-1" tradePrice="90" ibCommission="0" netCash="90" levelOfDetail="EXECUTION" />
        </Trades>"#,
    )
}

#[tokio::test]
async fn positions_older_than_a_stored_trade_put_the_redraw_off_until_they_catch_up() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("IWDA", "90").await;
    f.price_on("IWDA", "2025-03-05", "85").await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    f.flex_history(&with_a_round_trip_on_the_14th(TRADES)).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    let id = body[0]["id"].as_i64().unwrap();
    f.forget_cash_from_opening().await;
    let cash = with_a_round_trip_on_the_14th(&trades_with_daily_cash());
    f.sync_again("20260114", &cash).await;

    // A hole the next import would fill.
    picsou::db::query("DELETE FROM balance_snapshot WHERE account_id = $1 AND date = $2")
        .bind(id)
        .bind(chrono::NaiveDate::from_ymd_opt(2025, 3, 6).unwrap())
        .execute(&f.app.state.db)
        .await
        .unwrap();

    // Positions of the 13th, older than the purchase stored for the 14th: the replay would read
    // it as shares gone. The cash is fetched from the opening, nothing is drawn.
    f.sync_again("20260113", &cash).await;
    assert!(f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("680")));
    assert_eq!(
        f.balance_on(id, "2025-03-06").await,
        None,
        "not filled either"
    );
    assert!(!f.cash_drawn().await);

    // The positions catch up: drawn with the cash, without asking the opening again.
    f.sync_again("20260114", &cash).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260106".to_owned())
    );
    assert!(!f.asked_from_opening().await);
    assert_eq!(f.balance_on(id, "2025-03-05").await, Some(dec("730")));
    assert!(f.cash_drawn().await);
}

#[tokio::test]
async fn a_refused_fetch_from_the_opening_still_fetches_the_last_days() {
    let f = Fixture::new().await;
    imported_before_the_cash(&f).await;
    // IBKR refuses the oldest window, every time.
    f.server.reset().await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    f.flex_history(&trades_with_daily_cash()).await;
    f.dated_answer("20241201", FAIL_1003, None).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    // The last days first, then the days before them, refused.
    let ranges = f.history_ranges().await;
    assert_eq!(
        ranges.first(),
        Some(&("20260107".to_owned(), "20260114".to_owned()))
    );
    assert!(f.asked_from_opening().await, "{ranges:?}");
    assert_eq!(
        f.trades_fetched_through().await,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 14)
    );
    assert!(!f.cash_drawn().await);

    // The attempt is recorded: not asked again before later days of cash are stored.
    f.sync_again("20260114", &trades_with_daily_cash()).await;
    assert_eq!(
        f.history_ranges().await.first().map(|(fd, _)| fd.clone()),
        Some("20260107".to_owned())
    );
    assert!(!f.asked_from_opening().await);
}

impl Fixture {
    /// The dated SendRequest for `fd` answers its own statement, `body`.
    async fn dated_statement(&self, fd: &str, reference: &str, body: &str) {
        Mock::given(method("GET"))
            .and(path("/SendRequest"))
            .and(query_param("fd", fd))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<FlexStatementResponse><Status>Success</Status>\
                 <ReferenceCode>{reference}</ReferenceCode></FlexStatementResponse>"
            )))
            .with_priority(1)
            .mount(&self.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/GetStatement"))
            .and(query_param("q", reference))
            .respond_with(ResponseTemplate::new(200).set_body_string(body.to_owned()))
            .mount(&self.server)
            .await;
    }
}

#[tokio::test]
async fn the_cash_from_the_opening_is_proved_by_the_request_that_reached_it() {
    let f = Fixture::new().await;
    imported_before_the_cash(&f).await;
    // The last days come by day, the days before them as one-day summary rows only (a query
    // without the option, on one-day windows): no proof that the past has its cash.
    let one_day = TRADES.replace(
        "<Trades>",
        "<CashReport><CashReportCurrency accountId=\"U1234567\" currency=\"BASE_SUMMARY\" \
         fromDate=\"20250305\" toDate=\"20250305\" endingCash=\"50\"/></CashReport><Trades>",
    );
    f.server.reset().await;
    f.flex(&[&statement_with_trades_on(IWDA_5, "20260114")])
        .await;
    f.flex_history(&trades_with_daily_cash()).await;
    f.dated_statement("20241201", "5550003", &one_day).await;
    f.dated_statement("20251201", "5550003", &one_day).await;
    let (status, body) = f.sync().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f.wait_for_history(f.connection_id().await).await;
    assert!(f.asked_from_opening().await);
    let covered: bool =
        picsou::db::query_scalar("SELECT cash_from_opening FROM ibkr_trade_history")
            .fetch_one(&f.app.state.db)
            .await
            .unwrap();
    assert!(!covered);
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let f = Fixture::new().await;
    f.connect().await;
    f.price("AAPL", "180").await;
    f.flex(&[&statement("", MIXED)]).await;
    assert_eq!(f.sync().await.0, StatusCode::OK);
    keep_by_hand(&f.app, &f.admin, "ibkr_U1234567").await;
    let numberless = f.numberless_account().await;

    let (status, body) = f.sync().await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_left_alone(&f.app, "ibkr_U1234567").await;
    // Kept by hand is not deleted: the numberless account still hands over its positions.
    assert!(f.holdings(numberless).await.is_empty());
}
