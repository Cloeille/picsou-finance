//! Account charts must use the same positions as the corresponding valuation.

use super::*;

#[tokio::test]
async fn pyramid_uses_the_entire_last_import_when_one_bitvavo_quote_expires() {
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
    price(&app, "ETH", "300").await;
    picsou::db::query("UPDATE price_snapshot SET date = $1 WHERE ticker = 'ETH'")
        .bind(app.state.clock.today())
        .execute(&app.state.db)
        .await
        .unwrap();
    let client = app.login_admin().await;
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
