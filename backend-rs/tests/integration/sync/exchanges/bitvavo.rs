//! Bitvavo's signed spot and fixed staking reads, with synthetic balances.

use picsou::ledger::snapshots;

use super::*;

mod charts;
mod credentials;
mod ownership;

const SPOT: &str = "/v2/balance";
const STAKING: &str = "/v2/stakingBalance";
const PRICES: &str = "/v2/ticker/price";
const BVTEST_EUR: &str = r#"[{"market":"BVTEST-EUR","price":"2"}]"#;
const WALLET: &str = r#"[
    {"symbol":"ETH","available":"1.25","inOrder":"0.5"},
    {"symbol":"EUR","available":"0","inOrder":"10"},
    {"symbol":"BTC","available":"0","inOrder":"0"}
]"#;
const FIXED: &str = r#"[{"symbol":"ETH","amount":"0.25"}]"#;

fn credentials() -> Value {
    json!({"type": "BITVAVO", "apiKey": KEY, "apiSecret": SECRET})
}

fn ok(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "application/json")
}

async fn get(client: &Client, url: &str) -> Value {
    let response = client.get(url).send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

async fn replies(server: &MockServer, spot: ResponseTemplate, staking: ResponseTemplate) {
    server.reset().await;
    for (endpoint, reply) in [(SPOT, spot), (STAKING, staking)] {
        Mock::given(method("GET"))
            .and(path(endpoint))
            .respond_with(reply)
            .mount(server)
            .await;
    }
}

async fn public_prices(server: &MockServer, reply: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(PRICES))
        .respond_with(reply)
        .mount(server)
        .await;
}

async fn connected() -> (TestApp, Client, MockServer, Value) {
    let server = MockServer::start().await;
    replies(&server, ok(WALLET), ok(FIXED)).await;
    let app = app_with(&server).await;
    price(&app, "ETH", "100").await;
    let client = app.login_admin().await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    (app, client, server, added.json())
}

#[tokio::test]
async fn bitvavo_signs_both_reads_and_counts_reserved_orders_and_fixed_staking_once() {
    let (app, client, server, account) = connected().await;
    // Independent HMAC-SHA256 vectors for SECRET and "1768471200000GET" + endpoint.
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 4, "probe and first sync");
    let signed = [
        (
            SPOT,
            "c8d9808985f50ab725b15a69e9c8505fd81f53c14dfd60fd42115125639dee89",
        ),
        (
            STAKING,
            "0c76b1ab29016e350b4bda7b371ff7c04f4341810030c56864b1658e13d7efbb",
        ),
    ];
    for (request, (endpoint, expected)) in requests.iter().zip(signed.into_iter().cycle()) {
        assert_eq!(request.method, "GET");
        assert_eq!(request.url.path(), endpoint);
        assert_eq!(request.url.query(), None);
        assert!(request.body.is_empty());
        assert_eq!(request.headers["bitvavo-access-key"], KEY);
        assert_eq!(request.headers["bitvavo-access-signature"], expected);
        assert_eq!(request.headers["bitvavo-access-timestamp"], "1768471200000");
    }
    assert_eq!(account["provider"], "BITVAVO");
    assert_eq!(account["currentBalance"].to_string(), "210.00");
    let id = account["id"].as_i64().unwrap();
    assert_eq!(
        holdings(&app, id).await,
        [("ETH".into(), d("2")), ("EUR".into(), d("10"))]
    );
    let lines = get(&client, &format!("/api/accounts/{id}/positions")).await;
    let lines = lines.as_array().unwrap();
    assert_eq!(lines.len(), 3);
    for (line, (product, ticker, quantity)) in lines.iter().zip([
        ("SPOT", "ETH", "1.75000000"),
        ("SPOT", "EUR", "10.00000000"),
        ("STAKING", "ETH", "0.25000000"),
    ]) {
        assert_eq!(line["product"], product);
        assert_eq!(line["ticker"], ticker);
        assert_eq!(line["quantity"].to_string(), quantity);
        assert!(line.get("principal").is_none() && line.get("interest").is_none());
    }
}

#[tokio::test]
async fn bitvavo_fills_only_missing_prices_and_keeps_recent_quotes_on_resync() {
    let server = MockServer::start().await;
    let app = app_with(&server).await;
    price(&app, "ETH", "100").await;
    let client = app.login_admin().await;
    let prices = r#"[
        {"market":"BVTEST-EUR","price":"2.50"},
        {"market":"BVTEST-USD","price":"50"},
        {"market":"ETH-EUR","price":"999"}
    ]"#;
    let usd_only = r#"[{"market":"BVTEST-USD","price":"50"}]"#;
    let mut session = None;
    for (spot, public, quote) in [
        (2, ok(usd_only), None),
        (3, ok(prices), Some(d("2.50"))),
        (4, ResponseTemplate::new(503), Some(d("2.50"))),
        (5, ok(usd_only), Some(d("2.50"))),
        (6, ok(BVTEST_EUR), Some(d("2"))),
    ] {
        let wallet = json!([
            {"symbol":"ETH","available":"1","inOrder":"0"},
            {"symbol":"EUR","available":"10","inOrder":"0"},
            {"symbol":"BVTEST","available":spot.to_string(),"inOrder":"0"}
        ]);
        let fixed = ok(r#"[{"symbol":"BVTEST","amount":"1"}]"#);
        replies(&server, ok(&wallet.to_string()), fixed).await;
        public_prices(&server, public).await;

        let result = match session {
            None => add(&client, credentials()).await,
            Some(id) => client.post(&format!("{EXCHANGE}/{id}/sync")).send().await,
        };
        assert_eq!(result.status, 200, "{}", result.text());
        let account = result.json();
        let id = account["id"].as_i64().unwrap();
        let total = d("110") + quote.unwrap_or_default() * Decimal::from(spot + 1);
        assert_eq!(d(&account["currentBalance"].to_string()), total);
        let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].balance, total);

        let holdings = get(&client, &format!("/api/accounts/{id}/holdings")).await;
        assert_eq!(holdings.as_array().unwrap().len(), 3);
        assert_line(&holdings, "EUR", None, 10, Some(d("1")));
        assert_line(&holdings, "ETH", None, 1, Some(d("100")));
        assert_line(&holdings, "BVTEST", None, spot + 1, quote);
        let positions = get(&client, &format!("/api/accounts/{id}/positions")).await;
        assert_line(&positions, "BVTEST", Some("SPOT"), spot, quote);
        assert_line(&positions, "BVTEST", Some("STAKING"), 1, quote);

        let requests = server.received_requests().await.unwrap();
        let paths: Vec<_> = requests.iter().map(|r| r.url.path()).collect();
        if session.is_none() {
            assert_eq!(paths, [SPOT, STAKING, SPOT, STAKING, PRICES]);
            let status = get(&client, &format!("{EXCHANGE}/status")).await;
            session = Some(status[0]["id"].as_i64().unwrap());
        } else {
            assert_eq!(paths, [SPOT, STAKING, PRICES]);
        }
        let request = requests.last().unwrap();
        assert_eq!(request.method, "GET");
        assert_eq!(request.url.query(), None);
        assert!(request.body.is_empty());
        assert!(!request.headers.contains_key("authorization"));
        assert!(
            !request
                .headers
                .keys()
                .any(|key| key.as_str().starts_with("bitvavo-"))
        );
    }
}

fn assert_line(
    lines: &Value,
    ticker: &str,
    product: Option<&str>,
    quantity: i32,
    price: Option<Decimal>,
) {
    let line = lines
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["ticker"] == ticker && row["product"].as_str() == product)
        .unwrap_or_else(|| panic!("missing {ticker} {product:?} in {lines}"));
    let quantity = Decimal::from(quantity);
    assert_eq!(d(&line["quantity"].to_string()), quantity, "{line}");
    let field = if product.is_some() {
        "currentPriceEur"
    } else {
        "currentPrice"
    };
    for (key, expected) in [
        (field, price),
        ("currentValueEur", price.map(|p| p * quantity)),
    ] {
        assert_eq!(line.get(key).map(|v| d(&v.to_string())), expected, "{line}");
    }
}

/// A sync writes the account before saving holdings read with their old cost.
/// Both edit routes must wait until the sync has finished that write.
async fn edit_during_sync<T>(app: &TestApp, id: i64, edit: impl Future<Output = T>) -> T {
    let mut sync = app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE account SET current_balance = current_balance WHERE id = $1")
        .bind(id)
        .execute(&mut sync)
        .await
        .unwrap();
    let (answer, ()) = tokio::join!(edit, async {
        app.wait_for_blocked(1).await;
        picsou::db::query(
            "UPDATE account_holding SET average_buy_in = 2 WHERE account_id = $1 AND ticker = 'BVTEST'",
        )
        .bind(id)
        .execute(&mut sync)
        .await
        .unwrap();
        sync.commit().await.unwrap();
    });
    answer
}

#[tokio::test]
async fn an_mcp_cost_edit_cannot_supply_a_bitvavo_quote_during_an_outage() {
    let server = MockServer::start().await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let spot = r#"[{"symbol":"BVTEST","available":"3","inOrder":"0"}]"#;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ok(BVTEST_EUR)).await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let first = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    app.clock.advance(std::time::Duration::from_secs(86_400));
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let args = json!({
        "accountId": id, "ticker": "BVTEST", "name": "Test",
        "quantity": 30, "currentPriceEur": 20, "averageBuyIn": 1
    });
    let (error, text) =
        edit_during_sync(&app, id, mcp.call_tool(2, "upsert_holding", args.clone())).await;
    assert!(!error, "{text}");
    let lines: Value = serde_json::from_str(&text).unwrap();
    assert_line(&lines, "BVTEST", None, 3, Some(d("2")));
    assert_eq!(d(&lines[0]["averageBuyIn"].to_string()), d("1"));
    let mut missing = args.clone();
    missing.as_object_mut().unwrap().remove("averageBuyIn");
    let (error, text) = mcp.call_tool(3, "upsert_holding", missing).await;
    assert!(error && text.contains("averageBuyIn"), "{text}");
    let mut new_line = args;
    new_line["ticker"] = json!("NEW");
    let (error, text) = mcp.call_tool(4, "upsert_holding", new_line).await;
    assert!(error && text.contains("ticker"), "{text}");

    let client = app.login_admin().await;
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    let sync = format!("{EXCHANGE}/{}/sync", status[0]["id"]);
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ResponseTemplate::new(503)).await;
    assert_eq!(client.post(&sync).send().await.status, 200);
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(history.len(), 2);
    assert!(history.contains(&first[0]));
    assert!(history.iter().all(|point| point.balance == d("6")));
    let stored = get(&client, &format!("/api/accounts/{id}/holdings")).await;
    assert_eq!(stored[0]["priceAsOf"], first[0].date.to_string());
    assert_eq!(d(&stored[0]["averageBuyIn"].to_string()), d("1"));
}

#[tokio::test]
async fn bitvavo_does_not_redate_a_fallback_or_write_a_partial_balance_after_expiry() {
    let server = MockServer::start().await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let wallet = |quantity: &str| {
        ResponseTemplate::new(200).set_body_json(json!([
            {"symbol":"EUR","available":"10","inOrder":"0"},
            {"symbol":"BVTEST","available":quantity,"inOrder":"0"}
        ]))
    };
    replies(&server, wallet("3"), ok("[]")).await;
    public_prices(&server, ok(BVTEST_EUR)).await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    let sync = format!("{EXCHANGE}/{}/sync", status[0]["id"]);
    let edited = client
        .put(&format!("/api/accounts/{id}/holdings/BVTEST"))
        .json(&json!({"quantity": 3, "averageBuyIn": 1.5}))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let first = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].balance, d("16"));

    // The last dated unit price values the new quantity, not the original quantity.
    let day = std::time::Duration::from_secs(86_400);
    app.clock.advance(7 * day);
    let client = app.login_admin().await;
    replies(&server, wallet("5"), ok("[]")).await;
    public_prices(&server, ResponseTemplate::new(503)).await;
    let refreshed = client.post(&sync).send().await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.text());
    assert_eq!(refreshed.json()["id"], id);
    let before = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(before.len(), 2);
    assert!(before.contains(&first[0]));
    assert!(before.iter().any(|point| point.balance == d("20")));
    let lines_url = format!("/api/accounts/{id}/holdings");
    let lines = get(&client, &lines_url).await;
    assert_line(&lines, "BVTEST", None, 5, Some(d("2")));
    let coin = lines
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["ticker"] == "BVTEST")
        .unwrap();
    assert_eq!(coin["priceAsOf"], first[0].date.to_string());
    assert_eq!(coin["priceStale"], true);
    assert_eq!(d(&coin["averageBuyIn"].to_string()), d("1.5"));

    // EUR is still priced. A partial write would fake a loss and replace the old holdings.
    app.clock.advance(day);
    let client = app.login_admin().await;
    let before_failure = get(&client, &lines_url).await;
    replies(&server, wallet("9"), ok("[]")).await;
    public_prices(&server, ok("[]")).await;
    let failed = client.post(&sync).send().await;
    assert_eq!(failed.status, 422, "{}", failed.text());
    assert_eq!(get(&client, &lines_url).await, before_failure);
    // The scheduled job must respect the same expiry, even without a new sync.
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        before
    );

    // A genuine sale removes the asset, keeping the old history on the same account.
    replies(&server, wallet("0"), ok("[]")).await;
    let sold = client.post(&sync).send().await;
    assert_eq!(sold.status, 200, "{}", sold.text());
    assert_eq!(sold.json()["id"], id);
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(history.len(), 3);
    assert!(before.iter().all(|point| history.contains(point)));
    assert_eq!(holdings(&app, id).await, [("EUR".into(), d("10"))]);
}

#[tokio::test]
async fn bitvavo_daily_history_skips_the_day_when_a_registry_price_expires() {
    let (app, _, server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let before = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(before[0].balance, d("210"));
    app.clock
        .advance(std::time::Duration::from_secs(8 * 86_400));
    let client = app.login_admin().await;
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    public_prices(&server, ok("[]")).await;
    let sync = format!("{EXCHANGE}/{}/sync", status[0]["id"]);
    assert_eq!(client.post(&sync).send().await.status, 422);
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        before
    );
    let accounts = get(&client, "/api/accounts").await;
    let wallet = accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap();
    assert_eq!(d(&wallet["currentBalance"].to_string()), d("210"));

    // Registry prices have no Bitvavo quote date. Keep the saved price visible
    // on all products without creating a fictitious fresh quote or new snapshot.
    let lines = get(&client, &format!("/api/accounts/{id}/holdings")).await;
    let eth = lines
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["ticker"] == "ETH")
        .unwrap();
    assert_eq!(d(&eth["currentValueEur"].to_string()), d("200"));
    assert_eq!(eth["priceStale"], true);
    assert!(eth["priceAsOf"].is_null());
    let positions = get(&client, &format!("/api/accounts/{id}/positions")).await;
    let direct = exchanges::get_positions(&app.state, id, admin_member(&app).await)
        .await
        .unwrap();
    let positions = positions.as_array().unwrap();
    assert_eq!(positions.len(), 3);
    assert_eq!(direct.len(), positions.len());
    for (line, row) in positions.iter().zip(direct) {
        assert_eq!(line["ticker"], row.ticker);
        assert_eq!(line["product"], row.product);
        let expected = match line["ticker"].as_str().unwrap() {
            "EUR" => "10",
            "ETH" if line["product"] == "STAKING" => "25",
            "ETH" => "175",
            _ => panic!("unexpected position"),
        };
        assert_eq!(
            d(&line["currentValueEur"].to_string()),
            d(expected),
            "{line}"
        );
        assert_eq!(line["priceStale"], true);
        assert!(line["priceAsOf"].is_null());
        assert_eq!(row.current_value_eur, Some(d(expected)));
        assert!(row.price_stale && row.price_as_of.is_none());
        assert_eq!(row.pnl_eur, Some(d("0")));
    }
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        before
    );
}

#[tokio::test]
async fn bitvavo_intraday_keeps_reserved_euros_and_coins_without_an_hourly_series() {
    let (_app, client, _server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let chart = get(
        &client,
        &format!("/api/history/net-worth/intraday?accountIds={id}"),
    )
    .await;
    let points = chart.as_array().unwrap();
    assert!(!points.is_empty());
    for point in points {
        assert_eq!(d(&point["total"].to_string()), d("210"));
        assert_eq!(d(&point["invested"].to_string()), d("210"));
    }
}

#[tokio::test]
async fn the_first_bitvavo_quote_seeds_the_buy_in_and_an_edit_keeps_the_quote() {
    let server = MockServer::start().await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let spot = r#"[{"symbol":"BVTEST","available":"3","inOrder":"0"}]"#;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ok("[]")).await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let url = format!("/api/accounts/{id}/holdings");
    let initial = get(&client, &url).await;
    assert_line(&initial, "BVTEST", None, 3, None);
    assert!(initial[0].get("averageBuyIn").is_none());

    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ok(BVTEST_EUR)).await;
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    let sync = format!("{EXCHANGE}/{}/sync", status[0]["id"]);
    assert_eq!(client.post(&sync).send().await.status, 200);
    let priced = get(&client, &url).await;
    assert_line(&priced, "BVTEST", None, 3, Some(d("2")));
    assert_eq!(d(&priced[0]["averageBuyIn"].to_string()), d("2"));

    let edit = client
        .put(&format!("{url}/BVTEST"))
        .json(&json!({"quantity": 3, "averageBuyIn": 1.5}));
    let edited = edit_during_sync(&app, id, edit.send()).await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let stored = get(&client, &url).await;
    // Without an hourly series, intraday history uses the saved EUR value after a cost edit.
    let chart = get(
        &client,
        &format!("/api/history/net-worth/intraday?accountIds={id}"),
    )
    .await;
    assert_eq!(d(&chart[0]["total"].to_string()), d("6"));
    assert_eq!(d(&chart[0]["invested"].to_string()), d("4.5"));
    assert_eq!(client.post(&sync).send().await.status, 200);
    let refreshed = get(&client, &url).await;
    for line in [&edited.json(), &stored[0], &refreshed[0]] {
        assert_eq!(d(&line["averageBuyIn"].to_string()), d("1.5"));
        assert_eq!(d(&line["currentPrice"].to_string()), d("2"));
        assert_eq!(d(&line["currentValueEur"].to_string()), d("6"));
    }
}

#[tokio::test]
async fn a_failed_bitvavo_read_saves_nothing_and_never_echoes_upstream_details() {
    let server = MockServer::start().await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let denied =
        |status: u16| ResponseTemplate::new(status).set_body_json(json!({"error": SECRET}));
    let forbidden =
        |code| ResponseTemplate::new(403).set_body_json(json!({"errorCode":code, "error": SECRET}));
    let access = "Bitvavo refused access. Check the API key, secret and View permission.";
    let limited = "Bitvavo rate limit reached. Try again later.";
    for (spot, staking, calls, expected) in [
        (denied(401), ok(FIXED), 1, access),
        (ok(WALLET), denied(403), 2, access),
        (
            forbidden(304),
            ok(FIXED),
            1,
            "Bitvavo rejected the timestamp. Check the Picsou server clock.",
        ),
        (
            forbidden(306),
            ok(FIXED),
            1,
            "Activate the API key in Bitvavo and confirm it by email.",
        ),
        (
            forbidden(307),
            ok(FIXED),
            1,
            "Check the IP restrictions on the Bitvavo API key.",
        ),
        (ok(WALLET), denied(429), 2, limited),
    ] {
        replies(&server, spot, staking).await;
        let response = add(&client, credentials()).await;
        assert_eq!(response.status, 422, "{}", response.text());
        assert_eq!(detail(&response), expected);
        assert!(!response.text().contains(SECRET));
        assert_eq!(server.received_requests().await.unwrap().len(), calls);
        assert_no_exchange_writes(&app).await;
    }
}

#[tokio::test]
async fn bitvavo_never_forwards_signed_headers_on_redirects() {
    let server = MockServer::start().await;
    let other = MockServer::start().await;
    let redirect = ResponseTemplate::new(302).insert_header("Location", other.uri());
    replies(&server, redirect, ok(FIXED)).await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let response = add(&client, credentials()).await;
    assert_eq!(response.status, 422);
    assert_eq!(detail(&response), "Bitvavo returned HTTP 302.");
    assert!(other.received_requests().await.unwrap().is_empty());
    assert_no_exchange_writes(&app).await;
}

#[tokio::test]
async fn an_invalid_bitvavo_read_keeps_the_entire_previous_snapshot() {
    let (app, client, server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    assert_eq!(status[0]["exchangeType"], "BITVAVO");
    let session = status[0]["id"].as_i64().unwrap();
    let positions = format!("/api/accounts/{id}/positions");
    let before = get(&client, &positions).await;
    let quantities = holdings(&app, id).await;
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert_eq!(history.len(), 1);

    // A changed wallet must not be recorded on its own if the second read fails.
    let changed = r#"[{"symbol":"ETH","available":"99","inOrder":"0"}]"#;
    for (spot, staking) in [
        (r#"[["ETH","99","0"]]"#, FIXED),
        (changed, r#"[["ETH","1"]]"#),
        (r#"[{"symbol":"ETH","available":"1"}]"#, FIXED),
        (
            r#"[{"symbol":"ETH","available":"1","inOrder":"-1"}]"#,
            FIXED,
        ),
        (changed, r#"[{"symbol":"ETH","amount":"oops"}]"#),
        (changed, r#"[{"symbol":"ETH","amount":"1","amount":"2"}]"#),
        (
            changed,
            r#"[{"symbol":"ETH","amount":"1"},{"symbol":"eth","amount":"2"}]"#,
        ),
        (changed, r#"{"errorCode":101}"#),
    ] {
        replies(&server, ok(spot), ok(staking)).await;
        let sync = client
            .post(&format!("{EXCHANGE}/{session}/sync"))
            .send()
            .await;
        assert_eq!(sync.status, 422, "{spot}, {staking}: {}", sync.text());
        assert!(
            detail(&sync).starts_with("BITVAVO returned an invalid response."),
            "{}",
            sync.text()
        );
    }
    // Both inputs fit NUMERIC(20,8) but their product does not.
    let large = r#"[{"symbol":"BVTEST","available":"500000000000","inOrder":"0"}]"#;
    replies(&server, ok(large), ok("[]")).await;
    public_prices(&server, ok(BVTEST_EUR)).await;
    let overflow = client
        .post(&format!("{EXCHANGE}/{session}/sync"))
        .send()
        .await;
    assert_invalid_response(
        &overflow,
        "BITVAVO",
        "The EUR valuation is outside the supported range.",
    );

    assert_eq!(session_status(&app, session).await, "ERROR");
    assert_eq!(holdings(&app, id).await, quantities);
    assert_eq!(get(&client, &positions).await, before);
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
    let after = get(&client, &format!("/api/accounts/{id}")).await;
    assert_eq!(
        d(&after["currentBalance"].to_string()),
        d(&account["currentBalance"].to_string())
    );
}
