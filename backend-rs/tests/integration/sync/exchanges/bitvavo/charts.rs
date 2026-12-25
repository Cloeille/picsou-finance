//! Account charts must use the same positions as the corresponding valuation.

use super::*;

#[tokio::test]
async fn pyramid_preserves_bitvavo_market_prices_when_one_quote_expires() {
    check_allocation(false).await;
}

#[tokio::test]
async fn pyramid_preserves_registry_prices_when_a_bitvavo_quote_expires() {
    check_allocation(true).await;
}

async fn check_allocation(eth_in_registry: bool) {
    let server = MockServer::start().await;
    let spot = r#"[
        {"symbol":"ETH","available":"1","inOrder":"0"},
        {"symbol":"BVTEST","available":"50","inOrder":"0"}
    ]"#;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(
        &server,
        ok(r#"[
        {"market":"ETH-EUR","price":"100"},
        {"market":"BVTEST-EUR","price":"2"}
    ]"#),
    )
    .await;
    let app = app_with(&server).await;
    if eth_in_registry {
        price(&app, "ETH", "100").await;
    }
    let client = app.login_admin().await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let classified = client
        .put(&format!("/api/accounts/{id}/holdings/ETH/classification"))
        .json(&json!({"wealthTier": "EQUITY"}))
        .send()
        .await;
    assert!(classified.status.is_success(), "{}", classified.text());

    // Only ETH has a fresh price. Mixing that EUR 300 quote into the saved
    // EUR 200 total would create a fictitious EUR -100 crypto position.
    app.clock
        .advance(std::time::Duration::from_secs(8 * 86_400));
    if !eth_in_registry {
        price(&app, "ETH", "300").await;
    }
    picsou::db::query("UPDATE price_snapshot SET date = $1, price_eur = 300 WHERE ticker = 'ETH'")
        .bind(app.state.clock.today())
        .execute(&app.state.db)
        .await
        .unwrap();
    let client = app.login_admin().await;
    let lines = get(&client, &format!("/api/accounts/{id}/holdings")).await;
    let batch = get(&client, &format!("/api/accounts/holdings?accountIds={id}")).await;
    assert_eq!(lines, batch[id.to_string()]);
    for line in lines.as_array().unwrap() {
        assert_eq!(d(&line["currentValueEur"].to_string()), d("100"), "{line}");
        assert_eq!(line["priceStale"], true);
        let undated = eth_in_registry && line["ticker"] == "ETH";
        assert_eq!(line["priceAsOf"].is_null(), undated, "{line}");
    }
    let edited = client
        .put(&format!("/api/accounts/{id}/holdings/ETH"))
        .json(&json!({"quantity": 1, "averageBuyIn": 80}))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    assert_eq!(d(&edited.json()["currentValueEur"].to_string()), d("100"));
    assert_eq!(d(&edited.json()["pnlEur"].to_string()), d("20"));
    let pyramid = get(&client, "/api/analysis/pyramid").await;
    assert_eq!(d(&pyramid["totalAssetsEur"].to_string()), d("200"));
    for tier in ["EQUITY", "CRYPTO"] {
        let row = pyramid["tiers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["tier"] == tier)
            .unwrap();
        assert_eq!(d(&row["valueEur"].to_string()), d("100"), "{tier}");
    }
}

#[tokio::test]
async fn intraday_only_counts_an_edited_bitvavo_cost_from_the_first_hour_with_a_price() {
    let server = MockServer::start().await;
    let spot = r#"[
        {"symbol":"EUR","available":"10","inOrder":"0"},
        {"symbol":"BVTEST","available":"3","inOrder":"0"}
    ]"#;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ok("[]")).await;
    let app = TestApp::builder()
        .with_admin()
        .env("BITVAVO_BASE_URL", server.uri())
        .env("COINGECKO_BASE_URL", server.uri())
        .spawn()
        .await;
    let client = app.login_admin().await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let edited = client
        .put(&format!("/api/accounts/{id}/holdings/BVTEST"))
        .json(&json!({"quantity": 3, "averageBuyIn": 2}))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());

    picsou::db::query(
        "INSERT INTO crypto_asset (ticker, coingecko_id, name, source, resolved_at) \
         VALUES ('BVTEST', 'coin-bvtest', 'Test', 'CURATED', now())",
    )
    .execute(&app.state.db)
    .await
    .unwrap();
    let at = (app.state.clock.now() - chrono::Duration::hours(12)).timestamp_millis();
    Mock::given(method("GET"))
        .and(path("/coins/coin-bvtest/market_chart/range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"prices": [[at, 4]]})))
        .mount(&server)
        .await;

    let chart = get(
        &client,
        &format!("/api/history/net-worth/intraday?accountIds={id}"),
    )
    .await;
    let points = chart.as_array().unwrap();
    assert_eq!(points.len(), 25);
    for (hour, point) in points.iter().enumerate() {
        let (total, invested) = if hour < 12 {
            ("10", "10")
        } else {
            ("22", "16")
        };
        assert_eq!(d(&point["total"].to_string()), d(total), "{point}");
        assert_eq!(d(&point["invested"].to_string()), d(invested), "{point}");
    }
}
