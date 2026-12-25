//! Integration & parser contract tests for Phase 3A native Rust sidecars:
//! DEGIRO, CMES, Sofidy, and CIC (+ shared Euro-Information client).
//!
//! All upstream bank calls are stubbed with `wiremock` (synthetic fixtures only, zero internet).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use http::{Method, StatusCode};
use picsou::connectors::sidecar::base_url;
use picsou::ledger::sidecar::SidecarBank;
use picsou::native_sidecars::NativeSidecar;
use picsou::native_sidecars::cic::parser::{self, AccountsFormatError, Category};
use picsou::native_sidecars::cic::{self, NativeCic};
use picsou::native_sidecars::cmes::{self, NativeCmes};
use picsou::native_sidecars::degiro::{self, CashBalanceOutput, NativeDegiro, RawPosition};
use picsou::native_sidecars::euro_info;
use picsou::native_sidecars::sofidy::{self, NativeSofidy};
use picsou::testing::{ADMIN_USERNAME, Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

pub(crate) mod euro_info_login;

fn d(s: &str) -> Decimal {
    s.parse().expect("valid decimal literal")
}

fn n(s: &str) -> Value {
    serde_json::from_str(s).expect("valid JSON number")
}

async fn admin_client(app: &TestApp) -> (Client, i64) {
    let client = app.login_admin().await;
    let member_id = picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = $1")
        .bind(ADMIN_USERNAME)
        .fetch_one(&app.state.db)
        .await
        .expect("admin member");
    (client, member_id)
}

async fn settle(app: &TestApp) {
    app.state.connectors.jobs.wait_idle().await;
}

// ─── Base URL validation for native:// ──────────────────────────────────────

#[test]
fn base_url_accepts_native_schemes_and_rejects_malformed_ones() {
    for valid in [
        "native",
        "NATIVE",
        "native://degiro",
        "native://degiro-auth",
        "native://cmes-auth",
        "native://sofidy-auth",
        "native://cic-auth",
    ] {
        assert!(base_url::validate("x", valid).is_ok(), "{valid}");
    }
    for bad in [
        "native://",
        "native://user:pass@degiro-auth",
        "native://degiro-auth?x=1",
        "native://degiro-auth#frag",
        "native://degiro.example.com",
    ] {
        assert!(base_url::validate("x", bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn cic_warns_only_when_the_global_python_fallback_no_longer_applies() {
    for (flag, url, expected) in [
        ("true", None, false),
        ("false", None, true),
        ("false", Some("http://legacy-cic:8001"), false),
    ] {
        let (logs, _guard) = euro_info_login::capture_logs();
        let mut builder = TestApp::builder().env("APP_NATIVE_SIDECARS", flag);
        if let Some(url) = url {
            builder = builder.env("CIC_AUTH_URL", url);
        }
        let app = builder.spawn().await;
        assert_eq!(
            app.state.config.sidecar_url("cic-auth"),
            Some(url.unwrap_or("native://cic-auth"))
        );
        assert_eq!(
            logs.text()
                .contains("APP_NATIVE_SIDECARS=false no longer selects a Python container for CIC"),
            expected
        );
    }
}

#[tokio::test]
async fn mixed_case_native_urls_resolve_the_same_handler_and_unknown_targets_stay_local() {
    use picsou::connectors::sidecar::{CallError, SidecarHttp};

    let app = TestApp::builder()
        .env("CIC_AUTH_URL", "NaTiVe://CIC-AUTH/")
        .env("CMES_AUTH_URL", "NaTiVe://missing")
        .spawn()
        .await;
    let cic = SidecarHttp::new(&app.state, "cic-auth", "CIC");
    let health = cic
        .send::<Value>(Method::GET, "/health", None, Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(health.json::<Value>().unwrap(), json!({"status": "ok"}));
    let registry = &app.state.connectors.native;
    assert!(registry.resolve("cic-auth", "native://CIC").is_some());
    assert!(registry.resolve("cic-auth", "native").is_some());
    assert!(registry.resolve("cic-auth", "NaTiVe://CMES-AUTH").is_none());
    let missing = SidecarHttp::new(&app.state, "cmes-auth", "CMES");
    assert!(matches!(
        missing
            .send::<Value>(Method::GET, "/health", None, Duration::from_secs(2))
            .await,
        Err(CallError::Unreachable)
    ));
}

#[tokio::test]
async fn a_cic_login_cannot_be_routed_to_the_installed_cmes_handler() {
    let bank = MockServer::start().await;
    let app = TestApp::builder()
        .with_admin()
        .env("CIC_AUTH_URL", "NaTiVe://CMES-AUTH")
        .env("CMES_BASE_URL", bank.uri())
        .spawn()
        .await;
    let client = app.login_admin().await;
    let response = client
        .post("/api/cic/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret"}))
        .send()
        .await;
    assert_eq!(response.json()["code"], "UPSTREAM_UNAVAILABLE");
    assert!(bank.received_requests().await.unwrap().is_empty());
}

// ============================================================================
// 1. DEGIRO
// ============================================================================

#[test]
fn degiro_portfolio_parser_handles_live_quirks_and_enrichment() {
    // is_real_product_id
    assert!(degiro::is_real_product_id(Some(&json!("15690087"))));
    assert!(degiro::is_real_product_id(Some(&json!(15690087))));
    assert!(!degiro::is_real_product_id(Some(&json!("FLATEX_EUR"))));
    assert!(!degiro::is_real_product_id(None));
    assert!(!degiro::is_real_product_id(Some(&Value::Null)));
    assert!(!degiro::is_real_product_id(Some(&json!("NULL"))));

    // sanitize_product_info
    let sanitized = degiro::sanitize_product_info(&json!({
        "isin": "NULL",
        "symbol": "  ",
        "name": "Real Name",
        "closePrice": "NULL"
    }));
    assert_eq!(sanitized.isin, None);
    assert_eq!(sanitized.symbol, None);
    assert_eq!(sanitized.name.as_deref(), Some("Real Name"));
    assert_eq!(sanitized.close_price, None);

    let sanitized_ci = degiro::sanitize_product_info(&json!({
        "isin": "null",
        "symbol": "Null",
        "name": Value::Null,
        "closePrice": n("38.0")
    }));
    assert_eq!(sanitized_ci.isin, None);
    assert_eq!(sanitized_ci.symbol, None);
    assert_eq!(sanitized_ci.close_price, Some(d("38.0")));

    // value_pairs_to_dict
    let pairs = degiro::value_pairs_to_dict(&json!({
        "id": "1",
        "value": [
            {"name": "size", "value": 10},
            {"name": "price", "value": n("42.5")},
            "garbage"
        ]
    }));
    assert_eq!(pairs.get("size"), Some(&json!(10)));
    assert_eq!(pairs.get("price"), Some(&n("42.5")));

    // parse_cash_eur
    assert_eq!(
        degiro::parse_cash_eur(&[
            json!({"value": [{"name": "currencyCode", "value": "USD"}, {"name": "value", "value": n("100.0")}]}),
            json!({"value": [{"name": "currencyCode", "value": "EUR"}, {"name": "value", "value": n("250.5")}]}),
        ]),
        d("250.5")
    );
    assert_eq!(degiro::parse_cash_eur(&[]), Decimal::ZERO);

    // parse_raw_positions: filters zero size and FLATEX_EUR
    let raw = degiro::parse_raw_positions(&[
        json!({"id": "FLATEX_EUR", "value": [{"name": "size", "value": n("250.0")}, {"name": "price", "value": 1}]}),
        json!({"id": "1", "value": [{"name": "size", "value": 0}, {"name": "price", "value": 10}]}),
        json!({"id": "15690087", "value": [
            {"name": "size", "value": n("290.67")},
            {"name": "price", "value": n("121.36")},
            {"name": "breakEvenPrice", "value": n("69.48")}
        ]}),
    ]);
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].product_id.as_deref(), Some("15690087"));
    assert_eq!(raw[0].size, d("290.67"));
    assert_eq!(raw[0].break_even_price, d("69.48"));

    // build_product_info_map & build_positions end-to-end
    let mut info_map = Map::new();
    info_map.insert(
        "FLATEX_EUR".into(),
        json!({"isin": Value::Null, "symbol": Value::Null, "name": "Cash"}),
    );
    info_map.insert(
        "15690087".into(),
        json!({
            "isin": "IE00BGSF1X88",
            "symbol": "IB01",
            "name": "iShares Treasury Bond",
            "closePrice": n("125.00")
        }),
    );
    let products = degiro::build_product_info_map(&info_map);
    assert!(!products.contains_key("FLATEX_EUR"));
    assert!(products.contains_key("15690087"));

    let built = degiro::build_positions(&raw, &products);
    assert_eq!(built.len(), 1);
    assert_eq!(built[0].isin.as_deref(), Some("IE00BGSF1X88"));
    assert_eq!(built[0].symbol, "IB01");
    assert_eq!(built[0].current_price, d("125.00"));
    assert_eq!(built[0].buying_price, d("69.48"));

    // Fallback when closePrice is "NULL" or product info missing
    let mut null_close = Map::new();
    null_close.insert(
        "123".into(),
        json!({"isin": "IE00B4L5Y983", "symbol": "IWDA", "name": "iShares", "closePrice": "NULL"}),
    );
    let built_null = degiro::build_positions(
        &[RawPosition {
            product_id: Some("123".into()),
            size: d("10"),
            price: d("42"),
            break_even_price: d("38"),
        }],
        &degiro::build_product_info_map(&null_close),
    );
    assert_eq!(built_null[0].current_price, d("42"));

    let built_missing = degiro::build_positions(
        &[RawPosition {
            product_id: Some("999".into()),
            size: d("1"),
            price: d("5"),
            break_even_price: d("4.5"),
        }],
        &std::collections::HashMap::new(),
    );
    assert_eq!(built_missing[0].isin, None);
    assert_eq!(built_missing[0].symbol, "999");
    assert_eq!(built_missing[0].name, "999");
}

#[tokio::test]
async fn degiro_portfolio_url_rejects_malicious_session_blobs() {
    let bank = MockServer::start().await;
    let degiro = NativeDegiro::with_base_url(bank.uri().parse().unwrap());
    let valid_sid = "8F1A2B3C4D5E6F708192A3B4C5D6E7F8.prod_b_112_1";

    for bad_acct in [
        json!("1/../../pa/secure/client"),
        json!("1?x=1"),
        json!("1#f"),
        json!("abc"),
        Value::Null,
        json!([1]),
        json!({"a": 1}),
    ] {
        let blob = json!({"sessionId": valid_sid, "intAccount": bad_acct}).to_string();
        let err = degiro
            .call(Method::POST, "/portfolio", json!({"sessionBlob": blob}))
            .await
            .expect_err("malicious intAccount must fail");
        assert_eq!(err.status, StatusCode::BAD_REQUEST);
    }

    let long_sid = "x".repeat(257);
    for bad_sid in [
        json!("a/b"),
        json!("a?b=1"),
        json!("a#b"),
        json!("a%2Fb"),
        json!("a;b"),
        json!("a@b"),
        json!("a b"),
        json!("a\nb"),
        json!(""),
        json!(123),
        Value::Null,
        json!(long_sid),
    ] {
        let blob = json!({"sessionId": bad_sid, "intAccount": 31415926}).to_string();
        let err = degiro
            .call(Method::POST, "/portfolio", json!({"sessionBlob": blob}))
            .await
            .expect_err("malicious sessionId must fail");
        assert_eq!(err.status, StatusCode::BAD_REQUEST);
    }

    // Zero requests reached upstream bank
    assert!(bank.received_requests().await.unwrap().is_empty());

    // Valid numeric string intAccount reaches the exact expected path
    Mock::given(method("GET"))
        .and(path(format!(
            "/trading/secure/v5/update/31415926;jsessionid={valid_sid}"
        )))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&bank)
        .await;

    let blob = json!({"sessionId": valid_sid, "intAccount": "31415926"}).to_string();
    let err = degiro
        .call(Method::POST, "/portfolio", json!({"sessionBlob": blob}))
        .await
        .expect_err("401 from bank");
    assert_eq!(err.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn degiro_end_to_end_native_through_test_app() {
    let bank = MockServer::start().await;
    let sid = "ABC123.prod_1";

    // Step 1: initial login asks for TOTP
    Mock::given(method("POST"))
        .and(path("/login/secure/login"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "status": 6,
            "statusText": "totpNeeded"
        })))
        .mount(&bank)
        .await;

    // Step 2: TOTP login sets JSESSIONID cookie
    Mock::given(method("POST"))
        .and(path("/login/secure/login/totp"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", format!("JSESSIONID={sid}; Path=/"))
                .set_body_json(json!({"status": 0, "statusText": "success"})),
        )
        .mount(&bank)
        .await;

    // Step 3: /pa/secure/client resolves intAccount
    Mock::given(method("GET"))
        .and(path("/pa/secure/client"))
        .and(query_param("sessionId", sid))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"intAccount": 998877}})),
        )
        .mount(&bank)
        .await;

    // Step 4: portfolio update + product info
    Mock::given(method("GET"))
        .and(path(format!(
            "/trading/secure/v5/update/998877;jsessionid={sid}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "cashFunds": {
                "value": [
                    {"value": [{"name": "currencyCode", "value": "EUR"}, {"name": "value", "value": n("125.50")}]}
                ]
            },
            "portfolio": {
                "value": [
                    {"id": "FLATEX_EUR", "value": [{"name": "size", "value": n("125.50")}, {"name": "price", "value": 1}]},
                    {"id": "15690087", "value": [
                        {"name": "size", "value": n("10")},
                        {"name": "price", "value": n("40.00")},
                        {"name": "breakEvenPrice", "value": n("35.00")}
                    ]}
                ]
            }
        })))
        .mount(&bank)
        .await;

    Mock::given(method("POST"))
        .and(path("/product_search/secure/v5/products/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "15690087": {
                    "isin": "IE00B4L5Y983",
                    "symbol": "IWDA",
                    "name": "iShares Core MSCI World",
                    "currency": "EUR",
                    "closePrice": n("45.00")
                }
            }
        })))
        .mount(&bank)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("DEGIRO_AUTH_URL", "native://degiro-auth")
        .env("DEGIRO_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;

    let init = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({"username": "demo", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    let init_json = init.json();
    assert_eq!(init_json["totpRequired"], true);
    let process_id = init_json["processId"].as_str().unwrap().to_owned();

    let comp = client
        .post("/api/degiro/auth/complete")
        .json(&json!({"processId": process_id, "code": "123456"}))
        .send()
        .await;
    assert_eq!(comp.status, 200, "{}", comp.text());
    assert_eq!(comp.json()["isActive"], true);

    // Account balance = 125.50 cash + 10 * 45.00 = 575.50
    let (balance, cash): (Decimal, Decimal) = picsou::db::query_as(
        "SELECT current_balance, cash_balance FROM account WHERE external_account_id = 'degiro-portfolio'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((balance, cash), (d("575.50"), d("125.50")));

    let (qty, buy_in, price): (Decimal, Decimal, Decimal) = picsou::db::query_as(
        "SELECT quantity, average_buy_in, current_price FROM account_holding LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((qty, buy_in, price), (d("10"), d("35.00"), d("45.00")));
}

#[test]
fn degiro_portfolio_parser_preserves_currency_and_foreign_cash_pockets() {
    let ccy = |raw| degiro::sanitize_product_info(&json!({"currency": raw})).currency;
    assert_eq!(ccy("GBp").as_deref(), Some("GBp"));
    assert_eq!(ccy("gbx").as_deref(), Some("GBX"));
    assert_eq!(ccy(" usd ").as_deref(), Some("USD"));
    assert_eq!(ccy("NULL"), None);
    assert_eq!(
        ccy("FLATEX_EUR"),
        None,
        "an internal pocket name is not a currency"
    );

    let cash_row = |code, val| json!({"value": [{"name": "currencyCode", "value": code}, {"name": "value", "value": n(val)}]});
    let cash_rows = [
        cash_row("EUR", "100.00"),
        cash_row("EUR", "25.50"),
        cash_row("USD", "200.00"),
        cash_row("CHF", "-20.00"),
        cash_row("JPY", "0"),
        cash_row("NULL", "50.00"),
        cash_row("FLATEX_EUR", "75.00"),
    ];
    let cb = |c: &str, a: &str| CashBalanceOutput {
        currency: c.into(),
        amount: d(a),
    };
    assert_eq!(
        degiro::parse_cash_balances(&cash_rows),
        vec![
            cb("CHF", "-20.00"),
            cb("EUR", "125.50"),
            cb("USD", "200.00")
        ]
    );
    assert_eq!(degiro::parse_cash_eur(&cash_rows), d("125.50"));
}

#[tokio::test]
async fn degiro_end_to_end_native_converts_usd_gbp_pence_and_chf_to_eur() {
    let bank = MockServer::start().await;
    let yahoo = MockServer::start().await;
    let sid = "FXTEST.prod_1";

    for (pair, rate, times) in [
        ("USDEUR=X", "0.90", 1),
        ("GBPEUR=X", "1.15", 1),
        ("CHFEUR=X", "1.05", 1),
        ("JPYEUR=X", "0.006", 0),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/v8/finance/chart/{pair}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chart": {"result": [{"meta": {"currency": "EUR", "regularMarketPrice": n(rate)}, "timestamp": [1768471200], "indicators": {"quote": [{"close": [n(rate)]}]}}], "error": null}
            })))
            .expect(times)
            .mount(&yahoo)
            .await;
    }

    Mock::given(method("POST"))
        .and(path("/login/secure/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", format!("JSESSIONID={sid}; Path=/"))
                .set_body_json(json!({"status": 0, "statusText": "success"})),
        )
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path("/pa/secure/client"))
        .and(query_param("sessionId", sid))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"intAccount": 445566}})),
        )
        .mount(&bank)
        .await;
    let cash_row = |code, val| json!({"value": [{"name": "currencyCode", "value": code}, {"name": "value", "value": n(val)}]});
    let pos_row = |id, size, price, bep| json!({"id": id, "value": [{"name": "size", "value": n(size)}, {"name": "price", "value": n(price)}, {"name": "breakEvenPrice", "value": n(bep)}]});
    Mock::given(method("GET"))
        .and(path(format!(
            "/trading/secure/v5/update/445566;jsessionid={sid}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "cashFunds": {"value": [
                cash_row("EUR", "100.00"), cash_row("USD", "200.00"),
                cash_row("GBP", "40.00"), cash_row("CHF", "-50.00"), cash_row("JPY", "0")
            ]},
            "portfolio": {"value": [
                pos_row("FLATEX_EUR", "100.00", "1", "1"),
                pos_row("FLATEX_USD", "200.00", "1", "1"),
                pos_row("1001", "4", "195", "100.00"),
                pos_row("1005", "6", "195", "200.00"),
                pos_row("1002", "50", "1180", "1000"),
                pos_row("1003", "20", "590", "500"),
                pos_row("1004", "4", "88", "80.00"),
                pos_row("1006", "0", "10", "10")
            ]}
        })))
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path("/product_search/secure/v5/products/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "1001": {"symbol": "ACME", "name": "Acme Corp", "currency": "USD", "closePrice": n("200.00")},
                "1005": {"symbol": "ACME", "name": "Acme Corp", "currency": "USD", "closePrice": n("200.00")},
                "1002": {"symbol": "LOND", "name": "London Plc", "currency": "GBp", "closePrice": n("1200")},
                "1003": {"symbol": "PENC", "name": "Pence Plc", "currency": "GBX", "closePrice": n("600")},
                "1004": {"symbol": "HELV", "name": "Helvetia AG", "currency": "CHF", "closePrice": n("90.00")}
            }
        })))
        .mount(&bank)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("DEGIRO_AUTH_URL", "native://degiro-auth")
        .env("DEGIRO_BASE_URL", bank.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;
    let init = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({"username": "demo", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());

    // Cash = 100 + 200*0.90 + 40*1.15 - 50*1.05 = 273.50; positions = 3006.00; total = 3279.50.
    let (balance, cash): (Decimal, Decimal) = picsou::db::query_as(
        "SELECT current_balance, cash_balance FROM account WHERE external_account_id = 'degiro-portfolio'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((balance, cash), (d("3279.50"), d("273.50")));

    let rows: Vec<(String, Decimal, Decimal, Decimal, Option<String>)> = picsou::db::query_as(
        "SELECT ticker, quantity, average_buy_in, current_price, quote_currency \
         FROM account_holding ORDER BY ticker",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let line = |t: &str, q: &str, b: &str, p: &str| {
        (t.to_owned(), d(q), d(b), d(p), Some("EUR".to_owned()))
    };
    assert_eq!(
        rows,
        vec![
            line("ACME", "10", "144.00", "180.00"),
            line("HELV", "4", "84.00", "94.50"),
            line("LOND", "50", "11.50", "13.80"),
            line("PENC", "20", "5.75", "6.90"),
        ]
    );
    let (snap_balance, snap_invested): (Decimal, Decimal) = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    // The snapshot keeps the converted total. Each position carries its DEGIRO EUR value as
    // provider_value_eur, so valuation includes all four converted cost bases alongside cash:
    // 273.50 + 10*144 + 4*84 + 50*11.50 + 20*5.75 = 2739.50.
    assert_eq!((snap_balance, snap_invested), (d("3279.50"), d("2739.50")));
}

#[tokio::test]
async fn degiro_native_refuses_a_portfolio_whose_position_currency_is_unknown() {
    let bank = MockServer::start().await;
    let sid = "NOCCY.prod_1";
    Mock::given(method("POST"))
        .and(path("/login/secure/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", format!("JSESSIONID={sid}; Path=/"))
                .set_body_json(json!({"status": 0, "statusText": "success"})),
        )
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path("/pa/secure/client"))
        .and(query_param("sessionId", sid))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"intAccount": 445566}})),
        )
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/trading/secure/v5/update/445566;jsessionid={sid}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "cashFunds": {"value": []},
            "portfolio": {"value": [
                {"id": "1001", "value": [{"name": "size", "value": n("5")}, {"name": "price", "value": n("120")}, {"name": "breakEvenPrice", "value": n("100")}]}
            ]}
        })))
        .mount(&bank)
        .await;
    // The product lookup fails once: the USD price must not be stored as euros.
    Mock::given(method("POST"))
        .and(path("/product_search/secure/v5/products/info"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&bank)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("DEGIRO_AUTH_URL", "native://degiro-auth")
        .env("DEGIRO_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;
    let init = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({"username": "demo", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());

    let accounts: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM account WHERE external_account_id = 'degiro-portfolio'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        accounts, 0,
        "nothing is written when a position currency is unknown"
    );
    let holdings: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(holdings, 0);
}

// ============================================================================
// 2. CMES
// ============================================================================

const CMES_LOGOUT: &str = r#"<a href="/fr/epargnants/espace-client/tableau-de-bord/index.html?_fid=GoLogOut" class="_c1 ei_tpl_ident_logout _c1">Déconnexion</a>"#;

fn cmes_dashboard(title: &str) -> String {
    format!(
        r#"<html><body>{CMES_LOGOUT}
<div id="I0:M:C:root" class="es_dashboard ei_mainfunctionblock">
<div role="heading" aria-level="1" class="ei_fbtitleblock__header">
{title}
</div></div></body></html>"#
    )
}

const CMES_LOGIN_PAGE: &str = r#"
<html><body>
<form method="post" autocomplete="off" name="bloc_ident" id="bloc_ident">
  <input type="text" id="_userid" name="_cm_user" value="" />
  <input type="hidden" name="flag" value="password">
  <input type="hidden" name="_charset_">
  <input type="password" name="_cm_pwd" id="_pwduser" />
</form>
</body></html>"#;

fn cmes_wrong_password_page() -> String {
    CMES_LOGIN_PAGE.replace(
        "<body>",
        r#"<body><div class="blocmsg err"><p>Votre identifiant ou mot de passe est incorrect.</p></div>"#,
    )
}

fn cmes_fund_row(index: usize, label: &str, value: &str, gain: &str, sign: &str) -> String {
    format!(
        r##"
<tr id="I0:P3:F_{index}.L10:root">
  <td class="i eir_tblcaption">
    <a id="I0:P3:F_{index}.L0" href="#" class="_c1 es_fund-clickable _c1 needscript">{label}</a>
    <input type="submit" value="{label}" name="_FID_GoFundSummary_selectedFundIndex:{index}" class="hideifscript" />
  </td>
  <td class="i eir_tblline d mntt"><div class="eir_tblcnt">
    <span class="eir_tblcnt_header"><span aria-hidden="true">Montant total estim&#233;</span></span>
    <span class="_c1 nowrap _c1">{value} &#8364; <a href="#1" class="renvoi"><span class="ei_sronly">Note :</span> 1</a></span>
  </div></td>
  <td class="i eir_tblline d mntt"><div class="eir_tblcnt">
    <span class="eir_tblcnt_header"><span aria-hidden="true">Plus ou moins values</span></span>
    <span class="ei_hdet_itemtext ei_iblock"><span class="_c1 {sign} nowrap es_pvl _c1">{gain} %</span></span>
  </div></td>
  <td class="i a_actions nowrap c"><div class="ei_actionsblock"></div></td>
</tr>"##
    )
}

fn cmes_plan_table(label: &str, total: &str, rows: &str) -> String {
    format!(
        r#"
<table class="_c1 tb_accordeon _c1 liste ei_cellspacing" style="width:100%;">
<tbody>
<tr id="I0:P3:T0" class="_c1 ei_row_show pointer _c1 ___TrExpander">
  <th class="rupture _c1 nowrap _c1"><div> {label} </div></th>
  <td class="datarupture i"><div><span>Disponible</span><br /><span class="_c1 em nowrap _c1">0,00 &#8364;</span></div></td>
  <td class="datarupture i"><div><span>Bloqu&#233;</span><br /><span class="_c1 em nowrap _c1">{total} &#8364;</span></div></td>
  <td class="datarupture i"><span>Montant total estim&#233;</span><br /><span class="_c1 em nowrap _c1">{total} &#8364;</span></td>
</tr>
<tr id="I0:P3:T1"><td colspan="5">
<table id="I0:P3:L:root" class="eir_xs_listtable liste ei_cellspacing" style="width:100%;">
<tbody>{rows}</tbody>
</table>
</td></tr>
</tbody>
</table>"#
    )
}

fn cmes_situation_page(plans: &str) -> String {
    format!(
        r#"
<html><body>
<div class="ei_tpl_profil_content">
</div>
{CMES_LOGOUT}
<form id="I0:P3:F" action="/fr/epargnants/espace-client/epargne-salariale/mon-epargne/situation-financiere-detaillee/index.html?_tabi=I0&amp;_pid=FinancialSituation" method="post">
  <input name="$CPT" type="hidden" value="opaque-page-state" />
  {plans}
</form>
</body></html>"#
    )
}

fn cmes_default_situation() -> String {
    let rows = format!(
        "{}{}",
        cmes_fund_row(
            0,
            "FONDS EQUILIBRE SOLIDAIRE",
            "1&nbsp;000,00",
            "+ 10,00",
            "pos"
        ),
        cmes_fund_row(1, "FONDS ACTIONS MONDE", "500,50", "-2,50", "neg"),
    );
    cmes_situation_page(&cmes_plan_table(
        "Plan d&#39;&#233;pargne groupe",
        "1&nbsp;500,50",
        &rows,
    ))
}

fn cmes_fund_summary(index: usize, code: &str) -> String {
    let base = format!(
        "/fr/epargnants/espace-client/epargne-salariale/supports/synthese-du-support.html?_tabi=C&amp;_pid=FundSummary&amp;k_fundIndex={index}"
    );
    format!(
        r#"<html><body>
<nav><a href="/fr/epargnants/espace-client/epargne-salariale/mon-epargne/index.html">Mon &#233;pargne</a></nav>
{CMES_LOGOUT}
<ul id="C:T3:tabslist" class="ei_newtabs">
  <li class="sel"><span>Synth&#232;se</span></li>
  <li><a href="{base}&amp;_fid=GoMyAsset">Mon &#233;pargne</a></li>
</ul>
<table class="fiche"><tbody>
<tr><th scope="row">Code du support</th><td>{code}</td></tr>
</tbody></table>
</body></html>"#
    )
}

fn cmes_fund_savings(value: &str, gain: &str, units: &str, price: &str) -> String {
    format!(
        r#"<html><body>{CMES_LOGOUT}
<table class="saisie fiche"><tbody>
<tr><th scope="row">Montant estim&#233;</th><td>{value} &#160; &#8364;</td></tr>
<tr><th scope="row">Dont plus ou moins value</th><td><em><span class="_c1 es_pvl pos nowrap _c1">{gain} &#160; &#8364;</span></em></td></tr>
<tr><th scope="row">Nombre de parts</th><td><em>{units}</em></td></tr>
<tr><th scope="row">Valeur de la part au 22/10/2026</th><td><em>{price} &#160; &#8364;</em></td></tr>
</tbody></table></body></html>"#
    )
}

const CMES_MOBILE_MFA: &str = r#"<html><body>
<form id="C:P:F" action="/fr/epargnants/espace-client/premiers-pas/authentification-forte-es/index.html?_tabi=C" method="post">
  <input name="$CPT" type="hidden" value="opaque-page-state" />
  <input type="submit" name="_FID_DoValidate" value="Continuer" />
</form>
<script>
  $dv.O('C:P:polling', 'OtpPolling', {transactionId: '0123456789abcdef', getTransactionStateUrl: '/fr/async/otp/SOSD_OTP_GetTransactionState.htm', cancelUrl: '/fr/async/otp/SOSD_OTP_CancelTransaction.htm'});
</script></body></html>"#;

const CMES_SMS_MFA: &str = r#"<html><body>
<form id="C:P:F" action="/fr/epargnants/espace-client/premiers-pas/authentification-forte-es/index.html?_tabi=C" method="post">
  <input type="hidden" name="otp_hidden" value="opaque-otp-state" />
  <input type="text" name="otp_password" maxlength="6" />
  <input type="submit" name="_FID_CheckOrDeliverBackup" value="Valider" />
  <input name="$CPT" type="hidden" value="opaque-page-state" />
</form></body></html>"#;

const CMES_SMS_WRONG: &str = r#"<html><body>
<form id="C:P:F" action="/fr/epargnants/espace-client/premiers-pas/authentification-forte-es/index.html?_tabi=C" method="post">
  <div class="bloctxt err">Le code de confirmation saisi est erroné.</div>
  <input type="hidden" name="otp_hidden" value="opaque-otp-state" />
  <input type="text" name="otp_password" maxlength="6" />
  <input type="submit" name="_FID_CheckOrDeliverBackup" value="Valider" />
  <input name="$CPT" type="hidden" value="opaque-page-state" />
</form></body></html>"#;

#[test]
fn cmes_parsers_match_python_contract() {
    assert_eq!(
        cmes::parse_money("22&nbsp;427,72 &#160; &#8364;").unwrap(),
        d("22427.72")
    );
    assert_eq!(
        cmes::parse_money("+4\u{202f}171,84 €").unwrap(),
        d("4171.84")
    );
    assert_eq!(cmes::parse_money("-12,83 €").unwrap(), d("-12.83"));
    assert_eq!(cmes::parse_percent("+ 22,85 %").unwrap(), d("22.85"));
    assert_eq!(cmes::parse_percent("-1,43 %").unwrap(), d("-1.43"));
    for bad in ["", "N/A", "1 234,56", "1 234,56 USD"] {
        assert!(cmes::parse_money(bad).is_err(), "{bad}");
    }

    let sit = cmes_default_situation();
    assert_eq!(
        cmes::parse_employer(&cmes_dashboard(
            "Mon &#233;pargne salariale ACME INDUSTRIES"
        )),
        Some("ACME INDUSTRIES".into())
    );
    for title in [
        "",
        "Mon &#233;pargne salariale",
        "Tableau de bord ACME INDUSTRIES",
    ] {
        assert_eq!(
            cmes::parse_employer(&cmes_dashboard(title)),
            None,
            "{title}"
        );
    }
    let exact_employer = "é".repeat(200);
    assert_eq!(
        cmes::parse_employer(&cmes_dashboard(&format!(
            "Mon &#233;pargne salariale {exact_employer}"
        ))),
        Some(exact_employer)
    );
    assert_eq!(
        cmes::parse_employer(&cmes_dashboard(&format!(
            "Mon &#233;pargne salariale {}",
            "A".repeat(201)
        ))),
        None
    );
    let plans = cmes::parse_situation(&sit).unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].name, "Plan d'épargne groupe");
    assert_eq!(plans[0].plan_kind.as_deref(), Some("PEG"));
    assert_eq!(plans[0].balance_eur, d("1500.50"));
    assert_eq!(plans[0].funds.len(), 2);
    assert_eq!(plans[0].funds[0].value_eur, d("1000.00"));
    assert_eq!(plans[0].funds[1].gain_percent, d("-2.50"));

    // Plan external IDs & legacy IDs
    let id_a = cmes::plan_external_id("Plan d'épargne entreprise ACME+A");
    let id_b = cmes::plan_external_id("Plan d'épargne entreprise ACME A");
    assert_ne!(id_a, id_b);
    assert!(
        cmes::plan_external_id("Plan d'épargne entreprise")
            .starts_with("cmes_plan-d-pargne-entreprise-")
    );
    assert_eq!(
        cmes::legacy_external_ids("Plan d'épargne groupe ACME", Some("PEG")),
        vec!["cmes_PEG", "cmes_PEG-plan-d-pargne-groupe-acme"]
    );

    // Mismatched total -> PORTFOLIO_INCOMPLETE
    let bad_total = cmes_situation_page(&cmes_plan_table(
        "Plan d&#39;&#233;pargne groupe",
        "9&nbsp;999,99",
        &cmes_fund_row(0, "FONDS", "100,00", "+1,00", "pos"),
    ));
    assert_eq!(
        cmes::parse_situation(&bad_total).unwrap_err().code,
        cmes::INCOMPLETE
    );

    // Empty plan kept with 0 balance
    let empty_plan = cmes_situation_page(&cmes_plan_table(
        "Plan d&#39;&#233;pargne entreprise",
        "0,00",
        "",
    ));
    let empty_parsed = cmes::parse_situation(&empty_plan).unwrap();
    assert_eq!(empty_parsed[0].balance_eur, d("0.00"));
    assert!(empty_parsed[0].funds.is_empty());

    // Fund parsers
    let savings_html = cmes_fund_savings("1&nbsp;000,00", "+90,91", "50,0000", "20,0000");
    let details = cmes::parse_my_savings(&savings_html).unwrap();
    assert_eq!(details.quantity, d("50.0000"));
    assert_eq!(details.unit_value, d("20.0000"));
    assert_eq!(details.pnl_eur, d("90.91"));
    assert_eq!(details.price_date.unwrap().to_string(), "2026-10-22");

    // Units mismatch refused
    let mismatch = cmes_fund_savings("1&nbsp;000,00", "+90,91", "5,0000", "20,0000");
    assert!(cmes::parse_my_savings(&mismatch).is_err());

    // Tab link vs header link + fund identity
    let summary = cmes_fund_summary(1, "1613");
    let tab = cmes::my_savings_tab(&summary).unwrap();
    assert!(tab.contains("k_fundIndex=1&_fid=GoMyAsset"));
    assert_eq!(
        cmes::parse_fund_identity(&summary),
        (None, Some("1613".into()))
    );

    // Non-finite units refused
    for bad in ["NaN", "Infinity", "-inf"] {
        assert_eq!(
            cmes::parse_units(bad).unwrap_err().code,
            cmes::FORMAT_CHANGED
        );
    }

    // Euro-Information HTML forms: only checked checkboxes/radios sent; field_names never leaks values
    let forms = euro_info::parse_forms(
        r#"<form action="/a">
             <input type="checkbox" name="consent" value="unchecked" />
             <input type="checkbox" name="remember" checked />
             <input type="radio" name="channel" value="sms" checked="checked" />
           </form>"#,
    );
    assert_eq!(
        forms[0].fields.get("remember").map(String::as_str),
        Some("on")
    );
    assert_eq!(
        forms[0].fields.get("channel").map(String::as_str),
        Some("sms")
    );
    assert!(!forms[0].fields.contains_key("consent"));
    assert!(euro_info::field_names(&sit).contains(&"$CPT".to_owned()));
    assert!(
        !euro_info::field_names(&sit)
            .join(" ")
            .contains("opaque-page-state")
    );
}

struct CmesFakeSite {
    second_factor: &'static str,
    poll_calls: AtomicUsize,
    poll_states: Vec<&'static str>,
    cancelled: AtomicUsize,
    dashboard_status: u16,
    /// Where the saver's pages are: `cmes::SAVER_SPACE` on creditmutuel-ere.fr,
    /// `cmes::LEGACY_SAVER_SPACE` on cic-ere.fr.
    saver_space: &'static str,
    /// A Crédit Mutuel saver whom the site sends from `saver_space` to the former space.
    legacy_space: bool,
}

impl CmesFakeSite {
    fn situation_path(&self) -> String {
        format!(
            "{}/mon-epargne/situation-financiere-detaillee/index.html",
            self.saver_space
        )
    }

    fn dashboard_path(&self) -> String {
        format!("{}/tableau-de-bord/index.html", self.saver_space)
    }
}

impl Respond for CmesFakeSite {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let p = request.url.path();
        let m = request.method.as_str();
        let cookies = request
            .headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let logged = cookies.contains("IdSes=");
        let body = String::from_utf8_lossy(&request.body);
        let (situation, dashboard) = (self.situation_path(), self.dashboard_path());

        if p == cmes::LOGIN_PATH && m == "GET" {
            return ResponseTemplate::new(200).set_body_string(CMES_LOGIN_PAGE);
        }
        if p == cmes::LOGIN_PATH && m == "POST" {
            if !body.contains("_cm_pwd=secret") {
                return ResponseTemplate::new(200).set_body_string(cmes_wrong_password_page());
            }
            let trusted = cookies.contains("auth_client_state=trusted-device");
            if !self.second_factor.is_empty() && !trusted {
                return ResponseTemplate::new(302)
                    .insert_header(
                        "location",
                        "/fr/epargnants/espace-client/premiers-pas/authentification-forte-es/index.html",
                    )
                    .insert_header("set-cookie", "IdSes=pending; Path=/");
            }
            return ResponseTemplate::new(302)
                .insert_header("location", situation.as_str())
                .insert_header("set-cookie", "IdSes=live; Path=/");
        }
        if p.ends_with("authentification-forte-es/index.html") && m == "GET" {
            let html = match self.second_factor {
                "sms" => CMES_SMS_MFA,
                _ => CMES_MOBILE_MFA,
            };
            return ResponseTemplate::new(200).set_body_string(html);
        }
        if p.ends_with("SOSD_OTP_GetTransactionState.htm") {
            let idx = self.poll_calls.fetch_add(1, Ordering::SeqCst);
            let state = self.poll_states.get(idx).copied().unwrap_or("PENDING");
            return ResponseTemplate::new(200).set_body_string(format!(
                r#"<?xml version="1.0" encoding="utf-8"?><root><transactionState>{state}</transactionState></root>"#
            ));
        }
        if p.ends_with("SOSD_OTP_CancelTransaction.htm") {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
            return ResponseTemplate::new(200);
        }
        if p.ends_with("authentification-forte-es/index.html") && m == "POST" {
            if self.second_factor == "sms"
                && (!body.contains("otp_password=123456")
                    || !body.contains("_FID_CheckOrDeliverBackup"))
            {
                return ResponseTemplate::new(200).set_body_string(CMES_SMS_WRONG);
            }
            if self.second_factor == "mobile" && !body.contains("_FID_DoValidate") {
                return ResponseTemplate::new(200).set_body_string(CMES_MOBILE_MFA);
            }
            return ResponseTemplate::new(302)
                .insert_header("location", situation.as_str())
                .append_header("set-cookie", "IdSes=live; Path=/")
                .append_header("set-cookie", "auth_client_state=trusted-device; Path=/");
        }
        if !logged {
            return ResponseTemplate::new(302).insert_header("location", cmes::LOGIN_PATH);
        }
        if self.legacy_space && p.starts_with(self.saver_space) {
            return ResponseTemplate::new(302)
                .insert_header("location", cmes::LEGACY_DASHBOARD_PATH);
        }
        if self.legacy_space && p == cmes::LEGACY_DASHBOARD_PATH {
            return ResponseTemplate::new(200)
                .set_body_string(format!("<html><body>{CMES_LOGOUT}</body></html>"));
        }
        // A relative action only reaches the fund when resolved against the page served.
        let (space, situation, form_action) = if self.legacy_space {
            (
                cmes::LEGACY_SAVER_SPACE,
                cmes::LEGACY_SITUATION_PATH.to_owned(),
                "index.html".to_owned(),
            )
        } else {
            (self.saver_space, situation.clone(), situation)
        };
        if p == dashboard && m == "GET" {
            if self.dashboard_status != 200 {
                return ResponseTemplate::new(self.dashboard_status);
            }
            return ResponseTemplate::new(200)
                .set_body_string(cmes_dashboard("Mon &#233;pargne salariale ACME INDUSTRIES"));
        }
        if p == situation && m == "GET" {
            // The fixtures carry the new saver space in their links and form actions.
            return ResponseTemplate::new(200).set_body_string(
                cmes_default_situation()
                    .replace(cmes::SITUATION_PATH, &form_action)
                    .replace(cmes::SAVER_SPACE, space),
            );
        }
        if p == situation && m == "POST" {
            let idx =
                if body.contains("selectedFundIndex%3A1") || body.contains("selectedFundIndex:1") {
                    1
                } else {
                    0
                };
            return ResponseTemplate::new(302).insert_header(
                "location",
                format!("{space}/supports/synthese-du-support.html?k_fundIndex={idx}"),
            );
        }
        if p.ends_with("synthese-du-support.html") {
            let q = request.url.query().unwrap_or("");
            let idx: usize = if q.contains("k_fundIndex=1") { 1 } else { 0 };
            if q.contains("_fid=GoMyAsset") {
                return ResponseTemplate::new(302).insert_header(
                    "location",
                    format!("{space}/supports/epargne-sur-le-support.html?k_fundIndex={idx}"),
                );
            }
            return ResponseTemplate::new(200).set_body_string(
                cmes_fund_summary(idx, &format!("16{idx}")).replace(cmes::SAVER_SPACE, space),
            );
        }
        if p.ends_with("epargne-sur-le-support.html") {
            let q = request.url.query().unwrap_or("");
            let html = if q.contains("k_fundIndex=1") {
                cmes_fund_savings("500,50", "-12,83", "25,0250", "20,0000")
            } else {
                cmes_fund_savings("1&nbsp;000,00", "+90,91", "50,0000", "20,0000")
            };
            return ResponseTemplate::new(200).set_body_string(html);
        }
        ResponseTemplate::new(404)
    }
}

#[tokio::test]
async fn cmes_reads_the_plans_of_a_saver_still_on_the_legacy_space() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec![],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: true,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake))
        .mount(&bank)
        .await;
    let sidecar = NativeCmes::with_site(cmes::default_site(bank.uri().parse().unwrap()));

    let login = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap();
    let plans = sidecar
        .call(
            Method::POST,
            "/positions",
            json!({"sessionState": login["sessionState"]}),
        )
        .await
        .unwrap();

    assert_eq!(plans.as_array().unwrap().len(), 1);
    assert_eq!(plans[0]["positions"].as_array().unwrap().len(), 2);
    assert_eq!(
        plans[0]["externalId"],
        cmes::plan_external_id(plans[0]["name"].as_str().unwrap())
    );
    assert!(plans[0]["employer"].is_null());
}

#[tokio::test]
async fn cmes_mobile_confirmation_remembered_device_and_unattended_withdrawal() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "mobile",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec!["PENDING", "VALIDATED"],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: false,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake.clone()))
        .mount(&bank)
        .await;

    let mut site = cmes::default_site(bank.uri().parse().unwrap());
    site.app_validation_poll = Duration::ZERO;
    let cmes_sidecar = NativeCmes::with_site(site);

    // Wrong password -> 401 INVALID_CREDENTIALS
    let bad = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "wrong"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (bad.status, bad.detail.as_str()),
        (StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS")
    );

    // Unattended login withdraws confirmation from phone -> 401 SESSION_EXPIRED
    let unattended = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "unattended": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (unattended.status, unattended.detail.as_str()),
        (StatusCode::UNAUTHORIZED, "SESSION_EXPIRED")
    );
    assert_eq!(fake.cancelled.load(Ordering::SeqCst), 1);

    // Normal mobile confirmation
    let init = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap();
    assert_eq!(init["mfaRequired"], true);
    assert_eq!(init["mfaType"], "APP_PUSH");
    let pid = init["processId"].as_str().unwrap().to_owned();

    // Complete -> polls PENDING then VALIDATED
    let done = cmes_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": Value::Null}),
        )
        .await
        .unwrap();
    let session = done["sessionState"].as_str().unwrap().to_owned();
    assert!(session.contains("auth_client_state"));

    // Positions
    let plans = cmes_sidecar
        .call(Method::POST, "/positions", json!({"sessionState": session}))
        .await
        .unwrap();
    let arr = plans.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["employer"], "ACME INDUSTRIES");
    assert_eq!(arr[0]["positions"].as_array().unwrap().len(), 2);

    // Remembered device spares MFA on next initiate
    let relogin = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "sessionState": session}),
        )
        .await
        .unwrap();
    assert_eq!(relogin["mfaRequired"], false);
    assert!(relogin["sessionState"].is_string());

    // Malformed session & unknown processId
    let bad_sess = cmes_sidecar
        .call(Method::POST, "/positions", json!({"sessionState": "{]"}))
        .await
        .unwrap_err();
    assert_eq!(
        (bad_sess.status, bad_sess.detail.as_str()),
        (StatusCode::BAD_REQUEST, "INVALID_DATA")
    );

    let unknown = cmes_sidecar
        .call(Method::POST, "/complete", json!({"processId": "nope"}))
        .await
        .unwrap_err();
    assert_eq!(
        (unknown.status, unknown.detail.as_str()),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED")
    );

    let bad_code = cmes_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": "p", "code": "12ab"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (bad_code.status, bad_code.detail.as_str()),
        (StatusCode::BAD_REQUEST, "INVALID_OTP")
    );
}

#[tokio::test]
async fn an_unknown_confirmation_state_is_named_in_the_log() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "mobile",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec!["REFUSED"],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: false,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake.clone()))
        .mount(&bank)
        .await;
    let mut site = cmes::default_site(bank.uri().parse().unwrap());
    site.app_validation_poll = Duration::ZERO;
    let cmes_sidecar = NativeCmes::with_site(site);
    let init = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap();
    let pid = init["processId"].as_str().unwrap().to_owned();
    let (logs, _capture) = euro_info_login::capture_logs();

    let err = cmes_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": Value::Null}),
        )
        .await
        .unwrap_err();

    assert_eq!(err.detail, "UPSTREAM_FORMAT_CHANGED");
    assert_eq!(fake.cancelled.load(Ordering::SeqCst), 1);
    let text = logs.text();
    assert!(text.contains("unknown state (state=REFUSED)"), "{text}");
}

#[tokio::test]
async fn cmes_sms_retry_and_end_to_end_test_app() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "sms",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec![],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: false,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake))
        .mount(&bank)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("CMES_AUTH_URL", "native://cmes-auth")
        .env("CMES_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;

    let init = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    let init_json = init.json();
    assert_eq!(init_json["mfaType"], "SMS");
    let pid = init_json["processId"].as_str().unwrap().to_owned();

    // Wrong SMS code -> 422 INVALID_OTP, attempt stays open!
    let wrong = client
        .post("/api/cmes/auth/complete")
        .json(&json!({"processId": pid, "code": "000000"}))
        .send()
        .await;
    assert_eq!(wrong.status, 422);
    assert_eq!(wrong.json()["code"], "INVALID_OTP");

    // Retry with right SMS code -> 200 and queues background sync
    let right = client
        .post("/api/cmes/auth/complete")
        .json(&json!({"processId": pid, "code": "123456"}))
        .send()
        .await;
    assert_eq!(right.status, 200, "{}", right.text());
    settle(&app).await;

    let status = client.get("/api/cmes/status").send().await.json();
    assert_eq!(status["isActive"], true);
    assert_eq!(status["syncStatus"], "SUCCESS");

    let balance: Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE provider = $1 LIMIT 1")
            .bind(picsou::ledger::providers::CMES)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balance, d("1500.50"));

    let holdings_count: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM account_holding h JOIN account a ON a.id = h.account_id WHERE a.provider = $1",
    )
    .bind(picsou::ledger::providers::CMES)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(holdings_count, 2);
}

#[tokio::test]
async fn cmes_sync_stores_the_balance_and_holdings_of_a_legacy_space_saver() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "sms",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec![],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: true,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake))
        .mount(&bank)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("CMES_AUTH_URL", "native://cmes-auth")
        .env("CMES_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;

    let init = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    let complete = client
        .post("/api/cmes/auth/complete")
        .json(&json!({"processId": init.json()["processId"], "code": "123456"}))
        .send()
        .await;
    assert_eq!(complete.status, 200, "{}", complete.text());
    settle(&app).await;

    let status = client.get("/api/cmes/status").send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS");

    let balances: Vec<Decimal> =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE provider = $1")
            .bind(picsou::ledger::providers::CMES)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balances, [d("1500.50")]);

    let mut holdings: Vec<(Decimal, Decimal)> = picsou::db::query_as(
        "SELECT h.quantity, h.provider_value_eur FROM account_holding h JOIN account a ON a.id = h.account_id WHERE a.provider = $1",
    )
    .bind(picsou::ledger::providers::CMES)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    holdings.sort();
    assert_eq!(
        holdings,
        [(d("25.0250"), d("500.50")), (d("50.0000"), d("1000.00"))]
    );
}

struct CmesResponder(Arc<CmesFakeSite>);
impl Respond for CmesResponder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.0.respond(request)
    }
}

async fn cmes_fake_bank(saver_space: &'static str) -> (MockServer, Arc<CmesFakeSite>) {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "mobile",
        poll_calls: AtomicUsize::new(0),
        poll_states: vec!["PENDING", "VALIDATED"],
        cancelled: AtomicUsize::new(0),
        dashboard_status: 200,
        saver_space,
        legacy_space: false,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake.clone()))
        .mount(&bank)
        .await;
    (bank, fake)
}

/// CIC Épargne Salariale is the same platform on its own host, its savers still in the
/// former saver space: a `bank: "CIC"` login and read stay on that host and in that space.
#[tokio::test]
async fn cmes_cic_saver_logs_in_and_reads_the_old_saver_space_on_its_own_host() {
    let (credit_mutuel, _) = cmes_fake_bank(cmes::SAVER_SPACE).await;
    let (cic, cic_fake) = cmes_fake_bank(cmes::LEGACY_SAVER_SPACE).await;
    let mut cic_site = cmes::cic_site(cic.uri().parse().unwrap());
    cic_site.app_validation_poll = Duration::ZERO;
    let sidecar = NativeCmes::with_sites(
        cmes::default_site(credit_mutuel.uri().parse().unwrap()),
        cic_site,
    );

    let init = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "bank": "CIC"}),
        )
        .await
        .unwrap();
    let pid = init["processId"].as_str().unwrap().to_owned();
    // A confirmation belongs to the site it started on.
    let elsewhere = sidecar
        .call(Method::POST, "/complete", json!({"processId": pid}))
        .await
        .unwrap_err();
    assert_eq!(
        (elsewhere.status, elsewhere.detail.as_str()),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED")
    );
    let done = sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "bank": "CIC"}),
        )
        .await
        .unwrap();
    let session = done["sessionState"].as_str().unwrap().to_owned();

    let plans = sidecar
        .call(
            Method::POST,
            "/positions",
            json!({"sessionState": session, "bank": "CIC"}),
        )
        .await
        .unwrap();
    let plans = plans.as_array().unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0]["balanceEur"], "1500.50");
    assert_eq!(plans[0]["employer"], "ACME INDUSTRIES");
    assert_eq!(plans[0]["positions"].as_array().unwrap().len(), 2);
    assert_eq!(cic_fake.poll_calls.load(Ordering::SeqCst), 2);
    let paths: Vec<String> = cic
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(paths.contains(&cmes::LEGACY_SITUATION_PATH.to_owned()));
    assert!(paths.contains(&cmes::LEGACY_DASHBOARD_PATH.to_owned()));
    assert!(!paths.iter().any(|p| p.starts_with(cmes::SAVER_SPACE)));
    assert!(credit_mutuel.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn cmes_bodies_without_a_bank_stay_on_credit_mutuel_and_an_unknown_bank_is_refused() {
    let (credit_mutuel, _) = cmes_fake_bank(cmes::SAVER_SPACE).await;
    let (cic, _) = cmes_fake_bank(cmes::LEGACY_SAVER_SPACE).await;
    let sidecar = NativeCmes::with_base_urls(
        credit_mutuel.uri().parse().unwrap(),
        cic.uri().parse().unwrap(),
    );

    for body in [
        json!({"login": "12345678", "password": "secret"}),
        json!({"login": "12345678", "password": "secret", "bank": "CREDIT_MUTUEL"}),
    ] {
        let init = sidecar.call(Method::POST, "/initiate", body).await.unwrap();
        assert_eq!(init["mfaRequired"], true);
    }
    assert!(!credit_mutuel.received_requests().await.unwrap().is_empty());
    for body in [
        json!({"login": "12345678", "password": "secret", "bank": "cic"}),
        json!({"login": "12345678", "password": "secret", "bank": null}),
        json!({"processId": "p", "bank": "BNP"}),
        json!({"sessionState": "{}", "bank": 1}),
    ] {
        let route = if body.get("login").is_some() {
            "/initiate"
        } else if body.get("processId").is_some() {
            "/complete"
        } else {
            "/positions"
        };
        let refused = sidecar.call(Method::POST, route, body).await.unwrap_err();
        assert_eq!(
            (refused.status, refused.detail.as_str()),
            (StatusCode::BAD_REQUEST, "INVALID_DATA"),
            "{route}"
        );
    }
    assert!(cic.received_requests().await.unwrap().is_empty());
}

// ============================================================================
// 3. SOFIDY
// ============================================================================

fn sofidy_page(rows: &str, total: &str) -> String {
    format!(
        "<html><body><span>Portefeuille SCPI au 27/09/2026</span>\
         <table><thead><tr><th>Nombre de parts</th><th>Valeur unitaire*</th></tr></thead>\
         <tbody>{rows}{total}</tbody></table></body></html>"
    )
}

fn sofidy_fund_row(label: &str, parts: &str, unit: &str, total: &str, code: &str) -> String {
    format!(
        r#"<tr class="line_marron">
          <td>{label}</td>
          <td class="sepmillier">{parts}</td>
          <td>Pleine propriété</td>
          <td><span class="sepmillier">{unit}</span> &euro;</td>
          <td><span class="sepmillier">{total}</span> &euro;</td>
          <td><a href="scripts/ajax/rapportdetail.php?Code_Produit={code}">Rapport</a></td>
        </tr>"#
    )
}

fn sofidy_total_row(parts: &str, total: &str) -> String {
    format!(
        r#"<tr class="titre_table">
          <td>Total</td><td class="sepmillier">{parts}</td><td></td><td></td>
          <td><span class="sepmillier">{total}</span> &euro;</td><td></td>
        </tr>"#
    )
}

#[test]
fn sofidy_positions_parser_covers_all_validation_rules() {
    let row = sofidy_fund_row("FONDS-EXEMPLE", "3.00000", "100.00", "300.00", "XY");
    let tot = sofidy_total_row("3.00000", "300.00");
    let decoy = "<table><tr><td>Menu</td></tr></table>";

    let snap = sofidy::parse_portfolio(&format!("{decoy}{}", sofidy_page(&row, &tot))).unwrap();
    assert_eq!(snap.valuation_date.as_deref(), Some("2026-09-27"));
    assert_eq!(snap.total_eur, d("300.00"));
    assert_eq!(snap.holdings.len(), 1);
    assert_eq!(snap.holdings[0].fund_code, "XY");
    assert_eq!(snap.holdings[0].quantity, d("3.00000"));
    assert_eq!(snap.holdings[0].withdrawal_price, Some(d("100.00")));
    assert!(snap.snapshot_complete);

    // Missing withdrawal price -> None; "0.00" -> Some(0.00)
    let unpriced = sofidy::parse_portfolio(&sofidy_page(
        &sofidy_fund_row("FONDS-EXEMPLE", "3.00000", "", "300.00", "XY"),
        &tot,
    ))
    .unwrap();
    assert_eq!(unpriced.holdings[0].withdrawal_price, None);

    let zero_priced = sofidy::parse_portfolio(&sofidy_page(
        &sofidy_fund_row("FONDS-EXEMPLE", "3.00000", "0.00", "0.00", "XY"),
        &sofidy_total_row("3.00000", "0.00"),
    ))
    .unwrap();
    assert_eq!(zero_priced.holdings[0].withdrawal_price, Some(d("0.00")));

    // Empty portfolio with exact zero total is valid
    let empty =
        sofidy::parse_portfolio(&sofidy_page("", &sofidy_total_row("0.00000", "0.00"))).unwrap();
    assert!(empty.holdings.is_empty());
    assert_eq!(empty.total_eur, Decimal::ZERO);

    // Empty portfolio with nonzero or unreadable total refused
    for (total, code) in [
        ("300.00", "PORTFOLIO_INCOMPLETE"),
        ("0.01", "PORTFOLIO_INCOMPLETE"),
        ("n/c", "INVALID_DATA"),
        ("NaN", "INVALID_DATA"),
    ] {
        let err =
            sofidy::parse_portfolio(&sofidy_page("", &sofidy_total_row("0", total))).unwrap_err();
        assert_eq!(err.code, code);
    }

    // Login form -> SESSION_EXPIRED
    assert_eq!(
        sofidy::parse_portfolio(r#"<form id="connexion_espace_partenaire"></form>"#)
            .unwrap_err()
            .code,
        "SESSION_EXPIRED"
    );

    // Mismatched total -> PORTFOLIO_INCOMPLETE; 1 cent drift tolerated
    assert_eq!(
        sofidy::parse_portfolio(&sofidy_page(&row, &sofidy_total_row("3.00000", "5000.00")))
            .unwrap_err()
            .code,
        "PORTFOLIO_INCOMPLETE"
    );
    assert!(
        sofidy::parse_portfolio(&sofidy_page(&row, &sofidy_total_row("3.00000", "300.01"))).is_ok()
    );

    // A fund row with no product code is a format change, not a row to drop
    assert_eq!(
        sofidy::parse_portfolio(&sofidy_page(
            &row.replace("Code_Produit=XY", "Code=XY"),
            &tot
        ))
        .unwrap_err()
        .code,
        "UPSTREAM_FORMAT_CHANGED"
    );

    // Duplicate fund codes, comma-formatted numbers, truncated row -> UPSTREAM_FORMAT_CHANGED
    assert_eq!(
        sofidy::parse_portfolio(&sofidy_page(&format!("{row}{row}"), &tot))
            .unwrap_err()
            .code,
        "UPSTREAM_FORMAT_CHANGED"
    );
    assert_eq!(
        sofidy::parse_portfolio(&sofidy_page(
            &sofidy_fund_row("F", "1,5", "100.00", "150.00", "XY"),
            &sofidy_total_row("1,5", "150.00"),
        ))
        .unwrap_err()
        .code,
        "UPSTREAM_FORMAT_CHANGED"
    );
    assert_eq!(
        sofidy::parse_portfolio(&sofidy_page(
            "<tr><td>FONDS</td><td>3.00000</td><td>PP</td></tr>",
            &sofidy_total_row("0", "0.00"),
        ))
        .unwrap_err()
        .code,
        "UPSTREAM_FORMAT_CHANGED"
    );
}

#[tokio::test]
async fn sofidy_contract_outcomes_retry_and_redirect_security() {
    let bank = MockServer::start().await;
    let sofidy_sidecar = NativeSofidy::with_base_url(bank.uri().parse().unwrap());

    // Validation errors -> 400 INVALID_REQUEST
    let bad_code = sofidy_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"associateCode": "12345", "password": "secret"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (bad_code.status, bad_code.detail.as_str()),
        (StatusCode::BAD_REQUEST, "INVALID_REQUEST")
    );

    // Cross-origin 307 redirect blocked BEFORE sending request
    Mock::given(method("GET"))
        .and(path(sofidy::HOME_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "PHPSESSID=abc; Path=/")
                .set_body_string("<html>accueil</html>"),
        )
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::LOGIN_PATH))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", "https://attacker.example/steal?token=secret"),
        )
        .mount(&bank)
        .await;

    let redir_err = sofidy_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"associateCode": "123456", "password": "secret"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (redir_err.status, redir_err.detail.as_str()),
        (StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE")
    );

    // Test portal outcomes: faux, compteur_4, inactif, firstyes
    for (portal_body, expected_status, expected_detail) in [
        ("faux", StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS"),
        ("compteur_4", StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED"),
        ("inactif", StatusCode::FORBIDDEN, "ACCOUNT_INACTIVE"),
        ("firstyes", StatusCode::CONFLICT, "FIRST_VISIT_PENDING"),
    ] {
        bank.reset().await;
        Mock::given(method("GET"))
            .and(path(sofidy::HOME_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>ok</html>"))
            .mount(&bank)
            .await;
        Mock::given(method("POST"))
            .and(path(sofidy::LOGIN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_string(portal_body))
            .mount(&bank)
            .await;
        let err = sofidy_sidecar
            .call(
                Method::POST,
                "/initiate",
                json!({"associateCode": "123456", "password": "secret"}),
            )
            .await
            .unwrap_err();
        assert_eq!(
            (err.status, err.detail.as_str()),
            (expected_status, expected_detail)
        );
    }

    // Wrong 2FA code stays retryable, then succeeds, then second complete -> 410
    bank.reset().await;
    Mock::given(method("GET"))
        .and(path(sofidy::HOME_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "PHPSESSID=sess1; Path=/")
                .set_body_string("<html>connecte</html>"),
        )
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::LOGIN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("2FA|a***@example.com"))
        .mount(&bank)
        .await;
    let verify_calls = Arc::new(AtomicUsize::new(0));
    let vc = verify_calls.clone();
    Mock::given(method("POST"))
        .and(path(sofidy::VERIFY_2FA_PATH))
        .respond_with(move |_req: &Request| {
            if vc.fetch_add(1, Ordering::SeqCst) == 0 {
                ResponseTemplate::new(200).set_body_string("faux")
            } else {
                ResponseTemplate::new(200).set_body_string("fauxyes")
            }
        })
        .mount(&bank)
        .await;

    let init = sofidy_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"associateCode": "123456", "password": "secret"}),
        )
        .await
        .unwrap();
    let pid = init["processId"].as_str().unwrap().to_owned();
    assert_eq!(init["mfaType"], "EMAIL_CODE");

    let first_try = sofidy_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "000000"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (first_try.status, first_try.detail.as_str()),
        (StatusCode::UNAUTHORIZED, "MFA_INVALID")
    );

    let second_try = sofidy_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "480921"}),
        )
        .await
        .unwrap();
    assert!(
        second_try["sessionState"]
            .as_str()
            .unwrap()
            .contains("PHPSESSID")
    );

    let replay = sofidy_sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "480921"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (replay.status, replay.detail.as_str()),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED")
    );
}

#[tokio::test]
async fn sofidy_end_to_end_native_through_test_app() {
    let bank = MockServer::start().await;
    let row = sofidy_fund_row("IMMORENTE", "3.00000", "100.00", "300.00", "IM");
    let tot = sofidy_total_row("3.00000", "300.00");

    Mock::given(method("GET"))
        .and(path(sofidy::HOME_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "PHPSESSID=live123; Path=/")
                .set_body_string("<html>accueil connecte</html>"),
        )
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::LOGIN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("2FA|u***@example.com"))
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::VERIFY_2FA_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("fauxyes"))
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path(sofidy::PORTFOLIO_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string(sofidy_page(&row, &tot)))
        .mount(&bank)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("SOFIDY_AUTH_URL", "native://sofidy-auth")
        .env("SOFIDY_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, _) = admin_client(&app).await;

    let init = client
        .post("/api/sofidy/auth/initiate")
        .json(&json!({"associateCode": "123456", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    let pid = init.json()["processId"].as_str().unwrap().to_owned();

    let comp = client
        .post("/api/sofidy/auth/complete")
        .json(&json!({"processId": pid, "code": "480921"}))
        .send()
        .await;
    assert_eq!(comp.status, 200, "{}", comp.text());
    settle(&app).await;

    let status = client.get("/api/sofidy/status").send().await.json();
    assert_eq!(status["isActive"], true);
    assert_eq!(status["syncStatus"], "SUCCESS");
}

// ============================================================================
// 4. CIC
// ============================================================================

const CIC_LOGOUT: &str =
    r#"<a href="/fr/identification/deconnexion/deconnexion.cgi">Déconnexion</a>"#;

const CIC_LOGIN_PAGE: &str = r#"
<html><body>
<form method="post" autocomplete="off" name="bloc_ident" id="bloc_ident">
  <input type="text" id="_userid" name="_cm_user" value="" />
  <input type="hidden" name="flag" value="password">
  <input type="hidden" name="_charset_">
  <input type="password" name="_cm_pwd" id="_pwduser" />
</form>
</body></html>"#;

fn cic_account_row(index: usize, title: &str, number: &str, amount: &str) -> String {
    format!(
        r#"
<tr id="I0:ac.s1.A1:al.A:F_{index}.A1:T0" class="_c1 _c1">
<td colspan="1" class="_c1 decal1 _c1"><a href="https://www.cic.fr/fr/banque/mouvements.html?webid=0a{index}" target="_self">
<span><span class="_c1 ei_sdsf_title _c1">{title}</span> <span class="_c1 nowrap _c1">M JOHN DOE</span> <span>-</span>
<span class="_c1 nowrap doux _c1">{number}</span></span></a></td>
<td class="d nowrap "></td><td class="d nowrap ei_sdsf_solde"><span class="ei_sdsf_montant pos">{amount}</span></td>
</tr>"#
    )
}

fn cic_accounts_table(category: &str, rows: &str) -> String {
    format!(
        r#"
<table id="I0:ac.T" class="_c1 ei_comptescontrats _c1 liste ei_cellspacing">
<caption class="invisible"><span class="invisible">Liste des comptes li&#233;s &#224; la cat&#233;gorie : {category}</span></caption>
<tbody>{rows}</tbody></table>"#
    )
}

fn cic_accounts_page() -> String {
    let checking = cic_accounts_table(
        "Comptes courants",
        &cic_account_row(
            0,
            "COMPTE COURANT",
            "10000 000123456 01",
            "+1&nbsp;234,56 EUR",
        ),
    );
    let savings = cic_accounts_table(
        "Livrets et comptes d&#39;épargne",
        &format!(
            "{}{}{}",
            cic_account_row(1, "LIVRET A", "10000 000123456 02", "+5&nbsp;000,00 EUR"),
            cic_account_row(
                2,
                "LIVRET DE DEVELOPPEMENT DURABLE SOLIDAIRE",
                "10000 000123456 03",
                "+800,00 EUR"
            ),
            cic_account_row(
                3,
                "PLAN EPARGNE LOGEMENT",
                "10000 000123456 04",
                "+3&nbsp;100,50 EUR"
            ),
        ),
    );
    let other = r#"<table class="_c1 ei_comptescontrats _c1 liste">
<caption class="invisible"><span class="invisible">Liste des comptes li&#233;s &#224; la cat&#233;gorie : Autres contrats li&#233;s</span></caption>
<tbody><tr><td><a href="/lien">XXXX1234 Épargne Retraite</a></td><td></td></tr></tbody></table>"#;
    format!(
        r#"<html><body>{CIC_LOGOUT}<form id="I0:P:F" method="post">{checking}{savings}{other}</form></body></html>"#
    )
}

const CIC_MOBILE_MFA: &str = r#"<html><body>
<form id="C:P:F" action="/fr/banque/validation.aspx?_tabi=C" method="post">
  <input name="$CPT" type="hidden" value="opaque-page-state" />
  <input type="submit" name="_FID_DoValidate" value="Continuer" />
</form>
<script>
  $dv.O('C:P:polling', 'OtpPolling', {transactionId: '0123456789abcdef', getTransactionState: true});
</script></body></html>"#;

const CIC_SMS_MFA: &str = r#"<html><body>
<form id="C:P:F" action="/fr/banque/validation.aspx?_tabi=C" method="post">
  <input type="hidden" name="otp_hidden" value="opaque-otp-state" />
  <input type="text" name="otp_password" maxlength="6" />
  <input type="submit" name="_FID_CheckOrDeliverBackup" value="Valider" />
  <input name="$CPT" type="hidden" value="opaque-page-state" />
</form></body></html>"#;

const CIC_AUTHORITY_PAGE: &str = r#"<html><body>
<form id="C:P:F" action="/fr/banque/migr_gestion_pouvoirs.html?_tabi=C" method="post">
  <input name="$CPT" type="hidden" value="opaque-page-state" />
  <input type="submit" name="_FID_DoStopPaciAndRemind" value="Plus tard" />
</form></body></html>"#;

#[test]
fn cic_accounts_parser_matches_python_security_and_edge_cases() {
    // Amounts
    assert_eq!(
        parser::parse_amount("+1&nbsp;234,56 EUR").unwrap(),
        d("1234.56")
    );
    assert_eq!(parser::parse_amount("-42,10 EUR").unwrap(), d("-42.10"));
    assert_eq!(parser::parse_amount("+0,00 €").unwrap(), d("0.00"));
    for bad in ["+12,00 USD", "", "N/A"] {
        assert!(parser::parse_amount(bad).is_err(), "{bad}");
    }

    // Linear-time scanning on long digit runs (no quadratic backtracking)
    let long_run = format!("<td>{}</td>", "1 ".repeat(20_000));
    let started = Instant::now();
    assert!(!parser::has_balance(&long_run));
    assert!(parser::has_balance(&format!(
        "{long_run}<td>12,34 EUR</td>"
    )));
    assert!(started.elapsed() < Duration::from_secs(1));

    // Account types & diacritic folding
    assert_eq!(
        parser::account_type(Category::Savings, "LIVRET A SUP"),
        "LIVRET_A"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "LIVRET BLEU"),
        "LIVRET_A"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "Plan d\u{2019}épargne logement"),
        "PEL"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "COMPTE ÉPARGNE LOGEMENT"),
        "CEL"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "LIVRET D'ÉPARGNE POPULAIRE"),
        "LEP"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "LIVRET JEUNE"),
        "LIVRET_JEUNE"
    );
    assert_eq!(
        parser::account_type(Category::Savings, "LIVRET PREMIERE EPARGNE"),
        "SAVINGS"
    );
    assert_eq!(
        parser::account_type(Category::Checking, "COMPTE COURANT"),
        "CHECKING"
    );

    // Standard full page
    let page = cic_accounts_page();
    let parser::AccountsListing {
        accounts,
        skipped_categories,
        categories_read,
    } = parser::parse_accounts_listing(&page).unwrap();
    assert_eq!(accounts.len(), 4);
    assert_eq!(accounts[0].id, "1000000012345601");
    assert_eq!(accounts[0].name, "Compte Courant");
    assert_eq!(accounts[0].account_type, "CHECKING");
    assert_eq!(accounts[0].balance_eur, d("1234.56"));
    assert_eq!(accounts[1].account_type, "LIVRET_A");
    assert_eq!(accounts[2].account_type, "LDDS");
    assert_eq!(accounts[3].account_type, "PEL");
    assert_eq!(skipped_categories, vec!["autres contrats liés"]);
    assert_eq!(categories_read, [Category::Checking, Category::Savings]);

    // Typographic apostrophe in category caption
    let typo = page.replace("d&#39;épargne", "d’épargne");
    assert_eq!(
        parser::parse_accounts_listing(&typo)
            .unwrap()
            .accounts
            .len(),
        4
    );

    // Incidental prose, ambiguous words, percentage offers, scripts/styles/comments keep all accounts
    for extra in [
        "<p>Total : 10 135,06 EUR</p>",
        r#"<table class="layout"><tr><td>Depuis 2026 ils proposent. SOS 24h/24. Top 10</td></tr></table>"#,
        r#"<table class="layout"><tr><td>TOP 10 des offres</td></tr></table>"#,
        r#"<table class="layout"><tr><td>ALL 3 offres</td></tr></table>"#,
        r#"<table class="layout"><tr><td>SOS 112</td></tr></table>"#,
        r#"<table class="ei_comptescontrats"><tr><td><span class="ei_sdsf_title">Contrat 2024 USD</span></td><td class="ei_sdsf_solde"></td></tr></table>"#,
        r#"<table class="ei_comptescontrats"><tr><td><span class="ei_sdsf_title">Nos offres</span><span>À partir de 2,99 % TAEG</span></td><td class="ei_sdsf_solde"></td></tr></table>"#,
        r#"<table><tr><td><script>s.replace(/x/, "$1");</script></td></tr></table>"#,
        r#"<!-- <script> --><div title="<style>">Aide</div><script>ignored</script>"#,
        r#"<!help><!-- > <script> --><!--->"#,
    ] {
        let with_extra = page.replace("</body>", &format!("{extra}</body>"));
        assert_eq!(
            parser::parse_accounts_listing(&with_extra)
                .unwrap()
                .accounts
                .len(),
            4,
            "should succeed for: {extra}"
        );
    }

    // Truncated page, unterminated comment, content after </html>, unknown balances fail closed
    assert!(parser::parse_accounts_listing(&page[..page.find("</html>").unwrap()]).is_err());
    assert!(parser::parse_accounts_listing(&format!("{page}<p>trailing</p>")).is_err());
    assert!(parser::parse_accounts_listing(&page.replace("<body>", "<body><!-- help")).is_err());

    for bad_row in [
        r#"<td>EUR 0</td>"#,
        r#"<td>eur 12</td>"#,
        r#"<td>USD 500</td>"#,
        r#"<td>1 234,56</td><td>3,50 %</td>"#,
        r#"<td>3,50 %</td><td>1 234,56</td>"#,
        r#"<td>1 EURO</td>"#,
        r#"<td>1 234,56 euros</td>"#,
        r#"<td>TOP 10,50</td>"#,
        r#"<td>10 TOP</td>"#,
        r#"<td><span class="ei_sdsf_title">X<td>1 234 EUR</td>"#,
        r#"<td><span class="ei_sdsf_title">LIVRET X <span>1 234 EUR</span></span></td>"#,
        r#"<td><span class="ei_sdsf_title">LIVRET X</span><span class=doux>0001 12345678</span></td>"#,
    ] {
        let tbl = cic_accounts_table("Nouveaux comptes", &format!("<tr>{bad_row}</tr>"));
        let p = page.replace("</body>", &format!("{tbl}</body>"));
        let err = parser::parse_accounts_listing(&p).unwrap_err();
        assert_eq!(
            err,
            AccountsFormatError::UnknownCategory("nouveaux comptes".into()),
            "must fail for: {bad_row}"
        );
    }

    // Error omits private product text and truncates category name to 60 chars
    let private_title = "Assurance 12 500,00 EUR M EXAMPLE";
    let long_cat = "C".repeat(100);
    let tbl = cic_accounts_table(
        &long_cat,
        &format!(r#"<tr><td><span class="ei_sdsf_title">{private_title}</span></td></tr>"#),
    );
    let err =
        parser::parse_accounts_listing(&format!("<html><body>{tbl}</body></html>")).unwrap_err();
    let message = err.to_string();
    assert!(!message.contains("EXAMPLE"));
    assert!(!message.contains("12 500"));
    assert!(message.contains(&"c".repeat(60)));
    assert!(!message.contains(&"c".repeat(61)));
}

#[test]
fn cic_requires_consistent_thousands_groups_before_importing_any_balance() {
    for (raw, expected) in [
        ("+1.234,56 EUR", "1234.56"),
        ("- 1.234.567,89 €", "-1234567.89"),
        ("1&nbsp;234&#8239;567,8 EUR", "1234567.8"),
        ("1234567 EUR", "1234567"),
    ] {
        assert_eq!(parser::parse_amount(raw).unwrap(), d(expected), "{raw}");
    }
    let page = cic_accounts_page();
    for invalid in [
        "12.34 EUR",
        "0.05 €",
        "1..000 EUR",
        "1 2 EUR",
        "1 23 456 EUR",
        "1234.000,00 EUR",
        "1.234 567,89 EUR",
        "1,234 EUR",
    ] {
        // A bad amount in the last row must also reject the earlier, valid accounts.
        let broken = page.replace("+3&nbsp;100,50 EUR", invalid);
        assert_eq!(
            parser::parse_accounts_listing(&broken),
            Err(AccountsFormatError::UnreadableBalance),
            "{invalid}",
        );
    }
}

#[test]
fn cic_named_spaces_and_apostrophes_preserve_the_account_listing() {
    let page = cic_accounts_page();
    let expected = parser::parse_accounts_listing(&page).unwrap();
    for space in ["&numsp;", "&NonBreakingSpace;", "&hairsp;"] {
        let variant = page.replace("&nbsp;", space);
        assert_ne!(variant, page);
        assert_eq!(
            parser::parse_accounts_listing(&variant).unwrap(),
            expected,
            "{space}"
        );
    }
    let variant = page.replace("&#39;", "&rsquor;");
    assert_ne!(variant, page);
    assert_eq!(parser::parse_accounts_listing(&variant).unwrap(), expected);
}

#[test]
fn cic_only_reports_savings_as_read_after_parsing_a_complete_table() {
    let checking = cic_accounts_table(
        "Comptes courants",
        &cic_account_row(0, "COMPTE COURANT", "10000 000123456 01", "+1,00 EUR"),
    );
    let savings = "Livrets et comptes d&#39;épargne";
    let listing = |extra: &str| {
        parser::parse_accounts_listing(&format!("<html><body>{checking}{extra}</body></html>"))
    };

    // Only an empty table is evidence that the last savings account was closed.
    assert_eq!(listing("").unwrap().categories_read, [Category::Checking]);
    let empty = cic_accounts_table(savings, "");
    assert_eq!(
        parser::categories_read(&format!("{checking}{empty}")),
        [Category::Checking, Category::Savings]
    );
    assert_eq!(
        listing(&empty).unwrap().categories_read,
        [Category::Checking, Category::Savings]
    );

    let row = cic_account_row(1, "LIVRET A", "10000 000123456 02", "+5,00 EUR");
    let table = cic_accounts_table(savings, &row);
    for (broken, expected) in [
        (
            empty.replace("</table>", ""),
            AccountsFormatError::UnterminatedTable,
        ),
        (
            table.replace("ei_comptescontrats", "ei_savingscontracts"),
            AccountsFormatError::OutsideTables,
        ),
        (
            table.replace("ei_sdsf_montant", "unknown"),
            AccountsFormatError::MalformedRow,
        ),
        (
            cic_accounts_table(savings, &format!("{row}{row}")),
            AccountsFormatError::DuplicateNumber,
        ),
    ] {
        assert_eq!(listing(&broken).unwrap_err(), expected);
    }
}

fn cic_other_products() -> String {
    let contract = |label, title, amount| {
        cic_accounts_table(
            label,
            &format!(
                r#"<tr><td><span class="ei_sdsf_title">{title}</span></td>
<td class="ei_sdsf_solde"><span class="ei_sdsf_montant">{amount}</span></td></tr>"#
            ),
        )
    };
    contract("Cr&#233;dits", "PRÊT", "-800,00 EUR")
        + &contract("Épargne&nbsp;financi&egrave;re", "TITRES", "+250,00 EUR")
}

#[test]
fn cic_loans_and_investments_are_neither_accounts_nor_evidence_of_a_savings_table() {
    let extra = cic_other_products();
    let page = format!("<html>{extra}</html>");
    let listing = parser::parse_accounts_listing(&page).unwrap();
    assert!(listing.accounts.is_empty());
    assert!(listing.categories_read.is_empty());
    assert_eq!(
        listing.skipped_categories,
        ["crédits", "épargne financière"]
    );
    assert!(parser::categories_read(&page).is_empty());

    // A changed caption or a lost table boundary must not hide an account.
    for broken in [
        extra.replace("financi&egrave;re", "disponible"),
        extra.replace("Cr&#233;dits", "Crédits et comptes"),
        extra.replacen("</table>", "", 1),
        extra.replacen("</tr>", "", 1),
    ] {
        let page = cic_accounts_page().replace("</form>", &format!("{broken}</form>"));
        assert!(parser::parse_accounts_listing(&page).is_err());
    }
}

#[test]
fn cic_a_missing_boundary_cannot_turn_a_loan_into_savings_or_hide_a_livret() {
    let loan = cic_accounts_table(
        "Crédits",
        &cic_account_row(8, "PRÊT", "10000 000123456 08", "-800,00 EUR"),
    );
    let savings = cic_accounts_table(
        "Livrets et comptes d'épargne",
        &cic_account_row(1, "LIVRET A", "10000 000123456 02", "+500,00 EUR"),
    );
    for (first, second) in [(&loan, &savings), (&savings, &loan)] {
        let open = first.replace("</table>", "");
        let page = format!("<html>{open}{second}</html>");
        assert!(parser::categories_read(&page).is_empty());
        assert_eq!(
            parser::parse_accounts_listing(&page).unwrap_err(),
            AccountsFormatError::AmbiguousTable
        );
    }
}

#[test]
fn cic_a_caption_must_be_unique_and_precede_account_rows() {
    let table = cic_accounts_table("Crédits", "<tr><td>12 EUR</td></tr>");
    for extra in ["<CAPTION>Épargne", "<table>", "<caption>Autre</caption>"] {
        let page = format!("<html>{}</html>", table.replace("</tbody>", extra));
        assert_eq!(
            parser::parse_accounts_listing(&page).unwrap_err(),
            AccountsFormatError::AmbiguousTable
        );
    }
    let quoted = table.replace("<td>", r#"<td title="<table> <caption>">"#);
    assert!(parser::parse_accounts_listing(&format!("<html>{quoted}</html>")).is_ok());
    let fake = r#"<html><table class="ei_comptescontrats">
<tr><td title="<caption>Catégorie : Crédits</caption>">12 EUR</td></tr></table></html>"#;
    assert!(matches!(
        parser::parse_accounts_listing(fake),
        Err(AccountsFormatError::UnknownCategory(_))
    ));
}

struct CicFakeBank {
    second_factor: &'static str,
    authority_notice: AtomicUsize,
    poll_calls: AtomicUsize,
    poll_status: AtomicUsize,
    cancelled: AtomicUsize,
}

impl Respond for CicFakeBank {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let p = request.url.path();
        let m = request.method.as_str();
        let cookies = request
            .headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let logged = cookies.contains("IdSes=live");
        let body = String::from_utf8_lossy(&request.body);

        if p == cic::LOGIN_PATH && m == "GET" {
            return ResponseTemplate::new(200).set_body_string(CIC_LOGIN_PAGE);
        }
        if p == cic::LOGIN_PATH && m == "POST" {
            if !body.contains("_cm_pwd=secret") {
                return ResponseTemplate::new(200).set_body_string(
                    CIC_LOGIN_PAGE.replace(
                        "<body>",
                        r#"<body><div class="blocmsg err"><p>Votre identifiant ou mot de passe est incorrect.</p></div>"#,
                    ),
                );
            }
            let trusted = cookies.contains("auth_client_state=trusted-device")
                && cookies.contains("device_guid=dev1");
            if !self.second_factor.is_empty() && !trusted {
                return ResponseTemplate::new(302)
                    .insert_header("location", "/fr/banque/validation.aspx")
                    .insert_header("set-cookie", "IdSes=pending; Path=/");
            }
            let target = if self.authority_notice.load(Ordering::SeqCst) > 0 {
                "/fr/banque/migr_gestion_pouvoirs.html"
            } else {
                "/fr/banque/pageaccueil.html"
            };
            return ResponseTemplate::new(302)
                .insert_header("location", target)
                .insert_header("set-cookie", "IdSes=live; Path=/");
        }
        if p == "/fr/banque/validation.aspx" && m == "GET" {
            let html = if self.second_factor == "sms" {
                CIC_SMS_MFA
            } else {
                CIC_MOBILE_MFA
            };
            return ResponseTemplate::new(200).set_body_string(html);
        }
        if p == cic::DEFAULT_STATE_PATH {
            let override_status = self.poll_status.load(Ordering::SeqCst);
            if override_status > 0 {
                return ResponseTemplate::new(override_status as u16)
                    .set_body_string("Polling failed");
            }
            let idx = self.poll_calls.fetch_add(1, Ordering::SeqCst);
            let st = if idx == 0 { "PENDING" } else { "VALIDATED" };
            return ResponseTemplate::new(200).set_body_string(format!(
                r#"<?xml version="1.0" encoding="utf-8"?><root><transactionState>{st}</transactionState></root>"#
            ));
        }
        if p == cic::DEFAULT_CANCEL_PATH {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
            return ResponseTemplate::new(200);
        }
        if p == "/fr/banque/validation.aspx" && m == "POST" {
            if self.second_factor == "sms"
                && (!body.contains("otp_password=123456")
                    || !body.contains("_FID_CheckOrDeliverBackup"))
            {
                return ResponseTemplate::new(200).set_body_string(CIC_SMS_MFA);
            }
            let target = if self.authority_notice.load(Ordering::SeqCst) > 0 {
                "/fr/banque/migr_gestion_pouvoirs.html"
            } else {
                "/fr/banque/pageaccueil.html"
            };
            return ResponseTemplate::new(302)
                .insert_header("location", target)
                .append_header("set-cookie", "IdSes=live; Path=/")
                .append_header("set-cookie", "auth_client_state=trusted-device; Path=/")
                .append_header("set-cookie", "device_guid=dev1; Path=/");
        }
        if !logged {
            return ResponseTemplate::new(302).insert_header("location", cic::LOGIN_PATH);
        }
        if p == "/fr/banque/migr_gestion_pouvoirs.html" && m == "GET" {
            return ResponseTemplate::new(200).set_body_string(CIC_AUTHORITY_PAGE);
        }
        if p == "/fr/banque/migr_gestion_pouvoirs.html" && m == "POST" {
            assert!(body.contains("_FID_DoStopPaciAndRemind"));
            self.authority_notice.store(0, Ordering::SeqCst);
            return ResponseTemplate::new(302)
                .insert_header("location", "/fr/banque/pageaccueil.html");
        }
        if p == "/fr/banque/pageaccueil.html" || p == cic::ACCOUNTS_PATH {
            return ResponseTemplate::new(200).set_body_string(cic_accounts_page());
        }
        ResponseTemplate::new(404)
    }
}

struct CicResponder(Arc<CicFakeBank>);
impl Respond for CicResponder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.0.respond(request)
    }
}

#[tokio::test]
async fn cic_diagnostics_never_log_skipped_or_rejected_bank_captions() {
    #[derive(Clone, Default)]
    struct Logs(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Logs {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let bank = MockServer::start().await;
    let sidecar = NativeCic::with_site(cic::default_site(bank.uri().parse().unwrap()));
    let session = json!({"cookies":[{"name":"IdSes","value":"live","domain":"127.0.0.1"}]});
    let body = json!({"sessionState":session.to_string()});
    let logs = Logs::default();
    let writer = logs.clone();
    let _serial = crate::LOG_CAPTURE.lock().await;
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    for (caption, row) in [
        ("private-skipped", "<tr><td>Offre</td></tr>"),
        ("private-rejected", "<tr><td>1,00 EUR</td></tr>"),
    ] {
        bank.reset().await;
        let table = cic_accounts_table(caption, row);
        let page = cic_accounts_page().replace("</body>", &format!("{table}</body>"));
        Mock::given(method("GET"))
            .and(path(cic::ACCOUNTS_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_string(page))
            .mount(&bank)
            .await;
        let result = sidecar
            .call(Method::POST, "/accounts/listing", body.clone())
            .await;
        if caption == "private-skipped" {
            assert_eq!(result.unwrap()["accounts"].as_array().unwrap().len(), 4);
        } else {
            assert_eq!(result.unwrap_err().detail, "UPSTREAM_FORMAT_CHANGED");
        }
    }
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("skipped") && text.contains("UPSTREAM_FORMAT_CHANGED"));
    assert!(!text.contains("private-skipped"));
    assert!(!text.contains("private-rejected"));
}

#[tokio::test]
async fn cic_mobile_confirmation_authority_notice_poll_errors_and_remembered_device() {
    let bank = MockServer::start().await;
    let fake = Arc::new(CicFakeBank {
        second_factor: "mobile",
        authority_notice: AtomicUsize::new(1),
        poll_calls: AtomicUsize::new(0),
        poll_status: AtomicUsize::new(0),
        cancelled: AtomicUsize::new(0),
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CicResponder(fake.clone()))
        .mount(&bank)
        .await;

    let mut site = cic::default_site(bank.uri().parse().unwrap());
    site.app_validation_poll = Duration::ZERO;
    let cic_sidecar = NativeCic::with_site(site);

    // Complete mobile confirmation + postpone authority notice
    let init = cic_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap();
    let pid = init["processId"].as_str().unwrap().to_owned();
    let done = cic_sidecar
        .call(Method::POST, "/complete", json!({"processId": pid}))
        .await
        .unwrap();
    let session = done["sessionState"].as_str().unwrap().to_owned();
    assert_eq!(fake.authority_notice.load(Ordering::SeqCst), 0);

    // /accounts/listing returns accounts + categoriesRead
    let listing = cic_sidecar
        .call(
            Method::POST,
            "/accounts/listing",
            json!({"sessionState": session}),
        )
        .await
        .unwrap();
    assert_eq!(listing["accounts"].as_array().unwrap().len(), 4);
    assert_eq!(listing["categoriesRead"], json!(["CHECKING", "SAVINGS"]));

    // Remembered device (replaying ALL cookies) spares MFA
    let relogin = cic_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "sessionState": session}),
        )
        .await
        .unwrap();
    assert_eq!(relogin["mfaRequired"], false);

    // Polling 403 -> 410 AUTH_ATTEMPT_EXPIRED + cancels; polling 404 -> 502 UPSTREAM_FORMAT_CHANGED + cancels
    for (http_status, expected_status, expected_detail) in [
        (403usize, StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED"),
        (404usize, StatusCode::BAD_GATEWAY, "UPSTREAM_FORMAT_CHANGED"),
        (503usize, StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE"),
    ] {
        fake.poll_status.store(http_status, Ordering::SeqCst);
        fake.cancelled.store(0, Ordering::SeqCst);
        let started = cic_sidecar
            .call(
                Method::POST,
                "/initiate",
                json!({"login": "12345678", "password": "secret"}),
            )
            .await
            .unwrap();
        let err = cic_sidecar
            .call(
                Method::POST,
                "/complete",
                json!({"processId": started["processId"].as_str().unwrap()}),
            )
            .await
            .unwrap_err();
        assert_eq!(
            (err.status, err.detail.as_str()),
            (expected_status, expected_detail)
        );
        assert_eq!(fake.cancelled.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn cic_runs_natively_by_default_through_test_app() {
    let bank = cic_bank("sms").await;

    let app = TestApp::builder()
        .with_admin()
        .env("CIC_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, member_id) = admin_client(&app).await;

    let init = client
        .post("/api/cic/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    let pid = init.json()["processId"].as_str().unwrap().to_owned();

    let comp = client
        .post("/api/cic/auth/complete")
        .json(&json!({"processId": pid, "code": "123456"}))
        .send()
        .await;
    assert_eq!(comp.status, 200, "{}", comp.text());
    settle(&app).await;

    let status = client.get("/api/cic/status").send().await.json();
    assert_eq!(status["isActive"], true);
    assert_eq!(status["syncStatus"], "SUCCESS");
    assert_eq!(status["canReconnect"], true);

    let rows: Vec<(String, String, Decimal)> = picsou::db::query_as(
        "SELECT external_account_id, type::text, current_balance FROM account \
         WHERE member_id = $1 AND provider = 'CIC' ORDER BY external_account_id",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "cic_cic_1000000012345601".into(),
                "CHECKING".into(),
                d("1234.56")
            ),
            (
                "cic_cic_1000000012345602".into(),
                "LIVRET_A".into(),
                d("5000.00")
            ),
            (
                "cic_cic_1000000012345603".into(),
                "LDDS".into(),
                d("800.00")
            ),
            (
                "cic_cic_1000000012345604".into(),
                "PEL".into(),
                d("3100.50")
            ),
        ]
    );
}

/// An empty second factor lets the login land in the customer space at once.
async fn cic_bank(second_factor: &'static str) -> MockServer {
    let bank = MockServer::start().await;
    let fake = Arc::new(CicFakeBank {
        second_factor,
        authority_notice: AtomicUsize::new(0),
        poll_calls: AtomicUsize::new(0),
        poll_status: AtomicUsize::new(0),
        cancelled: AtomicUsize::new(0),
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CicResponder(fake))
        .mount(&bank)
        .await;
    bank
}

async fn requests_to(bank: &MockServer) -> usize {
    bank.received_requests().await.expect("recorded").len()
}

#[tokio::test]
async fn cic_renews_a_python_session_on_its_original_site_and_reuses_it_the_next_day() {
    use picsou::connectors::sidecar::session::{self, NewSession};

    for bank in [cic::BANK_CIC, cic::BANK_CREDIT_MUTUEL] {
        let cic_site = cic_bank("sms").await;
        let cm_site = cic_bank("sms").await;
        let app = TestApp::builder()
            .with_admin()
            .env("CIC_BASE_URL", cic_site.uri())
            .env("CREDIT_MUTUEL_BASE_URL", cm_site.uri())
            .spawn()
            .await;
        let (client, member_id) = admin_client(&app).await;
        let mut credentials = json!({"login": "12345678", "password": "secret"});
        let (site, other) = if bank == cic::BANK_CREDIT_MUTUEL {
            credentials["bank"] = bank.into();
            (&cm_site, &cic_site)
        } else {
            (&cic_site, &cm_site)
        };
        // Same cookie fields as the old Python connector. Only the device is still valid.
        let previous = json!({"cookies": [
            {"name":"IdSes","value":"expired","domain":"127.0.0.1","path":"/"},
            {"name":"auth_client_state","value":"trusted-device","domain":"127.0.0.1","path":"/"},
            {"name":"device_guid","value":"dev1","domain":"127.0.0.1","path":"/"}
        ]});
        let now = app.state.clock.now();
        let stored = NewSession {
            bank: SidecarBank::Cic,
            member_id,
            session_state: app.state.crypto.encrypt(&previous.to_string()).unwrap(),
            encrypted_credentials: Some(
                app.state.crypto.encrypt(&credentials.to_string()).unwrap(),
            ),
            unsupported_contracts: None,
            region: None,
            validated_at: now,
        };
        session::insert(&app.state.db, &stored, now).await.unwrap();

        assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
        settle(&app).await;
        let status = client.get("/api/cic/status").send().await.json();
        assert_eq!(status["syncStatus"], "SUCCESS", "{bank}");

        app.clock.advance(Duration::from_secs(24 * 60 * 60));
        let result = picsou::connectors::cic::resync_reporting(&app.state, member_id).await;
        assert_eq!(result.status, picsou::ledger::sidecar::SyncStatus::Queued);
        settle(&app).await;
        let saved = session::find(&app.state.db, SidecarBank::Cic, member_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.last_successful_sync_at, Some(app.state.clock.now()));

        let requests = site.received_requests().await.unwrap();
        let count = |path| requests.iter().filter(|r| r.url.path() == path).count();
        assert_eq!(count(cic::LOGIN_PATH), 2); // One GET and one POST.
        assert_eq!(count(cic::ACCOUNTS_PATH), 3); // Expired, renewed, then reused.
        assert_eq!(requests_to(other).await, 0);
    }
}

#[tokio::test]
async fn cic_accepts_the_python_limit_of_100_characters_per_login_field() {
    let bank = cic_bank("").await;
    let sidecar =
        NativeCic::with_base_urls(bank.uri().parse().unwrap(), bank.uri().parse().unwrap());
    let credentials = json!({
        "bank": cic::BANK_CREDIT_MUTUEL,
        "login": "é".repeat(100),
        "password": format!("secret{}", "é".repeat(94)),
    });

    for field in ["login", "password"] {
        let mut too_long = credentials.clone();
        too_long[field] = "é".repeat(101).into();
        let error = sidecar
            .call(Method::POST, "/initiate", too_long)
            .await
            .unwrap_err();
        assert_eq!(error.detail, "INVALID_DATA", "{field}");
    }
    assert_eq!(requests_to(&bank).await, 0);

    let init = sidecar
        .call(Method::POST, "/initiate", credentials)
        .await
        .unwrap();
    assert!(init["sessionState"].is_string());
}

#[tokio::test]
async fn a_credit_mutuel_login_and_its_accounts_only_reach_the_credit_mutuel_host() {
    let cic_site = cic_bank("").await;
    let credit_mutuel = cic_bank("").await;
    let sidecar = NativeCic::with_base_urls(
        cic_site.uri().parse().unwrap(),
        credit_mutuel.uri().parse().unwrap(),
    );

    let init = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "bank": cic::BANK_CREDIT_MUTUEL}),
        )
        .await
        .unwrap();
    let listing = sidecar
        .call(
            Method::POST,
            "/accounts/listing",
            json!({"sessionState": init["sessionState"], "bank": cic::BANK_CREDIT_MUTUEL}),
        )
        .await
        .unwrap();

    assert_eq!(listing["accounts"].as_array().unwrap().len(), 4);
    assert_eq!(listing["accounts"][0]["externalId"], "cic_1000000012345601");
    assert!(requests_to(&credit_mutuel).await > 0);
    assert_eq!(requests_to(&cic_site).await, 0);
}

#[tokio::test]
async fn an_unknown_bank_is_refused_before_any_request_to_a_site() {
    let cic_site = cic_bank("").await;
    let credit_mutuel = cic_bank("").await;
    let sidecar = NativeCic::with_base_urls(
        cic_site.uri().parse().unwrap(),
        credit_mutuel.uri().parse().unwrap(),
    );

    for bank in ["credit_mutuel", "BECM", ""] {
        let err = sidecar
            .call(
                Method::POST,
                "/initiate",
                json!({"login": "12345678", "password": "secret", "bank": bank}),
            )
            .await
            .unwrap_err();
        assert_eq!(
            (err.status, err.detail.as_str()),
            (StatusCode::BAD_REQUEST, "INVALID_DATA"),
            "{bank}"
        );
    }
    assert_eq!(requests_to(&cic_site).await, 0);
    assert_eq!(requests_to(&credit_mutuel).await, 0);
}

#[tokio::test]
async fn a_second_factor_started_at_one_site_cannot_be_completed_at_the_other() {
    let bank = cic_bank("sms").await;
    let sidecar =
        NativeCic::with_base_urls(bank.uri().parse().unwrap(), bank.uri().parse().unwrap());

    let init = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret", "bank": cic::BANK_CREDIT_MUTUEL}),
        )
        .await
        .unwrap();
    let pid = init["processId"].as_str().unwrap().to_owned();

    let err = sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "123456"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (err.status, err.detail.as_str()),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED")
    );
    let done = sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "123456", "bank": cic::BANK_CREDIT_MUTUEL}),
        )
        .await
        .unwrap();
    assert!(done["sessionState"].is_string());
}

#[tokio::test]
async fn credit_mutuel_imports_a_current_account_beside_loans_without_closing_missing_savings() {
    let bank = cic_bank("").await;
    let app = TestApp::builder()
        .with_admin()
        .env("CREDIT_MUTUEL_BASE_URL", bank.uri())
        .spawn()
        .await;
    let (client, member_id) = admin_client(&app).await;
    let init = client
        .post("/api/cic/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret", "bank": "CREDIT_MUTUEL"}))
        .send()
        .await;
    assert_eq!(init.status, 200);
    settle(&app).await;
    let balances = || async {
        picsou::db::query_as::<(i64, Decimal)>(
            "SELECT id, current_balance FROM account WHERE member_id = $1 ORDER BY external_account_id",
        )
        .bind(member_id)
        .fetch_all(&app.state.db)
        .await
        .unwrap()
    };
    let mut expected = balances().await;
    assert_eq!(expected.len(), 4);
    let checking = cic_accounts_table(
        "Comptes courants",
        &cic_account_row(0, "COMPTE COURANT", "10000 000123456 01", "+99,00 EUR"),
    );
    let extra = cic_other_products();
    bank.reset().await;
    Mock::given(method("GET"))
        .and(path(cic::ACCOUNTS_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "<html><body>{CIC_LOGOUT}{checking}{extra}</body></html>"
        )))
        .mount(&bank)
        .await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    let status = client.get("/api/cic/status").send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS");
    expected[0].1 = d("99");
    assert_eq!(balances().await, expected);
}

#[tokio::test]
async fn credit_mutuel_runs_natively_by_default_through_test_app() {
    let cic_site = cic_bank("").await;
    let credit_mutuel = cic_bank("").await;
    let app = TestApp::builder()
        .with_admin()
        .env("CIC_BASE_URL", cic_site.uri())
        .env("CREDIT_MUTUEL_BASE_URL", credit_mutuel.uri())
        .spawn()
        .await;
    let (client, member_id) = admin_client(&app).await;

    let init = client
        .post("/api/cic/auth/initiate")
        .json(&json!({"login": "12345678", "password": "secret", "bank": "CREDIT_MUTUEL"}))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    assert_eq!(init.json()["mfaRequired"], false);
    settle(&app).await;

    let status = client.get("/api/cic/status").send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS");
    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_account_id, provider FROM account WHERE member_id = $1 \
         ORDER BY external_account_id",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|(_, provider)| provider == "Crédit Mutuel"));
    assert_eq!(requests_to(&cic_site).await, 0);
}

// ---------------------------------------------------------------------------------------------
// Robustness: a mangled page is an error or an empty answer, never a panic. A bank changes its
// markup without notice, and a panic in a parser would abort the request instead of reporting
// UPSTREAM_FORMAT_CHANGED. Synthetic pages only.
// ---------------------------------------------------------------------------------------------

/// The page cut short at every character, cut from the start at every character, with one
/// character removed, and with a multi-byte character pushed in, at a stride that keeps the run
/// short. Byte offsets that split a UTF-8 sequence are exactly what a hand-written scanner trips on.
pub(crate) fn mangled(page: &str) -> Vec<String> {
    let boundaries: Vec<usize> = page.char_indices().map(|(i, _)| i).collect();
    let stride = (boundaries.len() / 1500).max(1);
    let mut out = Vec::new();
    for &at in boundaries.iter().step_by(stride) {
        out.push(page[..at].to_owned());
        out.push(page[at..].to_owned());
        let next = page[at..].chars().next().map_or(at, |c| at + c.len_utf8());
        out.push(format!("{}{}", &page[..at], &page[next..]));
        for inserted in ["é", "€", "𝄞", "<", ">", "\"", "&"] {
            out.push(format!("{}{inserted}{}", &page[..at], &page[at..]));
        }
    }
    out.push(String::new());
    out.push(page.to_owned());
    out
}

/// Runs `parse` over every mangled page on a worker thread. A panic fails the test with the
/// page that caused it; so does a parse that does not come back, which a scanner that stops
/// advancing would otherwise turn into a hung sync.
pub(crate) fn assert_never_panics(
    parser: &'static str,
    pages: &[String],
    parse: impl Fn(&str) + Send + 'static,
) {
    use std::sync::{Arc, Mutex, mpsc};

    let pages: Vec<String> = pages.iter().flat_map(|seed| mangled(seed)).collect();
    let current = Arc::new(Mutex::new(String::new()));
    let (tick, ticks) = mpsc::channel::<Result<(), String>>();
    let worker_current = Arc::clone(&current);
    std::thread::spawn(move || {
        for page in pages {
            *worker_current.lock().unwrap() = page.clone();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse(&page)));
            if tick.send(outcome.map_err(|_| page)).is_err() {
                return;
            }
        }
    });
    let excerpt = |page: &str| page.chars().take(240).collect::<String>();
    loop {
        match ticks.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => {}
            Ok(Err(page)) => panic!(
                "{parser} panicked on a mangled page of {} bytes: {:?}",
                page.len(),
                excerpt(&page)
            ),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let page = current.lock().unwrap().clone();
                panic!(
                    "{parser} did not return within 10 s on a mangled page of {} bytes: {:?}",
                    page.len(),
                    excerpt(&page)
                );
            }
        }
    }
}

#[test]
fn cic_parsers_never_panic_on_a_mangled_page() {
    let pages = [
        cic_accounts_page(),
        format!("<html>{}</html>", cic_other_products()),
        CIC_LOGIN_PAGE.to_owned(),
        CIC_MOBILE_MFA.to_owned(),
        CIC_SMS_MFA.to_owned(),
        CIC_AUTHORITY_PAGE.to_owned(),
        "<!-- é --><script>var a = '</scr';</script><style>é</style><!DOCTYPE é><td>1 234,56 €</td>"
            .to_owned(),
    ];
    assert_never_panics("cic", &pages, |page| {
        let _ = parser::visible_html(page);
        let _ = parser::has_balance(page);
        let _ = parser::categories_read(page);
        let _ = parser::parse_accounts_listing(page);
        let _ = parser::parse_amount(page);
        let _ = euro_info::parse_forms(page);
        let _ = euro_info::field_names(page);
        let _ = euro_info::find_form_by_name(page, "é");
        let _ = euro_info::link_with(page, &["déconnexion", "é"]);
    });
}

#[test]
fn cmes_parsers_never_panic_on_a_mangled_page() {
    let pages = [
        cmes_default_situation(),
        cmes_dashboard("Mon &#233;pargne salariale ACME INDUSTRIES"),
        cmes_fund_savings("1 234,56", "12,34", "10,0000", "123,456"),
        cmes_fund_summary(0, "QS0000000001"),
        CMES_LOGIN_PAGE.to_owned(),
        CMES_MOBILE_MFA.to_owned(),
        CMES_SMS_MFA.to_owned(),
    ];
    assert_never_panics("cmes", &pages, |page| {
        let _ = cmes::parse_employer(page);
        let _ = cmes::parse_situation(page);
        let _ = cmes::my_savings_tab(page);
        let _ = cmes::parse_fund_identity(page);
        let _ = cmes::parse_my_savings(page);
        let _ = cmes::parse_money(page);
        let _ = cmes::parse_percent(page);
        let _ = cmes::parse_units(page);
        let _ = euro_info::parse_forms(page);
        let _ = euro_info::field_names(page);
    });
}

#[test]
fn sofidy_parser_never_panics_on_a_mangled_page() {
    let row = sofidy_fund_row(
        "SOFIDY PIERRE EUROPE é",
        "10.00000",
        "235.00",
        "2350.00",
        "SPE",
    );
    let pages = [sofidy_page(&row, &sofidy_total_row("10.00000", "2350.00"))];
    assert_never_panics("sofidy", &pages, |page| {
        let _ = sofidy::parse_portfolio(page);
    });
}

#[test]
fn cmes_and_sofidy_parsers_report_errors_instead_of_panicking_on_decimal_overflow() {
    let huge = "50000000000000000000000000000";

    // CMES situation: two funds whose values overflow Decimal on sum.
    let cmes_rows = format!(
        "{}{}",
        cmes_fund_row(0, "FONDS A", huge, "+ 1,00", "pos"),
        cmes_fund_row(1, "FONDS B", huge, "+ 1,00", "pos"),
    );
    let cmes_page = cmes_situation_page(&cmes_plan_table(
        "Plan d&#39;&#233;pargne groupe",
        huge,
        &cmes_rows,
    ));
    let err = cmes::parse_situation(&cmes_page).unwrap_err();
    assert_eq!(err.code, cmes::FORMAT_CHANGED);

    // CMES fund savings: quantity * unit_value overflows Decimal.
    let savings_page =
        cmes_fund_savings("1 000,00", "0,00", "1000000000000000", "1000000000000000");
    let err = cmes::parse_my_savings(&savings_page).unwrap_err();
    assert_eq!(err.code, cmes::FORMAT_CHANGED);

    // CMES money_close: extreme opposite signs must not overflow.
    assert!(!cmes::money_close(Decimal::MAX, -Decimal::MAX));

    // Sofidy: two holdings whose totals overflow Decimal on sum.
    let sofidy_rows = format!(
        "{}{}",
        sofidy_fund_row("SCPI A", "10.00", "100.00", huge, "A"),
        sofidy_fund_row("SCPI B", "10.00", "100.00", huge, "B"),
    );
    let sofidy_html = sofidy_page(&sofidy_rows, &sofidy_total_row("20.00", huge));
    let err = sofidy::parse_portfolio(&sofidy_html).unwrap_err();
    assert_eq!(err.code, "INVALID_DATA");

    // Sofidy: computed - declared overflows Decimal -> PORTFOLIO_INCOMPLETE.
    let max_str = Decimal::MAX.to_string();
    let neg_max_str = (-Decimal::MAX).to_string();
    let sofidy_diff_html = sofidy_page(
        &sofidy_fund_row("SCPI A", "10.00", "100.00", &max_str, "A"),
        &sofidy_total_row("10.00", &neg_max_str),
    );
    let err = sofidy::parse_portfolio(&sofidy_diff_html).unwrap_err();
    assert_eq!(err.code, "PORTFOLIO_INCOMPLETE");
}

#[tokio::test]
async fn sofidy_wrong_otp_does_not_extend_pending_ttl() {
    let bank = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(sofidy::HOME_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "PHPSESSID=sid1; Path=/")
                .set_body_string("<html>accueil</html>"),
        )
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::LOGIN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("2FA|email"))
        .mount(&bank)
        .await;
    Mock::given(method("POST"))
        .and(path(sofidy::VERIFY_2FA_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_string("faux"))
        .mount(&bank)
        .await;

    let clock = Arc::new(picsou::clock::FixedClock::new(picsou::testing::epoch()));
    let sidecar = NativeSofidy::with_base_url_and_clock(bank.uri().parse().unwrap(), clock.clone());
    let init = sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"associateCode": "123456", "password": "secret"}),
        )
        .await
        .expect("initiate ok");
    let pid = init["processId"].as_str().unwrap().to_owned();

    // Wrong OTP 200s later must NOT reset the 300s TTL.
    clock.advance(Duration::from_secs(200));
    let wrong = sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "000000"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (wrong.status, wrong.detail.as_str()),
        (StatusCode::UNAUTHORIZED, "MFA_INVALID")
    );

    // 110s later (310s total > 300s TTL, but < 300s since the wrong OTP), attempt must be expired.
    clock.advance(Duration::from_secs(110));
    let expired = sidecar
        .call(
            Method::POST,
            "/complete",
            json!({"processId": pid, "code": "123456"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (expired.status, expired.detail.as_str()),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED")
    );
}

/// `/positions` on a saver logged in without a second factor, the dashboard answering `status`.
async fn cmes_positions_with_dashboard(
    status: u16,
) -> Result<Value, picsou::native_sidecars::NativeSidecarError> {
    let bank = MockServer::start().await;
    let fake = Arc::new(CmesFakeSite {
        second_factor: "",
        poll_calls: AtomicUsize::new(0),
        poll_states: Vec::new(),
        cancelled: AtomicUsize::new(0),
        dashboard_status: status,
        saver_space: cmes::SAVER_SPACE,
        legacy_space: false,
    });
    Mock::given(wiremock::matchers::any())
        .respond_with(CmesResponder(fake))
        .mount(&bank)
        .await;
    let cmes_sidecar = NativeCmes::with_site(cmes::default_site(bank.uri().parse().unwrap()));
    let init = cmes_sidecar
        .call(
            Method::POST,
            "/initiate",
            json!({"login": "12345678", "password": "secret"}),
        )
        .await
        .unwrap();
    let session = init["sessionState"].as_str().unwrap().to_owned();
    cmes_sidecar
        .call(
            Method::POST,
            "/positions",
            json!({ "sessionState": session }),
        )
        .await
}

#[tokio::test]
async fn cmes_a_dashboard_the_site_does_not_serve_gives_no_employer_but_the_plans() {
    let plans = cmes_positions_with_dashboard(404).await.unwrap();
    let arr = plans.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["employer"], Value::Null);
}

#[tokio::test]
async fn cmes_an_unavailable_dashboard_fails_the_read_rather_than_renaming_the_accounts() {
    for status in [408, 503] {
        let err = cmes_positions_with_dashboard(status).await.unwrap_err();
        assert_eq!(err.detail, "UPSTREAM_UNAVAILABLE", "{status}");
    }
}
